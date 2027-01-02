//! End-to-End & Boundary Tests for Phase A (WeChat WAL Live Decryption & Fingerprinting)
//! and Phase B (Native Moments Full Parsing, Additive Merging, ISAAC64 Media Vault,
//! Avatar Cache, and Self-Contained Offline HTML Album Export).

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use mosu_desktop_core::moments_archive::{
    archive_moments_media_async, compute_moments_vault_stats, export_moments_html_album,
    resolve_archived_moment_media,
};
use mosu_index::IndexStore;
use mosu_model::{
    ChatDataSource, Contact, MediaKind, MediaRef, Message, MessageQuery, Moment, MomentComment,
    MosuError, ResolvedMedia, Session, SourceKind,
};
use mosu_source_wechat::{WeChatConfig, WeChatDataSource};
use rusqlite::Connection;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Minimal test helper replicating ISAAC64 encryption for a synthetic WeChat SNS `enc_idx=1` asset.
fn encrypt_isaac64_be(plain: &[u8], seed: u64) -> Vec<u8> {
    struct Isaac64 {
        randrsl: [u64; 256],
        mm: [u64; 256],
        aa: u64,
        bb: u64,
        cc: u64,
    }
    impl Isaac64 {
        fn mix(a: &mut [u64; 8]) {
            a[0] = a[0].wrapping_sub(a[4]);
            a[5] ^= a[7] >> 9;
            a[7] = a[7].wrapping_add(a[0]);
            a[1] = a[1].wrapping_sub(a[5]);
            a[6] ^= a[0] << 9;
            a[0] = a[0].wrapping_add(a[1]);
            a[2] = a[2].wrapping_sub(a[6]);
            a[7] ^= a[1] >> 23;
            a[1] = a[1].wrapping_add(a[2]);
            a[3] = a[3].wrapping_sub(a[7]);
            a[0] ^= a[2] << 15;
            a[2] = a[2].wrapping_add(a[3]);
            a[4] = a[4].wrapping_sub(a[0]);
            a[1] ^= a[3] >> 14;
            a[3] = a[3].wrapping_add(a[4]);
            a[5] = a[5].wrapping_sub(a[1]);
            a[2] ^= a[4] << 20;
            a[4] = a[4].wrapping_add(a[5]);
            a[6] = a[6].wrapping_sub(a[2]);
            a[3] ^= a[5] >> 17;
            a[5] = a[5].wrapping_add(a[6]);
            a[7] = a[7].wrapping_sub(a[3]);
            a[4] ^= a[6] << 14;
            a[6] = a[6].wrapping_add(a[7]);
        }
        fn new(seed: u64) -> Self {
            let mut s = Self {
                randrsl: [0u64; 256],
                mm: [0u64; 256],
                aa: 0,
                bb: 0,
                cc: 0,
            };
            s.randrsl[0] = seed;
            let mut a = [0x9e37_79b9_7f4a_7c13_u64; 8];
            for _ in 0..4 {
                Self::mix(&mut a);
            }
            for i in (0..256).step_by(8) {
                for j in 0..8 {
                    a[j] = a[j].wrapping_add(s.randrsl[i + j]);
                }
                Self::mix(&mut a);
                s.mm[i..i + 8].copy_from_slice(&a);
            }
            for i in (0..256).step_by(8) {
                for j in 0..8 {
                    a[j] = a[j].wrapping_add(s.mm[i + j]);
                }
                Self::mix(&mut a);
                s.mm[i..i + 8].copy_from_slice(&a);
            }
            s.isaac();
            s
        }
        fn isaac(&mut self) {
            self.cc = self.cc.wrapping_add(1);
            self.bb = self.bb.wrapping_add(self.cc);
            let mut a = self.aa;
            let mut b = self.bb;
            for i in 0..256 {
                let x = self.mm[i];
                a = match i & 3 {
                    0 => !(a ^ (a << 21)),
                    1 => a ^ (a >> 5),
                    2 => a ^ (a << 12),
                    _ => a ^ (a >> 33),
                };
                a = a.wrapping_add(self.mm[(i + 128) & 255]);
                let y = self.mm[((x >> 3) as usize) & 255]
                    .wrapping_add(a)
                    .wrapping_add(b);
                self.mm[i] = y;
                b = self.mm[((y >> 11) as usize) & 255].wrapping_add(x);
                self.randrsl[i] = b;
            }
            self.aa = a;
            self.bb = b;
        }
    }
    let mut prng = Isaac64::new(seed);
    let mut out = plain.to_vec();
    let cap = out.len().min(131_072);
    let mut idx = 0usize;
    let mut pos = 0usize;
    while pos < cap {
        if idx == 256 {
            prng.isaac();
            idx = 0;
        }
        let bytes = prng.randrsl[idx].to_be_bytes();
        idx += 1;
        for &k in &bytes {
            if pos >= cap {
                break;
            }
            out[pos] ^= k;
            pos += 1;
        }
    }
    out
}

fn build_wechat_wal_fixture(root: &Path) -> (Connection, Connection, Connection) {
    let dbs = root.join("db_storage");
    fs::create_dir_all(dbs.join("contact")).unwrap();
    fs::create_dir_all(dbs.join("session")).unwrap();
    fs::create_dir_all(dbs.join("message")).unwrap();
    fs::create_dir_all(dbs.join("sns")).unwrap();
    fs::create_dir_all(dbs.join("head_image")).unwrap();

    // contact.db
    let c_conn = Connection::open(dbs.join("contact/contact.db")).unwrap();
    c_conn
        .execute_batch(
            "CREATE TABLE contact(username TEXT PRIMARY KEY, nick_name TEXT, remark TEXT, alias TEXT, big_head_url TEXT, small_head_url TEXT);
             INSERT INTO contact VALUES ('wxid_alice', 'Alice', '林清禾', '', '', '');
             INSERT INTO contact VALUES ('wxid_bob', 'Bob', '陈明远', '', '', '');",
        )
        .unwrap();

    // session.db
    let s_conn = Connection::open(dbs.join("session/session.db")).unwrap();
    s_conn
        .execute_batch(
            "CREATE TABLE SessionTable(username TEXT PRIMARY KEY, type INTEGER, unread_count INTEGER, summary TEXT, last_timestamp INTEGER, is_hidden INTEGER);
             INSERT INTO SessionTable VALUES ('wxid_alice', 1, 0, 'hi', 1735000000, 0);",
        )
        .unwrap();

    // message_0.db in WAL mode with autocheckpoint DISABLED so new inserts live strictly in `-wal`!
    let msg_table = WeChatDataSource::table_for("wxid_alice");
    let m_conn = Connection::open(dbs.join("message/message_0.db")).unwrap();
    m_conn
        .execute_batch(&format!(
            "PRAGMA journal_mode=WAL;
             PRAGMA wal_autocheckpoint=0;
             CREATE TABLE Name2Id(rowid INTEGER PRIMARY KEY, user_name TEXT);
             INSERT INTO Name2Id VALUES (1, 'wxid_alice');
             CREATE TABLE {msg_table}(local_id INTEGER PRIMARY KEY, server_id INTEGER, local_type INTEGER, sort_seq INTEGER, real_sender_id INTEGER, create_time INTEGER, message_content BLOB, packed_info_data BLOB);
             INSERT INTO {msg_table} VALUES (1, 1001, 1, 10, 1, 1735000000, 'old checkpointed msg', NULL);
             PRAGMA wal_checkpoint(TRUNCATE);"
        ))
        .unwrap();

    // sns.db in WAL mode with autocheckpoint DISABLED
    let sns_conn = Connection::open(dbs.join("sns/sns.db")).unwrap();
    sns_conn
        .execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA wal_autocheckpoint=0;
             CREATE TABLE SnsTimeLine(tid INTEGER PRIMARY KEY DESC, user_name TEXT, content BLOB);
             PRAGMA wal_checkpoint(TRUNCATE);",
        )
        .unwrap();

    // head_image.db in WAL mode with avatar written ONLY to `-wal`
    let hi_conn = Connection::open(dbs.join("head_image/head_image.db")).unwrap();
    hi_conn
        .execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA wal_autocheckpoint=0;
             CREATE TABLE head_image(username TEXT PRIMARY KEY, image_buffer BLOB);
             PRAGMA wal_checkpoint(TRUNCATE);",
        )
        .unwrap();

    (m_conn, sns_conn, hi_conn)
}

#[test]
fn live_01_and_02_wechat_wal_live_replay_fingerprint_head_image_and_4x_sns_xml() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("wxid_demo_1234");
    let (m_conn, sns_conn, hi_conn) = build_wechat_wal_fixture(&root);

    let fp_before = WeChatDataSource::db_fingerprint(&root);

    // Insert brand-new message, rich WeChat 4.x SnsDataItem, and avatar STRICTLY into `-wal`
    let msg_table = WeChatDataSource::table_for("wxid_alice");
    m_conn
        .execute(
            &format!("INSERT INTO {msg_table} VALUES (2, 1002, 1, 20, 1, 1735000120, 'live uncheckpointed WAL message', NULL)"),
            [],
        )
        .unwrap();

    let rich_sns_xml = r#"<SnsDataItem>
        <TimelineObject>
            <id>888001</id>
            <username>wxid_alice</username>
            <createTime>1735000200</createTime>
            <contentDesc>秋日安福路咖啡 &amp; 漫步</contentDesc>
            <location city="上海" poiName="安福路" />
            <ContentObject>
                <contentStyle>3</contentStyle>
                <title>本地优先桌面工具设计笔记</title>
                <contentUrl>https://example.com/note?a=1&amp;b=2</contentUrl>
                <mediaList>
                    <media>
                        <type>2</type>
                        <url type="1" md5="aabbccdd11223344aabbccdd11223344" token="tok_img" enc_idx="1" key="987654321">http://cdn.local/pic.jpg?x=1&amp;y=2</url>
                        <thumb type="1" token="tok_img" enc_idx="1" key="987654321">http://cdn.local/thumb.jpg</thumb>
                        <size width="1080" height="1440" totalSize="51200" />
                    </media>
                </mediaList>
            </ContentObject>
        </TimelineObject>
        <like_user_list>
            <user_comment><username>wxid_bob</username><nickname>Bob</nickname><b_deleted>0</b_deleted></user_comment>
            <user_comment><username>wxid_ghost</username><nickname>DeletedUser</nickname><b_deleted>1</b_deleted></user_comment>
        </like_user_list>
        <comment_user_list>
            <user_comment>
                <comment_id>101</comment_id>
                <username>wxid_bob</username>
                <nickname>Bob</nickname>
                <content>拍得真好看！</content>
                <create_time>1735000250</create_time>
                <ref_comment_id>0</ref_comment_id>
                <b_deleted>0</b_deleted>
            </user_comment>
            <user_comment>
                <comment_id>102</comment_id>
                <username>wxid_alice</username>
                <nickname>Alice</nickname>
                <content>下次一起去喝～</content>
                <create_time>1735000300</create_time>
                <ref_comment_id>101</ref_comment_id>
                <b_deleted>0</b_deleted>
            </user_comment>
            <user_comment>
                <comment_id>103</comment_id>
                <username>wxid_bob</username>
                <content>deleted comment</content>
                <b_deleted>1</b_deleted>
            </user_comment>
        </comment_user_list>
    </SnsDataItem>"#;
    sns_conn
        .execute(
            "INSERT INTO SnsTimeLine VALUES (888001, 'wxid_alice', ?1)",
            [rich_sns_xml.as_bytes()],
        )
        .unwrap();

    let fake_jpeg = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1,
    ];
    hi_conn
        .execute(
            "INSERT INTO head_image VALUES ('wxid_alice', ?1)",
            [&fake_jpeg],
        )
        .unwrap();

    // Fingerprint MUST change immediately upon WAL writes to ingested DBs
    let fp_after = WeChatDataSource::db_fingerprint(&root);
    assert_ne!(fp_before, fp_after, "WAL writes must change db_fingerprint");

    // Noisy non-ingested DBs (biz_message, message_resource) must NOT trigger false sync wakeups
    fs::write(
        root.join("db_storage/message/biz_message_0.db-wal"),
        b"noisy-biz-wal",
    )
    .unwrap();
    fs::write(
        root.join("db_storage/message/message_resource.db-wal"),
        b"noisy-res-wal",
    )
    .unwrap();
    let fp_after_noise = WeChatDataSource::db_fingerprint(&root);
    assert_eq!(
        fp_after, fp_after_noise,
        "non-ingested noisy DBs must not perturb db_fingerprint"
    );

    // Open WeChatDataSource read-only while live connections remain open & uncheckpointed
    let ds = WeChatDataSource::open(WeChatConfig::new(&root)).unwrap();
    let msgs = ds
        .query_messages(&MessageQuery::for_session("wxid_alice"))
        .unwrap();
    assert!(
        msgs.iter()
            .any(|m| m.content == "live uncheckpointed WAL message"),
        "WAL replay must surface uncheckpointed live messages"
    );

    // Rich WeChat 4.x SnsDataItem parsed cleanly from WAL
    let moments = ds.list_moments(10, 0).unwrap();
    assert_eq!(moments.len(), 1);
    let m = &moments[0];
    assert_eq!(m.id, "888001");
    assert_eq!(m.author_name, "林清禾");
    assert_eq!(m.content, "秋日安福路咖啡 & 漫步");
    assert_eq!(m.location.as_deref(), Some("上海 · 安福路"));
    assert_eq!(m.link_title.as_deref(), Some("本地优先桌面工具设计笔记"));
    assert_eq!(
        m.link_url.as_deref(),
        Some("https://example.com/note?a=1&b=2")
    );
    assert_eq!(m.media.len(), 1);
    assert_eq!(
        m.media[0].url.as_deref(),
        Some("http://cdn.local/pic.jpg?x=1&y=2")
    );
    assert_eq!(m.media[0].enc_idx.as_deref(), Some("1"));
    assert_eq!(m.media[0].enc_key.as_deref(), Some("987654321"));
    assert_eq!(m.media[0].token.as_deref(), Some("tok_img"));
    assert_eq!(m.media[0].width, Some(1080));
    assert_eq!(m.media[0].height, Some(1440));
    // Deleted like & deleted comment filtered out, reply chain resolved!
    assert_eq!(m.likes, vec!["陈明远".to_string()]);
    assert_eq!(m.comments.len(), 2);
    assert_eq!(m.comments[0].author_name.as_deref(), Some("陈明远"));
    assert_eq!(m.comments[1].author_name.as_deref(), Some("林清禾"));
    assert_eq!(m.comments[1].reply_to_name.as_deref(), Some("陈明远"));

    // Offline avatar read directly from head_image.db-wal
    let avatar_bytes = ds.read_head_image("wxid_alice").unwrap().unwrap();
    assert_eq!(avatar_bytes, fake_jpeg);

    drop((m_conn, sns_conn, hi_conn));
}

struct SimpleMomentSource(Vec<Moment>);
impl ChatDataSource for SimpleMomentSource {
    fn source_kind(&self) -> SourceKind {
        SourceKind::WeChat
    }
    fn list_sessions(&self) -> mosu_model::Result<Vec<Session>> {
        Ok(vec![])
    }
    fn list_contacts(&self) -> mosu_model::Result<Vec<Contact>> {
        Ok(vec![])
    }
    fn query_messages(&self, _q: &MessageQuery) -> mosu_model::Result<Vec<Message>> {
        Ok(vec![])
    }
    fn list_moments(&self, limit: usize, offset: usize) -> mosu_model::Result<Vec<Moment>> {
        Ok(self.0.iter().skip(offset).take(limit).cloned().collect())
    }
    fn resolve_media(&self, _m: &MediaRef) -> mosu_model::Result<ResolvedMedia> {
        Err(MosuError::NotFound("none".into()))
    }
}

#[test]
fn live_03_moments_additive_merge_preserves_archived_media_and_history() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("index.db");
    let mut store = IndexStore::open(&db_path).unwrap();

    // Pass 1: ingest initial moment with likes [A, B], comment C1, and remote URL
    let mut m1 = Moment {
        id: "feed_keep_01".to_string(),
        source: SourceKind::WeChat,
        author_id: "wxid_a".to_string(),
        author_name: "林清禾".to_string(),
        timestamp_ms: 1_765_000_000_000,
        content: "周末爬山记录".to_string(),
        location: Some("杭州 · 北高峰".to_string()),
        media: vec![
            MediaRef::new(MediaKind::Image)
                .with_md5("deadbeef00112233445566778899aabb")
                .with_url("http://cdn.example/old.jpg"),
        ],
        likes: vec!["张三".to_string(), "李四".to_string()],
        comments: vec![MomentComment {
            comment_id: Some("c1".to_string()),
            author_id: "u1".to_string(),
            author_name: Some("张三".to_string()),
            content: "风景真好".to_string(),
            timestamp_ms: Some(1_765_000_100_000),
            ..MomentComment::default()
        }],
        ..Moment::default()
    };
    store
        .ingest_source(&SimpleMomentSource(vec![m1.clone()]))
        .unwrap();

    // Simulate media vault archiving local path into unified_moments
    m1.media[0].local_path = Some("2025-12/feed_keep_01/m0.jpg".to_string());
    store
        .update_moment_archived_media(SourceKind::WeChat, "feed_keep_01", &m1.media, None)
        .unwrap();

    // Pass 2: later WeChat sync where `local_path` is None, "张三" unliked, and a new comment C2 arrived
    let m1_later = Moment {
        id: "feed_keep_01".to_string(),
        source: SourceKind::WeChat,
        author_id: "wxid_a".to_string(),
        author_name: "林清禾".to_string(),
        timestamp_ms: 1_765_000_000_000,
        content: "周末爬山记录".to_string(),
        location: None, // missing on trimmed sync
        media: vec![
            MediaRef::new(MediaKind::Image)
                .with_md5("deadbeef00112233445566778899aabb")
                .with_url("http://cdn.example/old.jpg"),
        ],
        likes: vec!["李四".to_string(), "王五".to_string()],
        comments: vec![MomentComment {
            comment_id: Some("c2".to_string()),
            author_id: "u2".to_string(),
            author_name: Some("王五".to_string()),
            reply_to_id: Some("c1".to_string()),
            reply_to_name: Some("张三".to_string()),
            content: "下周我也去".to_string(),
            timestamp_ms: Some(1_765_000_200_000),
        }],
        ..Moment::default()
    };
    store
        .ingest_source(&SimpleMomentSource(vec![m1_later]))
        .unwrap();

    let (items, total, _) = store.query_moments(None, None, None, false, 10, 0).unwrap();
    assert_eq!(total, 1);
    let merged = &items[0];
    // Archived local media path MUST survive!
    assert_eq!(
        merged.media[0].local_path.as_deref(),
        Some("2025-12/feed_keep_01/m0.jpg")
    );
    // Location preserved!
    assert_eq!(merged.location.as_deref(), Some("杭州 · 北高峰"));
    // Likes additive: 张三 + 李四 + 王五
    assert_eq!(merged.likes, vec!["张三", "李四", "王五"]);
    // Comments additive and sorted chronologically: c1 then c2
    assert_eq!(merged.comments.len(), 2);
    assert_eq!(merged.comments[0].content, "风景真好");
    assert_eq!(merged.comments[1].content, "下周我也去");
    assert_eq!(merged.comments[1].reply_to_name.as_deref(), Some("张三"));
}

#[tokio::test]
async fn live_04_moments_vault_isaac64_download_idempotency_and_html_album() {
    let seed: u64 = 9_876_543_210_123;
    let mut plain_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F'];
    plain_jpeg.extend_from_slice(&[0x55; 1024]);
    let enc_jpeg = encrypt_isaac64_be(&plain_jpeg, seed);

    let mut plain_mp4 = vec![
        0x00, 0x00, 0x00, 0x18, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm',
    ];
    plain_mp4.extend_from_slice(&[0x11; 512]);

    let hit_count = Arc::new(Mutex::new(0usize));
    let hit_clone = hit_count.clone();
    let enc_clone = enc_jpeg.clone();
    let mp4_clone = plain_mp4.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let hit = hit_clone.clone();
            let enc = enc_clone.clone();
            let mp4 = mp4_clone.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let line = req.lines().next().unwrap_or_default();
                *hit.lock().unwrap() += 1;

                let (body, mime) = if line.contains("/enc.jpg") && line.contains("token=tok_abc") {
                    (enc, "application/octet-stream")
                } else if line.contains("/clip.mp4") {
                    (mp4, "video/mp4")
                } else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    return;
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            });
        }
    });

    let tmp = TempDir::new().unwrap();
    let mosu_home = tmp.path().join("mosu_home");
    let db_path = mosu_home.join("index.db");
    let mut store = IndexStore::open(&db_path).unwrap();

    let mut m_img = MediaRef::new(MediaKind::Image).with_url(format!("http://{addr}/enc.jpg"));
    m_img.enc_idx = Some("1".to_string());
    m_img.enc_key = Some(seed.to_string());
    m_img.token = Some("tok_abc".to_string());

    let m_vid = MediaRef::new(MediaKind::Video).with_url(format!("http://{addr}/clip.mp4"));

    let moment = Moment {
        id: "feed_vault_99".to_string(),
        source: SourceKind::WeChat,
        author_id: "wxid_alice".to_string(),
        author_name: "林清禾".to_string(),
        timestamp_ms: 1_765_000_000_000,
        content: "加密原图与视频永久归档测试".to_string(),
        location: Some("苏州 · 平江路".to_string()),
        media: vec![m_img, m_vid],
        likes: vec!["陈明远".to_string()],
        ..Moment::default()
    };
    store
        .ingest_source(&SimpleMomentSource(vec![moment]))
        .unwrap();
    drop(store);

    // First archive pass downloads, decrypts ISAAC64 JPEG + saves MP4, updates index.db
    let rep1 = archive_moments_media_async(db_path.clone(), mosu_home.clone(), true, 50)
        .await
        .unwrap();
    assert_eq!(rep1.archived_files, 2);
    assert_eq!(rep1.updated_moments, 1);
    assert_eq!(rep1.failed_files, 0);
    assert_eq!(*hit_count.lock().unwrap(), 2);

    // Verify stored bytes on disk match original plaintext JPEG and MP4 byte-for-byte
    let ro = IndexStore::open_readonly(&db_path).unwrap();
    let (items, _, _) = ro.query_moments(None, None, None, false, 10, 0).unwrap();
    let lp0 = items[0].media[0].local_path.as_deref().unwrap();
    let lp1 = items[0].media[1].local_path.as_deref().unwrap();
    let abs0 = resolve_archived_moment_media(&mosu_home, lp0).unwrap();
    let abs1 = resolve_archived_moment_media(&mosu_home, lp1).unwrap();
    assert_eq!(fs::read(&abs0).unwrap(), plain_jpeg);
    assert_eq!(fs::read(&abs1).unwrap(), plain_mp4);

    // Second archive pass MUST be idempotent (zero new HTTP hits!)
    let rep2 = archive_moments_media_async(db_path.clone(), mosu_home.clone(), true, 50)
        .await
        .unwrap();
    assert_eq!(rep2.archived_files, 0);
    assert_eq!(rep2.already_archived, 2);
    assert_eq!(
        *hit_count.lock().unwrap(),
        2,
        "must not re-download archived files"
    );

    // Vault stats check
    let stats = compute_moments_vault_stats(&db_path, &mosu_home).unwrap();
    assert_eq!(stats.total_moments, 1);
    assert_eq!(stats.archived_media_items, 2);
    assert_eq!(stats.pending_media_items, 0);

    // Export offline HTML album (normal embeds base64 JPEG; demo masks text & omits images)
    let export_dir = tmp.path().join("exports");
    let normal_html_path =
        export_moments_html_album(&items, &mosu_home, &export_dir, false).unwrap();
    let normal_html = fs::read_to_string(&normal_html_path).unwrap();
    assert!(normal_html.contains("data:image/jpeg;base64,"));
    assert!(normal_html.contains("苏州 · 平江路"));

    let demo_html_path = export_moments_html_album(&items, &mosu_home, &export_dir, true).unwrap();
    let demo_html = fs::read_to_string(&demo_html_path).unwrap();
    assert!(!demo_html.contains("data:image/jpeg;base64,"));
    assert!(!demo_html.contains("苏州 · 平江路"));
}

#[tokio::test]
async fn archive_backlog_skips_complete_pages_defers_failures_and_preserves_previews() {
    use mosu_desktop_core::moments_archive::MomentsArchiveQueue;
    let tmp = TempDir::new().unwrap();
    let home = tmp.path().to_owned();
    let db = home.join("index.db");
    let mut store = IndexStore::open(&db).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut count = 0;
        while let Ok((mut s, _)) = listener.accept().await {
            let buf = read_headers(&mut s).await;
            count += 1;
            if buf.starts_with(b"GET /gone ") {
                s.write_all(b"HTTP/1.1 410 Gone\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
            } else {
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\n\xff\xd8\xff\xe0test").await.unwrap();
            }
            if count == 3 {
                break;
            }
        }
    });
    let mut items: Vec<_> = (3..270)
        .map(|n| Moment {
            id: n.to_string(),
            timestamp_ms: n,
            ..Default::default()
        })
        .collect();
    let mut missing = MediaRef::new(MediaKind::Image).with_url(format!("http://{addr}/gone"));
    missing.thumb_url = Some(format!("http://{addr}/small"));
    let mut older = Moment {
        id: "older".into(),
        timestamp_ms: 1,
        media: vec![MediaRef::new(MediaKind::Image).with_url(format!("http://{addr}/ok"))],
        ..Default::default()
    };
    items.push(Moment {
        id: "missing".into(),
        timestamp_ms: 2,
        media: vec![missing],
        ..Default::default()
    });
    items.push(older.clone());
    store.ingest_source(&SimpleMomentSource(items)).unwrap();
    let mut queue = MomentsArchiveQueue::default();
    let first = queue.run(db.clone(), home.clone(), true, 1).await.unwrap();
    assert!(queue.more);
    assert_eq!((first.failed_files, first.archived_files), (1, 1));
    assert_eq!(
        compute_moments_vault_stats(&db, &home)
            .unwrap()
            .preview_only_items,
        1
    );
    let second = queue.run(db.clone(), home.clone(), true, 1).await.unwrap();
    assert!(!queue.more);
    assert_eq!((second.failed_files, second.archived_files), (0, 1));
    server.await.unwrap();
    let third = queue.run(db.clone(), home.clone(), true, 1).await.unwrap();
    assert_eq!((third.failed_files, third.archived_files), (0, 0));
    let (saved, _, _) = store.query_moments(None, None, None, true, 10, 0).unwrap();
    let original = saved.iter().find(|m| m.id == "older").unwrap();
    let path = original.media[0].local_path.as_deref().unwrap();
    assert_eq!(
        fs::read(resolve_archived_moment_media(&home, path).unwrap()).unwrap(),
        b"\xff\xd8\xff\xe0test"
    );
    older.media[0].token = Some("fresh".into());
    older
        .media
        .push(MediaRef::new(MediaKind::Image).with_url("https://example.org/new"));
    store
        .ingest_source(&SimpleMomentSource(vec![older]))
        .unwrap();
    store
        .update_moment_archived_media(original.source, &original.id, &original.media, None)
        .unwrap();
    let (saved, _, _) = store.query_moments(None, None, None, true, 10, 0).unwrap();
    let current = saved.iter().find(|m| m.id == "older").unwrap();
    assert_eq!(current.media.len(), 2);
    assert_eq!(current.media[0].token.as_deref(), Some("fresh"));
}

#[tokio::test]
async fn source_identity_survives_permutation_and_rejects_replacement() {
    use md5::{Digest, Md5};
    let tmp = TempDir::new().unwrap();
    let home = tmp.path().to_path_buf();
    let db = home.join("index.db");
    let mut store = IndexStore::open(&db).unwrap();
    let mut image = MediaRef::new(MediaKind::Image).with_url("https://example.org/one");
    image.sns_media_id = Some("19999999999999999991".into());
    let mut other = image.clone();
    other.sns_media_id = Some("19999999999999999992".into());
    other.md5 = Some("def".into());
    other.url = Some("https://example.org/two".into());
    let mut m = Moment {
        id: "post".into(),
        timestamp_ms: 1_765_000_000_000,
        media: vec![other.clone(), image.clone()],
        ..Default::default()
    };
    store
        .ingest_source(&SimpleMomentSource(vec![m.clone()]))
        .unwrap();
    let dir = home.join("moments_media/2025-12/post");
    fs::create_dir_all(&dir).unwrap();
    let name = format!("m0-{:x}.source", Md5::digest(b"https://example.org/one"));
    fs::write(dir.join(&name), b"sample").unwrap();
    let pass = archive_moments_media_async(db.clone(), home.clone(), false, 50)
        .await
        .unwrap();
    assert_eq!(pass.linked_sources, 1);
    let read = |db: &IndexStore| {
        db.query_moments(None, None, None, false, 1, 0)
            .unwrap()
            .0
            .remove(0)
            .media
    };
    let saved = read(&store);
    assert!(saved[0].source_local_path.is_none());
    assert!(
        saved[1]
            .source_local_path
            .as_ref()
            .unwrap()
            .ends_with(&name)
    );
    image.url = Some("https://example.org/refreshed".into());
    m.media = vec![image.clone(), other];
    store
        .ingest_source(&SimpleMomentSource(vec![m.clone()]))
        .unwrap();
    store
        .update_moment_archived_media(m.source, &m.id, &saved, None)
        .unwrap();
    assert_eq!(
        read(&store)[0].source_local_path,
        saved[1].source_local_path
    );
    assert_eq!(
        compute_moments_vault_stats(&db, &home)
            .unwrap()
            .source_only_items,
        1
    );
    image.sns_media_id = Some("19999999999999999993".into());
    image.md5 = Some("xyz".into());
    m.media = vec![image];
    store.ingest_source(&SimpleMomentSource(vec![m])).unwrap();
    let result = read(&store);
    assert!(result[0].source_local_path.is_none());
    assert_eq!(result[1].source_local_path, saved[1].source_local_path);
    assert_eq!(
        archive_moments_media_async(db, home, false, 50)
            .await
            .unwrap()
            .linked_sources,
        0
    );
}

#[tokio::test]
async fn cache_backup_requires_byte_equality_and_restores_offline() {
    use md5::{Digest, Md5};
    let tmp = TempDir::new().unwrap();
    let home = tmp.path().to_owned();
    let db = home.join("index.db");
    let mut store = IndexStore::open(&db).unwrap();
    let root = home.join("moments_media");
    let cache = root.join("wechat-cache/2026-01");
    fs::create_dir_all(&cache).unwrap();
    let bytes = b"\xff\xd8\xff\xe0aaaa";
    let rel = format!("m0-{:x}.jpg", Md5::digest(bytes));
    fs::write(root.join(&rel), bytes).unwrap();
    fs::write(cache.join("different.jpg"), b"\xff\xd8\xff\xe0bbbb").unwrap();
    let mut a = MediaRef::new(MediaKind::Image)
        .with_url("https://example.org/item")
        .with_md5("image");
    a.local_path = Some(rel.clone());
    let m = Moment {
        id: "a".into(),
        timestamp_ms: 1_765_000_000_000,
        media: vec![a],
        ..Default::default()
    };
    store.ingest_source(&SimpleMomentSource(vec![m])).unwrap();
    let read = || {
        store
            .query_moments(None, None, None, false, 1, 0)
            .unwrap()
            .0
            .remove(0)
            .media
            .remove(0)
    };
    archive_moments_media_async(db.clone(), home.clone(), false, 1)
        .await
        .unwrap();
    assert!(read().cache_local_path.is_none());
    fs::write(cache.join("match.jpg"), bytes).unwrap();
    archive_moments_media_async(db.clone(), home.clone(), false, 1)
        .await
        .unwrap();
    assert!(read().cache_local_path.unwrap().ends_with("match.jpg"));
    fs::remove_file(root.join(rel)).unwrap();
    archive_moments_media_async(db, home, false, 1)
        .await
        .unwrap();
    assert_eq!(
        fs::read(root.join(read().local_path.unwrap())).unwrap(),
        bytes
    );
}

#[tokio::test]
async fn new_ingestion_precedes_backlog_without_reordering_the_feed() {
    use mosu_desktop_core::moments_archive::MomentsArchiveQueue;
    let tmp = TempDir::new().unwrap();
    let home = tmp.path().to_owned();
    let db = home.join("index.db");
    let mut store = IndexStore::open(&db).unwrap();
    let make = |id: &str, ts: i64| Moment {
        id: id.into(),
        timestamp_ms: ts,
        media: vec![MediaRef::new(MediaKind::Image).with_md5(id)],
        ..Default::default()
    };
    let mut old = make("existing", 300);
    store
        .ingest_source(&SimpleMomentSource(vec![old.clone()]))
        .unwrap();
    store
        .connection()
        .execute("UPDATE unified_moments SET meta_json='{}'", [])
        .unwrap();
    let new = make("newly-imported", 100);
    store.ingest_source(&SimpleMomentSource(vec![new])).unwrap();
    old.likes.push("like".into());
    store.ingest_source(&SimpleMomentSource(vec![old])).unwrap();
    assert_eq!(
        store
            .query_moments(None, None, None, false, 1, 0)
            .unwrap()
            .0[0]
            .id,
        "existing"
    );
    assert_eq!(
        store.archive_candidates(1, 0).unwrap().0[0].id,
        "newly-imported"
    );
    let mut queue = MomentsArchiveQueue::default();
    queue.run(db.clone(), home.clone(), false, 1).await.unwrap();
    assert!(queue.more);
    queue.run(db, home, false, 1).await.unwrap();
    assert!(!queue.more);
}

#[tokio::test]
async fn retry_survives_restart_and_is_independent_inside_one_post() {
    use mosu_desktop_core::moments_archive::MomentsArchiveQueue;
    use mosu_model::types::ArchiveProblem;
    let tmp = TempDir::new().unwrap();
    let home = tmp.path().to_owned();
    let db = home.join("index.db");
    let mut store = IndexStore::open(&db).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for (target, header) in [
            ("/missing", "400 Bad Request\r\nX-VideoErrno: -5103144"),
            ("/busy", "503 Unavailable"),
            ("/busy", "200 OK"),
        ] {
            let (mut s, _) = listener.accept().await.unwrap();
            let buf = read_headers(&mut s).await;
            assert!(buf.starts_with(format!("GET {target} ").as_bytes()));
            s.write_all(
                format!("HTTP/1.1 {header}\r\nContent-Length: 8\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
            s.write_all(b"\xff\xd8\xff\xe0test").await.unwrap();
        }
    });
    let m = Moment {
        id: "retry".into(),
        timestamp_ms: 100,
        media: ["missing", "busy"]
            .map(|p| MediaRef::new(MediaKind::Image).with_url(format!("http://{addr}/{p}")))
            .to_vec(),
        ..Default::default()
    };
    store
        .ingest_source(&SimpleMomentSource(vec![m.clone()]))
        .unwrap();
    let mut q = MomentsArchiveQueue::default();
    let rep = q.run(db.clone(), home.clone(), true, 1).await.unwrap();
    assert_eq!(rep.failed_files, 2);
    assert!(q.next_wait().as_secs() <= 60);
    store.ingest_source(&SimpleMomentSource(vec![m])).unwrap();
    let mut q = MomentsArchiveQueue::default();
    let rep = q.run(db.clone(), home.clone(), true, 1).await.unwrap();
    assert_eq!((rep.updated_moments, rep.failed_files), (0, 0));
    let read = || store.archive_candidates(1, 0).unwrap().0.remove(0).media;
    let a = read();
    assert_eq!(
        a[0].archive_failure.as_ref().unwrap().reason,
        ArchiveProblem::MissingToken
    );
    assert_eq!(
        a[1].archive_failure.as_ref().unwrap().reason,
        ArchiveProblem::Service
    );
    store.connection().execute("UPDATE unified_moments SET media_json=json_set(media_json,'$[1].archive_failure.retry_at_ms',0)",[]).unwrap();
    let rep = q.run(db, home, true, 1).await.unwrap();
    assert_eq!((rep.archived_files, rep.failed_files), (1, 0));
    assert!(read()[1].archive_failure.is_none());
    assert_eq!(read()[0].archive_failure, a[0].archive_failure);
    server.await.unwrap();
}

#[tokio::test]
async fn refreshed_url_wakes_failed_item_without_refetching_saved_siblings() {
    use mosu_desktop_core::moments_archive::MomentsArchiveQueue;
    let tmp = TempDir::new().unwrap();
    let home = tmp.path().to_owned();
    let db = home.join("index.db");
    let mut store = IndexStore::open(&db).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for (target, header) in [
            (
                "/first?token=old",
                "400 Bad Request\r\nX-VideoErrno: -5103142",
            ),
            ("/second", "200 OK"),
            ("/first?token=new", "404 Not Found"),
            ("/replaced?sign=ok", "200 OK"),
        ] {
            let (mut s, _) =
                tokio::time::timeout(std::time::Duration::from_secs(5), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
            let buf = read_headers(&mut s).await;
            assert!(buf.starts_with(format!("GET {target} ").as_bytes()));
            s.write_all(
                format!("HTTP/1.1 {header}\r\nContent-Length: 8\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
            s.write_all(b"\xff\xd8\xff\xe0test").await.unwrap();
        }
    });
    let mut m = Moment {
        id: "refresh".into(),
        timestamp_ms: 100,
        media: ["first", "second"]
            .map(|p| MediaRef::new(MediaKind::Image).with_url(format!("http://{addr}/{p}")))
            .to_vec(),
        ..Default::default()
    };
    m.media[0].sns_media_id = Some("7001".into());
    m.media[0].token = Some("old".into());
    let mut q = MomentsArchiveQueue::default();
    let read = |s: &IndexStore| s.archive_candidates(1, 0).unwrap().0.remove(0).media;
    store
        .ingest_source(&SimpleMomentSource(vec![m.clone()]))
        .unwrap();
    assert_eq!(
        q.run(db.clone(), home.clone(), true, 1)
            .await
            .unwrap()
            .archived_files,
        1
    );
    let old = read(&store);
    assert!(
        old[0]
            .archive_failure
            .as_ref()
            .unwrap()
            .retry_at_ms
            .is_none()
    );
    m.media[0].token = Some("new".into());
    store
        .ingest_source(&SimpleMomentSource(vec![m.clone()]))
        .unwrap();
    assert_eq!(
        q.run(db.clone(), home.clone(), true, 1)
            .await
            .unwrap()
            .failed_files,
        1
    );
    assert_eq!(
        read(&store)[0].archive_failure.as_ref().unwrap().attempts,
        1
    );
    m.media[0].url = Some(format!("http://{addr}/replaced?sign=ok"));
    m.media[0].token = None;
    m.media[0].enc_idx = Some("1".into());
    store
        .ingest_source(&SimpleMomentSource(vec![m.clone()]))
        .unwrap();
    store
        .update_moment_archived_media(m.source, &m.id, &old, None)
        .unwrap();
    assert!(read(&store)[0].archive_failure.is_none());
    assert_eq!(q.run(db, home, true, 1).await.unwrap().archived_files, 1);
    let saved = read(&store);
    assert_eq!(saved.len(), 2);
    assert!(
        saved
            .iter()
            .all(|a| a.local_path.is_some() && a.archive_failure.is_none())
    );
    assert_eq!(old[1].local_path, saved[1].local_path);
    server.await.unwrap();
}

#[test]
fn pending_filter_keeps_pagination_search_and_rejects_stale_paths() {
    use mosu_desktop_core::moments_archive::pending_moments_page;
    use mosu_model::types::{ArchiveFailure, ArchiveProblem};
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let db = home.join("index.db");
    let mut store = IndexStore::open(&db).unwrap();
    fs::create_dir(home.join("moments_media")).unwrap();
    fs::write(home.join("moments_media/ok.jpg"), b"test").unwrap();
    let posts: Vec<_> = (0..270)
        .map(|i| {
            let mut a =
                MediaRef::new(MediaKind::Image).with_url(format!("https://example.org/{i}"));
            a.local_path = Some(if i % 100 == 0 { "gone.jpg" } else { "ok.jpg" }.into());
            if i == 100 || i == 200 {
                a.archive_failure = Some(ArchiveFailure {
                    reason: if i == 100 {
                        ArchiveProblem::Network
                    } else {
                        ArchiveProblem::Expired
                    },
                    http_status: None,
                    last_attempt_ms: 0,
                    retry_at_ms: (i == 100).then_some(1000),
                    attempts: 1,
                });
            }
            Moment {
                id: i.to_string(),
                timestamp_ms: i,
                author_name: if i == 0 { "A" } else { "B" }.into(),
                content: format!("测试 {i}"),
                media: vec![a],
                ..Default::default()
            }
        })
        .collect();
    store.ingest_source(&SimpleMomentSource(posts)).unwrap();
    let stats = compute_moments_vault_stats(&db, home).unwrap();
    assert_eq!(
        (
            stats.pending_media_items,
            stats.scheduled_items,
            stats.waiting_items
        ),
        (3, 1, 1)
    );
    let first = pending_moments_page(&db, home, None, None, None, 2, 0).unwrap();
    assert_eq!(first.total, 3);
    assert!(first.has_more);
    assert!(first.items[0].media[0].local_path.is_none());
    let last = pending_moments_page(&db, home, None, None, None, 2, 2).unwrap();
    assert_eq!(last.items[0].id, "0");
    assert!(!last.has_more);
    // Internal queue timestamps must not become keyword hits.
    store
        .connection()
        .execute(
            "UPDATE unified_moments SET meta_json=json_set(meta_json,'$.archive_queued_at_ms',100)",
            [],
        )
        .unwrap();
    let matched = pending_moments_page(&db, home, Some("B"), Some("100"), None, 2, 0).unwrap();
    assert_eq!(matched.total, 1);
    assert_eq!(matched.items[0].id, "100");
}

#[tokio::test]
async fn shared_card_uses_local_preview_and_never_retries_a_blocked_original() {
    use mosu_desktop_core::moments_archive::{MomentsArchiveQueue, check_display_paths};
    use mosu_model::types::{ArchiveFailure, ArchiveProblem};
    let tmp = TempDir::new().unwrap();
    let home = tmp.path().to_owned();
    let db = home.join("index.db");
    let mut store = IndexStore::open(&db).unwrap();
    fs::create_dir(home.join("moments_media")).unwrap();
    fs::write(home.join("moments_media/preview.jpg"), b"test").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("http://{addr}/poster");
    let mut posts = Vec::new();
    for n in 0..7 {
        let mut a = MediaRef::new(if n == 1 {
            MediaKind::Image
        } else {
            MediaKind::Video
        })
        .with_url(format!("http://{addr}/file{n}"));
        a.thumb_url = Some(url.clone());
        if n == 0 {
            a.archive_failure = Some(ArchiveFailure {
                reason: ArchiveProblem::Expired,
                http_status: Some(400),
                attempts: 1,
                last_attempt_ms: 0,
                retry_at_ms: None,
            });
        } else {
            a.local_path = Some("preview.jpg".into());
            if n != 1 {
                a.thumb_local_path = Some("preview.jpg".into());
            }
        }
        posts.push(Moment {
            id: n.to_string(),
            link_thumb: Some(url.clone()),
            media: vec![a],
            ..Default::default()
        });
    }
    store.ingest_source(&SimpleMomentSource(posts)).unwrap();
    let mut queue = MomentsArchiveQueue::default();
    let rep = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        queue.run(db, home.clone(), true, 3),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(!queue.more);
    assert_eq!((rep.failed_files, rep.archived_files), (0, 0));
    for mut m in store.archive_candidates(10, 0).unwrap().0 {
        check_display_paths(&home, &mut m);
        assert_eq!(
            m.link_thumb.as_deref(),
            (m.id != "0").then_some("preview.jpg")
        );
    }
}

#[tokio::test]
async fn preview_uses_only_its_own_parameters_after_an_original_expires() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path().to_owned();
    let db = home.join("index.db");
    let mut store = IndexStore::open(&db).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for (target, header) in [
            (
                "/media?token=original&idx=1",
                "400 Bad Request\r\nX-VideoErrno: -5103142",
            ),
            ("/thumb?token=poster&idx=2", "200 OK"),
        ] {
            let (mut s, _) =
                tokio::time::timeout(std::time::Duration::from_secs(5), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
            let buf = read_headers(&mut s).await;
            assert!(buf.starts_with(format!("GET {target} ").as_bytes()));
            s.write_all(
                format!("HTTP/1.1 {header}\r\nContent-Length: 8\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
            s.write_all(b"\xff\xd8\xff\xe0test").await.unwrap();
        }
    });
    let mut a = MediaRef::new(MediaKind::Image).with_url(format!("http://{addr}/media"));
    a.token = Some("original".into());
    a.enc_idx = Some("1".into());
    a.thumb_url = Some(format!("http://{addr}/thumb"));
    a.thumb_token = Some("poster".into());
    a.thumb_enc_idx = Some("2".into());
    let m = Moment {
        id: "thumbnail".into(),
        timestamp_ms: 42,
        media: vec![a],
        ..Default::default()
    };
    store.ingest_source(&SimpleMomentSource(vec![m])).unwrap();
    let rep = archive_moments_media_async(db.clone(), home.clone(), true, 1)
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!((rep.archived_files, rep.failed_files), (1, 1));
    let stats = compute_moments_vault_stats(&db, &home).unwrap();
    assert_eq!(
        (
            stats.archived_media_items,
            stats.preview_only_items,
            stats.waiting_items
        ),
        (0, 1, 1)
    );
}

async fn read_headers(socket: &mut tokio::net::TcpStream) -> Vec<u8> {
    let mut buf = Vec::new();
    while !buf.ends_with(b"\r\n\r\n") {
        assert!(buf.len() < 16384, "oversized test request");
        buf.push(socket.read_u8().await.unwrap());
    }
    buf
}

//! End-to-end regression suite covering the GitHub-benchmarked UX upgrades:
//! 1. Cache storage breakdown & safe cleanup (preserving base caches & permanent Moments vault)
//! 2. Full-pipeline system diagnostics & demo_mode outbound isolation
//! 3. Two-person interaction ("双人互动") metrics + offline HTML souvenir export
//! 4. Session media gallery query + upgraded widescreen offline HTML chat reader

use std::fs;
use std::time::Duration;

use mosu_analytics::{ExportFormat, export_messages};
use mosu_desktop_core::backend::{GuiConfig, GuiLlmConfig};
use mosu_desktop_core::{
    Archive, cleanup_stale_caches, compute_cache_storage_stats, compute_duo_report,
    export_duo_report_html, load_session_media_gallery, run_system_diagnostics_async,
};
use mosu_index::IndexStore;
use mosu_model::{
    ChatDataSource, Contact, MediaKind, MediaRef, Message, MessageKind, MessageQuery, Moment,
    MosuError, ResolvedMedia, Session, SessionKind, SourceKind,
};
use tempfile::TempDir;

struct SyntheticPairSource {
    sessions: Vec<Session>,
    messages: Vec<Message>,
}

impl ChatDataSource for SyntheticPairSource {
    fn source_kind(&self) -> SourceKind {
        SourceKind::WeChat
    }
    fn list_sessions(&self) -> mosu_model::Result<Vec<Session>> {
        Ok(self.sessions.clone())
    }
    fn list_contacts(&self) -> mosu_model::Result<Vec<Contact>> {
        Ok(vec![])
    }
    fn query_messages(&self, q: &MessageQuery) -> mosu_model::Result<Vec<Message>> {
        let mut out: Vec<Message> = self
            .messages
            .iter()
            .filter(|m| {
                q.session_id
                    .as_deref()
                    .is_none_or(|sid| m.session_id == sid)
            })
            .cloned()
            .collect();
        out.sort_by_key(|m| m.timestamp_ms);
        Ok(out.into_iter().skip(q.offset).take(q.limit).collect())
    }
    fn list_moments(&self, _limit: usize, _offset: usize) -> mosu_model::Result<Vec<Moment>> {
        Ok(vec![])
    }
    fn resolve_media(&self, _m: &MediaRef) -> mosu_model::Result<ResolvedMedia> {
        Err(MosuError::NotFound("synthetic".into()))
    }
}

#[test]
fn ux_01_cache_storage_stats_and_safe_cleanup_preserves_vault() {
    let tmp = TempDir::new().unwrap();
    let mosu_home = tmp.path().join("mosu_home");
    let wc_dir = tmp.path().join("wechat_acc");
    let wc_cache = wc_dir.join(".mosu_cache");
    let qq_cache = mosu_home.join("qqnt-cache");
    let moments_dir = mosu_home.join("moments_media/2026-12/feed1");
    let avatars_dir = mosu_home.join("avatars");
    fs::create_dir_all(&wc_cache).unwrap();
    fs::create_dir_all(&qq_cache).unwrap();
    fs::create_dir_all(&moments_dir).unwrap();
    fs::create_dir_all(&avatars_dir).unwrap();

    // Base + newest active (MUST be kept)
    fs::write(wc_cache.join("message_0_base.db"), vec![1u8; 4096]).unwrap();
    fs::write(wc_cache.join("message_0_base.db.macs"), vec![2u8; 512]).unwrap();
    fs::write(
        wc_cache.join("message_0_active_100_1_0_0.db"),
        vec![3u8; 2048],
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(
        wc_cache.join("message_0_active_100_2_0_0.db"),
        vec![4u8; 2048],
    )
    .unwrap();

    // Legacy & transient leftovers (MUST be cleaned)
    fs::write(wc_cache.join("message_0_plain_100_1.db"), vec![5u8; 8192]).unwrap();
    fs::write(wc_cache.join("message_0_active.part"), vec![6u8; 1024]).unwrap();
    fs::write(qq_cache.join("nt_msg.part"), vec![7u8; 4096]).unwrap();

    // Permanent moments vault (MUST NEVER be cleaned)
    let permanent_photo = moments_dir.join("m0.jpg");
    fs::write(&permanent_photo, vec![0xFFu8; 3000]).unwrap();
    fs::write(avatars_dir.join("alice.jpg"), vec![0xEEu8; 1000]).unwrap();

    let before = compute_cache_storage_stats(&mosu_home, Some(&wc_dir), false);
    assert!(before.total_bytes >= 25_000);
    assert!(before.buckets.iter().any(|b| b.id == "wechat_cache"));
    assert!(
        before
            .buckets
            .iter()
            .any(|b| b.id == "moments_media" && !b.cleanable)
    );

    let rep = cleanup_stale_caches(&mosu_home, Some(&wc_dir), false);
    assert_eq!(
        rep.removed_files, 4,
        "old active + legacy plain + 2 .part files"
    );
    assert!(wc_cache.join("message_0_base.db").is_file());
    assert!(wc_cache.join("message_0_base.db.macs").is_file());
    assert!(wc_cache.join("message_0_active_100_2_0_0.db").is_file());
    assert!(!wc_cache.join("message_0_active_100_1_0_0.db").is_file());
    assert!(!wc_cache.join("message_0_plain_100_1.db").is_file());
    assert!(
        permanent_photo.is_file(),
        "permanent Moments vault must never be deleted"
    );
    assert!(
        avatars_dir.join("alice.jpg").is_file(),
        "avatars kept when include_avatars=false"
    );
}

#[tokio::test]
async fn ux_02_system_diagnostics_and_demo_mode_isolation() {
    let tmp = TempDir::new().unwrap();
    let idx_path = tmp.path().join("index.db");
    let store = IndexStore::open(&idx_path).unwrap();
    drop(store);

    let cfg = GuiConfig {
        llm: Some(GuiLlmConfig {
            base_url: Some("http://127.0.0.1:9/v1".to_string()),
            api_key: Some("demo-placeholder-token-unused".to_string()),
            model: Some("test-model".to_string()),
            ..GuiLlmConfig::default()
        }),
        ..GuiConfig::default()
    };

    // In demo_mode, diagnostics MUST skip external LLM HTTP probe and warn cleanly
    let rep = run_system_diagnostics_async(idx_path, cfg, true).await;
    assert!(rep.items.iter().any(|i| i.id == "index_db"));
    let llm_item = rep
        .items
        .iter()
        .find(|i| i.id == "llm_gateway")
        .expect("llm_gateway item");
    assert_eq!(llm_item.status, "warn");
    assert!(llm_item.detail.contains("演示脱敏"));
}

#[test]
fn ux_03_duo_report_metrics_and_offline_html_export() {
    let tmp = TempDir::new().unwrap();
    let idx_path = tmp.path().join("index.db");
    let mut store = IndexStore::open(&idx_path).unwrap();

    // Build synthetic two-person conversation across 2 topic windows (gap > 4h) + late night msg
    // 2026-06-15 10:00:00 UTC+8 = 1781488800_000 ms (approx)
    let base_ts: i64 = 1_781_488_800_000;
    let msgs = vec![
        Message {
            source: SourceKind::WeChat,
            id: "m1".into(),
            session_id: "wxid_friend".into(),
            kind: MessageKind::Text,
            timestamp_ms: base_ts,
            is_self: true,
            sender_id: "wxid_me".into(),
            sender_name: "我".into(),
            content: "周末去安福路喝咖啡吗？".into(),
            media: None,
            raw_type: 1,
        },
        Message {
            source: SourceKind::WeChat,
            id: "m2".into(),
            session_id: "wxid_friend".into(),
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 120_000, // peer replies in 2 min
            is_self: false,
            sender_id: "wxid_friend".into(),
            sender_name: "林清禾".into(),
            content: "好呀！安福路那家手冲咖啡超棒".into(),
            media: None,
            raw_type: 1,
        },
        Message {
            source: SourceKind::WeChat,
            id: "m3".into(),
            session_id: "wxid_friend".into(),
            kind: MessageKind::Image,
            timestamp_ms: base_ts + 180_000, // self replies in 1 min
            is_self: true,
            sender_id: "wxid_me".into(),
            sender_name: "我".into(),
            content: "[图片]".into(),
            media: Some(MediaRef::new(MediaKind::Image).with_md5("aabbccdd11223344")),
            raw_type: 3,
        },
        Message {
            source: SourceKind::WeChat,
            id: "m4".into(),
            session_id: "wxid_friend".into(),
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 5 * 3600 * 1000, // 5 hours later: peer initiates new topic
            is_self: false,
            sender_id: "wxid_friend".into(),
            sender_name: "林清禾".into(),
            content: "咖啡馆我已经订好位置啦".into(),
            media: None,
            raw_type: 1,
        },
        Message {
            source: SourceKind::WeChat,
            id: "m5".into(),
            session_id: "wxid_friend".into(),
            kind: MessageKind::Video,
            timestamp_ms: base_ts + 5 * 3600 * 1000 + 60_000,
            is_self: false,
            sender_id: "wxid_friend".into(),
            sender_name: "林清禾".into(),
            content: "[视频]".into(),
            media: Some(MediaRef::new(MediaKind::Video).with_local_path("clip.mp4")),
            raw_type: 43,
        },
    ];

    let src = SyntheticPairSource {
        sessions: vec![Session {
            id: "wxid_friend".into(),
            source: SourceKind::WeChat,
            kind: SessionKind::Direct,
            title: "林清禾<script>".into(),
            last_message_ts_ms: Some(base_ts + 5 * 3600 * 1000 + 60_000),
            last_message_preview: Some("[视频]".into()),
            message_count: 5,
            unread_count: 0,
            is_pinned: false,
            is_muted: false,
            avatar: None,
        }],
        messages: msgs.clone(),
    };
    store.ingest_source(&src).unwrap();
    drop(store);

    let archive = Archive::Index(idx_path);

    // 1. Duo report calculation + XSS-safe HTML export
    let duo = compute_duo_report(
        &archive,
        SourceKind::WeChat,
        "wxid_friend",
        "林清禾<script>",
        false,
    )
    .unwrap();
    assert_eq!(duo.total_messages, 5);
    assert_eq!(duo.my_messages, 2);
    assert_eq!(duo.peer_messages, 3);
    assert_eq!(duo.my_initiations, 1);
    assert_eq!(duo.peer_initiations, 1);
    assert_eq!(duo.my_avg_reply_secs, Some(60));
    assert_eq!(duo.peer_avg_reply_secs, Some(120));

    let out_html = export_duo_report_html(&duo, tmp.path()).unwrap();
    let html_str = fs::read_to_string(&out_html).unwrap();
    assert!(html_str.contains("MOSU · 双人互动纪念页"));
    assert!(
        html_str.contains("&lt;script&gt;"),
        "title must be HTML-escaped"
    );
    assert!(!html_str.contains("林清禾<script>"));

    // 2. Session media gallery query (newest first, images + videos)
    let gallery =
        load_session_media_gallery(&archive, SourceKind::WeChat, "wxid_friend", 50).unwrap();
    assert_eq!(gallery.len(), 2);
    assert_eq!(gallery[0].message_id, "m5");
    assert_eq!(gallery[0].kind, MediaKind::Video);
    assert_eq!(gallery[1].message_id, "m3");
    assert_eq!(gallery[1].kind, MediaKind::Image);

    // 3. Upgraded widescreen offline HTML chat reader
    let chat_html_path = tmp.path().join("chat_offline.html");
    export_messages(&msgs, "林清禾<script>", ExportFormat::Html, &chat_html_path).unwrap();
    let chat_html = fs::read_to_string(&chat_html_path).unwrap();
    assert!(chat_html.contains("id=\"btn-toggle-side\""));
    assert!(chat_html.contains("id=\"f-q\""));
    assert!(chat_html.contains("id=\"f-sender\""));
    assert!(chat_html.contains("id=\"f-kind\""));
    assert!(chat_html.contains("id=\"f-start\""));
    assert!(chat_html.contains("id=\"btn-theme\""));
    assert!(!chat_html.contains("<title>林清禾<script>"));
}

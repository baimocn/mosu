//! QQ NT data source adapter (1024B header, `nt_msg.db`, protobuf, media).

pub mod dataset;
pub mod locate;
pub mod protobuf;
pub mod wrapper;

pub const CRATE_NAME: &str = "mosu-source-qqnt";

pub use dataset::{QqNtConfig, QqNtDataSource};
pub use locate::{
    DB_NAME, DEFAULT_ALLOW_MISMATCH, DbInfo, LoginAccount, QQNT_LOGIN_DB_KEY, UnlockReport,
    default_db_dirs, find_login_db_for_account, info, locate, login_accounts, unlock,
    unlock_cached, verify,
};
pub use protobuf::{FieldValue, ParsedMessageBody, RawField, decode_fields, parse_message_blob};
pub use wrapper::{HEADER_LEN, QQ_MAGIC, QQ_TAG, QQHeader, SQLITE_MAGIC, is_qqnt, sniff};

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use aes::Aes256;
    use cbc::Encryptor;
    use cipher::block_padding::NoPadding;
    use cipher::{BlockEncryptMut, KeyIvInit};
    use mosu_crypto::{Key, MAGIC, QQ_NT, derive_keys, page_mac};
    use mosu_model::{
        ChatDataSource, MediaKind, MediaRef, MediaResolver, MessageKind, MessageQuery, MosuError,
        SessionKind, SourceKind,
    };
    use rusqlite::Connection;
    use tempfile::TempDir;

    use super::*;

    const PASSPHRASE: &str = "Z68aUxXXabcd1234";

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut byte = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if v == 0 {
                break;
            }
        }
    }

    fn pb_bytes(field: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        encode_varint((u64::from(field) << 3) | 2, &mut out);
        encode_varint(payload.len() as u64, &mut out);
        out.extend_from_slice(payload);
        out
    }

    fn pb_varint(field: u32, val: u64) -> Vec<u8> {
        let mut out = Vec::new();
        encode_varint(u64::from(field) << 3, &mut out);
        encode_varint(val, &mut out);
        out
    }

    fn make_synthetic_sqlite(page_size: usize, num_pages: usize) -> Vec<u8> {
        let mut plain = vec![0u8; page_size * num_pages];
        plain[0..16].copy_from_slice(MAGIC);
        plain[16..18].copy_from_slice(&(page_size as u16).to_be_bytes());
        for pg in 0..num_pages {
            let base = pg * page_size;
            let start = if pg == 0 { 100 } else { 0 };
            for (i, b) in plain[base + start..base + page_size - 48]
                .iter_mut()
                .enumerate()
            {
                *b = ((pg * 29 + i * 13 + 7) & 0xFF) as u8;
            }
        }
        plain
    }

    fn encrypt_qqnt_bytes(
        plain: &[u8],
        passphrase: &str,
        salt: [u8; 16],
        header_extra: &[u8],
    ) -> Vec<u8> {
        let page_size = QQ_NT.page_size();
        assert_eq!(plain.len() % page_size, 0);
        let key = Key::passphrase(passphrase);
        let (enc_key, mac_key) = derive_keys(&key, &salt, &QQ_NT).unwrap();

        let mut head = vec![0u8; HEADER_LEN];
        head[0..16].copy_from_slice(QQ_MAGIC);
        head[0x20..0x28].copy_from_slice(QQ_TAG);
        let n = header_extra.len().min(HEADER_LEN - 0x28);
        head[0x28..0x28 + n].copy_from_slice(&header_extra[..n]);

        let mut out = Vec::with_capacity(HEADER_LEN + plain.len());
        out.extend_from_slice(&head);

        let num_pages = plain.len() / page_size;
        for pg_idx in 0..num_pages {
            let pgno = (pg_idx + 1) as u32;
            let pt = &plain[pg_idx * page_size..(pg_idx + 1) * page_size];
            let mut enc_page = vec![0u8; page_size];
            let iv: [u8; 16] = core::array::from_fn(|i| ((pg_idx * 19 + i * 7 + 3) & 0xFF) as u8);

            let (ct_start, pt_slice) = if pgno == 1 {
                enc_page[0..16].copy_from_slice(&salt);
                (16, &pt[16..QQ_NT.iv_off()])
            } else {
                (0, &pt[0..QQ_NT.iv_off()])
            };

            {
                let dst = &mut enc_page[ct_start..QQ_NT.iv_off()];
                Encryptor::<Aes256>::new_from_slices(&enc_key, &iv)
                    .unwrap()
                    .encrypt_padded_b2b_mut::<NoPadding>(pt_slice, dst)
                    .unwrap();
            }

            enc_page[QQ_NT.iv_off()..QQ_NT.mac_off()].copy_from_slice(&iv);
            let mac = page_mac(
                &mac_key,
                &enc_page[ct_start..QQ_NT.iv_off()],
                &iv,
                pgno,
                &QQ_NT,
            );
            enc_page[QQ_NT.mac_off()..QQ_NT.mac_off() + QQ_NT.mac_len()].copy_from_slice(&mac);
            out.extend_from_slice(&enc_page);
        }

        out
    }

    fn create_mock_plain_nt_msg_db(path: &Path) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE profile_info (
                uid TEXT PRIMARY KEY,
                nick TEXT,
                remark TEXT,
                qid TEXT,
                avatar TEXT,
                is_group INTEGER DEFAULT 0
            );
            CREATE TABLE recent_contact_v3_table (
                "40021" TEXT PRIMARY KEY,
                "40095" TEXT,
                "40010" INTEGER,
                "40050" INTEGER,
                msg_preview TEXT,
                unread_cnt INTEGER,
                is_top INTEGER
            );
            -- Real QQ NT numeric schema (c2c_msg_table): 40013=direction,
            -- 40020=sender uid, 40021=peer uid, 40033=sender QQ, 40093=nickname.
            CREATE TABLE c2c_msg_table (
                "40001" TEXT PRIMARY KEY,
                "40010" INTEGER,
                "40011" INTEGER,
                "40013" INTEGER,
                "40020" TEXT,
                "40021" TEXT,
                "40027" INTEGER,
                "40030" INTEGER,
                "40033" INTEGER,
                "40050" INTEGER,
                "40058" INTEGER,
                "40093" TEXT,
                "40800" BLOB
            );
            -- Real QQ NT numeric schema (group_msg_table): 40090=group card,
            -- 40093=default nickname.
            CREATE TABLE group_msg_table (
                "40001" TEXT PRIMARY KEY,
                "40003" INTEGER,
                "40010" INTEGER,
                "40011" INTEGER,
                "40013" INTEGER,
                "40020" TEXT,
                "40021" TEXT,
                "40027" INTEGER,
                "40030" INTEGER,
                "40033" INTEGER,
                "40050" INTEGER,
                "40090" TEXT,
                "40093" TEXT,
                "40800" BLOB
            );
            "#,
        )
        .unwrap();

        conn.execute(
            "INSERT INTO profile_info(uid, nick, remark, qid, is_group) VALUES (?1, ?2, ?3, ?4, 0)",
            ("u_alice", "Alice", "Alice (Work)", "alice_q"),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO profile_info(uid, nick, remark, qid, is_group) VALUES (?1, ?2, ?3, ?4, 0)",
            ("u_me", "Me", "", "me_q"),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO profile_info(uid, nick, remark, qid, is_group) VALUES (?1, ?2, ?3, ?4, 1)",
            ("90001", "Rust Study Group", "", ""),
        )
        .unwrap();

        conn.execute(
            r#"INSERT INTO recent_contact_v3_table("40021","40095","40010","40050",msg_preview,unread_cnt,is_top)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)"#,
            ("u_alice", "Alice (Work)", 1, 1_734_160_100i64, "See photo", 1, 1),
        )
        .unwrap();

        let text_pb = pb_bytes(1, &pb_bytes(1, "你好，QQ NT！".as_bytes()));
        let mut img_elem = pb_varint(45002, 2);
        img_elem.extend(pb_bytes(2, b"d41d8cd98f00b204e9800998ecf8427e"));
        img_elem.extend(pb_bytes(3, b"photo.png"));
        let img_pb = pb_bytes(1, &img_elem);

        conn.execute(
            r#"INSERT INTO c2c_msg_table("40001","40010","40011","40013","40020","40021","40027","40030","40033","40050","40058","40093","40800")
               VALUES (?1, 1, 2, 0, ?2, ?3, 1, 10001, 10001, ?4, ?4, ?5, ?6)"#,
            ("c2c_1", "u_alice", "u_alice", 1_734_160_000i64, "Alice", &text_pb),
        )
        .unwrap();
        conn.execute(
            r#"INSERT INTO c2c_msg_table("40001","40010","40011","40013","40020","40021","40027","40030","40033","40050","40058","40093","40800")
               VALUES (?1, 1, 2, 1, ?2, ?3, 1, 10001, 20002, ?4, ?4, ?5, ?6)"#,
            ("c2c_2", "u_me", "u_alice", 1_734_160_100i64, "Me", &img_pb),
        )
        .unwrap();

        let group_pb = pb_bytes(1, &pb_bytes(2, "cargo test 全部通过".as_bytes()));
        conn.execute(
            r#"INSERT INTO group_msg_table("40001","40003","40010","40011","40013","40020","40021","40027","40030","40033","40050","40090","40093","40800")
               VALUES (?1, 1, 2, 2, 0, ?2, ?3, 1, 90001, 10001, ?4, ?5, ?6, ?7)"#,
            (
                "grp_1",
                "u_bob",
                "90001",
                1_734_160_200i64,
                "Bob",
                "BobNick",
                &group_pb,
            ),
        )
        .unwrap();
        conn.execute(
            r#"INSERT INTO group_msg_table("40001","40003","40010","40011","40013","40020","40021","40027","40030","40033","40050","40090","40093","40800")
               VALUES (?1, 2, 2, 2, 3, '', ?2, 2, 90001, 0, ?3, '', '', NULL)"#,
            ("grp_2", "90001", 1_734_160_300i64),
        )
        .unwrap();
    }

    #[test]
    fn test_wrapper_sniff_is_qqnt_and_rejects_bad_files() {
        let dir = TempDir::new().unwrap();
        let plain = make_synthetic_sqlite(QQ_NT.page_size(), 4);
        let salt = [0x42u8; 16];
        let enc = encrypt_qqnt_bytes(&plain, PASSPHRASE, salt, b" Z68aUxXX HMAC_SHA1");

        let enc_path = dir.path().join("nt_msg.db");
        fs::write(&enc_path, &enc).unwrap();

        assert!(is_qqnt(&enc_path));
        let hdr = sniff(&enc_path).unwrap();
        assert!(hdr.ok());
        assert_eq!(hdr.header_len, HEADER_LEN);
        assert_eq!(hdr.salt, salt);
        assert_eq!(hdr.marker, "HMAC_SHA1");
        assert_eq!(hdr.rand, "Z68aUxXX");

        // Plain SQLite without QQ_NT DB tag must be rejected with MosuError::Crypto
        let plain_path = dir.path().join("plain.db");
        fs::write(&plain_path, &plain).unwrap();
        assert!(!is_qqnt(&plain_path));
        assert!(matches!(sniff(&plain_path), Err(MosuError::Crypto(_))));

        // Truncated file rejected
        let short_path = dir.path().join("short.db");
        fs::write(&short_path, QQ_MAGIC).unwrap();
        assert!(!is_qqnt(&short_path));
        assert!(matches!(sniff(&short_path), Err(MosuError::Crypto(_))));

        // Missing file rejected
        let missing = dir.path().join("missing.db");
        assert!(!is_qqnt(&missing));
        assert!(matches!(sniff(&missing), Err(MosuError::Crypto(_))));
    }

    #[test]
    fn test_locate_info_verify_and_unlock_end_to_end() {
        let dir = TempDir::new().unwrap();
        let plain = make_synthetic_sqlite(QQ_NT.page_size(), 6);
        let salt = [0xA5u8; 16];
        let enc = encrypt_qqnt_bytes(&plain, PASSPHRASE, salt, b" HMAC_SHA1");

        let sub_small = dir.path().join("a");
        let sub_big = dir.path().join("b").join("deep");
        fs::create_dir_all(&sub_small).unwrap();
        fs::create_dir_all(&sub_big).unwrap();

        let small_db = sub_small.join("nt_msg.db");
        let big_db = sub_big.join("nt_msg.db");
        fs::write(&small_db, &enc[..HEADER_LEN + QQ_NT.page_size()]).unwrap();
        fs::write(&big_db, &enc).unwrap();

        // locate ranks largest first
        let found = locate(Some(dir.path()));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], big_db);
        assert_eq!(found[1], small_db);

        // info
        let meta = info(&big_db).unwrap();
        assert_eq!(meta.header_len, HEADER_LEN);
        assert_eq!(meta.salt, hex::encode(salt));
        assert_eq!(meta.marker, "HMAC_SHA1");
        assert_eq!(meta.kdf_iter, 4000);
        assert_eq!(meta.mac_hash, "sha1");

        // verify right & wrong key
        let ok_rep = verify(&big_db, PASSPHRASE).unwrap();
        assert!(ok_rep.valid && ok_rep.mac_ok && ok_rep.header_ok);

        let bad_rep = verify(&big_db, "WRONGKEY12345678").unwrap();
        assert!(!bad_rep.valid);
        assert!(!bad_rep.mac_ok);

        // unlock with wrong key fails and leaves nothing on disk
        let bad_out = dir.path().join("bad_out.db");
        assert!(matches!(
            unlock(&big_db, "WRONGKEY12345678", &bad_out, 0),
            Err(MosuError::Crypto(_))
        ));
        assert!(!bad_out.exists());
        assert!(!dir.path().join("bad_out.db.part").exists());

        // refuse overwriting input in place
        assert!(matches!(
            unlock(&big_db, PASSPHRASE, &big_db, 0),
            Err(MosuError::InvalidArgument(_))
        ));

        // unlock with right key succeeds and matches plaintext data regions
        let ok_out = dir.path().join("out").join("nt_msg_plain.db");
        let stats = unlock(&big_db, PASSPHRASE, &ok_out, 0).unwrap();
        assert_eq!(stats.pages, 6);
        assert_eq!(stats.mismatched, 0);
        assert_eq!(stats.spec, "qqnt");
        let decrypted = fs::read(&ok_out).unwrap();
        assert_eq!(&decrypted[0..16], MAGIC);
        for pg in 0..6 {
            let off = pg * QQ_NT.page_size();
            assert_eq!(
                &decrypted[off..off + QQ_NT.iv_off()],
                &plain[off..off + QQ_NT.iv_off()]
            );
        }
    }

    #[test]
    fn test_protobuf_text_nested_media_and_malformed_tolerance() {
        // 1. Plain UTF-8 fallback
        let plain = parse_message_blob("直接明文消息".as_bytes());
        assert_eq!(plain.text, "直接明文消息");
        assert_eq!(plain.kind_hint, Some(MessageKind::Text));

        // 2. Nested protobuf text segments
        let mut inner = pb_bytes(1, "第一段文本".as_bytes());
        inner.extend(pb_bytes(2, "第二段文本".as_bytes()));
        let outer = pb_bytes(1, &inner);
        let parsed = parse_message_blob(&outer);
        assert_eq!(parsed.segments, vec!["第一段文本", "第二段文本"]);
        assert_eq!(parsed.text, "第一段文本\n第二段文本");
        assert_eq!(parsed.kind_hint, Some(MessageKind::Text));

        // 3. Nested media (voice + md5 + size)
        let mut voice_msg = pb_varint(45002, 4);
        voice_msg.extend(pb_bytes(2, b"0123456789abcdef0123456789abcdef"));
        voice_msg.extend(pb_bytes(3, b"voice_01.silk"));
        voice_msg.extend(pb_varint(4, 12_345));
        let voice_blob = pb_bytes(1, &voice_msg);
        let parsed_voice = parse_message_blob(&voice_blob);
        assert!(parsed_voice.has_voice);
        assert_eq!(parsed_voice.kind_hint, Some(MessageKind::Voice));
        let m = parsed_voice.media.expect("voice media");
        assert_eq!(m.kind, MediaKind::Voice);
        assert_eq!(m.md5.as_deref(), Some("0123456789abcdef0123456789abcdef"));
        assert_eq!(m.local_path.as_deref(), Some("voice_01.silk"));
        assert_eq!(m.size_bytes, Some(12_345));

        // 3b. QQ gray-tip and legacy-forward element types
        let system_blob = pb_bytes(1, &pb_varint(45002, 8));
        let parsed_system = parse_message_blob(&system_blob);
        assert!(parsed_system.has_system);
        assert_eq!(parsed_system.kind_hint, Some(MessageKind::System));
        assert_eq!(parsed_system.text, "[系统消息]");

        let forward_blob = pb_bytes(1, &pb_varint(45002, 16));
        let parsed_forward = parse_message_blob(&forward_blob);
        assert!(parsed_forward.has_forward);
        assert_eq!(parsed_forward.kind_hint, Some(MessageKind::Forward));
        assert_eq!(parsed_forward.text, "[聊天记录]");

        // 3c. Reply block: quote text goes after `> `, transport UID is skipped.
        let mut quoted_content = pb_varint(45002, 1);
        quoted_content.extend(pb_bytes(45101, "被引用的原消息".as_bytes()));
        let mut quote_block = pb_varint(45002, 7);
        quote_block.extend(pb_bytes(40020, b"u_quotedSenderUID123456"));
        quote_block.extend(pb_bytes(47423, &quoted_content));
        let mut reply_content = pb_varint(45002, 1);
        reply_content.extend(pb_bytes(45101, "我的回复".as_bytes()));
        let mut quote_body = pb_bytes(40800, &quote_block);
        quote_body.extend(pb_bytes(40800, &reply_content));
        let parsed_quote = parse_message_blob(&quote_body);
        assert_eq!(parsed_quote.kind_hint, Some(MessageKind::Quote));
        assert_eq!(parsed_quote.text, "我的回复\n> 被引用的原消息");
        assert!(!parsed_quote.text.contains("u_quotedSenderUID"));

        // 4. Malformed / truncated / garbage bytes must never panic
        for garbage in [
            &[][..],
            &[
                0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
            ][..],
            &[0x0A, 0x7F, 0x01, 0x02][..], // truncated length-delimited
            &[0x03, 0x04, 0x06, 0x07][..], // invalid wire types
            &[0x00, 0x01, 0x80, 0xFE, 0xED][..],
        ] {
            let res = parse_message_blob(garbage);
            assert!(res.text.len() < 1024);
        }
    }

    #[test]
    fn test_dataset_sessions_contacts_messages_and_media() {
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("nt_msg_plain.db");
        create_mock_plain_nt_msg_db(&db_path);

        let media_dir = dir.path().join("media");
        fs::create_dir_all(&media_dir).unwrap();
        let png_bytes = b"\x89PNG\r\n\x1a\nfake_png_data";
        fs::write(media_dir.join("photo.png"), png_bytes).unwrap();

        let cfg = QqNtConfig::new(&db_path)
            .with_media_root(&media_dir)
            .with_self_uid("u_me");
        let ds = QqNtDataSource::open(cfg).unwrap();

        assert_eq!(ds.source_kind(), SourceKind::QqNt);
        assert_eq!(ds.account().unwrap().unwrap().id, "u_me");

        // list_sessions
        let sessions = ds.list_sessions().unwrap();
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].id, "u_alice");
        assert!(sessions[0].is_pinned);
        assert_eq!(sessions[0].kind, SessionKind::Direct);
        assert_eq!(sessions[0].message_count, 2);
        assert_eq!(sessions[0].title, "Alice (Work)");

        assert_eq!(sessions[1].id, "90001");
        assert_eq!(sessions[1].kind, SessionKind::Group);
        assert_eq!(sessions[1].message_count, 2);
        assert_eq!(sessions[1].title, "Rust Study Group");

        // list_contacts (profile_info + discovered Bob)
        let contacts = ds.list_contacts().unwrap();
        assert!(
            contacts
                .iter()
                .any(|c| c.id == "u_alice" && c.display_name() == "Alice (Work)")
        );
        assert!(contacts.iter().any(|c| c.id == "90001" && c.is_group));
        assert!(
            contacts
                .iter()
                .any(|c| c.id == "u_bob" && c.nickname == "Bob")
        );

        // query_messages (all)
        let all_msgs = ds.query_messages(&MessageQuery::default()).unwrap();
        assert_eq!(all_msgs.len(), 4);
        assert_eq!(all_msgs[0].content, "你好，QQ NT！");
        assert_eq!(all_msgs[0].timestamp_ms, 1_734_160_000_000);
        assert_eq!(all_msgs[0].sender_name, "Alice");
        assert!(!all_msgs[0].is_self);

        assert_eq!(all_msgs[1].kind, MessageKind::Image);
        assert_eq!(all_msgs[1].sender_name, "Me");
        assert!(all_msgs[1].is_self);

        assert_eq!(all_msgs[2].session_id, "90001");
        assert_eq!(all_msgs[2].sender_name, "Bob");
        assert_eq!(all_msgs[2].content, "cargo test 全部通过");
        assert!(!all_msgs[2].is_self);

        assert_eq!(all_msgs[3].session_id, "90001");
        assert_eq!(all_msgs[3].kind, MessageKind::System);
        assert_eq!(all_msgs[3].content, "[系统消息]");
        assert_eq!(all_msgs[3].sender_name, "系统消息");
        assert!(!all_msgs[3].is_self);

        let paged_group = ds
            .query_messages(&MessageQuery::for_session("90001").with_pagination(1, 1))
            .unwrap();
        assert_eq!(paged_group.len(), 1);
        assert_eq!(paged_group[0].id, "grp_2");
        assert_eq!(paged_group[0].kind, MessageKind::System);

        // query_messages filtered by session & kind
        let alice_images = ds
            .query_messages(
                &MessageQuery::for_session("u_alice").with_kinds(vec![MessageKind::Image]),
            )
            .unwrap();
        assert_eq!(alice_images.len(), 1);
        let media_ref = alice_images[0].media.as_ref().expect("image media ref");

        // MediaResolver + ChatDataSource::resolve_media
        let resolved = MediaResolver::resolve_media(&ds, media_ref).unwrap();
        assert_eq!(resolved.mime_type.as_deref(), Some("image/png"));
        assert_eq!(resolved.bytes, png_bytes);

        let resolved_missing = ChatDataSource::resolve_media(
            &ds,
            &MediaRef::new(MediaKind::File).with_local_path("nope.pdf"),
        );
        assert!(matches!(resolved_missing, Err(MosuError::NotFound(_))));
    }

    /// Opt-in real-data gate for QQ images/emoticons. Set `MOSU_QQ_REAL_DB`
    /// to the real `nt_msg.db`; the test reads `qqnt_key` from the local config
    /// but never prints it.
    #[test]
    fn real_qq_media_resolves_when_configured() {
        let Some(db_path) = std::env::var_os("MOSU_QQ_REAL_DB").map(PathBuf::from) else {
            eprintln!("skip: MOSU_QQ_REAL_DB is not set");
            return;
        };
        if !db_path.is_file() {
            eprintln!("skip: {} does not exist", db_path.display());
            return;
        }
        let config_path = std::env::var_os("MOSU_CONFIG")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|home| home.join(".mosu/config.json"))
            })
            .expect("config path");
        let config: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(config_path).unwrap()).unwrap();
        let key = config["qqnt_key"].as_str().expect("qqnt_key in config");
        let ds = QqNtDataSource::open(QqNtConfig::new(&db_path).with_key(key)).unwrap();
        let sessions = ds.list_sessions().unwrap();

        let mut resolved = 0usize;
        let mut missing = 0usize;
        for session in sessions.iter().take(12) {
            let images = ds
                .query_messages(
                    &MessageQuery::for_session(&session.id)
                        .with_kinds(vec![MessageKind::Image])
                        .with_pagination(5_000, 0),
                )
                .unwrap();
            for message in images {
                let Some(media) = message.media else {
                    continue;
                };
                match MediaResolver::resolve_media(&ds, &media) {
                    Ok(media) => {
                        assert!(!media.bytes.is_empty());
                        resolved += 1;
                    }
                    Err(MosuError::NotFound(_)) => missing += 1,
                    Err(error) => panic!("unexpected QQ media error: {error}"),
                }
                if resolved >= 3 {
                    break;
                }
            }
            if resolved >= 3 {
                break;
            }
        }
        assert!(
            resolved > 0,
            "no real QQ image could be resolved (missing={missing})"
        );
        println!("resolved={resolved} missing={missing}");
    }

    #[test]
    fn test_dataset_encrypted_db_requires_valid_key() {
        let dir = TempDir::new().unwrap();
        let plain = make_synthetic_sqlite(QQ_NT.page_size(), 2);
        let enc = encrypt_qqnt_bytes(&plain, PASSPHRASE, [0x11u8; 16], b" HMAC_SHA1");
        let enc_path = dir.path().join("nt_msg.db");
        fs::write(&enc_path, &enc).unwrap();

        // Opening an encrypted DB without key must return MosuError::Crypto
        assert!(matches!(
            QqNtDataSource::open(QqNtConfig::new(&enc_path)),
            Err(MosuError::Crypto(_))
        ));

        // Opening with wrong key must return MosuError::Crypto and not touch original file
        let cache_dir = dir.path().join("cache");
        assert!(matches!(
            QqNtDataSource::open(
                QqNtConfig::new(&enc_path)
                    .with_key("WRONGKEY12345678")
                    .with_cache_dir(&cache_dir)
            ),
            Err(MosuError::Crypto(_))
        ));
        assert_eq!(fs::read(&enc_path).unwrap(), enc);
    }
}

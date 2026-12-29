//! Parameterized SQLCipher 4 (WeChat / QQ NT) & media decryption engine.

pub mod engine;
pub mod error;
pub mod spec;

pub const CRATE_NAME: &str = "mosu-crypto";

pub use engine::{
    DecryptStats, IncrementalDecryptStats, Key, MAGIC, VerifyReport, WAL_FRAME_HEADER_SIZE,
    WAL_HEADER_SIZE, clone_file_cow, decrypt_file, decrypt_file_incremental, decrypt_page,
    decrypt_wal, derive_keys, first_page, page_mac, parse_key, read_salt, verify_key,
    verify_key_with_options, verify_page,
};
pub use error::CryptoError;
pub use spec::{CipherSpec, HashAlg, PRESETS, QQ_NT, WECHAT_PC, spec_by_name};

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use aes::Aes256;
    use cbc::Encryptor;
    use cipher::block_padding::NoPadding;
    use cipher::{BlockEncryptMut, KeyIvInit};
    use tempfile::TempDir;

    use super::*;

    fn make_synthetic_sqlite(page_size: usize, num_pages: usize) -> Vec<u8> {
        assert!(num_pages >= 1);
        let mut plain = vec![0u8; page_size * num_pages];
        plain[0..16].copy_from_slice(MAGIC);
        plain[16..18].copy_from_slice(&(page_size as u16).to_be_bytes());
        // Deterministic payload inside each page's data region (before reserve)
        for pg in 0..num_pages {
            let base = pg * page_size;
            let start = if pg == 0 { 100 } else { 0 };
            for (i, b) in plain[base + start..base + page_size - 80]
                .iter_mut()
                .enumerate()
            {
                *b = ((pg * 31 + i * 7 + 13) & 0xFF) as u8;
            }
        }
        plain
    }

    fn encrypt_synthetic_db(
        plain: &[u8],
        key: &Key,
        spec: &CipherSpec,
        salt: [u8; 16],
        header_bytes: Option<&[u8]>,
    ) -> Vec<u8> {
        let page_size = spec.page_size();
        assert_eq!(plain.len() % page_size, 0);
        let num_pages = plain.len() / page_size;
        let (enc_key, mac_key) = derive_keys(key, &salt, spec).expect("derive_keys");

        let mut out = Vec::with_capacity(spec.header_len() + plain.len());
        if spec.header_len() > 0 {
            let mut hdr = vec![0u8; spec.header_len()];
            if let Some(meta) = header_bytes {
                let n = meta.len().min(hdr.len());
                hdr[..n].copy_from_slice(&meta[..n]);
            }
            out.extend_from_slice(&hdr);
        }

        for pg_idx in 0..num_pages {
            let pgno = (pg_idx + 1) as u32;
            let pt_page = &plain[pg_idx * page_size..(pg_idx + 1) * page_size];
            let mut enc_page = vec![0u8; page_size];
            let iv: [u8; 16] = core::array::from_fn(|i| ((pg_idx * 17 + i * 11 + 5) & 0xFF) as u8);

            let (ct_start, pt_slice) = if pgno == 1 {
                enc_page[0..16].copy_from_slice(&salt);
                (16, &pt_page[16..spec.iv_off()])
            } else {
                (0, &pt_page[0..spec.iv_off()])
            };

            {
                let ct_dst = &mut enc_page[ct_start..spec.iv_off()];
                Encryptor::<Aes256>::new_from_slices(&enc_key, &iv)
                    .unwrap()
                    .encrypt_padded_b2b_mut::<NoPadding>(pt_slice, ct_dst)
                    .unwrap();
            }

            enc_page[spec.iv_off()..spec.mac_off()].copy_from_slice(&iv);
            let mac = page_mac(
                &mac_key,
                &enc_page[ct_start..spec.iv_off()],
                &iv,
                pgno,
                spec,
            );
            enc_page[spec.mac_off()..spec.mac_off() + spec.mac_len()].copy_from_slice(&mac);
            out.extend_from_slice(&enc_page);
        }

        out
    }

    fn assert_decrypted_matches(plain: &[u8], decrypted_path: &Path, spec: &CipherSpec) {
        let decrypted = fs::read(decrypted_path).expect("read decrypted db");
        assert_eq!(decrypted.len(), plain.len());
        assert_eq!(&decrypted[0..16], MAGIC);
        let num_pages = plain.len() / spec.page_size();
        for pg in 0..num_pages {
            let off = pg * spec.page_size();
            assert_eq!(
                &decrypted[off..off + spec.iv_off()],
                &plain[off..off + spec.iv_off()],
                "page {} plaintext mismatch",
                pg + 1
            );
            assert!(
                decrypted[off + spec.iv_off()..off + spec.page_size()]
                    .iter()
                    .all(|&b| b == 0),
                "page {} reserve tail must be zero-padded",
                pg + 1
            );
        }
    }

    #[test]
    fn test_spec_constants_and_lookup() {
        assert_eq!(WECHAT_PC.name(), "wechat-pc-4.x");
        assert_eq!(WECHAT_PC.page_size(), 4096);
        assert_eq!(WECHAT_PC.reserve(), 80);
        assert_eq!(WECHAT_PC.kdf_iter(), 256_000);
        assert_eq!(WECHAT_PC.kdf_hash(), HashAlg::Sha512);
        assert_eq!(WECHAT_PC.mac_hash(), HashAlg::Sha512);
        assert_eq!(WECHAT_PC.header_len(), 0);
        assert_eq!(WECHAT_PC.mac_key_len(), 32);
        assert_eq!(WECHAT_PC.iv_off(), 4016);
        assert_eq!(WECHAT_PC.mac_off(), 4032);
        assert_eq!(WECHAT_PC.mac_len(), 64);
        assert_eq!(WECHAT_PC.data_end(), 4016);
        assert_eq!(WECHAT_PC.salt_off(), 0);

        assert_eq!(QQ_NT.name(), "qqnt");
        assert_eq!(QQ_NT.page_size(), 4096);
        assert_eq!(QQ_NT.reserve(), 48);
        assert_eq!(QQ_NT.kdf_iter(), 4_000);
        assert_eq!(QQ_NT.kdf_hash(), HashAlg::Sha512);
        assert_eq!(QQ_NT.mac_hash(), HashAlg::Sha1);
        assert_eq!(QQ_NT.header_len(), 1024);
        assert_eq!(QQ_NT.mac_key_len(), 32);
        assert_eq!(QQ_NT.iv_off(), 4048);
        assert_eq!(QQ_NT.mac_off(), 4064);
        assert_eq!(QQ_NT.mac_len(), 20);
        assert_eq!(QQ_NT.data_end(), 4048);
        assert_eq!(QQ_NT.salt_off(), 1024);

        assert_eq!(spec_by_name("wechat-pc-4.x").unwrap(), WECHAT_PC);
        assert_eq!(spec_by_name("qqnt").unwrap(), QQ_NT);
        assert!(matches!(
            spec_by_name("unknown"),
            Err(CryptoError::UnknownSpec(_))
        ));
    }

    #[test]
    fn test_parse_key_and_debug_redaction() {
        let hex64 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let salt32 = "fedcba9876543210fedcba9876543210";

        let k_raw_x = parse_key(&format!("x'{hex64}{salt32}'")).unwrap();
        assert!(k_raw_x.is_raw());
        assert_eq!(k_raw_x.material(), hex::decode(hex64).unwrap().as_slice());

        let k_raw_upper_x = parse_key(&format!("  X'{hex64}'  ")).unwrap();
        assert!(k_raw_upper_x.is_raw());
        assert_eq!(k_raw_upper_x.material(), k_raw_x.material());

        let k_hex = parse_key(hex64).unwrap();
        assert!(k_hex.is_raw());
        assert_eq!(k_hex.material(), k_raw_x.material());

        let k_pass = parse_key("Z68aUxXXabcd1234").unwrap();
        assert!(!k_pass.is_raw());
        assert_eq!(k_pass.material(), b"Z68aUxXXabcd1234");

        // 64-char non-hex falls back to passphrase (raw = false), matching engine.py
        let non_hex_64 = "z".repeat(64);
        let k_non_hex = parse_key(&non_hex_64).unwrap();
        assert!(!k_non_hex.is_raw());
        assert_eq!(k_non_hex.material(), non_hex_64.as_bytes());

        // Debug must never leak key material
        let dbg_raw = format!("{k_raw_x:?}");
        let dbg_pass = format!("{k_pass:?}");
        assert_eq!(dbg_raw, "Key(<32 bytes raw>)");
        assert_eq!(dbg_pass, "Key(<16 bytes>)");
        assert!(!dbg_raw.contains("01234567"));
        assert!(!dbg_pass.contains("Z68aUxXX"));

        assert!(matches!(parse_key("   "), Err(CryptoError::EmptyKey)));
        assert!(matches!(
            parse_key("x'1234'"),
            Err(CryptoError::InvalidKey(_))
        ));
    }

    #[test]
    fn test_derive_keys_known_vectors() {
        // Known vectors from tests/test_sqlcipher4.py
        let m1: Vec<u8> = (0u8..32).collect();
        let s1: [u8; 16] = core::array::from_fn(|i| i as u8);
        let (enc1, mac1) = derive_keys(&Key::passphrase(m1), &s1, &WECHAT_PC).unwrap();
        assert_eq!(
            hex::encode(enc1),
            "d6d2e116eae459f966d0f24ffeba9c0eca5f0c66c4574816378c04dae2425862"
        );
        assert_eq!(mac1.len(), 32);

        let (enc2, _) = derive_keys(&Key::passphrase([b'p'; 32]), &[b's'; 16], &WECHAT_PC).unwrap();
        assert_eq!(
            hex::encode(enc2),
            "c82d5d7f029a297c833d0b6455c55c49f9f513c56252b4f87727d800f5993af2"
        );

        // Raw key skips passphrase PBKDF2, still derives mac_key with 2 rounds
        let raw_bytes: [u8; 32] = [0xAB; 32];
        let (enc_raw, mac_raw) = derive_keys(&Key::raw(raw_bytes), &s1, &WECHAT_PC).unwrap();
        assert_eq!(enc_raw, raw_bytes);
        assert_eq!(mac_raw.len(), 32);
    }

    #[test]
    fn test_wechat_pc_verify_and_decrypt_and_reject_wrong_key() {
        let dir = TempDir::new().unwrap();
        let plain = make_synthetic_sqlite(WECHAT_PC.page_size(), 8);
        let raw_hex = "11".repeat(32);
        let right_key = parse_key(&raw_hex).unwrap();
        let wrong_key = parse_key(&"22".repeat(32)).unwrap();
        let salt = [0x5Au8; 16];

        let enc_bytes = encrypt_synthetic_db(&plain, &right_key, &WECHAT_PC, salt, None);
        let enc_path = dir.path().join("wechat.db");
        fs::write(&enc_path, &enc_bytes).unwrap();

        // verify_page & verify_key
        let page1 = first_page(&enc_path, &WECHAT_PC).unwrap();
        assert!(verify_page(&page1, &right_key, &salt, 1, &WECHAT_PC).unwrap());
        assert!(!verify_page(&page1, &wrong_key, &salt, 1, &WECHAT_PC).unwrap());

        let rep_ok = verify_key(&enc_path, &right_key, &WECHAT_PC).unwrap();
        assert!(rep_ok.valid && rep_ok.mac_ok && rep_ok.header_ok);

        let rep_bad = verify_key(&enc_path, &wrong_key, &WECHAT_PC).unwrap();
        assert!(!rep_bad.valid);
        assert!(!rep_bad.mac_ok);

        // Wrong key must fail and leave neither dst nor .part on disk
        let bad_out = dir.path().join("wechat_bad.db");
        let bad_part = dir.path().join("wechat_bad.db.part");
        let err = decrypt_file(&enc_path, &bad_out, &wrong_key, &WECHAT_PC, 0).unwrap_err();
        assert!(matches!(err, CryptoError::HmacMismatch { pgno: 1, .. }));
        assert!(!bad_out.exists(), "wrong key must not produce output file");
        assert!(!bad_part.exists(), "wrong key must remove .part file");

        // Correct key decrypts all pages cleanly
        let ok_out = dir.path().join("wechat_plain.db");
        let ok_part = dir.path().join("wechat_plain.db.part");
        let stats = decrypt_file(&enc_path, &ok_out, &right_key, &WECHAT_PC, 0).unwrap();
        assert_eq!(stats.pages, 8);
        assert_eq!(stats.mismatched, 0);
        assert_eq!(stats.bytes, plain.len() as u64);
        assert_eq!(stats.spec, "wechat-pc-4.x");
        assert!(!ok_part.exists());
        assert_decrypted_matches(&plain, &ok_out, &WECHAT_PC);
    }

    #[test]
    fn test_qq_nt_verify_and_decrypt_and_reject_wrong_key() {
        let dir = TempDir::new().unwrap();
        let plain = make_synthetic_sqlite(QQ_NT.page_size(), 12);
        let right_key = parse_key("Z68aUxXXabcd1234").unwrap();
        let wrong_key = parse_key("WrongPassphrase!").unwrap();
        let salt = [0x3Cu8; 16];

        let mut header = vec![0u8; QQ_NT.header_len()];
        header[0..16].copy_from_slice(b"SQLite header 3\x00");
        header[0x20..0x28].copy_from_slice(b"QQ_NT DB");

        let enc_bytes = encrypt_synthetic_db(&plain, &right_key, &QQ_NT, salt, Some(&header));
        let enc_path = dir.path().join("nt_msg.db");
        fs::write(&enc_path, &enc_bytes).unwrap();

        assert_eq!(read_salt(&enc_path, &QQ_NT).unwrap(), salt);

        let rep_ok = verify_key(&enc_path, &right_key, &QQ_NT).unwrap();
        assert!(rep_ok.valid && rep_ok.mac_ok && rep_ok.header_ok);

        let rep_bad = verify_key(&enc_path, &wrong_key, &QQ_NT).unwrap();
        assert!(!rep_bad.valid);
        assert!(!rep_bad.mac_ok);

        // Wrong spec (WECHAT_PC on QQ_NT file) must also be rejected
        let wrong_spec = verify_key(&enc_path, &right_key, &WECHAT_PC).unwrap();
        assert!(!wrong_spec.valid);

        // Wrong key leaves nothing on disk
        let bad_out = dir.path().join("nt_msg_bad.db");
        let bad_part = dir.path().join("nt_msg_bad.db.part");
        let err = decrypt_file(&enc_path, &bad_out, &wrong_key, &QQ_NT, 0).unwrap_err();
        assert!(matches!(err, CryptoError::HmacMismatch { pgno: 1, .. }));
        assert!(!bad_out.exists());
        assert!(!bad_part.exists());

        // Right key decrypts all 12 pages
        let ok_out = dir.path().join("nt_msg_plain.db");
        let stats = decrypt_file(&enc_path, &ok_out, &right_key, &QQ_NT, 0).unwrap();
        assert_eq!(stats.pages, 12);
        assert_eq!(stats.mismatched, 0);
        assert_eq!(stats.spec, "qqnt");
        assert_decrypted_matches(&plain, &ok_out, &QQ_NT);
    }

    #[test]
    fn test_allow_mismatch_tolerance_and_overflow_cleanup() {
        let dir = TempDir::new().unwrap();
        let plain = make_synthetic_sqlite(QQ_NT.page_size(), 5);
        let key = parse_key("x'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'")
            .unwrap();
        let salt = [0x77u8; 16];
        let mut enc_bytes = encrypt_synthetic_db(&plain, &key, &QQ_NT, salt, None);

        // Corrupt MAC byte on page 3 (1 mismatch)
        let page3_mac_byte = QQ_NT.header_len() + 2 * QQ_NT.page_size() + QQ_NT.mac_off();
        enc_bytes[page3_mac_byte] ^= 0xFF;

        let enc_path = dir.path().join("corrupt1.db");
        fs::write(&enc_path, &enc_bytes).unwrap();

        // allow_mismatch = 0 fails and removes .part
        let out_strict = dir.path().join("strict.db");
        let err = decrypt_file(&enc_path, &out_strict, &key, &QQ_NT, 0).unwrap_err();
        assert!(matches!(
            err,
            CryptoError::HmacMismatch {
                pgno: 3,
                mismatched: 1,
                allow_mismatch: 0
            }
        ));
        assert!(!out_strict.exists());
        assert!(!dir.path().join("strict.db.part").exists());

        // allow_mismatch = 1 succeeds with mismatched = 1
        let out_tolerant = dir.path().join("tolerant.db");
        let stats = decrypt_file(&enc_path, &out_tolerant, &key, &QQ_NT, 1).unwrap();
        assert_eq!(stats.pages, 5);
        assert_eq!(stats.mismatched, 1);
        assert!(out_tolerant.exists());
    }

    #[test]
    fn test_edge_cases_and_wechat_passphrase() {
        let dir = TempDir::new().unwrap();
        let plain = make_synthetic_sqlite(WECHAT_PC.page_size(), 3);
        let pass_key = Key::passphrase(b"wechat-32-byte-passphrase-test!!");
        let salt = [0x19u8; 16];
        let enc_bytes = encrypt_synthetic_db(&plain, &pass_key, &WECHAT_PC, salt, None);
        let enc_path = dir.path().join("wc_pass.db");
        fs::write(&enc_path, &enc_bytes).unwrap();

        let (enc_key, _) = derive_keys(&pass_key, &salt, &WECHAT_PC).unwrap();
        let p1_plain = decrypt_page(&enc_bytes[0..4096], &enc_key, 1, &WECHAT_PC).unwrap();
        assert_eq!(&p1_plain[0..16], MAGIC);
        assert_eq!(
            &p1_plain[0..WECHAT_PC.iv_off()],
            &plain[0..WECHAT_PC.iv_off()]
        );
        let p2_plain = decrypt_page(&enc_bytes[4096..8192], &enc_key, 2, &WECHAT_PC).unwrap();
        assert_eq!(
            &p2_plain[0..WECHAT_PC.iv_off()],
            &plain[4096..4096 + WECHAT_PC.iv_off()]
        );

        assert!(matches!(
            decrypt_page(&enc_bytes[0..4096], &enc_key, 0, &WECHAT_PC),
            Err(CryptoError::InvalidPageNumber(0))
        ));
        assert!(matches!(
            decrypt_page(&enc_bytes[0..100], &enc_key, 1, &WECHAT_PC),
            Err(CryptoError::PageTooSmall { .. })
        ));

        let truncated_path = dir.path().join("truncated.db");
        fs::write(&truncated_path, &enc_bytes[..512]).unwrap();
        let rep = verify_key(&truncated_path, &pass_key, &WECHAT_PC).unwrap();
        assert!(!rep.valid);
        assert!(rep.error.is_some());

        let trunc_out = dir.path().join("trunc_out.db");
        assert!(matches!(
            decrypt_file(&truncated_path, &trunc_out, &pass_key, &WECHAT_PC, 0),
            Err(CryptoError::EmptyOrTruncated)
        ));
        assert!(!trunc_out.exists());
        assert!(!dir.path().join("trunc_out.db.part").exists());

        let ok_out = dir.path().join("wc_pass_out.db");
        let stats = decrypt_file(&enc_path, &ok_out, &pass_key, &WECHAT_PC, 0).unwrap();
        assert_eq!(stats.pages, 3);
        assert_decrypted_matches(&plain, &ok_out, &WECHAT_PC);
    }

    #[test]
    fn test_incremental_page_mac_diff_and_cow_clone() {
        let dir = TempDir::new().unwrap();
        let mut plain = make_synthetic_sqlite(QQ_NT.page_size(), 16);
        let key = parse_key("Z68aUxXXabcd1234").unwrap();
        let wrong_key = parse_key("WrongKey9999").unwrap();
        let salt = [0x4Bu8; 16];

        let enc_path = dir.path().join("nt_msg.db");
        let base_path = dir.path().join("nt_msg_base.db");
        let enc1 = encrypt_synthetic_db(&plain, &key, &QQ_NT, salt, None);
        fs::write(&enc_path, &enc1).unwrap();

        // 1. Cold incremental decrypt: decrypts all 16 pages and creates .macs
        let st1 = decrypt_file_incremental(&enc_path, &base_path, &key, &QQ_NT, 0).unwrap();
        assert_eq!(st1.total_pages, 16);
        assert_eq!(st1.decrypted_pages, 16);
        assert_eq!(st1.skipped_pages, 0);
        assert_decrypted_matches(&plain, &base_path, &QQ_NT);

        // 2. Unchanged file: skips all 16 pages (0 pages decrypted!)
        let st2 = decrypt_file_incremental(&enc_path, &base_path, &key, &QQ_NT, 0).unwrap();
        assert_eq!(st2.total_pages, 16);
        assert_eq!(st2.decrypted_pages, 0);
        assert_eq!(st2.skipped_pages, 16);
        assert_decrypted_matches(&plain, &base_path, &QQ_NT);

        // 3. Simulate passive checkpoint modifying only 2 pages (pages 4 and 11) + appending 1 page
        let ps = QQ_NT.page_size();
        plain[3 * ps + 128] ^= 0xAA;
        plain[10 * ps + 256] ^= 0x55;
        let mut page17 = vec![0x77u8; ps];
        page17[QQ_NT.iv_off()..].fill(0);
        plain.extend_from_slice(&page17);

        let mut enc2 = encrypt_synthetic_db(&plain, &key, &QQ_NT, salt, None);
        // Ensure modified pages get fresh IVs (as real SQLCipher does on every page rewrite)
        let (enc_key, mac_key) = derive_keys(&key, &salt, &QQ_NT).unwrap();
        for pg_idx in [3usize, 10usize] {
            let pgno = (pg_idx + 1) as u32;
            let iv: [u8; 16] = [0xEE; 16];
            let pt_slice = &plain[pg_idx * ps..pg_idx * ps + QQ_NT.iv_off()];
            let dst_off = QQ_NT.header_len() + pg_idx * ps;
            let ct_dst = &mut enc2[dst_off..dst_off + QQ_NT.iv_off()];
            Encryptor::<Aes256>::new_from_slices(&enc_key, &iv)
                .unwrap()
                .encrypt_padded_b2b_mut::<NoPadding>(pt_slice, ct_dst)
                .unwrap();
            enc2[dst_off + QQ_NT.iv_off()..dst_off + QQ_NT.mac_off()].copy_from_slice(&iv);
            let mac = page_mac(
                &mac_key,
                &enc2[dst_off..dst_off + QQ_NT.iv_off()],
                &iv,
                pgno,
                &QQ_NT,
            );
            enc2[dst_off + QQ_NT.mac_off()..dst_off + QQ_NT.mac_off() + QQ_NT.mac_len()]
                .copy_from_slice(&mac);
        }
        fs::write(&enc_path, &enc2).unwrap();

        let st3 = decrypt_file_incremental(&enc_path, &base_path, &key, &QQ_NT, 0).unwrap();
        assert_eq!(st3.total_pages, 17);
        assert_eq!(
            st3.decrypted_pages, 3,
            "only 2 dirty pages + 1 appended page should decrypt"
        );
        assert_eq!(st3.skipped_pages, 14);
        assert_decrypted_matches(&plain, &base_path, &QQ_NT);

        // 4. Wrong key MUST still fail immediately even with warm base cache
        let err =
            decrypt_file_incremental(&enc_path, &base_path, &wrong_key, &QQ_NT, 0).unwrap_err();
        assert!(matches!(err, CryptoError::HmacMismatch { pgno: 1, .. }));

        // 5. clone_file_cow produces an identical independent file
        let cloned = dir.path().join("cloned.db");
        let _ = clone_file_cow(&base_path, &cloned).unwrap();
        assert_eq!(fs::read(&base_path).unwrap(), fs::read(&cloned).unwrap());
    }
}

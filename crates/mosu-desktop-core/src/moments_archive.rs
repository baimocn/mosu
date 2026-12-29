//! Permanent local Moments media vault (`~/.mosu/moments_media/`), WeChat SNS
//! ISAAC64 (`enc_idx=1`) media decryption, offline avatar caching (`~/.mosu/avatars/`),
//! and self-contained offline HTML Moments album export.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use chrono::{Local, TimeZone};
use md5::{Digest, Md5};
use mosu_index::IndexStore;
use mosu_model::{MediaKind, MediaRef, Moment, SourceKind};
use mosu_source_wechat::{
    WeChatConfig, WeChatDataSource, convert_wxgf_to_png, decode_image, sniff_ext,
};
use serde::{Deserialize, Serialize};

use crate::backend::{self, GuiConfig};
use crate::demo;

const MAX_MOMENT_IMAGE_BYTES: usize = 30 * 1024 * 1024;
const MAX_MOMENT_VIDEO_BYTES: usize = 120 * 1024 * 1024;
const MAX_AVATAR_BYTES: usize = 5 * 1024 * 1024;

/// Summary of one Moments media archival pass.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MomentsArchiveReport {
    pub scanned_moments: usize,
    pub archived_files: usize,
    pub already_archived: usize,
    pub failed_files: usize,
    pub media_root: String,
    pub updated_moments: usize,
}

/// Statistics about archived Moments and local media permanence.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MomentsVaultStats {
    pub total_moments: usize,
    pub moments_with_media: usize,
    pub total_media_items: usize,
    pub archived_media_items: usize,
    pub pending_media_items: usize,
    pub vault_dir: String,
    pub years: Vec<i32>,
}

/// Returns `$MOSU_HOME/moments_media`.
#[must_use]
pub fn moments_media_root(mosu_home: &Path) -> PathBuf {
    mosu_home.join("moments_media")
}

/// Returns `$MOSU_HOME/avatars`.
#[must_use]
pub fn avatars_cache_root(mosu_home: &Path) -> PathBuf {
    mosu_home.join("avatars")
}

/// Resolves a relative or absolute path strictly inside `$MOSU_HOME/moments_media/`.
/// Rejects path traversal (`..`) and symlinks escaping the vault root.
#[must_use]
pub fn resolve_archived_moment_media(mosu_home: &Path, raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return None;
    }
    let root = moments_media_root(mosu_home);
    let canonical_root = fs::canonicalize(&root).ok()?;
    let candidate = Path::new(trimmed);
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        // Reject explicit parent-dir components up front
        if candidate
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir))
        {
            return None;
        }
        root.join(candidate)
    };
    let canonical = fs::canonicalize(&joined).ok()?;
    if canonical.starts_with(&canonical_root) && canonical.is_file() {
        Some(canonical)
    } else {
        None
    }
}

/// Sniffs image or video container extension from magic bytes.
#[must_use]
pub fn sniff_media_ext(data: &[u8]) -> &'static str {
    if data.len() >= 12 && &data[4..8] == b"ftyp" {
        // Distinguish HEIC/HEIF vs MP4/MOV
        let brand = &data[8..12];
        if matches!(brand, b"heic" | b"heix" | b"mif1" | b"msf1" | b"hevc") {
            return "heic";
        }
        return "mp4";
    }
    if data.len() >= 4 && &data[0..4] == b"wxgf" {
        return "wxgf";
    }
    sniff_ext(data)
}

/// Standard 64-bit ISAAC64 PRNG used by WeChat SNS CDN encrypted media (`enc_idx=1`).
struct Isaac64 {
    randrsl: [u64; 256],
    mm: [u64; 256],
    aa: u64,
    bb: u64,
    cc: u64,
}

impl Isaac64 {
    fn from_seed(seed: u64) -> Self {
        let mut s = Self {
            randrsl: [0u64; 256],
            mm: [0u64; 256],
            aa: 0,
            bb: 0,
            cc: 0,
        };
        s.randrsl[0] = seed;
        s.init();
        s
    }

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

    fn init(&mut self) {
        let mut a = [0x9e37_79b9_7f4a_7c13_u64; 8];
        for _ in 0..4 {
            Self::mix(&mut a);
        }
        for i in (0..256).step_by(8) {
            for j in 0..8 {
                a[j] = a[j].wrapping_add(self.randrsl[i + j]);
            }
            Self::mix(&mut a);
            self.mm[i..i + 8].copy_from_slice(&a);
        }
        for i in (0..256).step_by(8) {
            for j in 0..8 {
                a[j] = a[j].wrapping_add(self.mm[i + j]);
            }
            Self::mix(&mut a);
            self.mm[i..i + 8].copy_from_slice(&a);
        }
        self.isaac();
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

    /// Generates `len` keystream bytes using either big-endian (WeChat standard) or
    /// little-endian word serialization.
    fn generate_keystream(&mut self, len: usize, big_endian: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        let mut idx = 0usize;
        while out.len() < len {
            if idx == 256 {
                self.isaac();
                idx = 0;
            }
            let word = self.randrsl[idx];
            idx += 1;
            let bytes = if big_endian {
                word.to_be_bytes()
            } else {
                word.to_le_bytes()
            };
            let need = (len - out.len()).min(8);
            out.extend_from_slice(&bytes[..need]);
        }
        out
    }
}

/// Decrypts WeChat SNS CDN media protected with `enc_idx=1` and numeric `enc_key`.
///
/// WeChat encrypts at most the first 131,072 bytes (128 KiB) or full stream via an
/// ISAAC64 keystream seeded with `enc_key`. We validate magic bytes (JPEG/PNG/GIF/WEBP/WXGF/MP4)
/// so plaintext or corrupted responses are never mis-decrypted.
#[must_use]
pub fn decrypt_wechat_sns_media(
    raw: &[u8],
    enc_key_str: Option<&str>,
) -> Option<(Vec<u8>, &'static str)> {
    // 1. Already plaintext image/video/WXGF?
    let plain_ext = sniff_media_ext(raw);
    if plain_ext != "bin" {
        if plain_ext == "wxgf"
            && let Some(png) = convert_wxgf_to_png(raw)
        {
            return Some((png, "png"));
        }
        return Some((raw.to_vec(), plain_ext));
    }

    // 2. Try ISAAC64 decryption using numeric `enc_key`
    let seed = enc_key_str
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u64>().ok())?;

    let xor_cap = raw.len().min(131_072);
    for big_endian in [true, false] {
        let mut prng = Isaac64::from_seed(seed);
        let ks = prng.generate_keystream(xor_cap, big_endian);
        let mut candidate = raw.to_vec();
        for (b, k) in candidate[..xor_cap].iter_mut().zip(ks.iter()) {
            *b ^= *k;
        }
        let ext = sniff_media_ext(&candidate);
        if ext != "bin" {
            if ext == "wxgf"
                && let Some(png) = convert_wxgf_to_png(&candidate)
            {
                return Some((png, "png"));
            }
            return Some((candidate, ext));
        }
    }

    None
}

fn build_sns_cdn_url(base_url: &str, token: Option<&str>, enc_idx: Option<&str>) -> String {
    let mut url = base_url.trim().to_string();
    if let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty())
        && !url.contains("token=")
    {
        let sep = if url.contains('?') { '&' } else { '?' };
        url.push_str(&format!("{sep}token={tok}"));
    }
    if let Some(idx) = enc_idx
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "0")
        && !url.contains("idx=")
    {
        let sep = if url.contains('?') { '&' } else { '?' };
        url.push_str(&format!("{sep}idx={idx}"));
    }
    url
}

fn sanitize_id_component(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect();
    if cleaned.is_empty() {
        let mut h = Md5::new();
        h.update(raw.as_bytes());
        hex::encode(h.finalize())
    } else {
        cleaned
    }
}

fn month_bucket(timestamp_ms: i64) -> String {
    Local
        .timestamp_millis_opt(timestamp_ms)
        .single()
        .map(|dt| dt.format("%Y-%m").to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn atomic_write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建归档目录失败: {e}"))?;
    }
    let tmp = path.with_extension("tmp_part");
    fs::write(&tmp, bytes).map_err(|e| format!("写入归档媒体失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    if let Err(first) = fs::rename(&tmp, path) {
        if path.exists() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path).map_err(|e| format!("替换归档媒体失败: {e}"))?;
        } else {
            let _ = fs::remove_file(&tmp);
            return Err(format!("提交归档媒体失败: {first}"));
        }
    }
    Ok(())
}

/// Scans WeChat's `cache/*/Sns/` directory and builds a map of decoded-file MD5 or
/// filename-hash -> file path for offline extraction without any network traffic.
fn index_local_sns_cache(wechat_root: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let cache_root = wechat_root.join("cache");
    let Ok(months) = fs::read_dir(&cache_root) else {
        return map;
    };
    for entry in months.flatten() {
        let sns_dir = entry.path().join("Sns");
        if !sns_dir.is_dir() {
            continue;
        }
        for sub in ["Img", "Video", "Temp"] {
            let sub_dir = sns_dir.join(sub);
            if !sub_dir.is_dir() {
                continue;
            }
            let Ok(buckets) = fs::read_dir(&sub_dir) else {
                continue;
            };
            for bucket in buckets.flatten() {
                let bp = bucket.path();
                if bp.is_file() {
                    if let Some(stem) = bp.file_stem().and_then(|s| s.to_str()) {
                        map.insert(stem.to_ascii_lowercase(), bp);
                    }
                    continue;
                }
                let parent2 = bp
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let Ok(files) = fs::read_dir(&bp) else {
                    continue;
                };
                for f in files.flatten() {
                    let fp = f.path();
                    if !fp.is_file() {
                        continue;
                    }
                    if let Some(stem) = fp.file_stem().and_then(|s| s.to_str()) {
                        let lower = stem.to_ascii_lowercase();
                        map.insert(lower.clone(), fp.clone());
                        if parent2.len() == 2 && lower.len() == 30 {
                            map.insert(format!("{parent2}{lower}"), fp);
                        }
                    }
                }
            }
        }
    }
    map
}

fn parse_img_key(hex_opt: Option<&str>) -> Option<[u8; 16]> {
    let raw = hex_opt?.trim();
    if raw.is_empty() {
        return None;
    }
    let bytes = hex::decode(raw).ok()?;
    if bytes.len() != 16 {
        return None;
    }
    let mut arr = [0u8; 16];
    arr.copy_from_slice(&bytes);
    Some(arr)
}

async fn fetch_and_decode_remote(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
    enc_idx: Option<&str>,
    enc_key: Option<&str>,
    max_bytes: usize,
) -> Option<(Vec<u8>, &'static str)> {
    let full_url = build_sns_cdn_url(url, token, enc_idx);
    let resp = client.get(&full_url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(cl) = resp.content_length()
        && cl as usize > max_bytes
    {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > max_bytes {
        return None;
    }
    decrypt_wechat_sns_media(&bytes, enc_key)
}

/// Archives Moments media permanently into `$MOSU_HOME/moments_media/<YYYY-MM>/<feed_id>/`
/// and writes the relative archived paths back into `unified_moments`.
///
/// Safe & idempotent: already-archived files are never re-downloaded; WeChat directories
/// are only ever read.
pub async fn archive_moments_media_async(
    db_path: PathBuf,
    mosu_home: PathBuf,
    allow_remote_download: bool,
    max_moments: usize,
) -> Result<MomentsArchiveReport, String> {
    let vault_root = moments_media_root(&mosu_home);
    fs::create_dir_all(&vault_root).map_err(|e| format!("创建朋友圈媒体仓失败: {e}"))?;

    let cfg = GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
    let img_key = parse_img_key(cfg.img_key_hex.as_deref());
    let local_cache = backend::configured_wechat_user_dir()
        .map(|root| index_local_sns_cache(&root))
        .unwrap_or_default();

    let moments = {
        let store =
            IndexStore::open_readonly(&db_path).map_err(|e| format!("读取朋友圈索引失败: {e}"))?;
        let (items, _, _) = store
            .query_moments(None, None, None, false, max_moments.max(1), 0)
            .map_err(|e| format!("查询朋友圈失败: {e}"))?;
        items
    };

    let client = reqwest::Client::builder()
        .user_agent("MicroMessenger Client")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|e| format!("创建媒体下载客户端失败: {e}"))?;

    let mut report = MomentsArchiveReport {
        scanned_moments: moments.len(),
        media_root: vault_root.display().to_string(),
        ..MomentsArchiveReport::default()
    };

    let mut pending_updates: Vec<(SourceKind, String, Vec<MediaRef>, Option<String>)> = Vec::new();

    for moment in moments {
        let bucket = month_bucket(moment.timestamp_ms);
        let feed_dir = sanitize_id_component(&moment.id);
        let mut updated_media = moment.media.clone();
        let mut changed = false;

        for (idx, item) in updated_media.iter_mut().enumerate() {
            // Check if already permanently archived
            if let Some(lp) = item.local_path.as_deref()
                && resolve_archived_moment_media(&mosu_home, lp).is_some()
            {
                report.already_archived += 1;
                // Also ensure video thumbnail is archived if missing
                if item.kind == MediaKind::Video
                    && item
                        .thumb_local_path
                        .as_deref()
                        .and_then(|p| resolve_archived_moment_media(&mosu_home, p))
                        .is_none()
                    && allow_remote_download
                    && let Some(turl) = item.thumb_url.as_deref()
                    && let Some((bytes, ext)) = fetch_and_decode_remote(
                        &client,
                        turl,
                        item.token.as_deref(),
                        item.enc_idx.as_deref(),
                        item.enc_key.as_deref(),
                        MAX_MOMENT_IMAGE_BYTES,
                    )
                    .await
                {
                    let rel = format!("{bucket}/{feed_dir}/m{idx}_thumb.{ext}");
                    if atomic_write_private(&vault_root.join(&rel), &bytes).is_ok() {
                        item.thumb_local_path = Some(rel);
                        report.archived_files += 1;
                        changed = true;
                    }
                }
                continue;
            }

            let mut archived: Option<(Vec<u8>, &'static str)> = None;

            // Step 1: Try offline WeChat local SNS cache first
            if let Some(md5) = item.md5.as_deref()
                && let Some(cache_path) = local_cache.get(&md5.to_ascii_lowercase())
                && let Ok(raw) = fs::read(cache_path)
            {
                if let Some((dec, ext)) = decode_image(&raw, img_key.as_ref().map(|k| k.as_slice()))
                {
                    archived = Some((dec, ext));
                } else {
                    let ext = sniff_media_ext(&raw);
                    if ext != "bin" {
                        archived = Some((raw, ext));
                    }
                }
            }

            // Step 2: Optional remote CDN download + ISAAC64 decrypt while token is valid
            if archived.is_none() && allow_remote_download {
                let max_bytes = if item.kind == MediaKind::Video {
                    MAX_MOMENT_VIDEO_BYTES
                } else {
                    MAX_MOMENT_IMAGE_BYTES
                };
                if let Some(url) = item.url.as_deref() {
                    archived = fetch_and_decode_remote(
                        &client,
                        url,
                        item.token.as_deref(),
                        item.enc_idx.as_deref(),
                        item.enc_key.as_deref(),
                        max_bytes,
                    )
                    .await;
                }
                // Fallback to thumbnail if original expired/unavailable (for images)
                if archived.is_none()
                    && item.kind != MediaKind::Video
                    && let Some(turl) = item.thumb_url.as_deref()
                {
                    archived = fetch_and_decode_remote(
                        &client,
                        turl,
                        item.token.as_deref(),
                        item.enc_idx.as_deref(),
                        item.enc_key.as_deref(),
                        MAX_MOMENT_IMAGE_BYTES,
                    )
                    .await;
                }
            }

            if let Some((bytes, ext)) = archived {
                let rel = format!("{bucket}/{feed_dir}/m{idx}.{ext}");
                if atomic_write_private(&vault_root.join(&rel), &bytes).is_ok() {
                    item.local_path = Some(rel);
                    item.size_bytes = Some(bytes.len() as u64);
                    report.archived_files += 1;
                    changed = true;
                } else {
                    report.failed_files += 1;
                }
            } else if item.url.is_some() || item.thumb_url.is_some() || item.md5.is_some() {
                report.failed_files += 1;
            }

            // For videos, also archive the poster thumbnail separately if available
            if item.kind == MediaKind::Video
                && item
                    .thumb_local_path
                    .as_deref()
                    .and_then(|p| resolve_archived_moment_media(&mosu_home, p))
                    .is_none()
                && allow_remote_download
                && let Some(turl) = item.thumb_url.as_deref()
                && let Some((bytes, ext)) = fetch_and_decode_remote(
                    &client,
                    turl,
                    item.token.as_deref(),
                    item.enc_idx.as_deref(),
                    item.enc_key.as_deref(),
                    MAX_MOMENT_IMAGE_BYTES,
                )
                .await
            {
                let rel = format!("{bucket}/{feed_dir}/m{idx}_thumb.{ext}");
                if atomic_write_private(&vault_root.join(&rel), &bytes).is_ok() {
                    item.thumb_local_path = Some(rel);
                    report.archived_files += 1;
                    changed = true;
                }
            }
        }

        // Archive link card thumbnail if remote URL
        let mut new_link_thumb: Option<String> = None;
        if let Some(lt) = moment.link_thumb.as_deref()
            && (lt.starts_with("http://") || lt.starts_with("https://"))
            && allow_remote_download
            && let Some((bytes, ext)) =
                fetch_and_decode_remote(&client, lt, None, None, None, MAX_MOMENT_IMAGE_BYTES).await
        {
            let rel = format!("{bucket}/{feed_dir}/card_thumb.{ext}");
            if atomic_write_private(&vault_root.join(&rel), &bytes).is_ok() {
                new_link_thumb = Some(rel);
                report.archived_files += 1;
                changed = true;
            }
        }

        if changed {
            pending_updates.push((moment.source, moment.id, updated_media, new_link_thumb));
        }
    }

    if !pending_updates.is_empty() {
        let store = IndexStore::open(&db_path)
            .map_err(|e| format!("打开索引回写朋友圈媒体路径失败: {e}"))?;
        for (source, id, media, link_thumb) in pending_updates {
            if store
                .update_moment_archived_media(source, &id, &media, link_thumb.as_deref())
                .is_ok()
            {
                report.updated_moments += 1;
            }
        }
    }

    Ok(report)
}

/// Computes local permanence statistics for the Moments archive banner.
pub fn compute_moments_vault_stats(
    db_path: &Path,
    mosu_home: &Path,
) -> Result<MomentsVaultStats, String> {
    let vault_root = moments_media_root(mosu_home);
    let store = IndexStore::open_readonly(db_path).map_err(|e| format!("读取索引失败: {e}"))?;
    let (items, total, _) = store
        .query_moments(None, None, None, false, 10_000, 0)
        .map_err(|e| format!("统计朋友圈失败: {e}"))?;

    let mut stats = MomentsVaultStats {
        total_moments: total,
        vault_dir: vault_root.display().to_string(),
        ..MomentsVaultStats::default()
    };
    let mut year_set = std::collections::BTreeSet::new();
    for m in &items {
        if let Some(dt) = Local.timestamp_millis_opt(m.timestamp_ms).single() {
            use chrono::Datelike;
            year_set.insert(dt.year());
        }
        if !m.media.is_empty() {
            stats.moments_with_media += 1;
        }
        for item in &m.media {
            stats.total_media_items += 1;
            let local_ok = item
                .local_path
                .as_deref()
                .and_then(|p| resolve_archived_moment_media(mosu_home, p))
                .is_some();
            if local_ok {
                stats.archived_media_items += 1;
            } else {
                stats.pending_media_items += 1;
            }
        }
    }
    stats.years = year_set.into_iter().rev().collect();
    Ok(stats)
}

/// Resolves and permanently caches a contact/author avatar under `$MOSU_HOME/avatars/`.
///
/// Order: local avatar cache -> WeChat `head_image.db` (WAL-aware) -> `unified_contacts.avatar` URL.
pub async fn resolve_avatar_bytes_async(
    db_path: PathBuf,
    mosu_home: PathBuf,
    source: SourceKind,
    contact_id: String,
) -> Result<(Vec<u8>, &'static str), String> {
    let trimmed = contact_id.trim().to_string();
    if trimmed.is_empty() {
        return Err("缺少联系人 ID".to_string());
    }
    let cache_dir = avatars_cache_root(&mosu_home);
    let mut hasher = Md5::new();
    hasher.update(format!("{}:{trimmed}", source.as_str()).as_bytes());
    let key_hash = hex::encode(hasher.finalize());

    for ext in ["jpg", "png", "webp", "gif"] {
        let p = cache_dir.join(format!("{key_hash}.{ext}"));
        if p.is_file()
            && let Ok(bytes) = fs::read(&p)
            && !bytes.is_empty()
        {
            return Ok((bytes, ext));
        }
    }

    // Try WeChat offline `head_image.db` first
    let cfg = GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
    if source == SourceKind::WeChat
        && let Some(data_dir) = cfg
            .db_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let dir = data_dir.to_string();
        let key = cfg.key_hex.clone().or(cfg.passphrase.clone());
        let id_clone = trimmed.clone();
        if let Ok(Ok(Some(bytes))) = tokio::task::spawn_blocking(move || {
            let mut wc = WeChatConfig::new(dir);
            if let Some(k) = key.filter(|s| !s.trim().is_empty()) {
                wc = wc.with_db_key(k);
            }
            let ds = WeChatDataSource::open(wc)?;
            ds.read_head_image(&id_clone)
        })
        .await
        {
            let ext = sniff_ext(&bytes);
            if ext != "bin" {
                let _ = atomic_write_private(&cache_dir.join(format!("{key_hash}.{ext}")), &bytes);
                return Ok((bytes, ext));
            }
        }
    }

    // Fallback: look up contact avatar URL from `unified_contacts` and cache locally
    let avatar_url = {
        let db = db_path.clone();
        let id_clone = trimmed.clone();
        tokio::task::spawn_blocking(move || {
            let store = IndexStore::open_readonly(&db).ok()?;
            store.contact_avatar(source, &id_clone).ok().flatten()
        })
        .await
        .ok()
        .flatten()
    };

    if let Some(url) = avatar_url
        && (url.starts_with("http://") || url.starts_with("https://"))
    {
        let client = reqwest::Client::builder()
            .user_agent("MicroMessenger Client")
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        if let Ok(resp) = client.get(&url).send().await
            && resp.status().is_success()
            && let Ok(bytes) = resp.bytes().await
            && !bytes.is_empty()
            && bytes.len() <= MAX_AVATAR_BYTES
        {
            let ext = sniff_ext(&bytes);
            let final_ext = if ext == "bin" { "jpg" } else { ext };
            let _ =
                atomic_write_private(&cache_dir.join(format!("{key_hash}.{final_ext}")), &bytes);
            return Ok((bytes.to_vec(), final_ext));
        }
    }

    Err("未找到该联系人的本地或远程头像".to_string())
}

/// Exports filtered Moments as a self-contained offline HTML album with archived images
/// embedded as data URIs (masked cleanly when `demo_mode == true`).
pub fn export_moments_html_album(
    moments: &[Moment],
    mosu_home: &Path,
    out_dir: &Path,
    demo_mode: bool,
) -> Result<PathBuf, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("创建导出目录失败: {e}"))?;
    let ts = Local::now().format("%Y%m%d-%H%M%S");
    let out_path = out_dir.join(format!("moments-album-{ts}.html"));

    let mut cards = String::new();
    for m in moments {
        let author = escape_html(&demo::mask_name(&m.author_name, demo_mode));
        let time_s = Local
            .timestamp_millis_opt(m.timestamp_ms)
            .single()
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        let body = escape_html(&demo::mask_content(&m.content, demo_mode)).replace('\n', "<br>");

        let mut media_html = String::new();
        if !demo_mode && !m.media.is_empty() {
            let cols = match m.media.len() {
                1 => "cols-1",
                4 => "cols-2",
                _ => "cols-3",
            };
            let mut cells = String::new();
            for item in &m.media {
                if item.kind == MediaKind::Image
                    && let Some(lp) = item.local_path.as_deref()
                    && let Some(abs) = resolve_archived_moment_media(mosu_home, lp)
                    && let Ok(bytes) = fs::read(&abs)
                    && bytes.len() <= 8 * 1024 * 1024
                {
                    let ext = sniff_ext(&bytes);
                    let mime = mosu_source_wechat::mime_from_ext(ext);
                    let b64 = encode_base64(&bytes);
                    cells.push_str(&format!(
                        "<img src=\"data:{mime};base64,{b64}\" loading=\"lazy\" />"
                    ));
                } else if item.kind == MediaKind::Video {
                    cells.push_str("<div class=\"video-chip\">[视频动态]</div>");
                }
            }
            if !cells.is_empty() {
                media_html = format!("<div class=\"grid {cols}\">{cells}</div>");
            }
        }

        let loc_html = m
            .location
            .as_deref()
            .map(|l| {
                format!(
                    "<div class=\"loc\">{}</div>",
                    escape_html(&demo::mask_content(l, demo_mode))
                )
            })
            .unwrap_or_default();

        let card_html = m
            .link_title
            .as_deref()
            .map(|t| {
                format!(
                    "<div class=\"link-card\">{}</div>",
                    escape_html(&demo::mask_content(t, demo_mode))
                )
            })
            .unwrap_or_default();

        let mut inter_html = String::new();
        if !m.likes.is_empty() || !m.comments.is_empty() {
            inter_html.push_str("<div class=\"interactions\">");
            if !m.likes.is_empty() {
                let likes_str = m
                    .likes
                    .iter()
                    .map(|l| escape_html(&demo::mask_name(l, demo_mode)))
                    .collect::<Vec<_>>()
                    .join("、");
                inter_html.push_str(&format!("<div class=\"likes\">♡ {likes_str}</div>"));
            }
            for c in &m.comments {
                let who = escape_html(&demo::mask_name(
                    c.author_name.as_deref().unwrap_or(&c.author_id),
                    demo_mode,
                ));
                let reply = c
                    .reply_to_name
                    .as_deref()
                    .map(|r| {
                        format!(
                            " 回复 <strong>{}</strong>",
                            escape_html(&demo::mask_name(r, demo_mode))
                        )
                    })
                    .unwrap_or_default();
                let txt = escape_html(&demo::mask_content(&c.content, demo_mode));
                inter_html.push_str(&format!(
                    "<div class=\"comment\"><strong>{who}</strong>{reply}：{txt}</div>"
                ));
            }
            inter_html.push_str("</div>");
        }

        cards.push_str(&format!(
            "<article class=\"post\"><header><span class=\"author\">{author}</span><time>{time_s}</time></header><div class=\"body\">{body}</div>{card_html}{media_html}{loc_html}{inter_html}</article>\n"
        ));
    }

    let html = format!(
        r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>墨溯 Mosu · 朋友圈永久档案</title>
<style>
body{{font-family:-apple-system,BlinkMacSystemFont,"Noto Sans SC",sans-serif;background:#F3F5F2;color:#14231D;margin:0;padding:28px 16px}}
.wrap{{max-width:680px;margin:0 auto}}
.hero{{background:#113627;color:#EEF4F0;padding:22px 24px;border-radius:16px;margin-bottom:20px}}
.hero h1{{margin:0 0 6px;font-size:20px}}
.hero p{{margin:0;opacity:.82;font-size:13px}}
.post{{background:#fff;border:1px solid #D8E1DB;border-radius:14px;padding:18px;margin-bottom:14px}}
.post header{{display:flex;justify-content:space-between;align-items:center;margin-bottom:8px}}
.author{{font-weight:600;color:#0F5132;font-size:15px}}
time{{font-size:12px;color:#6E8278;font-family:monospace}}
.body{{font-size:14px;line-height:1.7;margin-bottom:10px}}
.grid{{display:grid;gap:6px;margin:10px 0}}
.grid.cols-1{{grid-template-columns:minmax(0,280px)}}
.grid.cols-2{{grid-template-columns:repeat(2,minmax(0,160px))}}
.grid.cols-3{{grid-template-columns:repeat(3,minmax(0,130px))}}
.grid img{{width:100%;aspect-ratio:1/1;object-fit:cover;border-radius:8px;border:1px solid #E5ECE7}}
.grid.cols-1 img{{aspect-ratio:auto;max-height:320px;object-fit:contain}}
.video-chip{{padding:12px;background:#EEF3EF;border-radius:8px;font-size:12px;color:#465D52;text-align:center}}
.link-card{{background:#F4F7F5;border:1px solid #DCE5DF;border-radius:10px;padding:10px 12px;font-size:13px;color:#274437;margin:8px 0}}
.loc{{font-size:12px;color:#527A66;margin-top:6px}}
.interactions{{background:#F4F6F4;border-radius:10px;padding:10px 12px;margin-top:10px;font-size:12px;line-height:1.6}}
.likes{{color:#0F5132;padding-bottom:6px;margin-bottom:6px;border-bottom:1px solid #E1E8E3}}
.comment{{margin-top:3px}}
</style></head>
<body><div class="wrap"><div class="hero"><h1>墨溯 Mosu · 朋友圈永久档案</h1><p>共归档 {count} 条动态 · 离线单文件相册</p></div>{cards}</div></body></html>"#,
        count = moments.len()
    );

    fs::write(&out_path, html).map_err(|e| format!("写入朋友圈相册失败: {e}"))?;
    Ok(out_path)
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn isaac64_roundtrip_decrypts_jpeg_and_rejects_wrong_key() {
        let seed: u64 = 123_456_789_012_345;
        let mut plain = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F'];
        plain.extend_from_slice(&[0x42; 512]);

        let mut prng = Isaac64::from_seed(seed);
        let ks = prng.generate_keystream(plain.len(), true);
        let encrypted: Vec<u8> = plain.iter().zip(ks.iter()).map(|(p, k)| p ^ k).collect();
        assert_eq!(sniff_media_ext(&encrypted), "bin");

        let (dec, ext) = decrypt_wechat_sns_media(&encrypted, Some(&seed.to_string())).unwrap();
        assert_eq!(ext, "jpg");
        assert_eq!(dec, plain);

        assert!(decrypt_wechat_sns_media(&encrypted, Some("999999999")).is_none());
    }

    #[test]
    fn resolve_archived_moment_media_blocks_traversal() {
        let tmp = TempDir::new().unwrap();
        let vault = moments_media_root(tmp.path());
        fs::create_dir_all(vault.join("2026-12/feed1")).unwrap();
        let file = vault.join("2026-12/feed1/m0.jpg");
        fs::write(&file, b"\xFF\xD8\xFF\xE0test").unwrap();

        let outside = tmp.path().join("secret.txt");
        fs::write(&outside, b"secret").unwrap();

        assert!(resolve_archived_moment_media(tmp.path(), "2026-12/feed1/m0.jpg").is_some());
        assert!(resolve_archived_moment_media(tmp.path(), "../secret.txt").is_none());
        assert!(resolve_archived_moment_media(tmp.path(), outside.to_str().unwrap()).is_none());
    }
}

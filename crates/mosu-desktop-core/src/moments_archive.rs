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
mod retry;
use mosu_model::types::ArchiveProblem as Problem;
use retry::Failure;

const MAX_MOMENT_IMAGE_BYTES: usize = 30 * 1024 * 1024;
const MAX_MOMENT_VIDEO_BYTES: usize = 120 * 1024 * 1024;
const MAX_AVATAR_BYTES: usize = 5 * 1024 * 1024;

/// The GUI holds a shared lease while its watcher owns automatic archiving.
/// The background process probes it without waiting. Process exit releases the lease.
pub fn watcher_lease(home: &Path) -> std::io::Result<fs::File> {
    fs::create_dir_all(home)?;
    fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(home.join(".moments-watcher.lock"))
}

/// Summary of one Moments media archival pass.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MomentsArchiveReport {
    pub scanned_moments: usize,
    pub archived_files: usize,
    pub cached_files: usize,
    pub linked_sources: usize,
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
    pub auto_save_enabled: bool,
    pub scheduled_items: usize,
    pub waiting_items: usize,
    pub preview_only_items: usize,
    pub source_only_items: usize,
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
    if canonical.starts_with(&canonical_root)
        && canonical.is_file()
        && canonical.metadata().ok()?.len() > 0
    {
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
    // A signed URL without a separate token is already complete.
    if token.is_none_or(|t| t.trim().is_empty()) || url.contains("token=") {
        return url;
    }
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
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))
        .map_err(|e| e.to_string())?;
    tmp.write_all(bytes)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.to_string())?;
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

// WeChat may evict cached previews before the feed supplies a matching media ID.
// Copy by cache identity only. Never guess a post from times, authors or order.
fn preserve_sns_cache(
    root: &Path,
    vault: &Path,
    cache: &HashMap<String, PathBuf>,
    key: Option<&[u8; 16]>,
) -> usize {
    let Ok(base) = root.join("cache").canonicalize() else {
        return 0;
    };
    let mut count = 0;
    for (id, path) in cache {
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let Ok(real) = path.canonicalize() else {
            continue;
        };
        let Ok(rel) = real.strip_prefix(&base) else {
            continue;
        };
        let parts = rel.iter().collect::<Vec<_>>();
        if parts.len() != 5
            || parts[1] != "Sns"
            || !(parts[2] == "Img" || parts[2] == "Video")
            || real.extension().is_some_and(|e| e == "tmp")
        {
            continue;
        }
        let Some(month) = parts[0]
            .to_str()
            .filter(|v| v.len() == 7 && v.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
        else {
            continue;
        };
        let Ok(meta) = real.metadata() else { continue };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_MOMENT_VIDEO_BYTES as u64 {
            continue;
        }
        let dir = vault.join("wechat-cache").join(month);
        let stem = format!("{id}-{}", meta.len());
        if [
            "jpg", "jpeg", "png", "gif", "webp", "mp4", "heic", "bmp", "wxgf",
        ]
        .iter()
        .any(|ext| {
            dir.join(format!("{stem}.{ext}"))
                .metadata()
                .is_ok_and(|m| m.len() > 0)
        }) {
            continue;
        }
        let Ok(raw) = fs::read(real) else { continue };
        if raw.len() as u64 != meta.len() {
            continue;
        }
        let ext = sniff_media_ext(&raw);
        let (bytes, ext) = if ext == "bin" {
            let Some(decoded) = decode_image(&raw, key.map(|k| k.as_slice())) else {
                continue;
            };
            decoded
        } else {
            (raw, ext)
        };
        if ext != "bin"
            && !bytes.is_empty()
            && atomic_write_private(&dir.join(format!("{stem}.{ext}")), &bytes).is_ok()
        {
            count += 1;
        }
    }
    count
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
    source_copy: Option<&Path>,
) -> Result<(Vec<u8>, &'static str), Failure> {
    let full_url = build_sns_cdn_url(url, token, enc_idx);
    let mut target = reqwest::Url::parse(&full_url).map_err(|_| Problem::BlockedUrl)?;
    let host = target.host_str().ok_or(Problem::BlockedUrl)?;
    if host.ends_with(".qpic.cn") || host.ends_with(".qq.com") {
        target
            .set_scheme("https")
            .map_err(|_| Problem::BlockedUrl)?;
    } else if !cfg!(debug_assertions) || !matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
        return Err(Problem::BlockedUrl.into());
    }
    let mut resp = client
        .get(target)
        .send()
        .await
        .map_err(|_| Problem::Network)?;
    if resp.status() != reqwest::StatusCode::OK {
        return Err(Failure::http(resp.status().as_u16(), resp.headers()));
    }
    if let Some(cl) = resp.content_length()
        && cl as usize > max_bytes
    {
        return Err(Problem::Oversize.into());
    }
    let expected = resp.content_length();
    let media_response = resp
        .headers()
        .get("content-type")
        .and_then(|h| h.to_str().ok())
        .is_some_and(|v| {
            v.starts_with("image/") || v.starts_with("video/") || v == "application/octet-stream"
        });
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| Problem::Incomplete)? {
        if bytes.len() + chunk.len() > max_bytes {
            return Err(Problem::Oversize.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() || expected.is_some_and(|n| n != bytes.len() as u64) {
        return Err(Problem::Incomplete.into());
    }
    let decoded = decrypt_wechat_sns_media(&bytes, enc_key);
    if decoded.is_none()
        && enc_key.is_some()
        && media_response
        && bytes.len() > 512
        && let Some(path) = source_copy
    {
        atomic_write_private(path, &bytes).map_err(|_| Problem::Storage)?;
    }
    decoded.ok_or(Problem::Decode.into())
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
    MomentsArchiveQueue {
        manual: true,
        ..Default::default()
    }
    .run(db_path, mosu_home, allow_remote_download, max_moments)
    .await
}

fn stored(home: &Path, path: Option<&str>) -> bool {
    path.and_then(|p| resolve_archived_moment_media(home, p))
        .is_some()
}

// Migrate legacy m<position>-<URL digest>.source files. The position alone
// is never evidence of identity, and ambiguous matches stay unbound.
fn source_path(home: &Path, dir: &str, item: &MediaRef) -> Option<String> {
    if let Some(rel) = item.source_local_path.as_ref()
        && Path::new(rel).parent() == Some(Path::new(dir))
        && rel.ends_with(".source")
        && stored(home, Some(rel))
    {
        return Some(rel.clone());
    }
    let url = item.url.as_deref().filter(|u| !u.is_empty())?;
    let suffix = format!("-{:x}.source", Md5::digest(url.as_bytes()));
    let mut matches = fs::read_dir(moments_media_root(home).join(dir))
        .ok()?
        .flatten()
        .filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            let idx = name.strip_prefix('m')?.strip_suffix(&suffix)?;
            let rel = format!("{dir}/{name}");
            (!idx.is_empty() && idx.bytes().all(|b| b.is_ascii_digit()) && stored(home, Some(&rel)))
                .then_some(rel)
        });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn new_source_path(dir: &str, idx: usize, url: &str) -> String {
    format!("{dir}/m{idx}-{:x}.source", Md5::digest(url.as_bytes()))
}

// A card can be a second rendering of the same media. Never let a card
// request bypass a media item's cooldown or reuse its credentials.
fn card_media(m: &Moment) -> Option<&MediaRef> {
    let url = m.link_thumb.as_deref()?;
    m.media
        .iter()
        .find(|a| a.thumb_url.as_deref() == Some(url) || a.url.as_deref() == Some(url))
}

fn pending(m: &Moment, home: &Path, remote: bool, manual: bool) -> bool {
    m.media.iter().any(|a| {
        let missing = !stored(home, a.local_path.as_deref());
        if missing && !manual && !retry::due(a, chrono::Utc::now().timestamp_millis()) {
            return false;
        }
        (missing
            && (a.md5.is_some()
                || a.cache_local_path.is_some()
                || remote
                || source_path(
                    home,
                    &format!(
                        "{}/{}",
                        month_bucket(m.timestamp_ms),
                        sanitize_id_component(&m.id)
                    ),
                    a,
                )
                .is_some()))
            || (remote
                && (missing || a.kind == MediaKind::Video)
                && a.thumb_url.is_some()
                && !stored(home, a.thumb_local_path.as_deref()))
    }) || (remote
        && card_media(m).is_none()
        && m.link_thumb
            .as_deref()
            .is_some_and(|v| v.starts_with("https://") || v.starts_with("http://")))
}

fn signature(m: &Moment) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    for a in &m.media {
        (
            &a.md5,
            &a.url,
            &a.thumb_url,
            &a.thumb_token,
            &a.thumb_enc_key,
            &a.thumb_enc_idx,
            &a.token,
            &a.enc_key,
            &a.enc_idx,
        )
            .hash(&mut h);
    }
    m.link_thumb.hash(&mut h);
    h.finish()
}

// File sizes only narrow candidates. Never use dimensions, proximity in time,
// or ordering to identify a photo. A backup must match every byte.
fn link_cache_copies(db: &Path, home: &Path) -> Result<usize, String> {
    let root = moments_media_root(home);
    let mut files: HashMap<u64, Vec<String>> = HashMap::new();
    let Ok(months) = fs::read_dir(root.join("wechat-cache")) else {
        return Ok(0);
    };
    for month in months.flatten() {
        if !month.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(entries) = fs::read_dir(month.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_MOMENT_IMAGE_BYTES as u64 {
                continue;
            }
            if let Ok(rel) = entry.path().strip_prefix(&root) {
                files
                    .entry(meta.len())
                    .or_default()
                    .push(rel.to_string_lossy().into_owned());
            }
        }
    }
    if files.is_empty() {
        return Ok(0);
    }
    let store = IndexStore::open_readonly(db).map_err(|e| e.to_string())?;
    let mut writer = None;
    let mut links = 0;
    let mut offset = 0;
    loop {
        let (items, _, more) = store
            .query_moments(None, None, None, true, 256, offset)
            .map_err(|e| e.to_string())?;
        offset += items.len();
        for mut m in items {
            if m.source != SourceKind::WeChat {
                continue;
            }
            let mut changed = false;
            for item in &mut m.media {
                if item.kind != MediaKind::Image || stored(home, item.cache_local_path.as_deref()) {
                    continue;
                }
                let Some(path) = item
                    .local_path
                    .as_deref()
                    .and_then(|v| resolve_archived_moment_media(home, v))
                else {
                    continue;
                };
                let Ok(meta) = path.metadata() else { continue };
                let Some(candidates) = files.get(&meta.len()) else {
                    continue;
                };
                let Ok(bytes) = fs::read(&path) else { continue };
                if let Some(rel) = candidates.iter().find(|rel| {
                    resolve_archived_moment_media(home, rel).is_some_and(|other| {
                        other != path && fs::read(other).is_ok_and(|b| b == bytes)
                    })
                }) {
                    item.cache_local_path = Some(rel.clone());
                    changed = true;
                    links += 1;
                }
            }
            if changed {
                if writer.is_none() {
                    writer = Some(IndexStore::open(db).map_err(|e| e.to_string())?);
                }
                writer
                    .as_ref()
                    .unwrap()
                    .update_moment_archived_media(m.source, &m.id, &m.media, None)
                    .map_err(|e| e.to_string())?;
            }
        }
        if !more {
            break;
        }
    }
    Ok(links)
}

#[derive(Default)]
pub struct MomentsArchiveQueue {
    retry: HashMap<(SourceKind, String), (u64, std::time::Instant, u32)>,
    pub more: bool,
    cache_checked: bool,
    manual: bool,
    next_retry_ms: Option<i64>,
}

impl MomentsArchiveQueue {
    pub fn next_wait(&mut self) -> Duration {
        let now = chrono::Utc::now().timestamp_millis();
        Duration::from_millis(
            self.next_retry_ms
                .take()
                .map_or(300000, |t| (t - now).clamp(1000, 300000)) as u64,
        )
    }
    fn schedule(&mut self, m: &Moment) {
        for f in m.media.iter().filter_map(|a| a.archive_failure.as_ref()) {
            if let Some(t) = f.retry_at_ms
                && t > chrono::Utc::now().timestamp_millis()
            {
                self.next_retry_ms = Some(self.next_retry_ms.map_or(t, |v| v.min(t)));
            }
        }
    }
    pub async fn run(
        &mut self,
        db_path: PathBuf,
        mosu_home: PathBuf,
        allow_remote_download: bool,
        max_moments: usize,
    ) -> Result<MomentsArchiveReport, String> {
        use futures_util::{StreamExt, stream};
        let vault_root = moments_media_root(&mosu_home);
        fs::create_dir_all(&vault_root).map_err(|e| e.to_string())?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(vault_root.join(".archive.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "朋友圈媒体正在保存，请稍后再试".to_string())?;
        self.more = false;
        let mut report = MomentsArchiveReport {
            media_root: vault_root.display().to_string(),
            ..Default::default()
        };
        let mut moments = Vec::new();
        {
            let store = IndexStore::open_readonly(&db_path).map_err(|e| e.to_string())?;
            let mut offset = 0;
            'pages: loop {
                let (items, _, more) = store
                    .archive_candidates(256, offset)
                    .map_err(|e| e.to_string())?;
                offset += items.len();
                for m in items {
                    report.scanned_moments += 1;
                    self.schedule(&m);
                    if !pending(&m, &mosu_home, allow_remote_download, self.manual) {
                        report.already_archived += m
                            .media
                            .iter()
                            .filter(|a| stored(&mosu_home, a.local_path.as_deref()))
                            .count();
                        self.retry.remove(&(m.source, m.id));
                        continue;
                    }
                    if self
                        .retry
                        .get(&(m.source, m.id.clone()))
                        .is_some_and(|(sig, until, _)| {
                            *until > std::time::Instant::now()
                                && *sig == signature(&m)
                                && !m.media.iter().any(|a| {
                                    a.archive_failure.is_some()
                                        && retry::due(a, chrono::Utc::now().timestamp_millis())
                                })
                        })
                    {
                        continue;
                    }
                    if moments.len() >= max_moments.max(1) {
                        self.more = true;
                        break 'pages;
                    }
                    moments.push(m);
                }
                if !more {
                    break;
                }
            }
        }
        let cfg = GuiConfig::load_from(backend::default_config_path())?;
        let img_key = parse_img_key(cfg.img_key_hex.as_deref());
        let wechat = backend::configured_wechat_user_dir();
        let local_cache = wechat
            .as_deref()
            .map(index_local_sns_cache)
            .unwrap_or_default();
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("MicroMessenger Client")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(45))
            .build()
            .map_err(|e| format!("创建媒体下载客户端失败: {e}"))?;

        let manual = self.manual;
        let mut work = stream::iter(moments)
            .map(|moment| {
                archive_one(
                    moment,
                    &mosu_home,
                    &vault_root,
                    &local_cache,
                    img_key,
                    &client,
                    allow_remote_download,
                    manual,
                )
            })
            .buffer_unordered(3);
        let mut writer = None;
        while let Some((m, r)) = work.next().await {
            self.schedule(&m);
            if r.archived_files > 0
                || r.linked_sources > 0
                || (allow_remote_download && r.failed_files > 0)
            {
                if writer.is_none() {
                    writer = Some(IndexStore::open(&db_path).map_err(|e| e.to_string())?);
                }
                let thumb = m
                    .link_thumb
                    .as_deref()
                    .filter(|v| stored(&mosu_home, Some(v)));
                writer
                    .as_ref()
                    .unwrap()
                    .update_moment_archived_media(m.source, &m.id, &m.media, thumb)
                    .map_err(|e| e.to_string())?;
                report.updated_moments += 1;
            }
            report.linked_sources += r.linked_sources;
            report.archived_files += r.archived_files;
            report.failed_files += r.failed_files;
            report.already_archived += r.already_archived;
            let key = (m.source, m.id.clone());
            if pending(&m, &mosu_home, allow_remote_download, false) {
                let sig = signature(&m);
                let step = self
                    .retry
                    .get(&key)
                    .filter(|v| v.0 == sig)
                    .map_or(0, |v| (v.2 + 1).min(5));
                self.retry.insert(
                    key,
                    (
                        sig,
                        std::time::Instant::now() + Duration::from_secs(300 << step),
                        step,
                    ),
                );
            } else {
                self.retry.remove(&key);
            }
        }
        // Attempt expiring originals first. Bulk cache copying and matching can wait
        // until the last batch; the next wake always rechecks the newest items.
        if report.archived_files > 0 {
            self.cache_checked = false;
        }
        if !self.more {
            if allow_remote_download && let Some(root) = wechat.as_deref() {
                report.cached_files =
                    preserve_sns_cache(root, &vault_root, &local_cache, img_key.as_ref());
            }
            if !self.cache_checked || report.cached_files > 0 {
                link_cache_copies(&db_path, &mosu_home)?;
                self.cache_checked = true;
            }
        }
        Ok(report)
    }
}

// Optional Linux reader uses the original media metadata from WeChat.
// No account DB, URLs, paths, or credentials are passed on the command line.
#[cfg(target_os = "linux")]
fn read_moment_source(path: &Path, key: &str, video: bool) -> Option<(Vec<u8>, &'static str)> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    if key.is_empty() || key.len() > 20 || !key.bytes().all(|v| v.is_ascii_digit()) {
        return None;
    }
    let reader = PathBuf::from(std::env::var_os("HOME")?)
        .join(".local/share/mosu/readers/agent-wechat-dd18662e7f057823479b9f1a308ee0db0efaa7de");
    if !reader.is_dir() {
        return None;
    }
    let limit = if video {
        MAX_MOMENT_VIDEO_BYTES
    } else {
        MAX_MOMENT_IMAGE_BYTES
    };
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > limit as u64 {
        return None;
    }
    let mut input = fs::File::open(path).ok()?;
    let mut child = Command::new("/usr/bin/python3")
        .env_clear()
        .args(["-IB", "-c", include_str!("moments_reader.py")])
        .arg(reader)
        .arg(if video { "video" } else { "image" })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = child.stdin.take()?;
    let sent = writeln!(pipe, "{key}").and_then(|_| std::io::copy(&mut input, &mut pipe));
    drop(pipe);
    let output = child.wait_with_output().ok()?;
    if !output.status.success()
        || sent.ok()? != meta.len()
        || output.stdout.len() as u64 != meta.len()
    {
        return None;
    }
    let ext = sniff_media_ext(&output.stdout);
    if (video && ext == "mp4") || (!video && matches!(ext, "jpg" | "jpeg" | "png" | "gif" | "webp"))
    {
        Some((output.stdout, ext))
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn video_poster(path: &Path) -> Option<Vec<u8>> {
    let p = std::process::Command::new("/usr/bin/ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-f",
            "mov",
            "-i",
        ])
        .arg(path)
        .args([
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-vf",
            "scale=480:-2",
            "-f",
            "image2pipe",
            "-c:v",
            "mjpeg",
            "pipe:1",
        ])
        .output()
        .ok()?;
    (p.status.success()
        && p.stdout.starts_with(&[255, 216, 255])
        && p.stdout.len() <= MAX_MOMENT_IMAGE_BYTES)
        .then_some(p.stdout)
}

async fn fetch_preview(
    client: &reqwest::Client,
    item: &MediaRef,
    url: &str,
) -> Option<(Vec<u8>, &'static str)> {
    // The local reader consumes a file. Keep any encoded preview private and
    // temporary, distinct from the permanent source for the original.
    let temp = if cfg!(target_os = "linux") && item.thumb_enc_key.is_some() {
        tempfile::tempdir().ok()
    } else {
        None
    };
    let path = temp.as_ref().map(|dir| dir.path().join("preview.source"));
    let result = fetch_and_decode_remote(
        client,
        url,
        item.thumb_token.as_deref(),
        item.thumb_enc_idx.as_deref(),
        item.thumb_enc_key.as_deref(),
        MAX_MOMENT_IMAGE_BYTES,
        path.as_deref(),
    )
    .await;
    if let Ok((bytes, ext)) = result {
        return (ext != "mp4").then_some((bytes, ext));
    }
    #[cfg(target_os = "linux")]
    if let (Some(path), Some(key)) = (path, item.thumb_enc_key.clone())
        && path.is_file()
    {
        return tokio::task::spawn_blocking(move || read_moment_source(&path, &key, false))
            .await
            .ok()
            .flatten();
    }
    None
}

#[allow(clippy::too_many_arguments)]
async fn archive_one(
    mut moment: Moment,
    mosu_home: &Path,
    vault_root: &Path,
    local_cache: &HashMap<String, PathBuf>,
    img_key: Option<[u8; 16]>,
    client: &reqwest::Client,
    allow_remote_download: bool,
    manual: bool,
) -> (Moment, MomentsArchiveReport) {
    let mut report = MomentsArchiveReport::default();
    let bucket = month_bucket(moment.timestamp_ms);
    let feed_dir = sanitize_id_component(&moment.id);
    let dir = format!("{bucket}/{feed_dir}");
    for (idx, item) in moment.media.iter_mut().enumerate() {
        if !manual
            && !retry::due(item, chrono::Utc::now().timestamp_millis())
            && !stored(mosu_home, item.local_path.as_deref())
        {
            continue;
        }
        let source = source_path(mosu_home, &dir, item);
        if source.is_some() && source != item.source_local_path {
            item.source_local_path = source.clone();
            report.linked_sources += 1;
        }
        if stored(mosu_home, item.local_path.as_deref()) {
            report.already_archived += 1;
        } else {
            let mut failure = Failure::from(if source.is_some() {
                Problem::Decode
            } else {
                Problem::NoUrl
            });
            let mut archived: Option<(Vec<u8>, &'static str)> = None;

            // Only restore a backup if the original content-based filename still agrees.
            if let Some(rel) = item.cache_local_path.as_deref()
                && Path::new(rel).starts_with("wechat-cache")
                && let Some(file) = resolve_archived_moment_media(mosu_home, rel)
                && file
                    .metadata()
                    .is_ok_and(|m| m.len() <= MAX_MOMENT_IMAGE_BYTES as u64)
                && let Ok(bytes) = fs::read(file)
                && let Some(lp) = item.local_path.as_deref()
                && lp.ends_with(&format!(
                    "-{:x}.{}",
                    Md5::digest(&bytes),
                    sniff_media_ext(&bytes)
                ))
            {
                let ext = sniff_media_ext(&bytes);
                archived = Some((bytes, ext));
            }
            // Step 1: Try offline WeChat local SNS cache first
            if archived.is_none()
                && let Some(md5) = item.md5.as_deref()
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

            // Keep the previous source linked until a replacement has actually landed.
            // A refreshed URL may provide a usable original after a previous decode failure.
            let replacement = source
                .as_ref()
                .zip(item.url.as_ref())
                .is_some_and(|(path, url)| {
                    !path.ends_with(&format!("-{:x}.source", Md5::digest(url.as_bytes())))
                });
            if archived.is_none() && allow_remote_download && (source.is_none() || replacement) {
                let max_bytes = if item.kind == MediaKind::Video {
                    MAX_MOMENT_VIDEO_BYTES
                } else {
                    MAX_MOMENT_IMAGE_BYTES
                };
                if let Some(url) = item.url.as_deref() {
                    let rel = new_source_path(&dir, idx, url);
                    match fetch_and_decode_remote(
                        client,
                        url,
                        item.token.as_deref(),
                        item.enc_idx.as_deref(),
                        item.enc_key.as_deref(),
                        max_bytes,
                        Some(&vault_root.join(&rel)),
                    )
                    .await
                    {
                        Ok(data) => archived = Some(data),
                        Err(err) => failure = err,
                    }
                    if stored(mosu_home, Some(&rel))
                        && item.source_local_path.as_ref() != Some(&rel)
                    {
                        item.source_local_path = Some(rel);
                        report.linked_sources += 1;
                    }
                }
            }
            #[cfg(target_os = "linux")]
            if archived.is_none()
                && let Some(rel) = source_path(mosu_home, &dir, item)
                && let Some(path) = resolve_archived_moment_media(mosu_home, &rel)
                && let Some(key) = item.enc_key.clone()
            {
                let video = item.kind == MediaKind::Video;
                archived =
                    tokio::task::spawn_blocking(move || read_moment_source(&path, &key, video))
                        .await
                        .ok()
                        .flatten();
            }
            if archived.is_some() {
                failure = Problem::Decode.into();
            }
            if let Some((bytes, ext)) =
                archived.filter(|(_, ext)| (*ext == "mp4") == (item.kind == MediaKind::Video))
            {
                let rel = format!("{bucket}/{feed_dir}/m{idx}-{:x}.{ext}", Md5::digest(&bytes));
                if atomic_write_private(&vault_root.join(&rel), &bytes).is_ok() {
                    item.local_path = Some(rel);
                    item.archive_failure = None;
                    item.size_bytes = Some(bytes.len() as u64);
                    report.archived_files += 1;
                } else {
                    failure = Problem::Storage.into();
                }
            }
            if !stored(mosu_home, item.local_path.as_deref()) {
                report.failed_files += 1;
                if allow_remote_download {
                    failure.record(item, chrono::Utc::now().timestamp_millis());
                }
            }
        }
        #[cfg(target_os = "linux")]
        if item.kind == MediaKind::Video
            && !stored(mosu_home, item.thumb_local_path.as_deref())
            && let Some(path) = item
                .local_path
                .as_deref()
                .and_then(|v| resolve_archived_moment_media(mosu_home, v))
            && let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || video_poster(&path)).await
        {
            let rel = format!("{dir}/m{idx}_thumb-{:x}.jpg", Md5::digest(&bytes));
            if atomic_write_private(&vault_root.join(&rel), &bytes).is_ok() {
                item.thumb_local_path = Some(rel);
                report.archived_files += 1;
            }
        }
        // Never count a thumbnail or poster as the original.
        if (item.kind == MediaKind::Video || !stored(mosu_home, item.local_path.as_deref()))
            && item
                .thumb_local_path
                .as_deref()
                .and_then(|p| resolve_archived_moment_media(mosu_home, p))
                .is_none()
            && allow_remote_download
            && let Some(turl) = item.thumb_url.as_deref()
            && Some(turl) != item.url.as_deref()
            && let Some((bytes, ext)) = fetch_preview(client, item, turl).await
        {
            let rel = format!(
                "{bucket}/{feed_dir}/m{idx}_thumb-{:x}.{ext}",
                Md5::digest(&bytes)
            );
            if atomic_write_private(&vault_root.join(&rel), &bytes).is_ok() {
                item.thumb_local_path = Some(rel);
                report.archived_files += 1;
            }
        }
    }

    // Only a distinct card URL needs its own download.
    if card_media(&moment).is_none()
        && let Some(lt) = moment.link_thumb.as_deref()
        && (lt.starts_with("http://") || lt.starts_with("https://"))
        && allow_remote_download
        && let Ok((bytes, ext)) =
            fetch_and_decode_remote(client, lt, None, None, None, MAX_MOMENT_IMAGE_BYTES, None)
                .await
    {
        let rel = format!("{bucket}/{feed_dir}/card_thumb.{ext}");
        if atomic_write_private(&vault_root.join(&rel), &bytes).is_ok() {
            moment.link_thumb = Some(rel);
            report.archived_files += 1;
        }
    }

    (moment, report)
}

/// Use the same file checks as the banner. Stale index paths must not produce
/// a broken lightbox or count as a successful archive.
pub fn check_display_paths(home: &Path, m: &mut Moment) -> bool {
    let mut missing = false;
    for a in &mut m.media {
        if !stored(home, a.local_path.as_deref()) {
            a.local_path = None;
            missing = true;
        } else {
            a.archive_failure = None;
        }
        if !stored(home, a.thumb_local_path.as_deref()) {
            a.thumb_local_path = None;
        }
    }
    if let Some(a) = card_media(m) {
        m.link_thumb = a.thumb_local_path.clone().or_else(|| {
            if a.kind == MediaKind::Image {
                a.local_path.clone()
            } else {
                None
            }
        });
    }
    missing
}

#[allow(clippy::too_many_arguments)]
pub fn pending_moments_page(
    db: &Path,
    home: &Path,
    author: Option<&str>,
    keyword: Option<&str>,
    year: Option<i32>,
    limit: usize,
    offset: usize,
) -> Result<backend::MomentPage, String> {
    let store = IndexStore::open_readonly(db).map_err(|e| e.to_string())?;
    let mut items = Vec::new();
    let mut total = 0;
    let mut scanned = 0;
    let limit = limit.clamp(1, 500);
    loop {
        let (page, _, more) = store
            .query_moments(author, keyword, year, true, 256, scanned)
            .map_err(|e| e.to_string())?;
        scanned += page.len();
        for mut m in page {
            if check_display_paths(home, &mut m) {
                if total >= offset && items.len() < limit {
                    items.push(m);
                }
                total += 1;
            }
        }
        if !more {
            break;
        }
    }
    Ok(backend::MomentPage {
        items,
        total,
        offset,
        has_more: offset.saturating_add(limit) < total,
    })
}

/// Computes local permanence statistics for the Moments archive banner.
pub fn compute_moments_vault_stats(
    db_path: &Path,
    mosu_home: &Path,
) -> Result<MomentsVaultStats, String> {
    let vault_root = moments_media_root(mosu_home);
    let store = IndexStore::open_readonly(db_path).map_err(|e| format!("读取索引失败: {e}"))?;
    let mut stats = MomentsVaultStats {
        auto_save_enabled: GuiConfig::load_from(backend::default_config_path())
            .is_ok_and(|cfg| cfg.moments_download_media),
        vault_dir: vault_root.display().to_string(),
        ..MomentsVaultStats::default()
    };
    let mut year_set = std::collections::BTreeSet::new();
    loop {
        let (items, _, more) = store
            .query_moments(None, None, None, false, 256, stats.total_moments)
            .map_err(|e| format!("统计朋友圈失败: {e}"))?;
        stats.total_moments += items.len();
        for m in &items {
            if let Some(dt) = Local.timestamp_millis_opt(m.timestamp_ms).single() {
                use chrono::Datelike;
                year_set.insert(dt.year());
            }
            if !m.media.is_empty() {
                stats.moments_with_media += 1;
            }
            let dir = format!(
                "{}/{}",
                month_bucket(m.timestamp_ms),
                sanitize_id_component(&m.id)
            );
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
                    if let Some(failure) = &item.archive_failure {
                        if failure.retry_at_ms.is_some() {
                            stats.scheduled_items += 1;
                        } else {
                            stats.waiting_items += 1;
                        }
                    }
                    if source_path(mosu_home, &dir, item).is_some() {
                        stats.source_only_items += 1;
                    }
                    if stored(mosu_home, item.thumb_local_path.as_deref()) {
                        stats.preview_only_items += 1;
                    }
                }
            }
        }
        if !more {
            break;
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

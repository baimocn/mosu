//! WeChat 4.x local media decryption (V0 XOR, V2 AES-128-ECB + XOR, encrypted emoticons)
//! and read-only local media store indexing.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use aes::Aes128;
use cbc::cipher::block_padding::{NoPadding, Pkcs7};
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use ecb::cipher::KeyInit;
use md5::{Digest, Md5};

/// Default single-byte XOR key observed in WeChat 4.x `.dat` images.
pub const DEFAULT_XOR_KEY: u8 = 0x3D;

/// Magic header for WeChat 4.x V2 image containers (`\x07\x08V2\x08\x07`).
pub const V2_MAGIC: &[u8; 6] = b"\x07\x08V2\x08\x07";

const JPEG_MAGIC: &[u8] = b"\xFF\xD8\xFF";
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1A\n";
const GIF87_MAGIC: &[u8] = b"GIF87a";
const GIF89_MAGIC: &[u8] = b"GIF89a";
const BMP_MAGIC: &[u8] = b"BM";

/// Sniffs image/media extension from magic bytes.
#[must_use]
pub fn sniff_ext(data: &[u8]) -> &'static str {
    if data.starts_with(JPEG_MAGIC) {
        return "jpg";
    }
    if data.starts_with(PNG_MAGIC) {
        return "png";
    }
    if data.starts_with(GIF87_MAGIC) || data.starts_with(GIF89_MAGIC) {
        return "gif";
    }
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return "webp";
    }
    if data.starts_with(BMP_MAGIC) {
        return "bmp";
    }
    if data.len() >= 8 && &data[4..8] == b"ftyp" {
        return "heic";
    }
    "bin"
}

/// Maps a lowercase file extension (without leading dot) to a MIME type.
#[must_use]
pub fn mime_from_ext(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "heic" => "image/heic",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

fn check_xor_magic(raw: &[u8], magic: &[u8]) -> Option<u8> {
    if raw.len() < magic.len() {
        return None;
    }
    let key = raw[0] ^ magic[0];
    if raw.iter().zip(magic.iter()).all(|(&r, &m)| (r ^ key) == m) {
        Some(key)
    } else {
        None
    }
}

/// Auto-detects the single-byte XOR key for a WeChat V0 `.dat` image by matching
/// JPEG, PNG, GIF87a/GIF89a, or WEBP magic headers.
///
/// Returns `Some(0x00)` if `raw` is already plaintext.
#[must_use]
pub fn detect_v0_xor_key(raw: &[u8]) -> Option<u8> {
    if let Some(k) = check_xor_magic(raw, JPEG_MAGIC) {
        return Some(k);
    }
    if let Some(k) = check_xor_magic(raw, PNG_MAGIC) {
        return Some(k);
    }
    if let Some(k) = check_xor_magic(raw, GIF87_MAGIC) {
        return Some(k);
    }
    if let Some(k) = check_xor_magic(raw, GIF89_MAGIC) {
        return Some(k);
    }
    // WEBP: "RIFF" at [0..4] and "WEBP" at [8..12]
    if raw.len() >= 12 {
        let key = raw[0] ^ b'R';
        let riff_ok = raw[0..4]
            .iter()
            .zip(b"RIFF".iter())
            .all(|(&r, &m)| (r ^ key) == m);
        let webp_ok = raw[8..12]
            .iter()
            .zip(b"WEBP".iter())
            .all(|(&r, &m)| (r ^ key) == m);
        if riff_ok && webp_ok {
            return Some(key);
        }
    }
    None
}

/// Decodes bytes with a known single-byte XOR key.
#[must_use]
pub fn decode_v0_with_key(raw: &[u8], xor_key: u8) -> Vec<u8> {
    if xor_key == 0 {
        return raw.to_vec();
    }
    raw.iter().map(|&b| b ^ xor_key).collect()
}

/// Decodes a WeChat V0 `.dat` image by auto-detecting its single-byte XOR key
/// (falling back to [`DEFAULT_XOR_KEY`] for formats like BMP/HEIC).
///
/// Returns `(plaintext_bytes, extension)` when a valid image header is detected.
#[must_use]
pub fn decode_v0(raw: &[u8]) -> Option<(Vec<u8>, &'static str)> {
    if let Some(key) = detect_v0_xor_key(raw) {
        let dec = decode_v0_with_key(raw, key);
        let ext = sniff_ext(&dec);
        if ext != "bin" {
            return Some((dec, ext));
        }
    }
    let fallback = decode_v0_with_key(raw, DEFAULT_XOR_KEY);
    let ext = sniff_ext(&fallback);
    if ext != "bin" {
        return Some((fallback, ext));
    }
    None
}

/// Decodes a WeChat 4.x V2 image container (`\x07\x08V2\x08\x07`):
///
/// Layout:
/// - `[0..6]`: magic `\x07\x08V2\x08\x07`
/// - `[6..10]`: `aes_size` (u32 LE)
/// - `[10..14]`: `xor_size` (u32 LE)
/// - `[14]`: flag byte
/// - `[15..15 + aes_size]`: AES-128-ECB ciphertext
/// - `[15 + aes_size .. 15 + aes_size + 16]`: 16-byte separator
/// - `[15 + aes_size + 16 ..]`: `xor_size` bytes XOR-obfuscated with [`DEFAULT_XOR_KEY`]
///
/// Returns `None` if header validation fails, key length != 16, or AES decryption fails.
#[must_use]
pub fn decode_v2(raw: &[u8], aes_key: &[u8]) -> Option<Vec<u8>> {
    decode_v2_with_xor(raw, aes_key, DEFAULT_XOR_KEY)
}

/// Same as [`decode_v2`], allowing a custom tail XOR key.
#[must_use]
pub fn decode_v2_with_xor(raw: &[u8], aes_key: &[u8], xor_key: u8) -> Option<Vec<u8>> {
    if raw.len() < 31 || &raw[0..6] != V2_MAGIC || aes_key.len() != 16 {
        return None;
    }
    let aes_size = u32::from_le_bytes(raw[6..10].try_into().ok()?) as usize;
    let xor_size = u32::from_le_bytes(raw[10..14].try_into().ok()?) as usize;
    if aes_size == 0 || !aes_size.is_multiple_of(16) {
        return None;
    }
    let sep_start = 15usize.checked_add(aes_size)?;
    let tail_start = sep_start.checked_add(16)?;
    let expected_len = tail_start.checked_add(xor_size)?;
    if expected_len != raw.len() {
        return None;
    }

    let mut head = raw[15..sep_start].to_vec();
    let decryptor = ecb::Decryptor::<Aes128>::new_from_slice(aes_key).ok()?;
    decryptor.decrypt_padded_mut::<NoPadding>(&mut head).ok()?;

    let mut out = Vec::with_capacity(aes_size + xor_size);
    out.extend_from_slice(&head);
    out.extend(raw[tail_start..].iter().map(|&b| b ^ xor_key));
    Some(out)
}

/// Decodes a WeChat image file (auto-detecting V2 container vs V0 XOR vs plaintext).
#[must_use]
pub fn decode_image(raw: &[u8], aes_key: Option<&[u8]>) -> Option<(Vec<u8>, &'static str)> {
    if raw.starts_with(V2_MAGIC)
        && let Some(key) = aes_key
        && let Some(dec) = decode_v2(raw, key)
    {
        let ext = sniff_ext(&dec);
        if ext != "bin" {
            return Some((dec, ext));
        }
    }
    decode_v0(raw)
}

/// Verifies whether `seed` matches the account's image key ASCII prefix:
/// `md5(seed + wxid)[:16] == img_key_ascii`.
#[must_use]
pub fn verify_emoticon_seed(seed: &str, wxid: &str, img_key_ascii: &str) -> bool {
    if img_key_ascii.len() != 16 {
        return false;
    }
    let mut hasher = Md5::new();
    hasher.update(seed.as_bytes());
    hasher.update(wxid.as_bytes());
    let digest_hex = hex::encode(hasher.finalize());
    digest_hex[..16].eq_ignore_ascii_case(img_key_ascii)
}

/// Convenience variant of [`verify_emoticon_seed`] when `img_key_hex` is stored
/// as hex-encoded ASCII bytes (32 hex chars -> 16 ASCII chars).
#[must_use]
pub fn verify_emoticon_seed_hex(seed: &str, wxid: &str, img_key_hex: &str) -> bool {
    let Ok(bytes) = hex::decode(img_key_hex.trim()) else {
        return false;
    };
    let Ok(ascii) = std::str::from_utf8(&bytes) else {
        return false;
    };
    verify_emoticon_seed(seed, wxid, ascii)
}

/// Derives the 16-byte AES-128-CBC key/IV for WeChat 4.x encrypted custom emoticons:
/// `MD5(f"{seed}{wxid}EMOTICON")`.
#[must_use]
pub fn derive_emoticon_key(seed: &str, wxid: &str) -> [u8; 16] {
    let mut hasher = Md5::new();
    hasher.update(seed.as_bytes());
    hasher.update(wxid.as_bytes());
    hasher.update(b"EMOTICON");
    let digest = hasher.finalize();
    let mut key = [0u8; 16];
    key.copy_from_slice(&digest);
    key
}

/// Decrypts a WeChat 4.x encrypted custom emoticon file using AES-128-CBC with
/// `key = IV = derived_key` and PKCS#7 padding.
#[must_use]
pub fn decrypt_emoticon(raw: &[u8], key: &[u8; 16]) -> Option<Vec<u8>> {
    if raw.is_empty() || !raw.len().is_multiple_of(16) {
        return None;
    }
    let mut buf = raw.to_vec();
    let decryptor = cbc::Decryptor::<Aes128>::new_from_slices(key, key).ok()?;
    let pt = decryptor.decrypt_padded_mut::<Pkcs7>(&mut buf).ok()?;
    Some(pt.to_vec())
}

/// Finds the 8–12 digit WeChat account seed by read-only scanning local config files.
///
/// The seed is verified with `MD5(seed + wxid)[:16] == imgKeyHex` (the same KDF
/// used for image/emoticon keys), so a candidate is never accepted by guessing.
/// Results are cached per `(wxid, imgKeyHex)` for the process lifetime.
#[must_use]
pub fn find_emoticon_seed(wxid: &str, img_key_hex: &str, user_dir: &Path) -> Option<String> {
    if let Ok(seed) = std::env::var("MOSU_EMOTICON_SEED")
        && !seed.trim().is_empty()
    {
        return Some(seed.trim().to_string());
    }
    let target = decode_img_key_ascii(img_key_hex)?;
    let cache_key = format!("{wxid}|{img_key_hex}");
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(&cache_key)
    {
        return hit.clone();
    }

    // Only one thread may scan the account tree. Other media loads wait here and
    // then reuse the cached seed instead of each walking ~5k config files.
    static SCAN_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let scan_lock = SCAN_LOCK.get_or_init(|| Mutex::new(()));
    let _scan_guard = scan_lock.lock().ok()?;
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(&cache_key)
    {
        return hit.clone();
    }

    let mut roots = Vec::new();
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        let home = PathBuf::from(home);
        roots.push(home.join(".xwechat"));
        roots.push(home.join("Documents").join("xwechat_files"));
        roots.push(home.join("文档").join("xwechat_files"));
    }
    roots.push(user_dir.to_path_buf());
    roots.sort();
    roots.dedup();

    let mut seen = HashSet::new();
    let mut tested = 0usize;
    let mut found = None;
    'roots: for root in roots {
        if !root.is_dir() {
            continue;
        }
        if let Some(seed) = scan_seed_root(&root, wxid, &target, &mut seen, &mut tested) {
            found = Some(seed);
            break 'roots;
        }
        if tested >= 200_000 {
            break;
        }
    }
    if let Ok(mut guard) = cache.lock() {
        guard.insert(cache_key, found.clone());
    }
    found
}

fn decode_img_key_ascii(img_key_hex: &str) -> Option<String> {
    let bytes = hex::decode(img_key_hex.trim()).ok()?;
    if bytes.len() != 16 {
        return None;
    }
    String::from_utf8(bytes).ok().filter(|s| s.len() == 16)
}

fn scan_seed_root(
    root: &Path,
    wxid: &str,
    target: &str,
    seen: &mut HashSet<String>,
    tested: &mut usize,
) -> Option<String> {
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        if *tested >= 200_000 {
            return None;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && let Some(seed) = matching_seed_in_bytes(name.as_bytes(), wxid, target, seen, tested)
        {
            return Some(seed);
        }
        if meta.is_dir() {
            if let Some(seed) = scan_seed_root(&path, wxid, target, seen, tested) {
                return Some(seed);
            }
        } else if meta.is_file() && meta.len() <= 4 * 1024 * 1024 {
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            if let Some(seed) = matching_seed_in_bytes(&bytes, wxid, target, seen, tested) {
                return Some(seed);
            }
        }
    }
    None
}

fn matching_seed_in_bytes(
    bytes: &[u8],
    wxid: &str,
    target: &str,
    seen: &mut HashSet<String>,
    tested: &mut usize,
) -> Option<String> {
    let mut i = 0usize;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let len = i - start;
        if !(8..=12).contains(&len) {
            continue;
        }
        let Ok(candidate) = std::str::from_utf8(&bytes[start..i]) else {
            continue;
        };
        if !seen.insert(candidate.to_string()) {
            continue;
        }
        *tested += 1;
        if seed_matches(candidate, wxid, target) {
            return Some(candidate.to_string());
        }
        if *tested >= 200_000 {
            return None;
        }
    }
    None
}

fn seed_matches(seed: &str, wxid: &str, target: &str) -> bool {
    let mut hasher = Md5::new();
    hasher.update(seed.as_bytes());
    hasher.update(wxid.as_bytes());
    hex::encode(hasher.finalize())[..16].eq_ignore_ascii_case(target)
}

/// Converts a decrypted WeChat `wxgf` private HEVC container to its first PNG frame.
///
/// `wxgf` is not a browser/iced-decodable image. The conversion deliberately uses
/// the first frame only; animated stickers and alpha are not preserved.
#[must_use]
pub fn convert_wxgf_to_png(decrypted: &[u8]) -> Option<Vec<u8>> {
    if !decrypted.starts_with(b"wxgf") {
        return None;
    }
    let start = decrypted
        .windows(4)
        .position(|window| window == b"\x00\x00\x00\x01")?;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("mosu_wxgf_{}_{seq}", std::process::id()));
    let input = base.with_extension("h265");
    let output = base.with_extension("png");
    fs::write(&input, &decrypted[start..]).ok()?;
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "hevc",
            "-i",
            input.to_string_lossy().as_ref(),
            "-frames:v",
            "1",
            "-update",
            "1",
            output.to_string_lossy().as_ref(),
        ])
        .stderr(Stdio::null())
        .status()
        .ok();
    let result = status
        .filter(|status| status.success())
        .and_then(|_| fs::read(&output).ok())
        .filter(|png| png.starts_with(PNG_MAGIC));
    let _ = fs::remove_file(&input);
    let _ = fs::remove_file(&output);
    result
}

/// Result of matching a logical attachment filename against local WeChat `msg/file` storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileMatchResult {
    /// Unambiguously verified local file matching name and metadata constraints.
    Verified(PathBuf),
    /// Multiple same-named files exist (e.g. across months) or metadata did not match uniquely.
    Ambiguous(Vec<PathBuf>),
    /// No local file exists for this filename (likely not downloaded locally).
    Missing,
}

/// Read-only local media index built from a WeChat account directory.
#[derive(Debug, Default)]
pub struct MediaStore {
    images: HashMap<String, HashMap<String, PathBuf>>,
    videos: HashMap<String, PathBuf>,
    thumbs: HashMap<String, PathBuf>,
    files: HashMap<String, PathBuf>,
    files_multi: HashMap<String, Vec<PathBuf>>,
    emoticons: Mutex<HashMap<String, PathBuf>>,
    builtin_emoticons: HashMap<String, PathBuf>,
}

impl MediaStore {
    /// Scans `user_dir` for WeChat 4.x media files (`msg/attach`, `msg/video`,
    /// `msg/file`, `cache`, `business/emoticon/{Persist,Thumb}`).
    #[must_use]
    pub fn scan(user_dir: &Path) -> Self {
        let mut store = Self::default();

        let attach_dir = user_dir.join("msg").join("attach");
        if attach_dir.is_dir() {
            walk_files(&attach_dir, &mut |path| {
                let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                    return;
                };
                let (stem, variant) = if let Some((s, rest)) = fname.split_once('_') {
                    let v = rest
                        .split('.')
                        .next()
                        .unwrap_or("main")
                        .to_ascii_lowercase();
                    (s, v)
                } else {
                    let s = fname.split('.').next().unwrap_or("");
                    (s, "main".to_string())
                };
                if is_hex32(stem) {
                    store
                        .images
                        .entry(stem.to_ascii_lowercase())
                        .or_default()
                        .insert(variant, path.to_path_buf());
                }
            });
        }

        let video_dir = user_dir.join("msg").join("video");
        if video_dir.is_dir() {
            walk_files(&video_dir, &mut |path| {
                let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                    return;
                };
                if let Some(stem) = fname.strip_suffix("_thumb.jpg") {
                    store.thumbs.insert(stem.to_string(), path.to_path_buf());
                } else if let Some(stem) = fname.strip_suffix(".mp4") {
                    store.videos.insert(stem.to_string(), path.to_path_buf());
                }
            });
        }

        let file_dir = user_dir.join("msg").join("file");
        if file_dir.is_dir() {
            walk_files(&file_dir, &mut |path| {
                if let Some(fname) = path.file_name().and_then(|s| s.to_str()) {
                    store
                        .files
                        .entry(fname.to_string())
                        .or_insert_with(|| path.to_path_buf());
                    store
                        .files_multi
                        .entry(fname.to_string())
                        .or_default()
                        .push(path.to_path_buf());
                }
            });
            for paths in store.files_multi.values_mut() {
                paths.sort();
            }
        }

        store.emoticons = Mutex::new(Self::scan_cache(user_dir, Some(&mut store)));

        // Built-in WeChat emoji tiles, named like `100_礼物_.webp` and stored as
        // V2 image containers. They are looked up by the `[礼物]` token in text.
        let builtin_dir = user_dir.join("resource").join("emoticon_webp");
        if builtin_dir.is_dir() {
            walk_files(&builtin_dir, &mut |path| {
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    return;
                };
                let Some((_id, rest)) = stem.split_once('_') else {
                    return;
                };
                let name = rest.trim_end_matches('_').trim();
                if !name.is_empty() {
                    store
                        .builtin_emoticons
                        .entry(name.to_string())
                        .or_insert_with(|| path.to_path_buf());
                }
            });
        }

        store
    }

    // A manual sticker retry should not walk the entire message attachment archive.
    fn scan_cache(user_dir: &Path, mut images: Option<&mut Self>) -> HashMap<String, PathBuf> {
        let mut emoticons = HashMap::new();
        let cache_dir = user_dir.join("cache");
        if cache_dir.is_dir() {
            walk_files(&cache_dir, &mut |path| {
                let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                    return;
                };
                let is_emoticon_dir = path
                    .ancestors()
                    .any(|a| a.file_name().and_then(|n| n.to_str()) == Some("Emoticon"));
                let stem = fname.split('.').next().unwrap_or("");
                if !is_hex32(stem) {
                    return;
                }
                let md5 = stem.to_ascii_lowercase();
                if is_emoticon_dir {
                    emoticons.entry(md5).or_insert_with(|| path.to_path_buf());
                } else if let Some(store) = images.as_deref_mut() {
                    let suffix = fname
                        .split_once('.')
                        .map(|(_, s)| s.split('_').next().unwrap_or("main").to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "main".to_string());
                    store
                        .images
                        .entry(md5)
                        .or_default()
                        .entry(suffix)
                        .or_insert_with(|| path.to_path_buf());
                }
            });
        }

        for sub in [
            "business/emoticon/Persist",
            "business/emoticon/ThumbStore",
            "business/emoticon/PersistStore",
            "business/emoticon/Thumb",
        ] {
            let dir = user_dir.join(sub);
            if dir.is_dir() {
                walk_files(&dir, &mut |path| {
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                        return;
                    };
                    if is_hex32(stem) {
                        emoticons
                            .entry(stem.to_ascii_lowercase())
                            .or_insert_with(|| path.to_path_buf());
                    }
                });
            }
        }

        emoticons
    }

    pub(crate) fn refresh_emoticons(&self, user_dir: &Path) {
        let updated = Self::scan_cache(user_dir, None);
        if let Ok(mut files) = self.emoticons.lock() {
            *files = updated;
        }
    }

    pub(crate) fn has_emoticon(&self, md5: &str) -> bool {
        self.emoticon_path(md5).is_some_and(|path| path.is_file())
    }

    fn emoticon_path(&self, md5: &str) -> Option<PathBuf> {
        self.emoticons
            .lock()
            .ok()?
            .get(&md5.to_ascii_lowercase())
            .cloned()
    }

    /// Resolves a built-in WeChat `[name]` emoji tile (`resource/emoticon_webp`).
    #[must_use]
    pub fn get_builtin_emoticon(
        &self,
        name: &str,
        aes_key: Option<&[u8]>,
    ) -> Option<(Vec<u8>, &'static str, PathBuf)> {
        let path = self.builtin_emoticons.get(name)?;
        let raw = fs::read(path).ok()?;
        let (dec, ext) = decode_image(&raw, aes_key)?;
        Some((dec, ext, path.clone()))
    }

    /// Resolves and decrypts an image by MD5, preferring full-size variants.
    #[must_use]
    pub fn get_image(
        &self,
        md5: &str,
        prefer_thumb: bool,
        aes_key: Option<&[u8]>,
    ) -> Option<(Vec<u8>, &'static str, PathBuf)> {
        let entry = self.images.get(&md5.to_ascii_lowercase())?;
        let order: &[&str] = if prefer_thumb {
            &["t", "main", "h", "w"]
        } else {
            &["w", "h", "main", "t"]
        };
        for &variant in order {
            if let Some(path) = entry.get(variant)
                && let Ok(raw) = fs::read(path)
                && let Some((dec, ext)) = decode_image(&raw, aes_key)
            {
                return Some((dec, ext, path.clone()));
            }
        }
        // Try any remaining variant not in the standard list.
        for path in entry.values() {
            if let Ok(raw) = fs::read(path)
                && let Some((dec, ext)) = decode_image(&raw, aes_key)
            {
                return Some((dec, ext, path.clone()));
            }
        }
        None
    }

    /// Resolves a custom emoticon by MD5 (plaintext or AES-128-CBC encrypted).
    #[must_use]
    pub fn get_emoticon(
        &self,
        md5: &str,
        emoticon_key: Option<&[u8; 16]>,
    ) -> Option<(Vec<u8>, &'static str, PathBuf)> {
        let path = self.emoticon_path(md5)?;
        let raw = fs::read(&path).ok()?;
        let plain_ext = sniff_ext(&raw);
        if plain_ext != "bin" {
            return Some((raw, plain_ext, path));
        }
        let key = emoticon_key?;
        let dec = decrypt_emoticon(&raw, key)?;
        let ext = sniff_ext(&dec);
        if ext != "bin" {
            return Some((dec, ext, path));
        }
        if let Some(png) = convert_wxgf_to_png(&dec) {
            return Some((png, "png", path));
        }
        None
    }

    /// Looks up a video file by video ID.
    #[must_use]
    pub fn get_video(&self, video_id: &str) -> Option<&PathBuf> {
        self.videos.get(video_id)
    }

    /// Looks up a video thumbnail by video ID.
    #[must_use]
    pub fn get_video_thumb(&self, video_id: &str) -> Option<&PathBuf> {
        self.thumbs.get(video_id)
    }

    /// Looks up a received file by file name (legacy first-match accessor).
    #[must_use]
    pub fn get_file(&self, name: &str) -> Option<&PathBuf> {
        self.files.get(name)
    }

    /// Returns all local paths matching `name` across monthly subdirectories.
    #[must_use]
    pub fn get_file_candidates(&self, name: &str) -> &[PathBuf] {
        self.files_multi.get(name).map_or(&[], Vec::as_slice)
    }

    /// Disambiguates a received file across monthly subdirectories using MD5, byte size,
    /// and message timestamp. Never silently picks the wrong same-named file.
    #[must_use]
    pub fn match_file(
        &self,
        name: &str,
        expected_size: Option<u64>,
        expected_md5: Option<&str>,
        message_ts_ms: Option<i64>,
    ) -> FileMatchResult {
        let candidates = self.get_file_candidates(name);
        if candidates.is_empty() {
            return FileMatchResult::Missing;
        }

        // 1. Exact MD5 check when available (strongest proof of identity).
        if let Some(md5_hex) = expected_md5
            .map(str::trim)
            .filter(|s| is_hex32(s))
            .map(str::to_ascii_lowercase)
        {
            let md5_matches: Vec<PathBuf> = candidates
                .iter()
                .filter(|p| file_md5_hex(p).as_deref() == Some(md5_hex.as_str()))
                .cloned()
                .collect();
            if md5_matches.len() == 1 {
                return FileMatchResult::Verified(md5_matches[0].clone());
            }
            if md5_matches.len() > 1 {
                return FileMatchResult::Verified(
                    pick_closest_by_month(&md5_matches, message_ts_ms)
                        .unwrap_or_else(|| md5_matches[0].clone()),
                );
            }
            // Local same-named file exists, but its MD5 does not match the message!
            return FileMatchResult::Ambiguous(candidates.to_vec());
        }

        // 2. Narrow by expected byte size when available.
        let narrowed: Vec<PathBuf> = if let Some(expected_sz) = expected_size.filter(|&n| n > 0) {
            let sized: Vec<PathBuf> = candidates
                .iter()
                .filter(|p| fs::metadata(p).ok().is_some_and(|m| m.len() == expected_sz))
                .cloned()
                .collect();
            if sized.is_empty() {
                return FileMatchResult::Ambiguous(candidates.to_vec());
            }
            sized
        } else {
            candidates.to_vec()
        };

        if narrowed.len() == 1 {
            return FileMatchResult::Verified(narrowed[0].clone());
        }

        // 3. Multiple candidates still remain: only mark Verified if a unique candidate matches
        // the message's YYYY-MM subdirectory; otherwise report Ambiguous to prevent mis-copying.
        if let Some(ts_ms) = message_ts_ms
            && let Some(ym) = unix_ms_to_yyyy_mm(ts_ms)
        {
            let same_month: Vec<PathBuf> = narrowed
                .iter()
                .filter(|p| path_contains_month(p, &ym))
                .cloned()
                .collect();
            if same_month.len() == 1 {
                return FileMatchResult::Verified(same_month[0].clone());
            }
        }

        FileMatchResult::Ambiguous(narrowed)
    }
}

fn file_md5_hex(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let mut hasher = Md5::new();
    hasher.update(&bytes);
    Some(hex::encode(hasher.finalize()))
}

fn unix_ms_to_yyyy_mm(ts_ms: i64) -> Option<String> {
    // Convert UTC+8 (or UTC) approximate month directory name `YYYY-MM`.
    let secs = ts_ms.div_euclid(1000) + 8 * 3600;
    let days = secs.div_euclid(86_400);
    // Civil date from Unix days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    Some(format!("{year:04}-{m:02}"))
}

fn path_contains_month(path: &Path, yyyy_mm: &str) -> bool {
    path.components()
        .any(|c| c.as_os_str().to_str() == Some(yyyy_mm))
}

fn pick_closest_by_month(paths: &[PathBuf], message_ts_ms: Option<i64>) -> Option<PathBuf> {
    let ts_ms = message_ts_ms?;
    let ym = unix_ms_to_yyyy_mm(ts_ms)?;
    paths.iter().find(|p| path_contains_month(p, &ym)).cloned()
}

fn is_hex32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn walk_files(dir: &Path, visitor: &mut impl FnMut(&Path)) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_files(&path, visitor);
        } else if path.is_file() {
            visitor(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use aes::Aes128;
    use cbc::Encryptor as CbcEncryptor;
    use cbc::cipher::BlockEncryptMut;
    use cbc::cipher::block_padding::{NoPadding, Pkcs7};
    use ecb::Encryptor as EcbEncryptor;

    use super::*;

    #[test]
    fn sticker_retry_detects_late_download_and_distinguishes_unreadable_files() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("cache/month/Emoticon");
        fs::create_dir_all(&dir).unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        let file = dir.join(id);
        let store = MediaStore::scan(root.path());
        assert!(!store.has_emoticon(id));
        fs::write(&file, b"not an image").unwrap();
        store.refresh_emoticons(root.path());
        assert!(store.has_emoticon(id));
        assert!(store.get_emoticon(id, None).is_none());
        fs::write(&file, b"GIF89a").unwrap();
        assert_eq!(store.get_emoticon(id, None).unwrap().1, "gif");
        fs::remove_file(&file).unwrap();
        assert!(!store.has_emoticon(id));
        let persist = root.path().join("business/emoticon/Persist");
        fs::create_dir_all(&persist).unwrap();
        fs::write(persist.join(format!("{id}.gif")), b"GIF89a").unwrap();
        store.refresh_emoticons(root.path());
        assert!(store.has_emoticon(&id.to_uppercase()));
    }

    #[test]
    fn v0_roundtrip_jpeg_png_gif_webp() {
        let cases: &[(&[u8], u8, &str)] = &[
            (b"\xFF\xD8\xFF\xE0\x00\x10JFIF\x00\x01", 0x3D, "jpg"),
            (b"\x89PNG\r\n\x1A\n\x00\x00\x00\rIHDR", 0xA5, "png"),
            (b"GIF89a\x01\x00\x01\x00\x80\x00\x00", 0x5C, "gif"),
            (b"RIFF\x24\x00\x00\x00WEBPVP8 ", 0x77, "webp"),
            (b"\xFF\xD8\xFF\xE1plaintext", 0x00, "jpg"),
        ];

        for &(plain, xor_key, expected_ext) in cases {
            let encoded: Vec<u8> = plain.iter().map(|&b| b ^ xor_key).collect();
            assert_eq!(detect_v0_xor_key(&encoded), Some(xor_key));
            let (decoded, ext) = decode_v0(&encoded).expect("v0 decode");
            assert_eq!(ext, expected_ext);
            assert_eq!(decoded, plain);
        }
    }

    #[test]
    fn v2_encrypt_decrypt_roundtrip() {
        let aes_key = *b"0123456789abcdef";
        // Head must be a multiple of 16 bytes for AES-128-ECB.
        let mut plain_head = b"\xFF\xD8\xFF\xE0\x00\x10JFIF\x00\x01\x01\x00\x00\x01".to_vec();
        plain_head.extend_from_slice(&[0x11u8; 16]); // 32 bytes total
        let plain_tail = b"trailing_jpeg_payload_\xFF\xD9";

        let mut enc_head = plain_head.clone();
        EcbEncryptor::<Aes128>::new_from_slice(&aes_key)
            .unwrap()
            .encrypt_padded_mut::<NoPadding>(&mut enc_head, plain_head.len())
            .unwrap();

        let enc_tail: Vec<u8> = plain_tail.iter().map(|&b| b ^ DEFAULT_XOR_KEY).collect();

        let mut container = Vec::new();
        container.extend_from_slice(V2_MAGIC);
        container.extend_from_slice(&(enc_head.len() as u32).to_le_bytes());
        container.extend_from_slice(&(enc_tail.len() as u32).to_le_bytes());
        container.push(0x01); // flag byte
        container.extend_from_slice(&enc_head);
        container.extend_from_slice(&[0xABu8; 16]); // 16-byte separator
        container.extend_from_slice(&enc_tail);

        let decoded = decode_v2(&container, &aes_key).expect("v2 decode");
        let mut expected = plain_head;
        expected.extend_from_slice(plain_tail);
        assert_eq!(decoded, expected);

        // decode_image auto-detects V2 and sniffs jpg
        let (img_bytes, ext) = decode_image(&container, Some(&aes_key)).expect("decode_image v2");
        assert_eq!(ext, "jpg");
        assert_eq!(img_bytes, expected);

        // Wrong key should not produce a valid JPEG header
        let wrong_key = *b"fedcba9876543210";
        assert!(decode_image(&container, Some(&wrong_key)).is_none());
    }

    #[test]
    fn emoticon_seed_verify_derive_and_cbc_roundtrip() {
        let seed = "1234567890";
        let wxid = "wxid_alice_001";

        let mut hasher = Md5::new();
        hasher.update(format!("{seed}{wxid}").as_bytes());
        let expected_prefix = &hex::encode(hasher.finalize())[..16];

        assert!(verify_emoticon_seed(seed, wxid, expected_prefix));
        assert!(!verify_emoticon_seed("9999999999", wxid, expected_prefix));
        assert!(verify_emoticon_seed_hex(
            seed,
            wxid,
            &hex::encode(expected_prefix.as_bytes())
        ));

        let key = derive_emoticon_key(seed, wxid);
        let mut expected_key_hasher = Md5::new();
        expected_key_hasher.update(format!("{seed}{wxid}EMOTICON").as_bytes());
        assert_eq!(key.as_slice(), expected_key_hasher.finalize().as_slice());

        // Encrypt a synthetic GIF payload with AES-128-CBC (key = IV = derived key) + PKCS#7.
        let plain = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xFF\xFF\xFF\x00\x00\x00;";
        let mut buf = vec![0u8; plain.len() + 16];
        buf[..plain.len()].copy_from_slice(plain);
        let ct_len = CbcEncryptor::<Aes128>::new_from_slices(&key, &key)
            .unwrap()
            .encrypt_padded_mut::<Pkcs7>(&mut buf, plain.len())
            .unwrap()
            .len();
        buf.truncate(ct_len);

        let decrypted = decrypt_emoticon(&buf, &key).expect("decrypt_emoticon");
        assert_eq!(decrypted, plain);
        assert_eq!(sniff_ext(&decrypted), "gif");
    }

    #[test]
    fn match_file_disambiguates_same_name_across_months_and_flags_conflicts() {
        let base =
            std::env::temp_dir().join(format!("mosu_media_match_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dir_jan = base.join("msg").join("file").join("2026-01");
        let dir_feb = base.join("msg").join("file").join("2026-02");
        fs::create_dir_all(&dir_jan).unwrap();
        fs::create_dir_all(&dir_feb).unwrap();

        let p_jan = dir_jan.join("slides.pdf");
        let p_feb = dir_feb.join("slides.pdf");
        fs::write(&p_jan, b"january-version-content").unwrap();
        fs::write(&p_feb, b"february-longer-version-content!").unwrap();

        let store = MediaStore::scan(&base);
        assert_eq!(store.get_file_candidates("slides.pdf").len(), 2);

        // Size disambiguates cleanly.
        assert_eq!(
            store.match_file("slides.pdf", Some(23), None, None),
            FileMatchResult::Verified(p_jan.clone())
        );

        // MD5 disambiguates cleanly even when size omitted.
        let feb_md5 = file_md5_hex(&p_feb).unwrap();
        assert_eq!(
            store.match_file("slides.pdf", None, Some(&feb_md5), None),
            FileMatchResult::Verified(p_feb.clone())
        );

        // Wrong MD5 must not silently select either file.
        assert!(matches!(
            store.match_file(
                "slides.pdf",
                None,
                Some("00000000000000000000000000000000"),
                None
            ),
            FileMatchResult::Ambiguous(_)
        ));

        // Same-sized files in different months disambiguated by message month, or Ambiguous if no timestamp.
        let p_jan_eq = dir_jan.join("report.pdf");
        let p_feb_eq = dir_feb.join("report.pdf");
        fs::write(&p_jan_eq, b"AAAA1111").unwrap();
        fs::write(&p_feb_eq, b"BBBB2222").unwrap();
        let store = MediaStore::scan(&base);
        assert!(matches!(
            store.match_file("report.pdf", Some(8), None, None),
            FileMatchResult::Ambiguous(_)
        ));
        // 2026-02-15 12:00:00 UTC -> 1771156800000 ms
        assert_eq!(
            store.match_file("report.pdf", Some(8), None, Some(1_771_156_800_000)),
            FileMatchResult::Verified(p_feb_eq)
        );
        assert_eq!(
            store.match_file("missing.pdf", None, None, None),
            FileMatchResult::Missing
        );

        let _ = fs::remove_dir_all(&base);
    }
}

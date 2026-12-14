//! Parameterized SQLCipher 4 verification and decryption engine.
//!
//! Aligned with `core/sqlcipher/engine.py`.

use std::fmt;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use aes::Aes256;
use cbc::Decryptor;
use cipher::block_padding::NoPadding;
use cipher::{BlockDecryptMut, KeyIvInit};
use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use rayon::prelude::*;
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use subtle::ConstantTimeEq;

use crate::error::CryptoError;
use crate::spec::{CipherSpec, HashAlg};

/// Standard 16-byte SQLite 3 database header magic.
pub const MAGIC: &[u8; 16] = b"SQLite format 3\x00";

/// Number of pages processed per parallel batch during [`decrypt_file`].
const STREAM_BATCH_PAGES: usize = 1024;

/// Key material used for SQLCipher key derivation and verification.
///
/// - `raw = false`: passphrase bytes passed through PBKDF2 according to `CipherSpec`.
/// - `raw = true`: 32-byte raw `enc_key` skipping passphrase PBKDF2.
///
/// `Debug` intentionally redacts the key bytes to avoid leaking secrets in logs.
#[derive(Clone, PartialEq, Eq)]
pub struct Key {
    material: Vec<u8>,
    raw: bool,
}

impl Key {
    /// Create a [`Key`] with explicit `material` and `raw` flag.
    pub fn new(material: impl Into<Vec<u8>>, raw: bool) -> Self {
        Self {
            material: material.into(),
            raw,
        }
    }

    /// Create a raw 32-byte key (`raw = true`).
    pub fn raw(material: impl Into<Vec<u8>>) -> Self {
        Self::new(material, true)
    }

    /// Create a passphrase key (`raw = false`).
    pub fn passphrase(pass: impl AsRef<[u8]>) -> Self {
        Self::new(pass.as_ref().to_vec(), false)
    }

    /// Borrow the underlying key bytes.
    pub fn material(&self) -> &[u8] {
        &self.material
    }

    /// Whether this key holds an already-derived raw encryption key.
    pub fn is_raw(&self) -> bool {
        self.raw
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        self.material.fill(0);
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Key(<{} bytes{}>)",
            self.material.len(),
            if self.raw { " raw" } else { "" }
        )
    }
}

/// Parse a CLI or config key string into a [`Key`].
///
/// Supported formats (matching `core/sqlcipher/engine.py`):
/// - `x'<64hex>...'` or `X'<64hex>...'` -> first 32 bytes decoded, `raw = true`
/// - 64-char hex string -> 32 bytes decoded, `raw = true`
/// - Any other non-empty text -> UTF-8 passphrase bytes, `raw = false`
pub fn parse_key(text: &str) -> Result<Key, CryptoError> {
    let s = text.trim();
    if s.is_empty() {
        return Err(CryptoError::EmptyKey);
    }

    if s.len() >= 4
        && (s.starts_with("x'") || s.starts_with("X'"))
        && s.ends_with('\'')
    {
        let inner = &s[2..s.len() - 1];
        if inner.len() < 64 || !inner.is_char_boundary(64) {
            return Err(CryptoError::InvalidKey(
                "x'...' format requires at least 64 hex characters".to_owned(),
            ));
        }
        let bytes = hex::decode(&inner[..64])?;
        return Ok(Key::new(bytes, true));
    }

    if s.len() == 64
        && let Ok(bytes) = hex::decode(s)
    {
        return Ok(Key::new(bytes, true));
    }

    Ok(Key::new(s.as_bytes().to_vec(), false))
}

fn pbkdf2_hash(alg: HashAlg, password: &[u8], salt: &[u8], iterations: u32, out: &mut [u8]) {
    match alg {
        HashAlg::Sha1 => pbkdf2_hmac::<Sha1>(password, salt, iterations, out),
        HashAlg::Sha256 => pbkdf2_hmac::<Sha256>(password, salt, iterations, out),
        HashAlg::Sha512 => pbkdf2_hmac::<Sha512>(password, salt, iterations, out),
    }
}

/// Derive `(enc_key, mac_key)` from a [`Key`], 16-byte `salt`, and [`CipherSpec`].
///
/// - If `key.is_raw()`, `enc_key` equals `key.material()` (must be 32 bytes);
///   otherwise `enc_key` is derived via PBKDF2(`spec.kdf_hash()`, `spec.kdf_iter()`).
/// - `mac_key` is derived via PBKDF2(`spec.kdf_hash()`, `enc_key`, `salt ^ 0x3A`, 2).
pub fn derive_keys(
    key: &Key,
    salt: &[u8; 16],
    spec: &CipherSpec,
) -> Result<([u8; 32], Vec<u8>), CryptoError> {
    let mut enc_key = [0u8; 32];
    if key.is_raw() {
        if key.material().len() != 32 {
            return Err(CryptoError::InvalidRawKeyLength {
                expected: 32,
                actual: key.material().len(),
            });
        }
        enc_key.copy_from_slice(key.material());
    } else {
        pbkdf2_hash(
            spec.kdf_hash(),
            key.material(),
            salt,
            spec.kdf_iter(),
            &mut enc_key,
        );
    }

    let mut mac_salt = [0u8; 16];
    for (dst, &src) in mac_salt.iter_mut().zip(salt.iter()) {
        *dst = src ^ 0x3A;
    }

    let mut mac_key = vec![0u8; spec.mac_key_len()];
    pbkdf2_hash(spec.kdf_hash(), &enc_key, &mac_salt, 2, &mut mac_key);
    Ok((enc_key, mac_key))
}

/// Compute SQLCipher 4 page HMAC over `ct || iv || pgno_le_u32`.
pub fn page_mac(
    mac_key: &[u8],
    ct: &[u8],
    iv: &[u8],
    pgno: u32,
    spec: &CipherSpec,
) -> Vec<u8> {
    fn compute<M: Mac + hmac::digest::KeyInit>(
        key: &[u8],
        ct: &[u8],
        iv: &[u8],
        pg_le: &[u8; 4],
    ) -> Vec<u8> {
        let mut mac = <M as hmac::digest::KeyInit>::new_from_slice(key)
            .expect("HMAC accepts any key length");
        mac.update(ct);
        mac.update(iv);
        mac.update(pg_le);
        mac.finalize().into_bytes().to_vec()
    }

    let pg_le = pgno.to_le_bytes();
    match spec.mac_hash() {
        HashAlg::Sha1 => compute::<Hmac<Sha1>>(mac_key, ct, iv, &pg_le),
        HashAlg::Sha256 => compute::<Hmac<Sha256>>(mac_key, ct, iv, &pg_le),
        HashAlg::Sha512 => compute::<Hmac<Sha512>>(mac_key, ct, iv, &pg_le),
    }
}

struct PageParts<'a> {
    ct: &'a [u8],
    iv: &'a [u8],
    stored: &'a [u8],
}

fn split_page<'a>(
    page: &'a [u8],
    pgno: u32,
    spec: &CipherSpec,
) -> Result<PageParts<'a>, CryptoError> {
    if pgno == 0 {
        return Err(CryptoError::InvalidPageNumber(0));
    }
    if page.len() < spec.page_size() {
        return Err(CryptoError::PageTooSmall {
            expected: spec.page_size(),
            actual: page.len(),
        });
    }
    let iv = &page[spec.iv_off()..spec.mac_off()];
    let ct = if pgno == 1 {
        &page[16..spec.iv_off()]
    } else {
        &page[0..spec.iv_off()]
    };
    let stored = &page[spec.mac_off()..spec.mac_off() + spec.mac_len()];
    Ok(PageParts { ct, iv, stored })
}

fn verify_page_with_mac_key(
    page: &[u8],
    mac_key: &[u8],
    pgno: u32,
    spec: &CipherSpec,
) -> Result<bool, CryptoError> {
    let parts = split_page(page, pgno, spec)?;
    let actual = page_mac(mac_key, parts.ct, parts.iv, pgno, spec);
    Ok(bool::from(actual.as_slice().ct_eq(parts.stored)))
}

/// Verify a single encrypted page's HMAC using `key` and `salt`.
pub fn verify_page(
    page: &[u8],
    key: &Key,
    salt: &[u8; 16],
    pgno: u32,
    spec: &CipherSpec,
) -> Result<bool, CryptoError> {
    if pgno == 0 || page.len() < spec.page_size() {
        return Ok(false);
    }
    let (_, mac_key) = derive_keys(key, salt, spec)?;
    verify_page_with_mac_key(page, &mac_key, pgno, spec)
}

/// Decrypt a single page with AES-256-CBC (no padding) into a `page_size`-byte buffer.
///
/// For `pgno == 1`, prepends `SQLite format 3\0` before the decrypted bytes;
/// trailing reserve bytes are zero-padded up to `spec.page_size()`.
pub fn decrypt_page(
    page: &[u8],
    enc_key: &[u8],
    pgno: u32,
    spec: &CipherSpec,
) -> Result<Vec<u8>, CryptoError> {
    if enc_key.len() != 32 {
        return Err(CryptoError::InvalidRawKeyLength {
            expected: 32,
            actual: enc_key.len(),
        });
    }
    let parts = split_page(page, pgno, spec)?;

    let mut out = vec![0u8; spec.page_size()];
    let dst = if pgno == 1 {
        out[..16].copy_from_slice(MAGIC);
        &mut out[16..spec.iv_off()]
    } else {
        &mut out[..spec.iv_off()]
    };

    let decryptor = Decryptor::<Aes256>::new_from_slices(enc_key, parts.iv)
        .map_err(|e| CryptoError::Cipher(e.to_string()))?;
    decryptor
        .decrypt_padded_b2b_mut::<NoPadding>(parts.ct, dst)
        .map_err(|e| CryptoError::Cipher(e.to_string()))?;

    Ok(out)
}

/// SQLite WAL header length in bytes.
pub const WAL_HEADER_SIZE: usize = 32;
/// SQLite WAL frame header length in bytes.
pub const WAL_FRAME_HEADER_SIZE: usize = 24;

fn wal_checksum(
    seed: [u32; 2],
    first: &[u8],
    second: &[u8],
    little_endian: bool,
) -> [u32; 2] {
    let word = |bytes: &[u8]| -> u32 {
        let arr: [u8; 4] = bytes
            .try_into()
            .expect("SQLite WAL checksum chunks are 8-byte aligned");
        if little_endian {
            u32::from_le_bytes(arr)
        } else {
            u32::from_be_bytes(arr)
        }
    };
    let mut state = seed;
    for src in [first, second] {
        let (pairs, _) = src.as_chunks::<8>();
        for pair in pairs {
            let w0 = word(&pair[..4]);
            let w1 = word(&pair[4..]);
            state[0] = state[0].wrapping_add(w0).wrapping_add(state[1]);
            state[1] = state[1].wrapping_add(w1).wrapping_add(state[0]);
        }
    }
    state
}

fn be_u32(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

/// Decrypt the encrypted pages of a SQLite WAL belonging to a QQ NT database.
///
/// The WAL header and frame headers stay plaintext; each frame carries one
/// SQLCipher page. SQLite computes frame checksums over the stored ciphertext,
/// so after decrypting pages this function rebuilds the rolling checksum chain
/// over the plaintext pages. Only the intact prefix is returned; a frame with a
/// bad ciphertext checksum, salt, SQLCipher page MAC, or page number stops the
/// chain, which mirrors SQLite recovery from a live/torn WAL.
///
/// `page1` is the first encrypted database page read at `spec.salt_off()`.
pub fn decrypt_wal(
    wal: &[u8],
    page1: &[u8],
    key: &Key,
    spec: &CipherSpec,
) -> Result<Option<Vec<u8>>, CryptoError> {
    if page1.len() < spec.page_size() || wal.len() < WAL_HEADER_SIZE {
        return Ok(None);
    }

    let mut salt = [0u8; 16];
    salt.copy_from_slice(&page1[..16]);
    let (enc_key, mac_key) = derive_keys(key, &salt, spec)?;
    if !verify_page_with_mac_key(page1, &mac_key, 1, spec)? {
        return Err(CryptoError::HmacMismatch {
            pgno: 1,
            mismatched: 1,
            allow_mismatch: 0,
        });
    }

    let magic = be_u32(&wal[..4]).unwrap_or_default();
    let little_endian = match magic {
        0x377f_0682 => true,
        0x377f_0683 => false,
        _ => return Ok(None),
    };
    if be_u32(&wal[8..12]) != Some(spec.page_size() as u32) {
        return Ok(None);
    }

    let header = &wal[..WAL_HEADER_SIZE];
    let header_seed = wal_checksum([0, 0], &header[..24], &[], little_endian);
    if header_seed
        != [
            be_u32(&header[24..28]).unwrap_or_default(),
            be_u32(&header[28..32]).unwrap_or_default(),
        ]
    {
        return Ok(None);
    }

    let frame_size = WAL_FRAME_HEADER_SIZE + spec.page_size();
    let frames = (wal.len() - WAL_HEADER_SIZE) / frame_size;
    let mut running = header_seed;
    let mut intact = 0usize;
    for idx in 0..frames {
        let offset = WAL_HEADER_SIZE + idx * frame_size;
        let frame_header = &wal[offset..offset + WAL_FRAME_HEADER_SIZE];
        let page = &wal[offset + WAL_FRAME_HEADER_SIZE..offset + frame_size];
        if frame_header[8..16] != header[16..24] {
            break;
        }
        running = wal_checksum(running, &frame_header[..8], page, little_endian);
        let stored = [
            be_u32(&frame_header[16..20]).unwrap_or_default(),
            be_u32(&frame_header[20..24]).unwrap_or_default(),
        ];
        if running != stored {
            break;
        }
        intact += 1;
    }
    if intact == 0 {
        return Ok(None);
    }

    let mut out = Vec::with_capacity(WAL_HEADER_SIZE + intact * frame_size);
    out.extend_from_slice(header);
    let mut running = header_seed;
    for idx in 0..intact {
        let offset = WAL_HEADER_SIZE + idx * frame_size;
        let frame_header = &wal[offset..offset + WAL_FRAME_HEADER_SIZE];
        let page = &wal[offset + WAL_FRAME_HEADER_SIZE..offset + frame_size];
        let pgno = be_u32(&frame_header[..4]).unwrap_or(0);
        if pgno == 0 || !verify_page_with_mac_key(page, &mac_key, pgno, spec)? {
            break;
        }
        let plain = decrypt_page(page, &enc_key, pgno, spec)?;
        let mut new_header = [0u8; WAL_FRAME_HEADER_SIZE];
        new_header.copy_from_slice(frame_header);
        running = wal_checksum(running, &new_header[..8], &plain, little_endian);
        new_header[16..20].copy_from_slice(&running[0].to_be_bytes());
        new_header[20..24].copy_from_slice(&running[1].to_be_bytes());
        out.extend_from_slice(&new_header);
        out.extend_from_slice(&plain);
    }

    if out.len() == WAL_HEADER_SIZE {
        Ok(None)
    } else {
        Ok(Some(out))
    }
}

/// Read the 16-byte salt from `db_path` at `spec.salt_off()`.
pub fn read_salt(db_path: impl AsRef<Path>, spec: &CipherSpec) -> Result<[u8; 16], CryptoError> {
    let mut f = File::open(db_path)?;
    f.seek(SeekFrom::Start(spec.salt_off() as u64))?;
    let mut salt = [0u8; 16];
    f.read_exact(&mut salt)?;
    Ok(salt)
}

/// Read the first encrypted page (starting after `spec.header_len()`) from `db_path`.
///
/// Returns fewer than `spec.page_size()` bytes if the file reaches EOF early.
pub fn first_page(db_path: impl AsRef<Path>, spec: &CipherSpec) -> Result<Vec<u8>, CryptoError> {
    let mut f = File::open(db_path)?;
    f.seek(SeekFrom::Start(spec.header_len() as u64))?;
    let mut buf = vec![0u8; spec.page_size()];
    let mut read_total = 0usize;
    while read_total < buf.len() {
        let n = f.read(&mut buf[read_total..])?;
        if n == 0 {
            break;
        }
        read_total += n;
    }
    buf.truncate(read_total);
    Ok(buf)
}

/// Detailed verification report returned by [`verify_key`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub valid: bool,
    pub spec: &'static str,
    pub salt: [u8; 16],
    pub mac_ok: bool,
    pub header_ok: bool,
    pub expect: Vec<u8>,
    pub actual: Vec<u8>,
    pub error: Option<String>,
}

/// Verify a key against page 1 of `db_path` (checks both page 1 HMAC and SQLite page-size header).
pub fn verify_key(
    db_path: impl AsRef<Path>,
    key: &Key,
    spec: &CipherSpec,
) -> Result<VerifyReport, CryptoError> {
    verify_key_with_options(db_path, key, spec, true)
}

/// Verify a key against page 1 of `db_path`, optionally checking the decrypted SQLite page-size field.
pub fn verify_key_with_options(
    db_path: impl AsRef<Path>,
    key: &Key,
    spec: &CipherSpec,
    check_header: bool,
) -> Result<VerifyReport, CryptoError> {
    let page1 = first_page(db_path, spec)?;
    if page1.len() < spec.page_size() {
        return Ok(VerifyReport {
            valid: false,
            spec: spec.name(),
            salt: [0u8; 16],
            mac_ok: false,
            header_ok: false,
            expect: Vec::new(),
            actual: Vec::new(),
            error: Some("file has fewer bytes than one page".to_owned()),
        });
    }

    let mut salt = [0u8; 16];
    salt.copy_from_slice(&page1[..16]);
    let (enc_key, mac_key) = derive_keys(key, &salt, spec)?;
    let parts = split_page(&page1, 1, spec)?;
    let actual = page_mac(&mac_key, parts.ct, parts.iv, 1, spec);
    let mac_ok = bool::from(actual.as_slice().ct_eq(parts.stored));

    let mut header_ok = true;
    if mac_ok && check_header {
        let plain = decrypt_page(&page1, &enc_key, 1, spec)?;
        let size_field = u16::from_be_bytes([plain[16], plain[17]]) as usize;
        header_ok = size_field == spec.page_size() || size_field == 1;
    }

    Ok(VerifyReport {
        valid: mac_ok && header_ok,
        spec: spec.name(),
        salt,
        mac_ok,
        header_ok,
        expect: parts.stored.to_vec(),
        actual,
        error: None,
    })
}

/// Summary statistics returned by [`decrypt_file`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecryptStats {
    pub pages: usize,
    pub mismatched: usize,
    pub bytes: u64,
    pub spec: &'static str,
}

fn part_path_for(dst: &Path) -> PathBuf {
    let mut os = dst.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

/// Removes the temporary `.part` file on drop unless explicitly disarmed after atomic rename.
struct PartFileGuard {
    path: PathBuf,
    armed: bool,
}

impl PartFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PartFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Verify and decrypt every page of `src` in parallel using `rayon`, writing atomically via `<dst>.part`.
///
/// If key verification fails (or HMAC mismatches exceed `allow_mismatch`), the `.part` file is removed
/// and `dst` is never created or overwritten.
pub fn decrypt_file(
    src: impl AsRef<Path>,
    dst: impl AsRef<Path>,
    key: &Key,
    spec: &CipherSpec,
    allow_mismatch: usize,
) -> Result<DecryptStats, CryptoError> {
    let src = src.as_ref();
    let dst = dst.as_ref();

    let mut fin_raw = File::open(src)?;
    let file_len = fin_raw.metadata()?.len() as usize;
    let page_size = spec.page_size();
    let total_pages = file_len.saturating_sub(spec.header_len()) / page_size;
    if total_pages == 0 {
        return Err(CryptoError::EmptyOrTruncated);
    }

    fin_raw.seek(SeekFrom::Start(spec.header_len() as u64))?;
    let mut salt = [0u8; 16];
    fin_raw.read_exact(&mut salt)?;
    let (enc_key, mac_key) = derive_keys(key, &salt, spec)?;

    fin_raw.seek(SeekFrom::Start(spec.header_len() as u64))?;
    let mut reader = BufReader::new(fin_raw);

    let part_path = part_path_for(dst);
    let part_file = File::create(&part_path)?;
    let mut guard = PartFileGuard::new(part_path.clone());
    let mut writer = BufWriter::new(part_file);

    let mut processed_pages = 0usize;
    let mut mismatched = 0usize;
    let mut batch_buf = Vec::new();
    let mut first_page_magic_ok = false;

    while processed_pages < total_pages {
        let batch_pages = (total_pages - processed_pages).min(STREAM_BATCH_PAGES);
        batch_buf.resize(batch_pages * page_size, 0);
        reader.read_exact(&mut batch_buf)?;

        let start_pgno = processed_pages + 1;
        let results: Vec<Result<(bool, Vec<u8>), CryptoError>> = batch_buf
            .par_chunks_exact(page_size)
            .enumerate()
            .map(|(idx, page)| {
                let pgno = u32::try_from(start_pgno + idx)
                    .map_err(|_| CryptoError::InvalidPageNumber(u32::MAX))?;
                let mac_ok = verify_page_with_mac_key(page, &mac_key, pgno, spec)?;
                let plain = decrypt_page(page, &enc_key, pgno, spec)?;
                Ok((mac_ok, plain))
            })
            .collect();

        for (idx, item) in results.into_iter().enumerate() {
            let (mac_ok, plain) = item?;
            let pgno = (start_pgno + idx) as u32;
            if !mac_ok {
                mismatched += 1;
                if mismatched > allow_mismatch {
                    drop(writer);
                    return Err(CryptoError::HmacMismatch {
                        pgno,
                        mismatched,
                        allow_mismatch,
                    });
                }
            }
            if pgno == 1 {
                first_page_magic_ok = plain.get(..16) == Some(MAGIC.as_slice());
            }
            writer.write_all(&plain)?;
        }

        processed_pages += batch_pages;
    }

    if !first_page_magic_ok {
        drop(writer);
        return Err(CryptoError::InvalidSqliteHeader);
    }

    writer.flush()?;
    drop(writer);
    fs::rename(&part_path, dst)?;
    guard.disarm();

    Ok(DecryptStats {
        pages: processed_pages,
        mismatched,
        bytes: (processed_pages * page_size) as u64,
        spec: spec.name(),
    })
}

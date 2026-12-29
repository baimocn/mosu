//! SQLCipher 4 parameter specifications aligned with `core/sqlcipher/spec.py`.

use crate::error::CryptoError;

/// Hash algorithm used for PBKDF2 key derivation and page HMAC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HashAlg {
    Sha1,
    Sha256,
    Sha512,
}

impl HashAlg {
    /// Digest output length in bytes (`sha1`=20, `sha256`=32, `sha512`=64).
    pub const fn digest_size(self) -> usize {
        match self {
            Self::Sha1 => 20,
            Self::Sha256 => 32,
            Self::Sha512 => 64,
        }
    }

    /// Canonical algorithm name matching Python `spec.py`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sha1 => "sha1",
            Self::Sha256 => "sha256",
            Self::Sha512 => "sha512",
        }
    }
}

/// Immutable SQLCipher parameter set (`Send + Sync + Copy`).
///
/// Page layout (`iv_off = page_size - reserve`):
/// - Page 1: `[0..16] salt | [16..iv_off] ciphertext | [iv_off..mac_off] IV | [mac_off..mac_off+mac_len] MAC | padding`
/// - Page N: `[0..iv_off] ciphertext | [iv_off..mac_off] IV | [mac_off..mac_off+mac_len] MAC | padding`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CipherSpec {
    name: &'static str,
    page_size: usize,
    reserve: usize,
    kdf_iter: u32,
    kdf_hash: HashAlg,
    mac_hash: HashAlg,
    header_len: usize,
    mac_key_len: usize,
}

impl CipherSpec {
    /// Construct a validated, immutable `CipherSpec`.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        name: &'static str,
        page_size: usize,
        reserve: usize,
        kdf_iter: u32,
        kdf_hash: HashAlg,
        mac_hash: HashAlg,
        header_len: usize,
        mac_key_len: usize,
    ) -> Self {
        assert!(page_size > 16, "page_size must exceed 16 bytes");
        assert!(reserve >= 16, "reserve must hold at least 16-byte IV");
        assert!(
            page_size > reserve,
            "page_size must be greater than reserve"
        );
        assert!(
            (page_size - reserve).is_multiple_of(16),
            "ciphertext region must align to 16-byte AES block size"
        );
        assert!(
            reserve >= 16 + mac_hash.digest_size(),
            "reserve must fit IV (16B) + MAC"
        );
        assert!(kdf_iter > 0, "kdf_iter must be positive");
        assert!(mac_key_len > 0, "mac_key_len must be positive");

        Self {
            name,
            page_size,
            reserve,
            kdf_iter,
            kdf_hash,
            mac_hash,
            header_len,
            mac_key_len,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn page_size(&self) -> usize {
        self.page_size
    }

    pub const fn reserve(&self) -> usize {
        self.reserve
    }

    pub const fn kdf_iter(&self) -> u32 {
        self.kdf_iter
    }

    pub const fn kdf_hash(&self) -> HashAlg {
        self.kdf_hash
    }

    pub const fn mac_hash(&self) -> HashAlg {
        self.mac_hash
    }

    pub const fn header_len(&self) -> usize {
        self.header_len
    }

    pub const fn mac_key_len(&self) -> usize {
        self.mac_key_len
    }

    /// Start offset of the 16-byte IV within each page (`page_size - reserve`).
    pub const fn iv_off(&self) -> usize {
        self.page_size - self.reserve
    }

    /// Start offset of the page MAC within each page (`iv_off + 16`).
    pub const fn mac_off(&self) -> usize {
        self.iv_off() + 16
    }

    /// Byte length of the page MAC (`mac_hash.digest_size()`).
    pub const fn mac_len(&self) -> usize {
        self.mac_hash.digest_size()
    }

    /// End offset of the ciphertext region (`== iv_off`).
    pub const fn data_end(&self) -> usize {
        self.iv_off()
    }

    /// File offset where the 16-byte database salt begins (`== header_len`).
    pub const fn salt_off(&self) -> usize {
        self.header_len
    }
}

/// WeChat PC 4.x preset (`page=4096, reserve=80, kdf_iter=256000, kdf=Sha512, mac=Sha512, header_len=0, mac_key_len=32`).
pub const WECHAT_PC: CipherSpec = CipherSpec::new(
    "wechat-pc-4.x",
    4096,
    80,
    256_000,
    HashAlg::Sha512,
    HashAlg::Sha512,
    0,
    32,
);

/// QQ NT preset (`page=4096, reserve=48, kdf_iter=4000, kdf=Sha512, mac=Sha1, header_len=1024, mac_key_len=32`).
pub const QQ_NT: CipherSpec = CipherSpec::new(
    "qqnt",
    4096,
    48,
    4_000,
    HashAlg::Sha512,
    HashAlg::Sha1,
    1024,
    32,
);

/// All built-in cipher presets.
pub const PRESETS: &[CipherSpec] = &[WECHAT_PC, QQ_NT];

/// Look up a built-in [`CipherSpec`] by name (`"wechat-pc-4.x"` or `"qqnt"`).
pub fn spec_by_name(name: &str) -> Result<CipherSpec, CryptoError> {
    PRESETS
        .iter()
        .copied()
        .find(|spec| spec.name == name)
        .ok_or_else(|| CryptoError::UnknownSpec(name.to_owned()))
}

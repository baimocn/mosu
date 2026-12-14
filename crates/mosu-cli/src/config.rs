//! Persistent CLI configuration (`~/.mosu/config.json`) with `MOSU_HOME` override
//! and backward-compatible legacy WeChat fields.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use mosu_model::{MosuError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Environment variable overriding the default `~/.mosu` home directory.
pub const MOSU_HOME_ENV: &str = "MOSU_HOME";

/// Default configuration file name inside `MOSU_HOME`.
pub const CONFIG_FILE_NAME: &str = "config.json";

/// Default unified SQLite FTS5 index file name inside `MOSU_HOME`.
pub const DEFAULT_INDEX_FILE_NAME: &str = "index.db";

/// Default OpenAI-compatible LLM base URL.
pub const DEFAULT_LLM_BASE_URL: &str = "https://api.openai.com/v1";

/// Default LLM model identifier when unspecified.
pub const DEFAULT_LLM_MODEL: &str = "gpt-4o-mini";

/// LLM endpoint configuration stored under `"llm"` in `config.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_model: Option<String>,
}

/// Top-level `~/.mosu/config.json` schema.
///
/// Preserves legacy WeChat keys (`db_path`, `key_hex`, `passphrase`, `img_key_hex`)
/// alongside cross-platform fields (`qqnt_db_path`, `qqnt_key`, `index_path`, `llm`,
/// `dispatch_token`) and forwards any unrecognized keys via `extra`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MosuConfig {
    /// Legacy WeChat data directory or database path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub db_path: Option<String>,
    /// Legacy WeChat SQLCipher raw 64-char hex key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_hex: Option<String>,
    /// Legacy WeChat SQLCipher passphrase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
    /// Legacy WeChat V2 image AES-128 hex key (32 hex chars).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub img_key_hex: Option<String>,

    /// QQ NT `nt_msg.db` path (encrypted or plaintext).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qqnt_db_path: Option<String>,
    /// QQ NT SQLCipher key or passphrase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qqnt_key: Option<String>,
    /// Unified FTS5 SQLite index path (defaults to `<MOSU_HOME>/index.db`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index_path: Option<String>,
    /// OpenAI-compatible LLM configuration for `agent` and `bot` commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llm: Option<LlmConfig>,
    /// Local `127.0.0.1` dispatch HTTP server bearer token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_token: Option<String>,

    /// Forward-compatible bucket preserving unknown legacy keys on round-trip.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Resolves the active `MOSU_HOME` directory:
/// 1. `MOSU_HOME` environment variable if set and non-empty.
/// 2. `$HOME/.mosu` (Unix) or `%USERPROFILE%\.mosu` (Windows).
/// 3. Fallback `./.mosu`.
#[must_use]
pub fn mosu_home() -> PathBuf {
    let env_override = std::env::var(MOSU_HOME_ENV).ok();
    let home = std::env::var("HOME")
        .ok()
        .or_else(|| std::env::var("USERPROFILE").ok());
    mosu_home_from(env_override.as_deref(), home.as_deref())
}

/// Pure helper computing `MOSU_HOME` from explicit environment values.
#[must_use]
pub fn mosu_home_from(mosu_home_env: Option<&str>, user_home: Option<&str>) -> PathBuf {
    if let Some(custom) = mosu_home_env.map(str::trim).filter(|s| !s.is_empty()) {
        return PathBuf::from(custom);
    }
    if let Some(home) = user_home.map(str::trim).filter(|s| !s.is_empty()) {
        return PathBuf::from(home).join(".mosu");
    }
    PathBuf::from(".mosu")
}

/// Returns the default `config.json` path inside [`mosu_home`].
#[must_use]
pub fn default_config_path() -> PathBuf {
    mosu_home().join(CONFIG_FILE_NAME)
}

/// Returns the default runs directory inside [`mosu_home`].
#[must_use]
pub fn default_runs_dir() -> PathBuf {
    mosu_home().join("runs")
}

/// Returns the default WeChat iLink bot state directory inside [`mosu_home`].
#[must_use]
pub fn default_wechat_bot_dir() -> PathBuf {
    mosu_home().join("wechat_bot")
}

impl MosuConfig {
    /// Loads configuration from `path`, returning [`MosuConfig::default`] if the file does not exist.
    pub fn load_from(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        if raw.trim().is_empty() {
            return Ok(Self::default());
        }
        let root: Value = serde_json::from_str(&raw)?;
        let mut cfg: Self = serde_json::from_value(root.clone())?;
        cfg.hydrate_legacy_v1_fields(&root);
        Ok(cfg)
    }

    /// Hydrates snake_case fields from the legacy Python config layout:
    /// `accounts[current].{dbPath,keyHex,imgKeyHex}` and `llm.{baseUrl,apiKey}`.
    fn hydrate_legacy_v1_fields(&mut self, root: &Value) {
        if let Some(current) = root.get("current").and_then(Value::as_str)
            && let Some(account) = root
                .get("accounts")
                .and_then(|accounts| accounts.get(current))
        {
            if self.db_path.is_none()
                && let Some(path) = account.get("dbPath").and_then(Value::as_str)
            {
                self.db_path = Some(path.to_string());
            }
            if self.key_hex.is_none()
                && let Some(key) = account.get("keyHex").and_then(Value::as_str)
            {
                self.key_hex = Some(key.to_string());
            }
            if self.img_key_hex.is_none()
                && let Some(key) = account.get("imgKeyHex").and_then(Value::as_str)
            {
                self.img_key_hex = Some(key.to_string());
            }
        }
        if let Some(llm_obj) = root.get("llm") {
            let llm = self.llm.get_or_insert_with(LlmConfig::default);
            if llm.base_url.is_none()
                && let Some(value) = llm_obj.get("baseUrl").and_then(Value::as_str)
            {
                llm.base_url = Some(value.to_string());
            }
            if llm.api_key.is_none()
                && let Some(value) = llm_obj.get("apiKey").and_then(Value::as_str)
            {
                llm.api_key = Some(value.to_string());
            }
            if llm.model.is_none()
                && let Some(value) = llm_obj.get("model").and_then(Value::as_str)
            {
                llm.model = Some(value.to_string());
            }
        }
    }

    /// Loads configuration from the active [`default_config_path`].
    #[allow(dead_code)]
    pub fn load() -> Result<Self> {
        Self::load_from(default_config_path())
    }

    /// Atomically writes configuration as pretty JSON to `path`, creating parent directories.
    pub fn save_to(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, format!("{body}\n"))?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Saves configuration to the active [`default_config_path`].
    #[allow(dead_code)]
    pub fn save(&self) -> Result<()> {
        self.save_to(default_config_path())
    }

    /// Resolves the unified index SQLite path (explicit CLI override -> config -> `<MOSU_HOME>/index.db`).
    #[must_use]
    pub fn effective_index_path(&self, cli_override: Option<&Path>) -> PathBuf {
        if let Some(p) = cli_override {
            return p.to_path_buf();
        }
        if let Some(p) = self
            .index_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return PathBuf::from(p);
        }
        mosu_home().join(DEFAULT_INDEX_FILE_NAME)
    }

    /// Returns the preferred WeChat SQLCipher key (`key_hex` takes precedence over `passphrase`).
    #[must_use]
    pub fn effective_wechat_key(&self) -> Option<&str> {
        self.key_hex
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.passphrase
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
    }

    /// Resolves the LLM `(base_url, api_key, model)` tuple from CLI flags, env vars, and config.
    pub fn resolve_llm(
        &self,
        cli_base_url: Option<&str>,
        cli_api_key: Option<&str>,
        cli_model: Option<&str>,
    ) -> Result<(String, String, String)> {
        let llm = self.llm.as_ref();
        let base_url = cli_base_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| {
                std::env::var("MOSU_LLM_BASE_URL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                std::env::var("OPENAI_BASE_URL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                llm.and_then(|c| c.base_url.clone())
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| DEFAULT_LLM_BASE_URL.to_string());

        let api_key = cli_api_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| std::env::var("MOSU_LLM_API_KEY").ok().filter(|s| !s.trim().is_empty()))
            .or_else(|| std::env::var("OPENAI_API_KEY").ok().filter(|s| !s.trim().is_empty()))
            .or_else(|| llm.and_then(|c| c.api_key.clone()).filter(|s| !s.trim().is_empty()))
            .ok_or_else(|| {
                MosuError::InvalidArgument(
                    "LLM API key not configured; pass --api-key, set OPENAI_API_KEY / MOSU_LLM_API_KEY, or run `mosu init --llm-api-key ...`"
                        .to_string(),
                )
            })?;

        let model = cli_model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| {
                std::env::var("MOSU_LLM_MODEL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                llm.and_then(|c| c.model.clone())
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| DEFAULT_LLM_MODEL.to_string());

        Ok((base_url, api_key, model))
    }

    /// Resolves the dispatch bearer token from CLI flag, `MOSU_DISPATCH_TOKEN` env, or config.
    pub fn resolve_dispatch_token(&self, cli_token: Option<&str>) -> Result<String> {
        cli_token
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| {
                std::env::var("MOSU_DISPATCH_TOKEN")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                self.dispatch_token
                    .clone()
                    .filter(|s| !s.trim().is_empty())
            })
            .ok_or_else(|| {
                MosuError::InvalidArgument(
                    "dispatch token not configured; pass --token, set MOSU_DISPATCH_TOKEN, or run `mosu init --dispatch-token ...`"
                        .to_string(),
                )
            })
    }

    /// Returns a redacted JSON summary safe to display in terminal output.
    #[must_use]
    pub fn redacted_summary(&self, config_path: &Path) -> Value {
        serde_json::json!({
            "config_path": config_path.display().to_string(),
            "db_path": self.db_path,
            "has_key_hex": self.key_hex.as_deref().is_some_and(|s| !s.is_empty()),
            "has_passphrase": self.passphrase.as_deref().is_some_and(|s| !s.is_empty()),
            "has_img_key_hex": self.img_key_hex.as_deref().is_some_and(|s| !s.is_empty()),
            "qqnt_db_path": self.qqnt_db_path,
            "has_qqnt_key": self.qqnt_key.as_deref().is_some_and(|s| !s.is_empty()),
            "index_path": self.effective_index_path(None).display().to_string(),
            "llm_base_url": self.llm.as_ref().and_then(|l| l.base_url.clone()),
            "llm_model": self.llm.as_ref().and_then(|l| l.model.clone()),
            "has_llm_api_key": self.llm.as_ref().and_then(|l| l.api_key.as_deref()).is_some_and(|s| !s.is_empty()),
            "has_dispatch_token": self.dispatch_token.as_deref().is_some_and(|s| !s.is_empty()),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static ENV_LOCK: Mutex<()> = Mutex::new(());
    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "mosu_cli_cfg_test_{tag}_{}_{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_mosu_home_override_and_fallback() {
        assert_eq!(
            mosu_home_from(Some("/custom/mosu_home"), Some("/home/alice")),
            PathBuf::from("/custom/mosu_home")
        );
        assert_eq!(
            mosu_home_from(Some("   "), Some("/home/alice")),
            PathBuf::from("/home/alice/.mosu")
        );
        assert_eq!(
            mosu_home_from(None, Some("/home/alice")),
            PathBuf::from("/home/alice/.mosu")
        );
        assert_eq!(mosu_home_from(None, None), PathBuf::from(".mosu"));
    }

    #[test]
    fn test_legacy_camelcase_config_hydration() {
        let tmp = TempDirGuard::new("legacy_camel");
        let path = tmp.0.join("config.json");
        fs::write(
            &path,
            r#"{
  "accounts": {
    "wxid_legacy": {
      "dbPath": "/data/wechat/wxid_legacy",
      "keyHex": "aa",
      "imgKeyHex": "bb"
    }
  },
  "current": "wxid_legacy",
  "llm": {
    "baseUrl": "https://legacy.example/v1",
    "apiKey": "sk-legacy",
    "model": "legacy-model"
  }
}"#,
        )
        .expect("write legacy config");

        let cfg = MosuConfig::load_from(&path).expect("load legacy config");
        assert_eq!(cfg.db_path.as_deref(), Some("/data/wechat/wxid_legacy"));
        assert_eq!(cfg.key_hex.as_deref(), Some("aa"));
        assert_eq!(cfg.img_key_hex.as_deref(), Some("bb"));
        let llm = cfg.llm.expect("llm config");
        assert_eq!(llm.base_url.as_deref(), Some("https://legacy.example/v1"));
        assert_eq!(llm.api_key.as_deref(), Some("sk-legacy"));
        assert_eq!(llm.model.as_deref(), Some("legacy-model"));
    }

    #[test]
    fn test_config_read_write_and_mosu_home_env_override() {
        let _guard = ENV_LOCK.lock().expect("lock env");
        let tmp = TempDirGuard::new("env_override");
        let prev = std::env::var(MOSU_HOME_ENV).ok();

        // SAFETY: serialized via ENV_LOCK within this test module.
        unsafe {
            std::env::set_var(MOSU_HOME_ENV, &tmp.0);
        }

        let resolved_home = mosu_home();
        assert_eq!(resolved_home, tmp.0);
        assert_eq!(default_config_path(), tmp.0.join("config.json"));

        // Missing file loads as default cleanly.
        let empty = MosuConfig::load().expect("load missing config");
        assert_eq!(empty, MosuConfig::default());

        // Write full config (legacy WeChat + new QQ NT + LLM + dispatch_token).
        let cfg = MosuConfig {
            db_path: Some("/data/wechat/wxid_abc".to_string()),
            key_hex: Some("11".repeat(32)),
            passphrase: Some("legacy_pass".to_string()),
            img_key_hex: Some("22".repeat(16)),
            qqnt_db_path: Some("/data/qq/nt_msg.db".to_string()),
            qqnt_key: Some("Z68aUxXXabcd1234".to_string()),
            index_path: Some(tmp.0.join("custom_index.db").display().to_string()),
            llm: Some(LlmConfig {
                base_url: Some("https://api.deepseek.com/v1".to_string()),
                api_key: Some("sk-test-secret".to_string()),
                model: Some("deepseek-chat".to_string()),
                write_base_url: None,
                write_api_key: None,
                write_model: Some("claude-sonnet-4".to_string()),
            }),
            dispatch_token: Some("tok_local_12345".to_string()),
            extra: BTreeMap::new(),
        };
        cfg.save().expect("save config");
        assert!(default_config_path().exists());

        let reloaded = MosuConfig::load().expect("reload config");
        assert_eq!(reloaded, cfg);
        assert_eq!(reloaded.effective_wechat_key(), cfg.key_hex.as_deref());
        assert_eq!(
            reloaded.effective_index_path(None),
            tmp.0.join("custom_index.db")
        );

        // Redacted summary never leaks raw secrets.
        let summary_str = reloaded
            .redacted_summary(&default_config_path())
            .to_string();
        assert!(!summary_str.contains("sk-test-secret"));
        assert!(!summary_str.contains("tok_local_12345"));
        assert!(!summary_str.contains("Z68aUxXXabcd1234"));

        // Restore previous env var.
        unsafe {
            match prev {
                Some(v) => std::env::set_var(MOSU_HOME_ENV, v),
                None => std::env::remove_var(MOSU_HOME_ENV),
            }
        }
    }

    #[test]
    fn test_config_preserves_legacy_extra_fields() {
        let tmp = TempDirGuard::new("legacy_extra");
        let path = tmp.0.join("config.json");
        let legacy_json = r#"{
            "db_path": "/old/wechat",
            "passphrase": "my-old-passphrase",
            "img_key_hex": "00112233445566778899aabbccddeeff",
            "legacy_custom_flag": true
        }"#;
        fs::write(&path, legacy_json).expect("write legacy");

        let mut cfg = MosuConfig::load_from(&path).expect("load legacy");
        assert_eq!(cfg.db_path.as_deref(), Some("/old/wechat"));
        assert_eq!(cfg.effective_wechat_key(), Some("my-old-passphrase"));
        assert_eq!(
            cfg.extra.get("legacy_custom_flag"),
            Some(&Value::Bool(true))
        );

        cfg.qqnt_db_path = Some("/new/qq/nt_msg.db".to_string());
        cfg.save_to(&path).expect("save updated");

        let reloaded = MosuConfig::load_from(&path).expect("reload updated");
        assert_eq!(reloaded.qqnt_db_path.as_deref(), Some("/new/qq/nt_msg.db"));
        assert_eq!(
            reloaded.extra.get("legacy_custom_flag"),
            Some(&Value::Bool(true))
        );
    }
}

//! Opt-in personal WeChat text channel. The daemon owns login and transport.
//! Mosu can read designated live messages and post a checked text reply only.
mod api;
mod store;
mod worker;

use serde::{Deserialize, Serialize};
use std::{fmt, path::Path};

pub use store::{acknowledge_review, init, read_config, set_paused, status};
pub use worker::Worker;

pub type Outcome<T> = Result<T, Fault>;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub port: u16,
    pub account_id: String,
    pub own_username: String,
    pub direct_ids: Vec<String>,
    pub group_ids: Vec<String>,
    pub allow_send: bool,
    pub persona: String,
    pub model_endpoint: String,
    pub max_age_secs: i64,
    pub cooldown_secs: i64,
    pub max_per_hour: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: 6174,
            account_id: String::new(),
            own_username: String::new(),
            direct_ids: vec![],
            group_ids: vec![],
            allow_send: false,
            persona: "listener".into(),
            model_endpoint: String::new(),
            max_age_secs: 90,
            cooldown_secs: 30,
            max_per_hour: 20,
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 512
        && !matches!(id, "." | ".." | "*")
        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

impl Config {
    fn validate_identity(&self) -> Outcome<()> {
        if self.port == 0 || !valid_id(&self.account_id) || !valid_id(&self.own_username) {
            return Err(Fault::Configuration);
        }
        Ok(())
    }

    fn validate(&self, send: bool) -> Outcome<()> {
        self.validate_identity()?;
        let invalid = (self.direct_ids.is_empty() && self.group_ids.is_empty())
            || self.direct_ids.iter().any(|id| {
                !valid_id(id)
                    || id == &self.own_username
                    || id.ends_with("@chatroom")
                    || id == "filehelper"
            })
            || self
                .group_ids
                .iter()
                .any(|id| !valid_id(id) || !id.ends_with("@chatroom"))
            || !(5..=300).contains(&self.max_age_secs)
            || !(1..=3600).contains(&self.cooldown_secs)
            || !(1..=300).contains(&self.max_per_hour)
            || (send && !self.allow_send);
        if invalid {
            return Err(Fault::Configuration);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    Configuration,
    Changed,
    Storage,
    Busy,
    Permissions,
    Token,
    Unavailable,
    Offline,
    Identity,
    Protocol,
    Missing,
    Expired,
    Paused,
    Model,
    Pending,
    Review,
}

impl Fault {
    pub fn label(self) -> &'static str {
        match self {
            Self::Configuration => "请核对账号、允许名单、限频与发送开关",
            Self::Changed => "配置已修改，请重启服务",
            Self::Storage => "无法读写通道状态，请检查文件及目录",
            Self::Busy => "通道已有进程持有运行锁",
            Self::Permissions => "配置或令牌文件须仅限本人访问（0600）",
            Self::Token => "令牌无效或权限不足",
            Self::Unavailable => "本机 Agent WeChat 服务不可用",
            Self::Offline => "微信已掉线，请检查连接或重新扫码",
            Self::Identity => "微信账号与绑定信息不符，已阻止处理",
            Self::Protocol => "微信接口返回异常",
            Self::Missing => "微信对象或待核对记录不存在",
            Self::Expired => "事件游标已失效，已跳过过期积压",
            Self::Paused => "通道已暂停",
            Self::Model => "回复生成失败，已跳过",
            Self::Pending => "正在等待微信确认发送",
            Self::Review => "发送结果未知，请人工核对，已阻止后续发送",
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}
impl std::error::Error for Fault {}
impl From<std::io::Error> for Fault {
    fn from(_: std::io::Error) -> Self {
        Self::Storage
    }
}

/// Safe for the GUI and systemd journal. No message bodies, user IDs or credentials.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Status {
    pub running: bool,
    pub paused: bool,
    pub sending: bool,
    pub updated_at: i64,
    pub direct_count: usize,
    pub group_count: usize,
    pub accepted: u64,
    pub declined: u64,
    pub previews: u64,
    pub skipped: u64,
    pub fault: Option<Fault>,
}

/// Read-only preflight. Neither starts a daemon nor changes login or read state.
pub async fn check(dir: &Path) -> Outcome<()> {
    let config = read_config(dir)?;
    config.validate(false)?;
    let api = api::Api::new(&config, store::token(dir)?)?;
    api.online(&config).await?;
    for thread in config.direct_ids.iter().chain(&config.group_ids) {
        api.verify_thread(&config.account_id, thread, thread.ends_with("@chatroom"))
            .await?;
    }
    api.events(None).await?;
    Ok(())
}

/// Coexistence probe. Only GET the bound account. No event or thread access,
/// daemon startup, session renewal, or LLM configuration is required.
pub struct Observer {
    api: api::Api,
    config: Config,
}

impl Observer {
    pub fn open(dir: &Path) -> Outcome<Self> {
        let config = read_config(dir)?;
        config.validate_identity()?;
        let api = api::Api::new(&config, store::token(dir)?)?;
        Ok(Self { api, config })
    }

    pub async fn probe(&self) -> Outcome<()> {
        self.api.online(&self.config).await
    }
}

#[cfg(test)]
mod tests;

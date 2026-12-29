//! Offline SQL-backed analytics engine (`AnalyticsEngine`) for cross-platform
//! chat statistics, active contact rankings, temporal distributions, and keyword extraction.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use chrono::{DateTime, Datelike, Local, Timelike};
use mosu_index::{IndexStore, ReadOnlySqlSandbox};
use mosu_model::{Message, MessageKind, MosuError, Result, SearchQuery, SourceKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const WEEKDAY_NAMES: [&str; 7] = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];

const CJK_STOPWORDS: &[&str] = &[
    "的一",
    "了我",
    "是你",
    "个的",
    "了的",
    "是不",
    "不是",
    "就是",
    "这个",
    "那个",
    "什么",
    "怎么",
    "可以",
    "现在",
    "一个",
    "我们",
    "你们",
    "他们",
    "她们",
    "没有",
    "自己",
    "已经",
    "还有",
    "这样",
    "那样",
    "干嘛",
    "哈哈",
    "嘿嘿",
    "好的",
    "谢谢",
    "没事",
    "知道",
    "因为",
    "所以",
    "但是",
    "然后",
    "如果",
    "还是",
    "觉得",
    "感觉",
    "有点",
    "一下",
    "今天",
    "明天",
    "昨天",
    "时候",
    "应该",
    "真的",
    "其实",
    "可能",
    "比较",
    "一样",
    "一直",
    "一起",
    "不会",
    "不要",
    "不能",
    "不过",
    "只是",
    "或者",
    "而且",
    "虽然",
    "以为",
    "出来",
    "起来",
    "回去",
    "回来",
    "过来",
    "过去",
    "东西",
    "地方",
    "问题",
    "大家",
    "别人",
    "这里",
    "那里",
    "哪里",
    "怎么",
    "为什么",
    "多少",
    "几个",
    "好吧",
    "行吧",
    "嗯嗯",
    "啊啊",
    "哦哦",
];

const EN_STOPWORDS: &[&str] = &[
    "the", "and", "for", "that", "this", "with", "you", "are", "was", "were", "from", "have",
    "has", "had", "not", "but", "all", "can", "out", "one", "get", "our", "your", "they", "them",
    "their", "what", "when", "where", "which", "will", "would", "there", "been", "into", "more",
    "some", "than", "then", "also", "just", "like", "about", "http", "https", "www", "com", "net",
    "org", "html", "null", "true", "false",
];

/// Message count breakdown across IM platforms.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceDistribution {
    pub wechat: u64,
    pub qqnt: u64,
}

/// High-level overview statistics for the unified chat index.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverviewStats {
    pub total_messages: u64,
    pub my_messages: u64,
    pub total_sessions: u64,
    pub total_contacts: u64,
    pub first_ts_ms: Option<i64>,
    pub last_ts_ms: Option<i64>,
    pub by_source: SourceDistribution,
}

/// Ranked active session entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRank {
    pub session_id: String,
    pub source: SourceKind,
    pub title: String,
    pub message_count: u64,
    pub my_message_count: u64,
    pub last_ts_ms: Option<i64>,
}

/// Single hour bucket (`0..=23`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HourBucket {
    pub hour: u8,
    pub count: u64,
}

/// Single weekday bucket (`0` = Sunday .. `6` = Saturday).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekdayBucket {
    pub weekday: u8,
    pub name: String,
    pub count: u64,
}

/// Single calendar month bucket (`YYYY-MM`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthBucket {
    pub month: String,
    pub count: u64,
}

/// Complete temporal distribution across hours of day, days of week, and calendar months.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeDistribution {
    pub hourly: Vec<HourBucket>,
    pub weekday: Vec<WeekdayBucket>,
    pub monthly: Vec<MonthBucket>,
    pub total: u64,
}

/// Keyword frequency pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeywordCount {
    pub word: String,
    pub count: u64,
}

enum AnalyticsBackend<'a> {
    OwnedSandbox(ReadOnlySqlSandbox),
    BorrowedSandbox(&'a ReadOnlySqlSandbox),
    InMemoryStore(&'a IndexStore),
}

/// Read-only analytics engine operating on [`ReadOnlySqlSandbox`] (or an in-memory [`IndexStore`]).
pub struct AnalyticsEngine<'a> {
    backend: AnalyticsBackend<'a>,
}

impl<'a> AnalyticsEngine<'a> {
    /// Creates an engine owning a [`ReadOnlySqlSandbox`].
    #[must_use]
    pub fn new(sandbox: ReadOnlySqlSandbox) -> Self {
        Self {
            backend: AnalyticsBackend::OwnedSandbox(sandbox),
        }
    }

    /// Creates an engine borrowing an existing [`ReadOnlySqlSandbox`].
    #[must_use]
    pub fn from_sandbox(sandbox: &'a ReadOnlySqlSandbox) -> Self {
        Self {
            backend: AnalyticsBackend::BorrowedSandbox(sandbox),
        }
    }

    /// Opens a disk-backed SQLite index file directly in read-only sandbox mode.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let sandbox = ReadOnlySqlSandbox::open(path)?;
        Ok(Self::new(sandbox))
    }

    /// Creates an engine from an [`IndexStore`].
    ///
    /// Disk-backed stores automatically open a hardware-enforced [`ReadOnlySqlSandbox`].
    /// In-memory stores (which cannot be reopened by path) fall back to read-only store queries.
    pub fn from_index_store(store: &'a IndexStore) -> Result<Self> {
        if store.path().is_some() {
            let sandbox = store.open_readonly_sandbox()?;
            Ok(Self::new(sandbox))
        } else {
            Ok(Self {
                backend: AnalyticsBackend::InMemoryStore(store),
            })
        }
    }

    fn sandbox(&self) -> Option<&ReadOnlySqlSandbox> {
        match &self.backend {
            AnalyticsBackend::OwnedSandbox(sb) => Some(sb),
            AnalyticsBackend::BorrowedSandbox(sb) => Some(sb),
            AnalyticsBackend::InMemoryStore(_) => None,
        }
    }

    /// Computes global overview statistics (totals, sessions, contacts, time span, platform breakdown).
    pub fn overview(&self, source_filter: Option<SourceKind>) -> Result<OverviewStats> {
        if let Some(sb) = self.sandbox() {
            return overview_via_sql(sb, source_filter);
        }
        let store = match &self.backend {
            AnalyticsBackend::InMemoryStore(s) => *s,
            _ => unreachable!(),
        };
        let messages = fetch_all_messages_from_store(store, None, source_filter)?;
        Ok(overview_from_messages(&messages))
    }

    /// Returns the most active chat sessions ordered by message count descending.
    pub fn top_sessions(
        &self,
        limit: usize,
        source_filter: Option<SourceKind>,
    ) -> Result<Vec<SessionRank>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        if let Some(sb) = self.sandbox() {
            return top_sessions_via_sql(sb, limit, source_filter);
        }
        let store = match &self.backend {
            AnalyticsBackend::InMemoryStore(s) => *s,
            _ => unreachable!(),
        };
        let messages = fetch_all_messages_from_store(store, None, source_filter)?;
        Ok(top_sessions_from_messages(&messages, limit))
    }

    /// Computes 24-hour, 7-weekday, and monthly message distributions.
    pub fn time_distribution(
        &self,
        session_id: Option<&str>,
        source_filter: Option<SourceKind>,
    ) -> Result<TimeDistribution> {
        if let Some(sb) = self.sandbox() {
            return time_distribution_via_sql(sb, session_id, source_filter);
        }
        let store = match &self.backend {
            AnalyticsBackend::InMemoryStore(s) => *s,
            _ => unreachable!(),
        };
        let messages = fetch_all_messages_from_store(store, session_id, source_filter)?;
        Ok(time_distribution_from_messages(&messages))
    }

    /// Extracts top keywords (CJK 2-grams + English words) excluding common stopwords.
    pub fn top_keywords(
        &self,
        session_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<KeywordCount>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let texts = if let Some(sb) = self.sandbox() {
            fetch_text_contents_via_sql(sb, session_id)?
        } else {
            let store = match &self.backend {
                AnalyticsBackend::InMemoryStore(s) => *s,
                _ => unreachable!(),
            };
            fetch_all_messages_from_store(store, session_id, None)?
                .into_iter()
                .filter(|m| matches!(m.kind, MessageKind::Text | MessageKind::Quote))
                .map(|m| m.content)
                .collect()
        };

        Ok(extract_keywords(texts.iter().map(String::as_str), limit))
    }
}

/// Cleans raw chat message text by stripping XML payloads, internal identifiers,
/// and bracketed WeChat emoji tags (e.g. `[旺柴]`).
#[must_use]
pub fn clean_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with('<') && trimmed.contains('>') {
        return String::new();
    }
    if trimmed.len() >= 8
        && !trimmed.chars().any(is_cjk)
        && (trimmed.contains('.') || trimmed.contains('_'))
        && !trimmed.contains(' ')
    {
        return String::new();
    }

    // Strip bracketed CJK emoji tokens like `[旺柴]`, `[捂脸]`.
    let chars: Vec<char> = trimmed.chars().collect();
    let mut out = String::with_capacity(trimmed.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '['
            && let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == ']')
        {
            let inner = &chars[i + 1..i + 1 + rel_end];
            if !inner.is_empty() && inner.len() <= 8 && inner.iter().all(|&c| is_cjk(c)) {
                i += rel_end + 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out.trim().to_string()
}

/// Extracts top CJK 2-grams and English tokens from an iterator of texts,
/// filtering out common Chinese and English stopwords as well as ID noise.
#[must_use]
pub fn extract_keywords<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    limit: usize,
) -> Vec<KeywordCount> {
    if limit == 0 {
        return Vec::new();
    }

    let mut freq: HashMap<String, u64> = HashMap::new();
    for raw in texts {
        let cleaned = clean_text(raw);
        if cleaned.is_empty() {
            continue;
        }
        let chars: Vec<char> = cleaned.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if is_cjk(chars[i]) {
                let start = i;
                while i < chars.len() && is_cjk(chars[i]) {
                    i += 1;
                }
                let run = &chars[start..i];
                if run.len() >= 2 {
                    for win in run.windows(2) {
                        let mut bigram = String::with_capacity(6);
                        bigram.push(win[0]);
                        bigram.push(win[1]);
                        if !is_cjk_stopword(&bigram) {
                            *freq.entry(bigram).or_insert(0) += 1;
                        }
                    }
                }
            } else if chars[i].is_ascii_alphanumeric() {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let token: String = chars[start..i]
                    .iter()
                    .map(|c| c.to_ascii_lowercase())
                    .collect();
                if is_valid_en_token(&token) {
                    *freq.entry(token).or_insert(0) += 1;
                }
            } else {
                i += 1;
            }
        }
    }

    let mut items: Vec<KeywordCount> = freq
        .into_iter()
        .map(|(word, count)| KeywordCount { word, count })
        .collect();
    items.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.word.cmp(&b.word)));
    items.truncate(limit);
    items
}

fn is_cjk(c: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&c)
}

fn is_cjk_stopword(word: &str) -> bool {
    CJK_STOPWORDS.contains(&word)
}

fn is_valid_en_token(token: &str) -> bool {
    if token.len() < 2 {
        return false;
    }
    if token.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    if token.starts_with("wxid") || token.starts_with("gh_") {
        return false;
    }
    // Filter out mixed alphanumeric IDs of length >= 6 containing both letters and digits + underscore.
    let has_alpha = token.chars().any(|c| c.is_ascii_alphabetic());
    let has_digit = token.chars().any(|c| c.is_ascii_digit());
    if token.len() >= 6 && has_alpha && has_digit && token.contains('_') {
        return false;
    }
    !EN_STOPWORDS.contains(&token)
}

// ----------------------------------------------------------------------------
// ReadOnlySqlSandbox SQL implementations
// ----------------------------------------------------------------------------

fn sql_quote(s: &str) -> Result<String> {
    if s.contains('\0') {
        return Err(MosuError::InvalidArgument(
            "SQL filter string cannot contain NUL byte".to_string(),
        ));
    }
    let escaped = s.replace('\'', "''");
    Ok(format!("'{escaped}'"))
}

fn source_where(alias: Option<&str>, source_filter: Option<SourceKind>) -> String {
    match source_filter {
        Some(src) => match alias {
            Some(a) => format!("WHERE {a}.source = '{}'", src.as_str()),
            None => format!("WHERE source = '{}'", src.as_str()),
        },
        None => String::new(),
    }
}

fn overview_via_sql(
    sb: &ReadOnlySqlSandbox,
    source_filter: Option<SourceKind>,
) -> Result<OverviewStats> {
    let where_sql = source_where(None, source_filter);

    let msg_sql = format!(
        "SELECT COUNT(*), \
                COALESCE(SUM(CASE WHEN is_self != 0 THEN 1 ELSE 0 END), 0), \
                MIN(timestamp_ms), \
                MAX(timestamp_ms) \
         FROM unified_messages {where_sql}"
    );
    let msg_res = sb.execute_readonly_sql(&msg_sql, 1)?;
    let (total_messages, my_messages, first_ts_ms, last_ts_ms) =
        if let Some(row) = msg_res.rows.first() {
            (
                val_u64(row.first()),
                val_u64(row.get(1)),
                val_opt_i64(row.get(2)),
                val_opt_i64(row.get(3)),
            )
        } else {
            (0, 0, None, None)
        };

    let sess_sql = format!("SELECT COUNT(*) FROM unified_sessions {where_sql}");
    let total_sessions = sb
        .execute_readonly_sql(&sess_sql, 1)?
        .rows
        .first()
        .map_or(0, |r| val_u64(r.first()));

    let contact_sql = format!("SELECT COUNT(*) FROM unified_contacts {where_sql}");
    let total_contacts = sb
        .execute_readonly_sql(&contact_sql, 1)?
        .rows
        .first()
        .map_or(0, |r| val_u64(r.first()));

    let src_sql =
        format!("SELECT source, COUNT(*) FROM unified_messages {where_sql} GROUP BY source");
    let src_res = sb.execute_readonly_sql(&src_sql, 10)?;
    let mut by_source = SourceDistribution::default();
    for row in &src_res.rows {
        let src = val_str(row.first());
        let cnt = val_u64(row.get(1));
        match src.as_str() {
            "wechat" => by_source.wechat = cnt,
            "qqnt" => by_source.qqnt = cnt,
            _ => {}
        }
    }

    Ok(OverviewStats {
        total_messages,
        my_messages,
        total_sessions,
        total_contacts,
        first_ts_ms,
        last_ts_ms,
        by_source,
    })
}

fn top_sessions_via_sql(
    sb: &ReadOnlySqlSandbox,
    limit: usize,
    source_filter: Option<SourceKind>,
) -> Result<Vec<SessionRank>> {
    let where_sql = source_where(Some("m"), source_filter);
    let sql = format!(
        "SELECT m.session_id, m.source, COALESCE(s.title, m.session_id) AS title, \
                COUNT(*) AS msg_cnt, \
                COALESCE(SUM(CASE WHEN m.is_self != 0 THEN 1 ELSE 0 END), 0) AS my_cnt, \
                MAX(m.timestamp_ms) AS last_ts \
         FROM unified_messages m \
         LEFT JOIN unified_sessions s \
           ON s.source = m.source AND s.id = m.session_id \
         {where_sql} \
         GROUP BY m.source, m.session_id \
         ORDER BY msg_cnt DESC, last_ts DESC \
         LIMIT {limit}"
    );
    let res = sb.execute_readonly_sql(&sql, limit)?;
    let mut out = Vec::with_capacity(res.rows.len());
    for row in &res.rows {
        let session_id = val_str(row.first());
        let source = parse_source_kind(&val_str(row.get(1)))?;
        let title = val_str(row.get(2));
        let message_count = val_u64(row.get(3));
        let my_message_count = val_u64(row.get(4));
        let last_ts_ms = val_opt_i64(row.get(5));
        out.push(SessionRank {
            session_id,
            source,
            title,
            message_count,
            my_message_count,
            last_ts_ms,
        });
    }
    Ok(out)
}

fn time_distribution_via_sql(
    sb: &ReadOnlySqlSandbox,
    session_id: Option<&str>,
    source_filter: Option<SourceKind>,
) -> Result<TimeDistribution> {
    let mut clauses = Vec::new();
    if let Some(src) = source_filter {
        clauses.push(format!("source = '{}'", src.as_str()));
    }
    if let Some(sid) = session_id {
        clauses.push(format!("session_id = {}", sql_quote(sid)?));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };

    let hour_sql = format!(
        "SELECT CAST(strftime('%H', timestamp_ms / 1000, 'unixepoch', 'localtime') AS INTEGER) AS h, \
                COUNT(*) \
         FROM unified_messages {where_sql} \
         GROUP BY h"
    );
    let mut hour_counts = [0_u64; 24];
    let mut total = 0_u64;
    for row in &sb.execute_readonly_sql(&hour_sql, 32)?.rows {
        let h = val_u64(row.first()) as usize;
        let cnt = val_u64(row.get(1));
        if h < 24 {
            hour_counts[h] += cnt;
            total += cnt;
        }
    }

    let wd_sql = format!(
        "SELECT CAST(strftime('%w', timestamp_ms / 1000, 'unixepoch', 'localtime') AS INTEGER) AS w, \
                COUNT(*) \
         FROM unified_messages {where_sql} \
         GROUP BY w"
    );
    let mut wd_counts = [0_u64; 7];
    for row in &sb.execute_readonly_sql(&wd_sql, 16)?.rows {
        let w = val_u64(row.first()) as usize;
        let cnt = val_u64(row.get(1));
        if w < 7 {
            wd_counts[w] += cnt;
        }
    }

    let month_sql = format!(
        "SELECT strftime('%Y-%m', timestamp_ms / 1000, 'unixepoch', 'localtime') AS ym, \
                COUNT(*) \
         FROM unified_messages {where_sql} \
         GROUP BY ym \
         ORDER BY ym ASC"
    );
    let mut monthly = Vec::new();
    for row in &sb.execute_readonly_sql(&month_sql, 2000)?.rows {
        let month = val_str(row.first());
        if !month.is_empty() {
            monthly.push(MonthBucket {
                month,
                count: val_u64(row.get(1)),
            });
        }
    }

    Ok(build_time_distribution(
        hour_counts,
        wd_counts,
        monthly,
        total,
    ))
}

fn fetch_text_contents_via_sql(
    sb: &ReadOnlySqlSandbox,
    session_id: Option<&str>,
) -> Result<Vec<String>> {
    let mut clauses = vec!["kind IN ('text', 'quote')".to_string()];
    if let Some(sid) = session_id {
        clauses.push(format!("session_id = {}", sql_quote(sid)?));
    }
    let sql = format!(
        "SELECT content FROM unified_messages WHERE {}",
        clauses.join(" AND ")
    );
    let res = sb.execute_readonly_sql(&sql, 100_000)?;
    Ok(res
        .rows
        .iter()
        .map(|row| val_str(row.first()))
        .filter(|s| !s.is_empty())
        .collect())
}

// ----------------------------------------------------------------------------
// In-memory IndexStore fallback implementations
// ----------------------------------------------------------------------------

fn fetch_all_messages_from_store(
    store: &IndexStore,
    session_id: Option<&str>,
    source_filter: Option<SourceKind>,
) -> Result<Vec<Message>> {
    const PAGE_SIZE: usize = 1000;
    let mut out = Vec::new();
    let mut offset = 0;
    loop {
        let query = SearchQuery {
            keyword: String::new(),
            session_id: session_id.map(ToOwned::to_owned),
            source: source_filter,
            start_ts_ms: None,
            end_ts_ms: None,
            kinds: Vec::new(),
            limit: PAGE_SIZE,
            offset,
        };
        let page = store.search(&query)?;
        let fetched = page.hits.len();
        out.extend(page.hits.into_iter().map(|h| h.message));
        if !page.truncated || fetched == 0 {
            break;
        }
        offset += fetched;
    }
    Ok(out)
}

pub fn overview_from_messages(messages: &[Message]) -> OverviewStats {
    let mut stats = OverviewStats::default();
    let mut sessions: BTreeSet<(SourceKind, &str)> = BTreeSet::new();
    let mut contacts: BTreeSet<(SourceKind, &str)> = BTreeSet::new();

    for m in messages {
        stats.total_messages += 1;
        if m.is_self {
            stats.my_messages += 1;
        } else {
            contacts.insert((m.source, m.sender_id.as_str()));
        }
        sessions.insert((m.source, m.session_id.as_str()));

        if m.timestamp_ms > 0 {
            stats.first_ts_ms = Some(match stats.first_ts_ms {
                Some(prev) => prev.min(m.timestamp_ms),
                None => m.timestamp_ms,
            });
            stats.last_ts_ms = Some(match stats.last_ts_ms {
                Some(prev) => prev.max(m.timestamp_ms),
                None => m.timestamp_ms,
            });
        }

        match m.source {
            SourceKind::WeChat => stats.by_source.wechat += 1,
            SourceKind::QqNt => stats.by_source.qqnt += 1,
        }
    }

    stats.total_sessions = sessions.len() as u64;
    stats.total_contacts = contacts.len() as u64;
    stats
}

pub fn top_sessions_from_messages(messages: &[Message], limit: usize) -> Vec<SessionRank> {
    let mut map: BTreeMap<(SourceKind, String), SessionRank> = BTreeMap::new();
    for m in messages {
        let key = (m.source, m.session_id.clone());
        let entry = map.entry(key).or_insert_with(|| SessionRank {
            session_id: m.session_id.clone(),
            source: m.source,
            title: if !m.is_self && !m.sender_name.is_empty() {
                m.sender_name.clone()
            } else {
                m.session_id.clone()
            },
            message_count: 0,
            my_message_count: 0,
            last_ts_ms: None,
        });
        entry.message_count += 1;
        if m.is_self {
            entry.my_message_count += 1;
        } else if entry.title == entry.session_id && !m.sender_name.is_empty() {
            entry.title = m.sender_name.clone();
        }
        entry.last_ts_ms = Some(match entry.last_ts_ms {
            Some(prev) => prev.max(m.timestamp_ms),
            None => m.timestamp_ms,
        });
    }

    let mut ranked: Vec<SessionRank> = map.into_values().collect();
    ranked.sort_by(|a, b| {
        b.message_count
            .cmp(&a.message_count)
            .then_with(|| b.last_ts_ms.cmp(&a.last_ts_ms))
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    ranked.truncate(limit);
    ranked
}

pub fn time_distribution_from_messages(messages: &[Message]) -> TimeDistribution {
    let mut hour_counts = [0_u64; 24];
    let mut wd_counts = [0_u64; 7];
    let mut month_counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut total = 0_u64;

    for m in messages {
        if m.timestamp_ms > 0
            && let Some(dt_utc) = DateTime::from_timestamp_millis(m.timestamp_ms)
        {
            let dt = dt_utc.with_timezone(&Local);
            let h = dt.hour() as usize;
            let wd = dt.weekday().num_days_from_sunday() as usize;
            if h < 24 {
                hour_counts[h] += 1;
            }
            if wd < 7 {
                wd_counts[wd] += 1;
            }
            let ym = dt.format("%Y-%m").to_string();
            *month_counts.entry(ym).or_insert(0) += 1;
            total += 1;
        }
    }

    let monthly = month_counts
        .into_iter()
        .map(|(month, count)| MonthBucket { month, count })
        .collect();
    build_time_distribution(hour_counts, wd_counts, monthly, total)
}

fn build_time_distribution(
    hour_counts: [u64; 24],
    wd_counts: [u64; 7],
    monthly: Vec<MonthBucket>,
    total: u64,
) -> TimeDistribution {
    let hourly = (0..24)
        .map(|h| HourBucket {
            hour: h as u8,
            count: hour_counts[h],
        })
        .collect();
    let weekday = (0..7)
        .map(|w| WeekdayBucket {
            weekday: w as u8,
            name: WEEKDAY_NAMES[w].to_string(),
            count: wd_counts[w],
        })
        .collect();
    TimeDistribution {
        hourly,
        weekday,
        monthly,
        total,
    }
}

fn val_u64(v: Option<&Value>) -> u64 {
    match v {
        Some(Value::Number(n)) => n
            .as_u64()
            .or_else(|| n.as_i64().and_then(|i| u64::try_from(i).ok()))
            .unwrap_or(0),
        _ => 0,
    }
}

fn val_opt_i64(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Number(n)) => n.as_i64(),
        _ => None,
    }
}

fn val_str(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn parse_source_kind(s: &str) -> Result<SourceKind> {
    match s {
        "wechat" => Ok(SourceKind::WeChat),
        "qqnt" => Ok(SourceKind::QqNt),
        other => Err(MosuError::Parse(format!("unknown source kind: {other}"))),
    }
}

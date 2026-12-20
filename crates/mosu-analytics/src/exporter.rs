//! Multi-format offline chat exporter (`Html`, `Json`, `Csv`, `Txt`) and
//! incremental export state tracking (`ExportState`).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use mosu_model::{Message, MessageKind, Result};
use serde::{Deserialize, Serialize};

/// Supported offline export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Html,
    Json,
    Csv,
    Txt,
}

/// Summary returned after an export operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportReport {
    pub format: ExportFormat,
    pub out_path: PathBuf,
    pub exported_count: usize,
    pub last_ts_ms: Option<i64>,
}

/// Per-session incremental export checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionExportState {
    pub last_ts_ms: i64,
    pub exported_count: u64,
    pub updated_at: String,
}

/// Persistent incremental export state recording the last exported timestamp per session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportState {
    pub sessions: BTreeMap<String, SessionExportState>,
}

impl ExportState {
    /// Creates an empty [`ExportState`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads an [`ExportState`] from a JSON file, returning an empty state if the file
    /// does not exist yet.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let p = path.as_ref();
        if !p.exists() {
            return Ok(Self::new());
        }
        let raw = fs::read_to_string(p)?;
        let state: Self = serde_json::from_str(&raw)?;
        Ok(state)
    }

    /// Persists the [`ExportState`] to a JSON file, creating parent directories as needed.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let p = path.as_ref();
        ensure_parent_dir(p)?;
        let json = serde_json::to_string_pretty(self)?;
        fs::write(p, json)?;
        Ok(())
    }

    /// Returns the last exported timestamp (ms) for `session_id`, if previously exported.
    #[must_use]
    pub fn last_ts_ms(&self, session_id: &str) -> Option<i64> {
        self.sessions.get(session_id).map(|s| s.last_ts_ms)
    }

    /// Records a completed export checkpoint for `session_id`.
    pub fn record_export(
        &mut self,
        session_id: impl Into<String>,
        last_ts_ms: i64,
        added_count: usize,
    ) {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let entry = self
            .sessions
            .entry(session_id.into())
            .or_insert_with(|| SessionExportState {
                last_ts_ms,
                exported_count: 0,
                updated_at: now.clone(),
            });
        entry.last_ts_ms = entry.last_ts_ms.max(last_ts_ms);
        entry.exported_count = entry.exported_count.saturating_add(added_count as u64);
        entry.updated_at = now;
    }

    /// Filters `messages` to only those newer than the last exported `last_ts_ms` for `session_id`.
    #[must_use]
    pub fn filter_incremental<'a>(
        &self,
        session_id: &str,
        messages: &'a [Message],
    ) -> Vec<&'a Message> {
        match self.last_ts_ms(session_id) {
            Some(last_ts) => messages
                .iter()
                .filter(|m| m.timestamp_ms > last_ts)
                .collect(),
            None => messages.iter().collect(),
        }
    }

    /// Incrementally exports only messages newer than the recorded `last_ts_ms` for `session_id`,
    /// updating this [`ExportState`] in place.
    ///
    /// - `Txt` / `Csv`: appends new rows to the existing file (or creates a new file with headers).
    /// - `Json`: merges new messages with existing exported JSON and deduplicates by `(source, id)`.
    /// - `Html`: re-renders the full slice so the offline HTML page stays self-contained, while
    ///   reporting only the newly added count.
    pub fn export_incremental(
        &mut self,
        session_id: &str,
        session_name: &str,
        messages: &[Message],
        format: ExportFormat,
        out_path: impl AsRef<Path>,
    ) -> Result<ExportReport> {
        let out_path = out_path.as_ref();
        let mut new_msgs: Vec<Message> = self
            .filter_incremental(session_id, messages)
            .into_iter()
            .cloned()
            .collect();
        new_msgs.sort_by_key(|m| m.timestamp_ms);

        if new_msgs.is_empty() {
            return Ok(ExportReport {
                format,
                out_path: out_path.to_path_buf(),
                exported_count: 0,
                last_ts_ms: self.last_ts_ms(session_id),
            });
        }

        let max_ts = new_msgs.iter().map(|m| m.timestamp_ms).max();
        let added = new_msgs.len();

        write_incremental_export(messages, &new_msgs, session_name, format, out_path)?;

        if let Some(ts) = max_ts {
            self.record_export(session_id, ts, added);
        }

        Ok(ExportReport {
            format,
            out_path: out_path.to_path_buf(),
            exported_count: added,
            last_ts_ms: max_ts,
        })
    }
}

/// Writes messages selected by the caller's checkpoint. The caller supplies the
/// complete result for HTML, which is regenerated as a self-contained page.
pub fn write_incremental_export(
    messages: &[Message],
    new_messages: &[Message],
    session_name: &str,
    format: ExportFormat,
    out_path: &Path,
) -> Result<()> {
    match format {
        ExportFormat::Txt if out_path.exists() => append_txt(new_messages, out_path)?,
        ExportFormat::Csv if out_path.exists() => append_csv(new_messages, out_path)?,
        ExportFormat::Json if out_path.exists() => {
            merge_json(new_messages, session_name, out_path)?
        }
        ExportFormat::Html => {
            export_messages(messages, session_name, format, out_path)?;
        }
        _ => {
            export_messages(new_messages, session_name, format, out_path)?;
        }
    }
    Ok(())
}

/// Exports `messages` for `session_name` into `out_path` using the requested [`ExportFormat`].
pub fn export_messages(
    messages: &[Message],
    session_name: &str,
    format: ExportFormat,
    out_path: impl AsRef<Path>,
) -> Result<ExportReport> {
    let out_path = out_path.as_ref();
    ensure_parent_dir(out_path)?;

    let mut sorted: Vec<&Message> = messages.iter().collect();
    sorted.sort_by_key(|m| m.timestamp_ms);

    match format {
        ExportFormat::Html => {
            let html = render_html(&sorted, session_name);
            fs::write(out_path, html)?;
        }
        ExportFormat::Json => {
            let payload = JsonExportPayload {
                session_name: session_name.to_string(),
                exported_count: sorted.len(),
                messages: sorted.iter().map(|&m| m.clone()).collect(),
            };
            let json = serde_json::to_string_pretty(&payload)?;
            fs::write(out_path, json)?;
        }
        ExportFormat::Csv => {
            let mut buf =
                String::from("\u{FEFF}timestamp_ms,time,source,direction,sender,kind,content\n");
            for m in &sorted {
                write_csv_row(&mut buf, m);
            }
            fs::write(out_path, buf)?;
        }
        ExportFormat::Txt => {
            let mut buf = String::new();
            let _ = writeln!(buf, "=== {session_name} ({} 条消息) ===", sorted.len());
            for m in &sorted {
                write_txt_line(&mut buf, m);
            }
            fs::write(out_path, buf)?;
        }
    }

    let last_ts_ms = sorted.last().map(|m| m.timestamp_ms);
    Ok(ExportReport {
        format,
        out_path: out_path.to_path_buf(),
        exported_count: sorted.len(),
        last_ts_ms,
    })
}

/// Escapes HTML special characters (`&`, `<`, `>`, `"`, `'`) to prevent XSS injection.
#[must_use]
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

#[derive(Debug, Serialize, Deserialize)]
struct JsonExportPayload {
    session_name: String,
    exported_count: usize,
    messages: Vec<Message>,
}

const WECHAT_CSS: &str = r#":root{--bg:#ededed;--self:#95ec69;--other:#fff;--line:#d9d9d9;--time:#9e9e9e;--name:#8c8c8c}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);font:15px/1.6 -apple-system,"PingFang SC","Microsoft YaHei",Segoe UI,sans-serif;color:#191919}
.wrap{max-width:820px;margin:0 auto;padding:24px 16px 80px}
header{text-align:center;padding:18px 0 24px;border-bottom:1px solid var(--line);margin-bottom:20px}
header h1{margin:0 0 6px;font-size:20px;font-weight:600}
header .meta{color:#8c8c8c;font-size:12.5px}
.day{text-align:center;margin:22px 0 12px}
.day span{display:inline-block;background:rgba(0,0,0,.06);color:#8c8c8c;font-size:12px;padding:2px 10px;border-radius:4px}
.row{display:flex;margin-bottom:14px;align-items:flex-start;gap:10px}
.row.me{flex-direction:row-reverse}
.avatar{width:38px;height:38px;border-radius:4px;background:#07c160;flex:0 0 38px;display:flex;align-items:center;justify-content:center;color:#fff;font-size:14px;font-weight:600}
.row.other .avatar{background:#576b95}
.col{max-width:72%;min-width:0}
.name{font-size:12px;color:var(--name);margin:0 0 4px 2px}
.row.me .name{text-align:right;margin:0 2px 4px 0}
.bubble{position:relative;background:var(--other);border-radius:6px;padding:9px 12px;word-break:break-word;white-space:pre-wrap;box-shadow:0 1px 1px rgba(0,0,0,.04)}
.row.me .bubble{background:var(--self)}
.bubble::after{content:"";position:absolute;top:12px;left:-5px;border:5px solid transparent;border-right-color:var(--other)}
.row.me .bubble::after{left:auto;right:-5px;border-right-color:transparent;border-left-color:var(--self)}
.badge{display:inline-block;font-size:12px;color:#555;background:rgba(0,0,0,.06);padding:2px 6px;border-radius:4px;margin-right:6px}
.sys{text-align:center;font-size:12px;color:var(--time);margin:14px 0}
footer{text-align:center;color:#aaa;font-size:12px;margin-top:40px;padding-top:18px;border-top:1px solid var(--line)}"#;

fn render_html(messages: &[&Message], session_name: &str) -> String {
    let escaped_title = escape_html(session_name);
    let span_text = match (messages.first(), messages.last()) {
        (Some(first), Some(last)) => format!(
            "{} ~ {}",
            fmt_datetime(first.timestamp_ms),
            fmt_datetime(last.timestamp_ms)
        ),
        _ => "无消息".to_string(),
    };

    let mut body = String::with_capacity(messages.len().saturating_mul(256) + 1024);
    let mut last_day = String::new();

    for m in messages {
        let day = fmt_day(m.timestamp_ms);
        if !day.is_empty() && day != last_day {
            let _ = writeln!(
                body,
                "<div class=\"day\"><span>{}</span></div>",
                escape_html(&day)
            );
            last_day = day;
        }

        if m.kind == MessageKind::System {
            let _ = writeln!(body, "<div class=\"sys\">{}</div>", escape_html(&m.content));
            continue;
        }

        let row_cls = if m.is_self { "row me" } else { "row other" };
        let sender = if m.sender_name.is_empty() {
            if m.is_self { "我" } else { &m.sender_id }
        } else {
            &m.sender_name
        };
        let avatar_char: String = sender.chars().take(1).collect();
        let time_str = fmt_time(m.timestamp_ms);
        let bubble_html = render_bubble_content(m);

        let _ = writeln!(
            body,
            "<div class=\"{row_cls}\">\
               <div class=\"avatar\">{}</div>\
               <div class=\"col\">\
                 <div class=\"name\">{} · {}</div>\
                 <div class=\"bubble\">{bubble_html}</div>\
               </div>\
             </div>",
            escape_html(&avatar_char),
            escape_html(sender),
            escape_html(&time_str),
        );
    }

    format!(
        "<!DOCTYPE html>\n\
         <html lang=\"zh-CN\">\n\
         <head>\n\
           <meta charset=\"UTF-8\">\n\
           <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n\
           <title>{escaped_title} - 聊天记录导出</title>\n\
           <style>{WECHAT_CSS}</style>\n\
         </head>\n\
         <body>\n\
           <div class=\"wrap\">\n\
             <header>\n\
               <h1>{escaped_title}</h1>\n\
               <div class=\"meta\">共 {} 条消息 · {}</div>\n\
             </header>\n\
             {body}\
             <footer>由 Mosu 离线导出生成</footer>\n\
           </div>\n\
         </body>\n\
         </html>\n",
        messages.len(),
        escape_html(&span_text),
    )
}

fn render_bubble_content(m: &Message) -> String {
    let escaped = escape_html(&m.content);
    match m.kind {
        MessageKind::Text | MessageKind::Quote => {
            if escaped.is_empty() {
                "<span class=\"badge\">空消息</span>".to_string()
            } else {
                escaped
            }
        }
        MessageKind::Image => format!("<span class=\"badge\">图片</span>{escaped}"),
        MessageKind::Voice => format!("<span class=\"badge\">语音</span>{escaped}"),
        MessageKind::Video => format!("<span class=\"badge\">视频</span>{escaped}"),
        MessageKind::File => format!("<span class=\"badge\">文件</span>{escaped}"),
        MessageKind::Emoticon => format!("<span class=\"badge\">表情</span>{escaped}"),
        MessageKind::Forward => format!("<span class=\"badge\">转发</span>{escaped}"),
        MessageKind::System | MessageKind::Unknown => escaped,
    }
}

fn append_txt(messages: &[Message], out_path: &Path) -> Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(out_path)?;
    let mut buf = String::new();
    for m in messages {
        write_txt_line(&mut buf, m);
    }
    file.write_all(buf.as_bytes())?;
    Ok(())
}

fn append_csv(messages: &[Message], out_path: &Path) -> Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(out_path)?;
    let mut buf = String::new();
    for m in messages {
        write_csv_row(&mut buf, m);
    }
    file.write_all(buf.as_bytes())?;
    Ok(())
}

fn merge_json(new_messages: &[Message], session_name: &str, out_path: &Path) -> Result<()> {
    let raw = fs::read_to_string(out_path)?;
    let mut payload: JsonExportPayload = serde_json::from_str(&raw)?;
    let mut seen: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (idx, m) in payload.messages.iter().enumerate() {
        seen.insert((m.source.as_str().to_string(), m.id.clone()), idx);
    }
    for m in new_messages {
        let key = (m.source.as_str().to_string(), m.id.clone());
        if let Some(&idx) = seen.get(&key) {
            payload.messages[idx] = m.clone();
        } else {
            seen.insert(key, payload.messages.len());
            payload.messages.push(m.clone());
        }
    }
    payload.messages.sort_by_key(|m| m.timestamp_ms);
    payload.session_name = session_name.to_string();
    payload.exported_count = payload.messages.len();
    let json = serde_json::to_string_pretty(&payload)?;
    fs::write(out_path, json)?;
    Ok(())
}

fn write_txt_line(buf: &mut String, m: &Message) {
    let dir = if m.is_self { "我" } else { "对方" };
    let sender = if m.sender_name.is_empty() {
        &m.sender_id
    } else {
        &m.sender_name
    };
    let content = m.content.replace(['\r', '\n'], " ");
    let _ = writeln!(
        buf,
        "[{}] {} ({}): {}",
        fmt_datetime(m.timestamp_ms),
        sender,
        dir,
        content
    );
}

fn write_csv_row(buf: &mut String, m: &Message) {
    let dir = if m.is_self { "out" } else { "in" };
    let kind = message_kind_label(m.kind);
    let _ = writeln!(
        buf,
        "{},{},{},{},{},{},{}",
        m.timestamp_ms,
        csv_escape(&fmt_datetime(m.timestamp_ms)),
        csv_escape(m.source.as_str()),
        csv_escape(dir),
        csv_escape(&m.sender_name),
        csv_escape(kind),
        csv_escape(&m.content),
    );
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        let escaped = field.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        field.to_string()
    }
}

fn message_kind_label(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Text => "text",
        MessageKind::Image => "image",
        MessageKind::Voice => "voice",
        MessageKind::Video => "video",
        MessageKind::File => "file",
        MessageKind::Emoticon => "emoticon",
        MessageKind::System => "system",
        MessageKind::Quote => "quote",
        MessageKind::Forward => "forward",
        MessageKind::Unknown => "unknown",
    }
}

fn fmt_datetime(ts_ms: i64) -> String {
    DateTime::from_timestamp_millis(ts_ms)
        .map(|dt| {
            dt.with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| ts_ms.to_string())
}

fn fmt_day(ts_ms: i64) -> String {
    DateTime::from_timestamp_millis(ts_ms)
        .map(|dt| dt.with_timezone(&Local).format("%Y年%m月%d日").to_string())
        .unwrap_or_default()
}

fn fmt_time(ts_ms: i64) -> String {
    DateTime::from_timestamp_millis(ts_ms)
        .map(|dt| dt.with_timezone(&Local).format("%H:%M:%S").to_string())
        .unwrap_or_default()
}

fn ensure_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

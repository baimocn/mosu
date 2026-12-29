//! Personal notebook (`notebook.json` / `notebook-sample.json`) persistence:
//! clips, dated diary entries, reusable prompt templates, reminders, and UI prefs.
//!
//! Corrupted notebook files are never silently overwritten. Writes use user-private
//! temporary files (`0600` on Unix) followed by atomic rename.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use mosu_model::{Message as ChatMessage, SourceKind};
use serde::{Deserialize, Serialize};

/// Excerpt saved from a chat message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clip {
    pub source: SourceKind,
    pub session: String,
    pub id: String,
    pub at: i64,
    pub who: String,
    pub body: String,
}

impl Clip {
    #[must_use]
    pub fn from_message(m: &ChatMessage) -> Self {
        Self {
            source: m.source,
            session: m.session_id.clone(),
            id: m.id.clone(),
            at: m.timestamp_ms,
            who: if m.is_self {
                "我".into()
            } else {
                m.sender_name.clone()
            },
            body: m.content.clone(),
        }
    }

    #[must_use]
    pub fn matches(&self, m: &ChatMessage) -> bool {
        self.id == m.id && self.source == m.source && self.session == m.session_id
    }
}

/// Recurrence cadence for a local desktop reminder.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Once,
    Daily,
    Yearly,
}

/// Wall-time local reminder. Triggers while Mosu is running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    #[serde(default)]
    pub repeat: Repeat,
    /// Unix timestamp in seconds.
    pub when: i64,
    pub title: String,
}

impl Reminder {
    /// Computes the next wall-time trigger after `now` for recurring reminders.
    #[must_use]
    pub fn next_timestamp(&self, now: chrono::DateTime<Local>) -> Option<i64> {
        let start = Local.timestamp_opt(self.when, 0).single()?;
        let after = start.max(now);
        let mut date = match self.repeat {
            Repeat::Once => return None,
            Repeat::Daily => after.date_naive(),
            Repeat::Yearly => NaiveDate::from_ymd_opt(after.year(), start.month(), 1)?,
        };
        for _ in 0..10 {
            let target = if self.repeat == Repeat::Yearly {
                date.with_day(start.day())
            } else {
                Some(date)
            };
            if let Some(candidate) = target.and_then(|day| {
                Local
                    .from_local_datetime(&day.and_time(start.time()))
                    .earliest()
            }) && candidate > after
            {
                return Some(candidate.timestamp());
            }
            date = if self.repeat == Repeat::Daily {
                date.succ_opt()?
            } else {
                date.with_year(date.year() + 1)?
            };
        }
        None
    }
}

/// Complete personal notebook persisted to `notebook.json` or `notebook-sample.json`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub skills: BTreeMap<String, String>,
    pub notes: BTreeMap<String, String>,
    pub clips: Vec<Clip>,
    pub reminders: Vec<Reminder>,
    pub dock: bool,
    pub night: bool,
}

/// Result of loading a notebook file from disk, surfacing parse corruption without panicking.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotebookLoadResult {
    pub book: Book,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// Resolves the notebook path for either real archives (`notebook.json`) or demo fallback
/// (`notebook-sample.json`).
#[must_use]
pub fn notebook_path(mosu_home: &Path, is_sample: bool) -> PathBuf {
    mosu_home.join(if is_sample {
        "notebook-sample.json"
    } else {
        "notebook.json"
    })
}

/// Reads the notebook JSON file. If the file exists but cannot be parsed, returns a default
/// `Book` alongside `problem = Some(...)` so callers block overwriting the damaged file.
#[must_use]
pub fn load_notebook(path: &Path) -> NotebookLoadResult {
    let path_str = path.display().to_string();
    match fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<Book>(&raw) {
            Ok(mut book) => {
                book.reminders.sort_by_key(|r| r.when);
                NotebookLoadResult {
                    book,
                    path: path_str,
                    problem: None,
                }
            }
            Err(e) => NotebookLoadResult {
                book: Book::default(),
                path: path_str,
                problem: Some(format!("笔记文件解析失败，已阻止覆盖以保护原数据：{e}")),
            },
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => NotebookLoadResult {
            book: Book::default(),
            path: path_str,
            problem: None,
        },
        Err(e) => NotebookLoadResult {
            book: Book::default(),
            path: path_str,
            problem: Some(format!("读取笔记文件失败，已阻止覆盖：{e}")),
        },
    }
}

/// Atomically persists `book` to `path`, refusing to overwrite if an existing file is corrupt.
pub fn save_notebook(path: &Path, book: &Book) -> Result<(), String> {
    if path.exists() {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("无法校验现有笔记文件，已阻止覆盖：{e}"))?;
        if serde_json::from_str::<Book>(&raw).is_err() {
            return Err("现有笔记文件已损坏，已阻止自动覆盖，请先手动备份修复。".to_string());
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建笔记目录失败：{e}"))?;
    }
    let json = serde_json::to_string_pretty(book).map_err(|e| format!("序列化笔记失败：{e}"))?;
    let tmp_path = path.with_extension(format!("json.tmp.{}", std::process::id()));

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp_path)
            .map_err(|e| format!("创建临时笔记文件失败：{e}"))?;
        f.write_all(json.as_bytes())
            .map_err(|e| format!("写入临时笔记失败：{e}"))?;
        f.sync_all().ok();
    }
    #[cfg(not(unix))]
    {
        let mut f = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp_path)
            .map_err(|e| format!("创建临时笔记文件失败：{e}"))?;
        f.write_all(json.as_bytes())
            .map_err(|e| format!("写入临时笔记失败：{e}"))?;
        f.sync_all().ok();
    }

    fs::rename(&tmp_path, path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("原子替换笔记文件失败：{e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_notebook_blocks_overwrite_and_valid_saves_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("notebook.json");
        fs::write(&p, "{corrupted json").unwrap();

        let loaded = load_notebook(&p);
        assert!(loaded.problem.is_some());
        assert!(save_notebook(&p, &Book::default()).is_err());

        let p2 = dir.path().join("notebook-ok.json");
        let mut book = Book::default();
        book.notes.insert("2026-12-29".into(), "测试日记".into());
        save_notebook(&p2, &book).unwrap();
        let reloaded = load_notebook(&p2);
        assert!(reloaded.problem.is_none());
        assert_eq!(
            reloaded.book.notes.get("2026-12-29").map(String::as_str),
            Some("测试日记")
        );
    }
}

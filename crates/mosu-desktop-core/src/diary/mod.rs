//! Local civil days. Keep the complete archive slice separate from any prompt budget.
pub mod drafts;
pub mod events;
pub mod memory;
pub mod recall;
pub mod review;
pub mod schedule;
use crate::Archive;
use chrono::{Local, NaiveDate};
use mosu_index::IndexStore;
use mosu_model::{Message, MessageKind, SourceKind};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub fn parse_day(date: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .ok()
        .filter(|day| day.to_string() == date && date.len() == 10)
        .ok_or_else(|| "日记日期无效".to_owned())
}

/// Half-open bounds. A local day may have fewer or more than 24 hours.
pub fn bounds(date: &str) -> Result<(i64, i64), String> {
    let day = parse_day(date)?;
    let midnight = |d: NaiveDate| {
        (0..1440)
            .find_map(|minute| {
                d.and_hms_opt(minute / 60, minute % 60, 0)?
                    .and_local_timezone(Local)
                    .earliest()
                    .map(|t| t.timestamp_millis())
            })
            .ok_or_else(|| "本地时区中不存在该日期".to_owned())
    };
    Ok((
        midnight(day)?,
        midnight(day.succ_opt().ok_or("日期超出范围")?)?,
    ))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Evidence {
    pub source: SourceKind,
    pub session_id: String,
    pub id: String,
    pub timestamp_ms: i64,
    pub kind: MessageKind,
    pub sender_name: String,
    pub is_self: bool,
    pub content: String,
}

impl From<Message> for Evidence {
    fn from(m: Message) -> Self {
        // Do not move media credentials, paths or binary content across IPC.
        let content = if m.content.trim().is_empty() {
            match m.kind {
                MessageKind::Image => "[图片]",
                MessageKind::File => "[文件]",
                MessageKind::Voice => "[语音]",
                MessageKind::Video => "[视频]",
                MessageKind::Emoticon => "[表情]",
                MessageKind::Forward => "[转发]",
                MessageKind::Quote => "[引用]",
                MessageKind::System => "[系统]",
                _ => "[无文字内容]",
            }
            .to_owned()
        } else {
            m.content
        };
        Self {
            source: m.source,
            session_id: m.session_id,
            id: m.id,
            timestamp_ms: m.timestamp_ms,
            kind: m.kind,
            sender_name: m.sender_name,
            is_self: m.is_self,
            content,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Day {
    pub date: String,
    pub total: usize,
    pub wechat: usize,
    pub qqnt: usize,
    pub sessions: usize,
    pub sent: usize,
    pub messages: Vec<Evidence>,
    pub events: Vec<events::Event>,
}

pub fn collect(archive: &Archive, date: &str) -> Result<Day, String> {
    let (start, end) = bounds(date)?;
    let messages: Vec<Evidence> = match archive {
        Archive::Index(path) => IndexStore::open_readonly(path)
            .and_then(|db| db.messages_for_analytics(None, None, Some(start), Some(end - 1), &[]))
            .map_err(|e| format!("读取日记素材失败，检查聊天索引后重试。{e}"))?,
        Archive::Sample(rows) => {
            let mut rows: Vec<_> = rows
                .iter()
                .filter(|m| (start..end).contains(&m.timestamp_ms))
                .cloned()
                .collect();
            rows.sort_by(|a, b| {
                (a.timestamp_ms, a.source.as_str(), &a.id).cmp(&(
                    b.timestamp_ms,
                    b.source.as_str(),
                    &b.id,
                ))
            });
            rows
        }
    }
    .into_iter()
    .map(Evidence::from)
    .collect();
    let wechat = messages
        .iter()
        .filter(|m| m.source == SourceKind::WeChat)
        .count();
    let sessions = messages
        .iter()
        .map(|m| (m.source, &m.session_id))
        .collect::<HashSet<_>>()
        .len();
    let sent = messages.iter().filter(|m| m.is_self).count();
    Ok(Day {
        events: events::select(&messages, 48),
        date: date.to_owned(),
        total: messages.len(),
        wechat,
        qqnt: messages.len() - wechat,
        sessions,
        sent,
        messages,
    })
}

impl Day {
    pub fn page(mut self, offset: usize) -> Self {
        self.messages = self.messages.into_iter().skip(offset).take(50).collect();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_day_dual_source_and_same_timestamp() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = Archive::Index(tmp.path().join("day.db"));
        let Archive::Index(path) = &archive else {
            unreachable!()
        };
        let db = IndexStore::open(path).unwrap();
        let date = "2026-12-31";
        let (start, end) = bounds(date).unwrap();
        let add = |source: &str, id: &str, time: i64, kind: &str, sent: bool, body: &str| {
            db.connection().execute("INSERT INTO unified_messages(source,id,session_id,kind,timestamp_ms,is_self,sender_id,sender_name,content) VALUES (?1,?2,'team',?3,?4,?5,'x','甲',?6)",rusqlite::params![source,id,kind,time,sent,body]).unwrap();
        };
        add("wechat", "y", start - 1, "text", false, "昨天");
        add("wechat", "a", start, "quote", true, "早晨约定");
        for i in 0..512 {
            add(
                "wechat",
                &i.to_string(),
                start + 20,
                "text",
                false,
                "后来的群聊",
            );
        }
        add("qqnt", "a", end - 1, "file", false, "");
        add("wechat", "t", end, "text", false, "次日");
        let day = collect(&archive, date).unwrap();
        assert_eq!(
            (day.total, day.wechat, day.qqnt, day.sessions, day.sent),
            (514, 513, 1, 2, 1)
        );
        assert_eq!(day.messages[0].content, "早晨约定");
        assert_eq!(day.messages[513].content, "[文件]");
        let paged: Vec<_> = (0..day.total)
            .step_by(50)
            .flat_map(|o| collect(&archive, date).unwrap().page(o).messages)
            .collect();
        assert_eq!(day.messages, paged);
        assert_eq!(collect(&archive, "2027-01-01").unwrap().total, 1);
        assert_eq!(collect(&archive, "2027-01-02").unwrap().total, 0);
        assert!(collect(&archive, "2027-02-29").is_err());
        assert!(collect(&Archive::Index(tmp.path().join("missing")), date).is_err());
    }
}

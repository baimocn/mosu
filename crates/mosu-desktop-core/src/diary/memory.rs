//! Explicit approval is the only path into durable personal memory.
use super::{
    bounds,
    drafts::{Library, db_err},
};
use mosu_model::SourceKind;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Memory {
    pub date: String,
    pub at: i64,
    pub source: SourceKind,
    pub session: String,
    pub message: String,
    pub category: String,
    pub text: String,
}

impl Library {
    pub fn approve(&self, item: &Memory) -> Result<(), String> {
        let (start, end) = bounds(&item.date)?;
        if !(start..end).contains(&item.at)
            || item.text.trim().is_empty()
            || item.text.chars().count() > 400
            || item.session.is_empty()
            || item.message.is_empty()
            || !["人物", "项目", "承诺", "偏好", "事件", "待办"].contains(&item.category.as_str())
        {
            return Err("请检查记忆类别、原文和内容（最多 400 字）".into());
        }
        let key = serde_json::to_string(&(item.source, &item.session, &item.message))
            .map_err(|e| e.to_string())?;
        self.0.execute("INSERT INTO approved(origin,body) VALUES(?1,?2) ON CONFLICT(origin) DO UPDATE SET body=excluded.body",
            params![key,serde_json::to_string(item).map_err(|e|e.to_string())?]).map_err(db_err)?;
        Ok(())
    }
    pub fn memories(&self) -> Result<Vec<(i64, Memory)>, String> {
        let mut stmt = self
            .0
            .prepare("SELECT id,body FROM approved ORDER BY id DESC")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))
            .map_err(db_err)?;
        rows.map(|row| {
            let (id, raw) = row.map_err(db_err)?;
            Ok((
                id,
                serde_json::from_str(&raw).map_err(|_| "记忆记录已损坏")?,
            ))
        })
        .collect()
    }
    pub fn forget(&self, id: i64) -> Result<(), String> {
        self.0
            .execute("DELETE FROM approved WHERE id=?1", [id])
            .map_err(db_err)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approval_is_editable_platform_specific_and_revocable() {
        let home = tempfile::tempdir().unwrap();
        let db = Library::open(home.path(), false).unwrap();
        let mut m = Memory {
            date: "2026-12-31".into(),
            at: bounds("2026-12-31").unwrap().0,
            source: SourceKind::WeChat,
            session: "x".into(),
            message: "1".into(),
            category: "项目".into(),
            text: "整理材料".into(),
        };
        assert!(db.memories().unwrap().is_empty());
        db.approve(&m).unwrap();
        m.text = "改到周五".into();
        db.approve(&m).unwrap();
        assert_eq!(db.memories().unwrap().len(), 1);
        assert_eq!(db.memories().unwrap()[0].1, m);
        m.source = SourceKind::QqNt;
        db.approve(&m).unwrap();
        let all = db.memories().unwrap();
        assert_eq!(all.len(), 2);
        db.forget(all[0].0).unwrap();
        assert_eq!(db.memories().unwrap()[0].1.source, SourceKind::WeChat);
        m.at -= 1;
        assert!(db.approve(&m).is_err());
    }
}

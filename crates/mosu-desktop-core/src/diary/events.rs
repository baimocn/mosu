//! Local candidates, not factual claims. Scan before limiting, then rotate sessions/time bands.
use super::Evidence;
use chrono::{Local, TimeZone, Timelike};
use mosu_model::MessageKind;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Event {
    pub label: String,
    pub evidence: Evidence,
}

fn classify(m: &Evidence) -> Option<(&'static str, u8)> {
    let t = m.content.trim();
    let has = |words: &[&str]| words.iter().any(|s| t.contains(s));
    if m.kind == MessageKind::System || t.is_empty() {
        return None;
    }
    if has(&[
        "取消",
        "改期",
        "延期",
        "不用了",
        "作废",
        "不需要",
        "不去了",
        "改到",
    ]) {
        return Some(("变更", 9));
    }
    if has(&["已提交", "已完成", "搞定了", "处理好了", "已经交", "已发给"]) {
        return Some(("进展", 8));
    }
    if has(&[
        "约定",
        "说好了",
        "我答应",
        "我负责",
        "我来交",
        "我来做",
        "我会",
        "到时见",
        "见面",
        "不见不散",
    ]) {
        return Some(("约定", 9));
    }
    if has(&[
        "截止",
        "提交",
        "交材料",
        "提醒",
        "记得",
        "待办",
        "之前发",
        "前发给",
        "别忘",
        "需要",
        "作业",
        "开会",
        "考试",
        "复习",
        "DDL",
        "明天",
        "后天",
        "下周",
    ]) {
        return Some(("待办", 8));
    }
    if has(&[
        "决定",
        "定了",
        "确定",
        "采用",
        "就按",
        "最终方案",
        "通过了",
        "发布了",
        "验收",
    ]) {
        return Some(("决定", 8));
    }
    if m.kind == MessageKind::File || has(&[".pdf", ".ppt", ".xlsx", ".docx", "[文件]"]) {
        return Some(("文件", 7));
    }
    if matches!(
        m.kind,
        MessageKind::Text | MessageKind::Quote | MessageKind::Forward
    ) && t.chars().count() >= 5
        && !t.starts_with("http")
    {
        return Some(("交流", 1));
    }
    None
}

pub fn select(messages: &[Evidence], limit: usize) -> Vec<Event> {
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for (i, m) in messages.iter().enumerate() {
        let Some((label, weight)) = classify(m) else {
            continue;
        };
        let hour = Local
            .timestamp_millis_opt(m.timestamp_ms)
            .single()
            .map_or(0, |t| t.hour());
        let group = (m.source, m.session_id.as_str(), hour / 4);
        if !seen.insert((group, m.is_self, &m.sender_name, &m.content)) {
            continue;
        }
        let priority = weight + u8::from(m.is_self) * 3;
        candidates.push((i, label, priority, group));
    }
    candidates.sort_by_key(|c| std::cmp::Reverse(c.2));
    let mut counts = HashMap::new();
    let mut ranked: Vec<_> = candidates
        .into_iter()
        .map(|(i, label, priority, group)| {
            let count = counts.entry(group).or_insert(0usize);
            let rank = (priority < 7, *count, std::cmp::Reverse(priority), i);
            *count += 1;
            (rank, i, label)
        })
        .collect();
    ranked.sort_unstable_by_key(|c| c.0);
    ranked.truncate(limit);
    ranked.sort_unstable_by_key(|c| c.1);
    ranked
        .into_iter()
        .map(|(_, i, label)| Event {
            label: label.into(),
            evidence: messages[i].clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mosu_model::SourceKind;
    #[test]
    fn early_commitment_survives_flood_without_losing_correction_or_other_platform() {
        let item = |i: u32, content: &str| Evidence {
            source: SourceKind::WeChat,
            session_id: "group".into(),
            id: i.to_string(),
            timestamp_ms: 1_700_000_000_000 + i as i64,
            kind: MessageKind::Text,
            sender_name: "甲".into(),
            is_self: i == 0,
            content: content.into(),
        };
        let mut items = vec![item(0, "早晨约定交材料")];
        for i in 1..1000 {
            items.push(item(i, &format!("普通聊天第{i}条")));
        }
        items.push(item(1000, "改期，不用交了"));
        let mut file = item(0, "报告.pdf");
        file.source = SourceKind::QqNt;
        items.push(file.clone());
        items.push(file);
        let mut system = item(1003, "系统提醒");
        system.kind = MessageKind::System;
        items.push(system);
        let events = select(&items, 3);
        assert_eq!(
            events.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(),
            ["约定", "变更", "文件"]
        );
        assert_eq!(events[0].evidence, items[0]);
        assert_eq!(events[2].evidence.source, SourceKind::QqNt);
        assert_eq!(select(&items, 2000).len(), 1002);
        assert!(select(&[], 10).is_empty());
    }
}

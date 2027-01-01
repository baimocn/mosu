//! Recall approved text only, constrained to the effective (post-correction) scope.
use super::drafts::Library;
use mosu_ai::Scope;
use std::collections::HashSet;
use std::path::Path;

fn terms(s: &str) -> HashSet<String> {
    let text = s.to_lowercase();
    let mut terms = HashSet::new();
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        if word.is_ascii() {
            if word.len() >= 2 {
                terms.insert(word.to_owned());
            }
        } else {
            for pair in word.chars().collect::<Vec<_>>().windows(2) {
                let pair = pair.iter().collect::<String>();
                if ![
                    "什么", "怎么", "时候", "一下", "有关", "那个", "今天", "昨天", "明天", "上次",
                    "记得", "之前", "事情", "还有",
                ]
                .contains(&pair.as_str())
                {
                    terms.insert(pair);
                }
            }
        }
    }
    terms
}

pub fn recall(
    home: &Path,
    index: &Path,
    question: &str,
    scope: &Scope,
) -> Result<Vec<(String, String)>, String> {
    if !scope.restrictions.is_empty() || !home.join("diary.db").exists() {
        return Ok(vec![]);
    }
    let mut query = terms(question);
    if ["答应", "约定", "承诺"]
        .iter()
        .any(|s| question.contains(s))
    {
        query.insert("承诺".into());
    }
    if ["没做", "没完成", "要做", "待办"]
        .iter()
        .any(|s| question.contains(s))
    {
        query.insert("待办".into());
    }
    let broad = [
        "最近的日记",
        "日记回顾",
        "日记里",
        "日记中",
        "回顾日记",
        "记住了什么",
    ]
    .iter()
    .any(|s| question.contains(s));
    let mut ranked = Vec::new();
    for (key, m) in Library::open(home, false)?.memories()? {
        if scope
            .source
            .as_ref()
            .is_some_and(|s| s != m.source.as_str())
            || scope.session_id.as_ref().is_some_and(|s| s != &m.session)
            || scope.start_at_ms.is_some_and(|t| t > m.at)
            || scope.end_at_ms.is_some_and(|t| t < m.at)
        {
            continue;
        }
        let score = query.intersection(&terms(&m.text)).count()
            + usize::from(query.contains(&m.category)) * 2;
        if score > 0 || broad {
            ranked.push((score, key, m));
        }
    }
    ranked.sort_by_key(|(score, key, m)| std::cmp::Reverse((*score, m.at, *key)));
    let mut results = Vec::new();
    if ranked.is_empty() {
        return Ok(results);
    }
    let store = mosu_index::IndexStore::open_readonly(index).map_err(|e| e.to_string())?;
    let mut stmt=store.connection().prepare("SELECT EXISTS(SELECT 1 FROM unified_messages WHERE source=?1 AND session_id=?2 AND id=?3 AND timestamp_ms=?4)").map_err(|e|e.to_string())?;
    for (_, key, m) in ranked {
        let found: bool = stmt
            .query_row(
                rusqlite::params![m.source.as_str(), m.session, m.message, m.at],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !found {
            continue;
        }
        let material =
            serde_json::json!({"编号":key,"日期":m.date,"分类":m.category,"内容":m.text})
                .to_string();
        let link = serde_json::json!({"key":key,"date":m.date,"source":m.source,"session":m.session,"message":m.message});
        results.push((material, format!("diary-ref:{link}")));
        if results.len() == 4 {
            break;
        }
    }
    Ok(results)
}

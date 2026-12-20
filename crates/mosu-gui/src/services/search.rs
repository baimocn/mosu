use super::Archive;
use mosu_index::IndexStore;
use mosu_model::{SearchHit, SearchQuery, SearchResult};

impl Archive {
    pub async fn search(self, query: SearchQuery) -> Result<SearchResult, String> {
        tokio::task::spawn_blocking(move || match self {
            Self::Index(path) => IndexStore::open_readonly(&path)
                .and_then(|store| store.search(&query))
                .map_err(|e| format!("检索失败，请检查本地索引后重试。{e}")),
            Self::Sample(messages) => {
                let keyword = query.keyword.to_lowercase();
                let mut matched: Vec<_> = messages
                    .into_iter()
                    .filter(|m| {
                        query
                            .session_id
                            .as_ref()
                            .is_none_or(|id| &m.session_id == id)
                            && query.source.is_none_or(|s| m.source == s)
                            && query
                                .start_ts_ms
                                .is_none_or(|start| m.timestamp_ms >= start)
                            && query.end_ts_ms.is_none_or(|end| m.timestamp_ms <= end)
                            && (query.kinds.is_empty() || query.kinds.contains(&m.kind))
                            && (keyword.is_empty()
                                || m.content.to_lowercase().contains(&keyword)
                                || m.sender_name.to_lowercase().contains(&keyword))
                    })
                    .collect();
                matched.sort_by(|a, b| {
                    b.timestamp_ms
                        .cmp(&a.timestamp_ms)
                        .then_with(|| a.source.as_str().cmp(b.source.as_str()))
                        .then_with(|| a.id.cmp(&b.id))
                });
                let total = matched.len();
                let hits: Vec<_> = matched
                    .into_iter()
                    .skip(query.offset)
                    .take(query.limit)
                    .map(|message| SearchHit {
                        message,
                        snippet: None,
                        score: None,
                    })
                    .collect();
                Ok(SearchResult {
                    total,
                    truncated: query.offset + hits.len() < total,
                    hits,
                    limit: query.limit,
                    offset: query.offset,
                })
            }
        })
        .await
        .map_err(|e| format!("检索任务中断，请重试。{e}"))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mosu_model::{Message, MessageKind, SourceKind};

    fn messages() -> Vec<Message> {
        (0..3)
            .map(|i| Message {
                id: i.to_string(),
                session_id: "session".into(),
                source: SourceKind::WeChat,
                kind: MessageKind::Text,
                timestamp_ms: i,
                is_self: false,
                sender_id: "sender".into(),
                sender_name: "name".into(),
                content: "hello".into(),
                media: None,
                raw_type: 1,
            })
            .collect()
    }

    #[tokio::test]
    async fn search_empty_keyword_pages_and_respects_session() {
        let mut query = SearchQuery::new("");
        query.limit = 2;
        let first = Archive::Sample(messages())
            .search(query.clone())
            .await
            .unwrap();
        assert_eq!(first.total, 3);
        assert!(first.truncated);
        query.offset = 2;
        let second = Archive::Sample(messages())
            .search(query.clone())
            .await
            .unwrap();
        assert_eq!(second.hits.len(), 1);
        assert!(!second.truncated);
        assert_ne!(first.hits[0].message.id, second.hits[0].message.id);
        query.session_id = Some("other".into());
        assert_eq!(
            Archive::Sample(messages())
                .search(query)
                .await
                .unwrap()
                .total,
            0
        );
    }

    #[tokio::test]
    async fn search_missing_index_returns_error() {
        let dir = std::env::temp_dir().join(format!("mosu-search-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let result = Archive::Index(dir.join("missing.db"))
            .search(SearchQuery::new(""))
            .await;
        std::fs::remove_dir(&dir).unwrap();
        assert!(result.is_err());
    }
}

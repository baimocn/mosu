//! Unified IM domain models, `ChatDataSource` trait, and error contracts.

pub mod error;
pub mod query;
pub mod source;
pub mod types;

pub const CRATE_NAME: &str = "mosu-model";

pub use error::{MosuError, Result};
pub use query::{DEFAULT_QUERY_LIMIT, MessageQuery, SearchHit, SearchQuery, SearchResult};
pub use source::{ChatDataSource, MediaResolver};
pub use types::{
    Account, Contact, MediaKind, MediaRef, Message, MessageKind, Moment, MomentComment,
    ResolvedMedia, Session, SessionKind, SourceKind,
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn sample_message(kind: MessageKind, media: Option<MediaRef>) -> Message {
        Message {
            id: "msg_001".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind,
            timestamp_ms: 1_734_160_000_123,
            is_self: false,
            sender_id: "wxid_alice".to_string(),
            sender_name: "Alice".to_string(),
            content: "hello mosu".to_string(),
            media,
            raw_type: 1,
        }
    }

    #[test]
    fn source_kind_json_roundtrip_and_aliases() {
        let wechat_json = serde_json::to_string(&SourceKind::WeChat).unwrap();
        let qq_json = serde_json::to_string(&SourceKind::QqNt).unwrap();
        assert_eq!(wechat_json, "\"wechat\"");
        assert_eq!(qq_json, "\"qqnt\"");
        assert_eq!(SourceKind::WeChat.to_string(), "wechat");
        assert_eq!(SourceKind::QqNt.to_string(), "qqnt");

        let parsed_wc: SourceKind = serde_json::from_str("\"WeChat\"").unwrap();
        let parsed_qq: SourceKind = serde_json::from_str("\"qq_nt\"").unwrap();
        assert_eq!(parsed_wc, SourceKind::WeChat);
        assert_eq!(parsed_qq, SourceKind::QqNt);
    }

    #[test]
    fn account_contact_session_json_roundtrip() {
        let account = Account {
            id: "wxid_me".to_string(),
            source: SourceKind::WeChat,
            display_name: "Me".to_string(),
            alias: Some("baimo".to_string()),
            avatar: None,
            data_dir: Some("/data/wechat".to_string()),
        };
        let account_roundtrip: Account =
            serde_json::from_str(&serde_json::to_string(&account).unwrap()).unwrap();
        assert_eq!(account, account_roundtrip);

        let contact = Contact {
            id: "123456789".to_string(),
            source: SourceKind::QqNt,
            nickname: "Bob".to_string(),
            remark: Some("Bob (Work)".to_string()),
            alias: None,
            avatar: None,
            is_group: false,
        };
        assert_eq!(contact.display_name(), "Bob (Work)");
        let contact_roundtrip: Contact =
            serde_json::from_str(&serde_json::to_string(&contact).unwrap()).unwrap();
        assert_eq!(contact, contact_roundtrip);

        let fallback_contact = Contact {
            remark: Some(String::new()),
            ..contact
        };
        assert_eq!(fallback_contact.display_name(), "Bob");

        let session = Session {
            id: "group_01@chatroom".to_string(),
            source: SourceKind::WeChat,
            kind: SessionKind::Group,
            title: "Rust Dev".to_string(),
            last_message_ts_ms: Some(1_734_160_000_000),
            last_message_preview: Some("cargo test".to_string()),
            message_count: 42,
            unread_count: 2,
            is_pinned: true,
            is_muted: false,
            avatar: None,
        };
        let session_roundtrip: Session =
            serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
        assert_eq!(session, session_roundtrip);
    }

    #[test]
    fn message_all_kinds_and_media_ref_roundtrip() {
        let kinds = [
            MessageKind::Text,
            MessageKind::Image,
            MessageKind::Voice,
            MessageKind::Video,
            MessageKind::File,
            MessageKind::Emoticon,
            MessageKind::System,
            MessageKind::Quote,
            MessageKind::Forward,
            MessageKind::Unknown,
        ];

        for kind in kinds {
            let media = if matches!(kind, MessageKind::Image | MessageKind::File) {
                Some(
                    MediaRef::new(MediaKind::Image)
                        .with_md5("d41d8cd98f00b204e9800998ecf8427e")
                        .with_local_path("/tmp/a.jpg")
                        .with_size_bytes(2048),
                )
            } else {
                None
            };
            let msg = sample_message(kind, media);
            let json = serde_json::to_string(&msg).unwrap();
            let decoded: Message = serde_json::from_str(&json).unwrap();
            assert_eq!(msg, decoded);
        }
    }

    #[test]
    fn moment_json_roundtrip() {
        let moment = Moment {
            id: "sns_999".to_string(),
            source: SourceKind::WeChat,
            author_id: "wxid_alice".to_string(),
            author_name: "Alice".to_string(),
            timestamp_ms: 1_734_100_000_000,
            content: "Hello Moments".to_string(),
            location: Some("上海 · 外滩".to_string()),
            media: vec![
                MediaRef::new(MediaKind::Image)
                    .with_md5("0123456789abcdef0123456789abcdef")
                    .with_size_bytes(10240),
            ],
            likes: vec!["wxid_bob".to_string()],
            comments: vec![MomentComment {
                author_id: "wxid_bob".to_string(),
                author_name: Some("Bob".to_string()),
                content: "Nice!".to_string(),
                timestamp_ms: Some(1_734_100_060_000),
                ..MomentComment::default()
            }],
            ..Moment::default()
        };

        let json = serde_json::to_string(&moment).unwrap();
        let decoded: Moment = serde_json::from_str(&json).unwrap();
        assert_eq!(moment, decoded);
    }

    #[test]
    fn message_query_defaults_and_partial_deserialization() {
        let q = MessageQuery::default();
        assert_eq!(q.session_id, None);
        assert_eq!(q.source, None);
        assert_eq!(q.start_ts_ms, None);
        assert_eq!(q.end_ts_ms, None);
        assert!(q.kinds.is_empty());
        assert_eq!(q.limit, DEFAULT_QUERY_LIMIT);
        assert_eq!(q.offset, 0);

        let partial: MessageQuery =
            serde_json::from_str(r#"{"session_id":"wxid_1","source":"qqnt"}"#).unwrap();
        assert_eq!(partial.session_id.as_deref(), Some("wxid_1"));
        assert_eq!(partial.source, Some(SourceKind::QqNt));
        assert_eq!(partial.limit, DEFAULT_QUERY_LIMIT);
        assert_eq!(partial.offset, 0);

        let built = MessageQuery::for_session("s1")
            .with_source(SourceKind::WeChat)
            .with_time_range(Some(100), Some(200))
            .with_kinds(vec![MessageKind::Text, MessageKind::Quote])
            .with_pagination(25, 50);
        assert_eq!(built.session_id.as_deref(), Some("s1"));
        assert_eq!(built.source, Some(SourceKind::WeChat));
        assert_eq!(built.start_ts_ms, Some(100));
        assert_eq!(built.end_ts_ms, Some(200));
        assert_eq!(built.kinds, vec![MessageKind::Text, MessageKind::Quote]);
        assert_eq!(built.limit, 25);
        assert_eq!(built.offset, 50);
    }

    #[test]
    fn search_query_and_result_roundtrip() {
        let query = SearchQuery::new("rust");
        assert_eq!(query.keyword, "rust");
        assert_eq!(query.limit, DEFAULT_QUERY_LIMIT);
        assert_eq!(query.offset, 0);

        let result = SearchResult {
            total: 1,
            hits: vec![SearchHit {
                message: sample_message(MessageKind::Text, None),
                snippet: Some("hello <em>mosu</em>".to_string()),
                score: Some(0.95),
            }],
            limit: 20,
            offset: 0,
            truncated: false,
        };

        let json = serde_json::to_string(&result).unwrap();
        let decoded: SearchResult = serde_json::from_str(&json).unwrap();
        assert_eq!(result, decoded);
    }

    #[test]
    fn error_variants_and_result_alias() {
        let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "missing db");
        let err: MosuError = io_err.into();
        assert!(err.to_string().contains("missing db"));

        let res: Result<()> = Err(MosuError::NotFound("session x".to_string()));
        assert!(matches!(res, Err(MosuError::NotFound(_))));
    }

    struct MockSource;

    impl ChatDataSource for MockSource {
        fn source_kind(&self) -> SourceKind {
            SourceKind::QqNt
        }

        fn list_sessions(&self) -> Result<Vec<Session>> {
            Ok(vec![Session {
                id: "u_10001".to_string(),
                source: SourceKind::QqNt,
                kind: SessionKind::Direct,
                title: "Test".to_string(),
                last_message_ts_ms: None,
                last_message_preview: None,
                message_count: 1,
                unread_count: 0,
                is_pinned: false,
                is_muted: false,
                avatar: None,
            }])
        }

        fn list_contacts(&self) -> Result<Vec<Contact>> {
            Ok(vec![])
        }

        fn query_messages(&self, _query: &MessageQuery) -> Result<Vec<Message>> {
            Ok(vec![sample_message(MessageKind::Text, None)])
        }

        fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia> {
            Ok(ResolvedMedia {
                kind: media.kind,
                local_path: media.local_path.clone(),
                mime_type: Some("image/png".to_string()),
                bytes: vec![0x89, 0x50, 0x4E, 0x47],
            })
        }
    }

    #[test]
    fn chat_data_source_trait_object_safe() {
        let ds: Arc<dyn ChatDataSource> = Arc::new(MockSource);
        assert_eq!(ds.source_kind(), SourceKind::QqNt);
        assert_eq!(ds.list_sessions().unwrap().len(), 1);
        assert!(ds.list_contacts().unwrap().is_empty());
        assert_eq!(
            ds.query_messages(&MessageQuery::default()).unwrap().len(),
            1
        );
        let media = ds.resolve_media(&MediaRef::new(MediaKind::Image)).unwrap();
        assert_eq!(media.mime_type.as_deref(), Some("image/png"));
        assert!(ds.account().unwrap().is_none());
        assert!(ds.list_moments(10, 0).unwrap().is_empty());
    }
}

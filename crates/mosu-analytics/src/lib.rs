//! Offline statistics, sentiment analysis, user/contact profiling,
//! verbatim citation verification, and multi-format export for `mosu`.

pub mod exporter;
pub mod profile;
pub mod sentiment;
pub mod stats;

pub const CRATE_NAME: &str = "mosu-analytics";

pub use exporter::{
    ExportFormat, ExportReport, ExportState, SessionExportState, escape_html, export_messages,
};
pub use profile::{
    CitationClaim, CitationVerificationReport, ContactProfile, RejectedCitation, ReplyRhythm,
    RhythmSummary, UserProfile, VerifiedCitation, build_contact_profile, build_user_profile,
    verify_citations,
};
pub use sentiment::{
    SentimentLabel, SentimentScore, SentimentSummary, SentimentWordCount, score_text, score_texts,
};
pub use stats::{
    AnalyticsEngine, HourBucket, KeywordCount, MonthBucket, OverviewStats, SessionRank,
    SourceDistribution, TimeDistribution, WeekdayBucket, clean_text, extract_keywords,
    overview_from_messages, time_distribution_from_messages, top_sessions_from_messages,
};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use chrono::{Local, TimeZone};
    use mosu_index::IndexStore;
    use mosu_model::{
        ChatDataSource, Contact, MediaRef, Message, MessageKind, MessageQuery, ResolvedMedia,
        Result, Session, SessionKind, SourceKind,
    };

    use super::*;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let dir = std::env::temp_dir().join(format!("mosu_analytics_test_{tag}_{pid}_{seq}"));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn local_ts_ms(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> i64 {
        Local
            .with_ymd_and_hms(year, month, day, hour, min, sec)
            .single()
            .expect("valid local datetime")
            .timestamp_millis()
    }

    #[allow(clippy::too_many_arguments)]
    fn make_msg(
        id: &str,
        session_id: &str,
        source: SourceKind,
        is_self: bool,
        sender_id: &str,
        sender_name: &str,
        ts_ms: i64,
        content: &str,
    ) -> Message {
        Message {
            id: id.to_string(),
            session_id: session_id.to_string(),
            source,
            kind: MessageKind::Text,
            timestamp_ms: ts_ms,
            is_self,
            sender_id: sender_id.to_string(),
            sender_name: sender_name.to_string(),
            content: content.to_string(),
            media: None,
            raw_type: 1,
        }
    }

    struct MockSource {
        kind: SourceKind,
        contacts: Vec<Contact>,
        sessions: Vec<Session>,
        messages: Vec<Message>,
    }

    impl ChatDataSource for MockSource {
        fn source_kind(&self) -> SourceKind {
            self.kind
        }

        fn list_sessions(&self) -> Result<Vec<Session>> {
            Ok(self.sessions.clone())
        }

        fn list_contacts(&self) -> Result<Vec<Contact>> {
            Ok(self.contacts.clone())
        }

        fn query_messages(&self, query: &MessageQuery) -> Result<Vec<Message>> {
            let filtered = self
                .messages
                .iter()
                .filter(|m| query.source.is_none_or(|s| m.source == s))
                .filter(|m| {
                    query
                        .session_id
                        .as_deref()
                        .is_none_or(|s| m.session_id == s)
                })
                .filter(|m| query.start_ts_ms.is_none_or(|ts| m.timestamp_ms >= ts))
                .filter(|m| query.end_ts_ms.is_none_or(|ts| m.timestamp_ms <= ts))
                .skip(query.offset)
                .take(query.limit)
                .cloned()
                .collect();
            Ok(filtered)
        }

        fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia> {
            Ok(ResolvedMedia {
                kind: media.kind,
                local_path: media.local_path.clone(),
                mime_type: None,
                bytes: Vec::new(),
            })
        }
    }

    fn build_cross_platform_sources() -> (MockSource, MockSource) {
        let wechat = MockSource {
            kind: SourceKind::WeChat,
            contacts: vec![Contact {
                id: "wxid_alice".to_string(),
                source: SourceKind::WeChat,
                nickname: "Alice".to_string(),
                remark: Some("爱丽丝".to_string()),
                alias: None,
                avatar: None,
                is_group: false,
            }],
            sessions: vec![Session {
                id: "wxid_alice".to_string(),
                source: SourceKind::WeChat,
                kind: SessionKind::Direct,
                title: "爱丽丝".to_string(),
                last_message_ts_ms: Some(local_ts_ms(2026, 2, 10, 23, 15, 0)),
                last_message_preview: Some("Rust 编译器真香".to_string()),
                message_count: 3,
                unread_count: 0,
                is_pinned: false,
                is_muted: false,
                avatar: None,
            }],
            messages: vec![
                make_msg(
                    "wx_1",
                    "wxid_alice",
                    SourceKind::WeChat,
                    false,
                    "wxid_alice",
                    "爱丽丝",
                    local_ts_ms(2026, 1, 15, 9, 30, 0),
                    "今天一起研究 Rust 异步架构吧，非常开心",
                ),
                make_msg(
                    "wx_2",
                    "wxid_alice",
                    SourceKind::WeChat,
                    true,
                    "wxid_me",
                    "我",
                    local_ts_ms(2026, 1, 15, 9, 32, 0),
                    "好呀，Rust 架构和离线检索我都喜欢",
                ),
                make_msg(
                    "wx_3",
                    "wxid_alice",
                    SourceKind::WeChat,
                    true,
                    "wxid_me",
                    "我",
                    local_ts_ms(2026, 2, 10, 23, 15, 0),
                    "晚上继续写 Rust 架构代码，[旺柴]",
                ),
            ],
        };

        let qq = MockSource {
            kind: SourceKind::QqNt,
            contacts: vec![Contact {
                id: "qq_bob".to_string(),
                source: SourceKind::QqNt,
                nickname: "Bob".to_string(),
                remark: Some("鲍勃".to_string()),
                alias: None,
                avatar: None,
                is_group: false,
            }],
            sessions: vec![Session {
                id: "group_rust".to_string(),
                source: SourceKind::QqNt,
                kind: SessionKind::Group,
                title: "Rust 交流群".to_string(),
                last_message_ts_ms: Some(local_ts_ms(2026, 2, 11, 1, 20, 0)),
                last_message_preview: Some("数据库索引性能".to_string()),
                message_count: 2,
                unread_count: 0,
                is_pinned: false,
                is_muted: false,
                avatar: None,
            }],
            messages: vec![
                make_msg(
                    "qq_1",
                    "group_rust",
                    SourceKind::QqNt,
                    false,
                    "qq_bob",
                    "鲍勃",
                    local_ts_ms(2026, 2, 11, 1, 10, 0),
                    "深夜排查 SQLite 数据库索引性能",
                ),
                make_msg(
                    "qq_2",
                    "group_rust",
                    SourceKind::QqNt,
                    true,
                    "qq_me",
                    "我",
                    local_ts_ms(2026, 2, 11, 1, 20, 0),
                    "SQLite 架构优化后非常流畅",
                ),
            ],
        };

        (wechat, qq)
    }

    // ------------------------------------------------------------------------
    // 1. Sentiment tests
    // ------------------------------------------------------------------------

    #[test]
    fn sentiment_positive_negative_and_neutral() {
        let pos = score_text("今天真是开心又温暖，谢谢你的支持");
        assert_eq!(pos.label, SentimentLabel::Positive);
        assert!(pos.score > 0.5);
        assert!(pos.matched_pos.contains(&"开心".to_string()));
        assert!(pos.matched_neg.is_empty());

        let neg = score_text("今天好累好难过，太糟糕了");
        assert_eq!(neg.label, SentimentLabel::Negative);
        assert!(neg.score < -0.5);
        assert!(!neg.matched_neg.is_empty());

        let neu = score_text("明天下午三点在三楼会议室开会");
        assert_eq!(neu.label, SentimentLabel::Neutral);
        assert_eq!(neu.score, 0.0);
        assert!(neu.matched_pos.is_empty());
        assert!(neu.matched_neg.is_empty());
    }

    #[test]
    fn sentiment_negation_flip_and_degree_weighting() {
        // Negation flips positive -> negative
        let like = score_text("喜欢");
        let dislike = score_text("不喜欢");
        assert_eq!(like.label, SentimentLabel::Positive);
        assert_eq!(dislike.label, SentimentLabel::Negative);
        assert!(dislike.score < 0.0);
        assert!(dislike.matched_neg.contains(&"喜欢".to_string()));

        // Negation flips negative -> positive
        let sad = score_text("难过");
        let not_sad = score_text("不难过");
        assert_eq!(sad.label, SentimentLabel::Negative);
        assert_eq!(not_sad.label, SentimentLabel::Positive);
        assert!(not_sad.score > 0.0);

        // Degree adverb increases / attenuates magnitude
        let mild_happy = score_text("有点开心");
        let normal_happy = score_text("开心");
        let very_happy = score_text("非常开心");
        assert!(
            very_happy.score > normal_happy.score && normal_happy.score > mild_happy.score,
            "expected very ({}) > normal ({}) > mild ({})",
            very_happy.score,
            normal_happy.score,
            mild_happy.score
        );

        // Mixed sentence with degree weighting tips toward the intensified side
        let mixed = score_text("非常开心，只是有点难过");
        assert_eq!(mixed.label, SentimentLabel::Positive);
        assert!(mixed.score > 0.15);

        // Batch summary
        let summary = score_texts(["非常开心", "太糟糕了", "普通消息"]);
        assert_eq!(summary.positive, 1);
        assert_eq!(summary.negative, 1);
        assert_eq!(summary.neutral, 1);
    }

    // ------------------------------------------------------------------------
    // 2. Cross-platform AnalyticsEngine tests (in-memory IndexStore + ReadOnlySqlSandbox)
    // ------------------------------------------------------------------------

    #[test]
    fn analytics_cross_platform_in_memory_store_and_sandbox() {
        let (wechat, qq) = build_cross_platform_sources();

        // A. In-memory IndexStore
        let mut mem_store = IndexStore::open_in_memory().unwrap();
        mem_store.ingest_source(&wechat).unwrap();
        mem_store.ingest_source(&qq).unwrap();

        let engine = AnalyticsEngine::from_index_store(&mem_store).unwrap();
        verify_cross_platform_analytics(&engine);

        // B. Disk-backed IndexStore -> ReadOnlySqlSandbox (real SQL execution path)
        let dir = TempDirGuard::new("sandbox_stats");
        let db_path = dir.path().join("unified.db");
        let mut disk_store = IndexStore::open(&db_path).unwrap();
        disk_store.ingest_source(&wechat).unwrap();
        disk_store.ingest_source(&qq).unwrap();

        let sandbox = disk_store.open_readonly_sandbox().unwrap();
        let sql_engine = AnalyticsEngine::new(sandbox);
        verify_cross_platform_analytics(&sql_engine);
    }

    fn verify_cross_platform_analytics(engine: &AnalyticsEngine<'_>) {
        // Overview across both platforms
        let ov = engine.overview(None).unwrap();
        assert_eq!(ov.total_messages, 5);
        assert_eq!(ov.my_messages, 3);
        assert_eq!(ov.total_sessions, 2);
        assert_eq!(ov.total_contacts, 2);
        assert_eq!(ov.by_source.wechat, 3);
        assert_eq!(ov.by_source.qqnt, 2);
        assert!(ov.first_ts_ms.unwrap() < ov.last_ts_ms.unwrap());

        // Source-filtered overview
        let qq_ov = engine.overview(Some(SourceKind::QqNt)).unwrap();
        assert_eq!(qq_ov.total_messages, 2);
        assert_eq!(qq_ov.by_source.wechat, 0);
        assert_eq!(qq_ov.by_source.qqnt, 2);

        // Top sessions
        let top = engine.top_sessions(10, None).unwrap();
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].session_id, "wxid_alice");
        assert_eq!(top[0].message_count, 3);
        assert_eq!(top[1].session_id, "group_rust");
        assert_eq!(top[1].message_count, 2);

        // Time distribution (24 hours, 7 weekdays, 2 months: 2026-01 & 2026-02)
        let dist = engine.time_distribution(None, None).unwrap();
        assert_eq!(dist.hourly.len(), 24);
        assert_eq!(dist.weekday.len(), 7);
        assert_eq!(dist.total, 5);
        assert_eq!(dist.hourly[9].count, 2);
        assert_eq!(dist.hourly[23].count, 1);
        assert_eq!(dist.hourly[1].count, 2);
        assert_eq!(dist.monthly.len(), 2);
        assert_eq!(dist.monthly[0].month, "2026-01");
        assert_eq!(dist.monthly[0].count, 2);
        assert_eq!(dist.monthly[1].month, "2026-02");
        assert_eq!(dist.monthly[1].count, 3);

        // Keywords (CJK 2-gram + English tokens, stopwords filtered)
        let kws = engine.top_keywords(None, 10).unwrap();
        let kw_map: std::collections::HashMap<&str, u64> =
            kws.iter().map(|k| (k.word.as_str(), k.count)).collect();
        assert_eq!(kw_map.get("架构").copied(), Some(4));
        assert_eq!(kw_map.get("rust").copied(), Some(3));
        assert_eq!(kw_map.get("sqlite").copied(), Some(2));
        // Stopwords & emoji tags must not appear
        assert!(!kw_map.contains_key("今天"));
        assert!(!kw_map.contains_key("旺柴"));
    }

    // ------------------------------------------------------------------------
    // 3. Profiling & verbatim citation verification tests
    // ------------------------------------------------------------------------

    #[test]
    fn user_and_contact_profile_generation() {
        let msgs = vec![
            make_msg(
                "m1",
                "wxid_alice",
                SourceKind::WeChat,
                false,
                "wxid_alice",
                "爱丽丝",
                local_ts_ms(2026, 3, 1, 1, 0, 0),
                "这么晚还没睡吗？今天很开心",
            ),
            make_msg(
                "m2",
                "wxid_alice",
                SourceKind::WeChat,
                true,
                "wxid_me",
                "我",
                local_ts_ms(2026, 3, 1, 1, 2, 0),
                "对呀，刚写完代码，太棒了？",
            ),
            make_msg(
                "m3",
                "wxid_alice",
                SourceKind::WeChat,
                false,
                "wxid_alice",
                "爱丽丝",
                local_ts_ms(2026, 3, 1, 1, 5, 0),
                "早点休息，晚安啦哈哈",
            ),
            make_msg(
                "m4",
                "wxid_alice",
                SourceKind::WeChat,
                true,
                "wxid_me",
                "我",
                local_ts_ms(2026, 3, 2, 10, 0, 0),
                "早安！昨晚睡得很好，非常满意",
            ),
        ];

        let user = build_user_profile(&msgs);
        assert_eq!(user.total_messages, 4);
        assert_eq!(user.my_messages, 2);
        assert_eq!(user.my_share, 0.5);
        assert_eq!(user.active_days, 2);
        assert_eq!(user.rhythm.night_messages, 1);
        assert_eq!(user.rhythm.night_owl_index, 0.5);
        assert!(user.question_rate > 0.4);
        assert!(user.sentiment.avg_score > 0.0);

        let contact = build_contact_profile("wxid_alice", "爱丽丝", &msgs);
        assert_eq!(contact.total_messages, 4);
        assert_eq!(contact.my_messages, 2);
        assert_eq!(contact.their_messages, 2);
        // Conversation 1 initiated by Alice at 01:00; Conversation 2 initiated by me at next day 10:00 (>6h)
        assert_eq!(contact.reply_rhythm.initiated_by_them, 1);
        assert_eq!(contact.reply_rhythm.initiated_by_me, 1);
        assert_eq!(contact.reply_rhythm.my_avg_reply_secs, Some(120.0));
        assert_eq!(contact.reply_rhythm.their_avg_reply_secs, Some(180.0));
        assert!(contact.intimacy_score > 30.0 && contact.intimacy_score <= 100.0);
    }

    #[test]
    fn citation_verifier_accepts_verbatim_and_rejects_fabricated() {
        let real_messages = vec![
            make_msg(
                "msg_101",
                "wxid_alice",
                SourceKind::WeChat,
                true,
                "wxid_me",
                "我",
                local_ts_ms(2026, 3, 1, 22, 0, 0),
                "我更喜欢先把架构设计清楚再动手写代码",
            ),
            make_msg(
                "msg_102",
                "wxid_alice",
                SourceKind::WeChat,
                false,
                "wxid_alice",
                "爱丽丝",
                local_ts_ms(2026, 3, 1, 22, 5, 0),
                "同意，文档和测试同样重要",
            ),
        ];

        let claims = vec![
            // Valid exact substring without explicit message_id
            CitationClaim {
                dimension: "cognition".to_string(),
                claim: "倾向先设计后编码".to_string(),
                quote: "先把架构设计清楚再动手写代码".to_string(),
                message_id: None,
            },
            // Valid exact substring with matching message_id
            CitationClaim {
                dimension: "values".to_string(),
                claim: "重视工程质量".to_string(),
                quote: "文档和测试同样重要".to_string(),
                message_id: Some("msg_102".to_string()),
            },
            // Fabricated / paraphrased quote -> MUST be rejected
            CitationClaim {
                dimension: "personality".to_string(),
                claim: "习惯边写边改".to_string(),
                quote: "我一般直接开干不画架构图".to_string(),
                message_id: None,
            },
            // Valid quote text, but wrong message_id anchor -> MUST be rejected
            CitationClaim {
                dimension: "values".to_string(),
                claim: "锚点错误".to_string(),
                quote: "文档和测试同样重要".to_string(),
                message_id: Some("msg_101".to_string()),
            },
            // Empty quote -> MUST be rejected
            CitationClaim {
                dimension: "expression".to_string(),
                claim: "空引文".to_string(),
                quote: "   ".to_string(),
                message_id: None,
            },
        ];

        let report = verify_citations(&claims, &real_messages);
        assert_eq!(report.verified.len(), 2);
        assert_eq!(report.verified[0].matched_message_id, "msg_101");
        assert_eq!(report.verified[1].matched_message_id, "msg_102");

        assert_eq!(report.rejected.len(), 3);
        assert!(report.rejected.iter().all(|r| !r.reason.is_empty()));
    }

    // ------------------------------------------------------------------------
    // 4. Multi-format export & ExportState incremental tests
    // ------------------------------------------------------------------------

    #[test]
    fn export_all_four_formats_and_xss_escaping() {
        let dir = TempDirGuard::new("export_formats");
        let msgs = vec![
            make_msg(
                "e1",
                "wxid_alice",
                SourceKind::WeChat,
                false,
                "wxid_alice",
                "Alice <script>",
                local_ts_ms(2026, 4, 1, 10, 0, 0),
                "Hello <script>alert('xss')</script> & \"quotes\"",
            ),
            make_msg(
                "e2",
                "wxid_alice",
                SourceKind::WeChat,
                true,
                "wxid_me",
                "我",
                local_ts_ms(2026, 4, 1, 10, 1, 0),
                "收到, 包含逗号与\"引号\"",
            ),
        ];

        // HTML with XSS protection
        let html_path = dir.path().join("chat.html");
        let html_rep =
            export_messages(&msgs, "<b>测试会话</b>", ExportFormat::Html, &html_path).unwrap();
        assert_eq!(html_rep.exported_count, 2);
        let html = std::fs::read_to_string(&html_path).unwrap();
        assert!(html.contains("&lt;script&gt;alert(&#x27;xss&#x27;)&lt;/script&gt;"));
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("&lt;b&gt;测试会话&lt;/b&gt;"));
        assert!(html.contains("row me"));
        assert!(html.contains("row other"));

        // JSON
        let json_path = dir.path().join("chat.json");
        let json_rep = export_messages(&msgs, "测试会话", ExportFormat::Json, &json_path).unwrap();
        assert_eq!(json_rep.exported_count, 2);
        let json_val: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        assert_eq!(json_val["exported_count"], 2);
        assert_eq!(json_val["messages"].as_array().unwrap().len(), 2);

        // CSV
        let csv_path = dir.path().join("chat.csv");
        let csv_rep = export_messages(&msgs, "测试会话", ExportFormat::Csv, &csv_path).unwrap();
        assert_eq!(csv_rep.exported_count, 2);
        let csv = std::fs::read_to_string(&csv_path).unwrap();
        assert!(csv.contains("timestamp_ms,time,source,direction,sender,kind,content"));
        assert!(csv.contains("\"收到, 包含逗号与\"\"引号\"\"\""));

        // TXT
        let txt_path = dir.path().join("chat.txt");
        let txt_rep = export_messages(&msgs, "测试会话", ExportFormat::Txt, &txt_path).unwrap();
        assert_eq!(txt_rep.exported_count, 2);
        let txt = std::fs::read_to_string(&txt_path).unwrap();
        assert!(txt.contains("=== 测试会话 (2 条消息) ==="));
        assert!(txt.contains("收到, 包含逗号与\"引号\""));
    }

    #[test]
    fn export_state_persistence_and_incremental_resume() {
        let dir = TempDirGuard::new("export_state");
        let state_file = dir.path().join(".mosu-state.json");
        let txt_file = dir.path().join("alice.txt");
        let json_file = dir.path().join("alice.json");

        let t1 = local_ts_ms(2026, 4, 1, 10, 0, 0);
        let t2 = local_ts_ms(2026, 4, 1, 10, 5, 0);
        let t3 = local_ts_ms(2026, 4, 1, 10, 10, 0);

        let batch1 = vec![
            make_msg(
                "i1",
                "wxid_alice",
                SourceKind::WeChat,
                false,
                "wxid_alice",
                "爱丽丝",
                t1,
                "第一条",
            ),
            make_msg(
                "i2",
                "wxid_alice",
                SourceKind::WeChat,
                true,
                "wxid_me",
                "我",
                t2,
                "第二条",
            ),
        ];

        let mut state = ExportState::load(&state_file).unwrap();
        assert_eq!(state.last_ts_ms("wxid_alice"), None);

        let r1 = state
            .export_incremental(
                "wxid_alice",
                "爱丽丝",
                &batch1,
                ExportFormat::Txt,
                &txt_file,
            )
            .unwrap();
        assert_eq!(r1.exported_count, 2);
        assert_eq!(state.last_ts_ms("wxid_alice"), Some(t2));
        state.save(&state_file).unwrap();

        // Reload state from disk and resume with overlapping + new message
        let mut reloaded = ExportState::load(&state_file).unwrap();
        assert_eq!(reloaded.last_ts_ms("wxid_alice"), Some(t2));

        let mut batch2 = batch1.clone();
        batch2.push(make_msg(
            "i3",
            "wxid_alice",
            SourceKind::WeChat,
            false,
            "wxid_alice",
            "爱丽丝",
            t3,
            "第三条增量消息",
        ));

        let r2 = reloaded
            .export_incremental(
                "wxid_alice",
                "爱丽丝",
                &batch2,
                ExportFormat::Txt,
                &txt_file,
            )
            .unwrap();
        assert_eq!(r2.exported_count, 1);
        assert_eq!(reloaded.last_ts_ms("wxid_alice"), Some(t3));

        let txt = std::fs::read_to_string(&txt_file).unwrap();
        assert_eq!(txt.matches("第一条").count(), 1);
        assert_eq!(txt.matches("第二条").count(), 1);
        assert_eq!(txt.matches("第三条增量消息").count(), 1);

        // Re-running with no newer messages exports 0
        let r3 = reloaded
            .export_incremental(
                "wxid_alice",
                "爱丽丝",
                &batch2,
                ExportFormat::Txt,
                &txt_file,
            )
            .unwrap();
        assert_eq!(r3.exported_count, 0);

        // Also verify JSON incremental merge deduplication
        let mut json_state = ExportState::new();
        json_state
            .export_incremental("s_json", "爱丽丝", &batch1, ExportFormat::Json, &json_file)
            .unwrap();
        json_state
            .export_incremental("s_json", "爱丽丝", &batch2, ExportFormat::Json, &json_file)
            .unwrap();
        let merged_json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&json_file).unwrap()).unwrap();
        assert_eq!(merged_json["exported_count"], 3);
        assert_eq!(merged_json["messages"].as_array().unwrap().len(), 3);
    }
}

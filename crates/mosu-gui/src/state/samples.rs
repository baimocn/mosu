//! Explicit sample source for an empty or missing archive.
use super::*;
pub(crate) fn build_sample_snapshot() -> LoadedSnapshot {
    let base_ts = Local
        .with_ymd_and_hms(2026, 3, 15, 9, 30, 0)
        .single()
        .map_or(1_742_000_000_000, |dt| dt.timestamp_millis());
    let hour = 3_600_000_i64;

    let sessions = vec![
        Session {
            id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: SessionKind::Direct,
            title: "林清禾".to_string(),
            last_message_ts_ms: Some(base_ts + 14 * hour),
            last_message_preview: Some("周六下午老地方喝咖啡聊架构".to_string()),
            message_count: 5,
            unread_count: 0,
            is_pinned: true,
            is_muted: false,
            avatar: None,
        },
        Session {
            id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            kind: SessionKind::Group,
            title: "Rust 桌面研发群".to_string(),
            last_message_ts_ms: Some(base_ts + 15 * hour),
            last_message_preview: Some("Iced 0.13 Canvas 贝塞尔曲线渲染很丝滑".to_string()),
            message_count: 4,
            unread_count: 2,
            is_pinned: false,
            is_muted: false,
            avatar: None,
        },
        Session {
            id: "wxid_chen".to_string(),
            source: SourceKind::WeChat,
            kind: SessionKind::Direct,
            title: "陈明远".to_string(),
            last_message_ts_ms: Some(base_ts + 11 * hour),
            last_message_preview: Some("SQLite 只读沙箱验收通过了".to_string()),
            message_count: 3,
            unread_count: 0,
            is_pinned: false,
            is_muted: false,
            avatar: None,
        },
    ];

    let all_messages = vec![
        ChatMessage {
            id: "demo_wx_1".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts,
            is_self: false,
            sender_id: "wxid_alice".to_string(),
            sender_name: "林清禾".to_string(),
            content: "早安！今天一起梳理 Rust 跨平台桌面架构吧，非常开心".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_2".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 180_000,
            is_self: true,
            sender_id: "wxid_me".to_string(),
            sender_name: "我".to_string(),
            content: "好呀，零 WebView 纯 Rust 渲染方案已经跑通了".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_3".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 4 * hour,
            is_self: false,
            sender_id: "wxid_alice".to_string(),
            sender_name: "林清禾".to_string(),
            content: "FTS5 中文全文检索和只读 SQL 沙箱速度怎么样？".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_4".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 4 * hour + 120_000,
            is_self: true,
            sender_id: "wxid_me".to_string(),
            sender_name: "我".to_string(),
            content: "毫秒级返回，而且 SQLite Authorizer 硬件级拦截一切写入".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_5".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 14 * hour,
            is_self: false,
            sender_id: "wxid_alice".to_string(),
            sender_name: "林清禾".to_string(),
            content: "太棒了！周六下午老地方喝咖啡聊架构 [旺柴]".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_qq_1".to_string(),
            session_id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 6 * hour,
            is_self: false,
            sender_id: "qq_1001".to_string(),
            sender_name: "周星辰".to_string(),
            content: "QQ NT 和微信双源统一索引后，检索效率提升很明显".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_qq_2".to_string(),
            session_id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 12 * hour,
            is_self: true,
            sender_id: "qq_me".to_string(),
            sender_name: "我".to_string(),
            content: "是的，多代理分支树和数字反幻觉审计也接入了桌面端".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_qq_3".to_string(),
            session_id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 14 * hour + 1_200_000,
            is_self: false,
            sender_id: "qq_1002".to_string(),
            sender_name: "沈知行".to_string(),
            content: "深夜调试有点累，不过看到测试全绿非常满意".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_qq_4".to_string(),
            session_id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 15 * hour,
            is_self: true,
            sender_id: "qq_me".to_string(),
            sender_name: "我".to_string(),
            content: "Iced 0.13 Canvas 贝塞尔曲线渲染很丝滑，三端编译零依赖".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_6".to_string(),
            session_id: "wxid_chen".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 10 * hour,
            is_self: false,
            sender_id: "wxid_chen".to_string(),
            sender_name: "陈明远".to_string(),
            content: "数字分身和 IM 管家权限完全隔离，这个设计很靠谱".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_7".to_string(),
            session_id: "wxid_chen".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 10 * hour + 300_000,
            is_self: true,
            sender_id: "wxid_me".to_string(),
            sender_name: "我".to_string(),
            content: "对，外接 iLink 通道只走分身语料，绝不碰全库隐私".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_8".to_string(),
            session_id: "wxid_chen".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 11 * hour,
            is_self: false,
            sender_id: "wxid_chen".to_string(),
            sender_name: "陈明远".to_string(),
            content: "SQLite 只读沙箱验收通过了，赞！".to_string(),
            media: None,
            raw_type: 1,
        },
    ];

    // Derive every chart and counter from the same sample rows used for
    // browsing and search. Session titles come from the session directory.
    let mut report = backend::analyze_messages(&all_messages);
    for rank in &mut report.top_sessions {
        if let Some(session) = sessions
            .iter()
            .find(|s| s.id == rank.session_id && s.source == rank.source)
        {
            rank.title = session.title.clone();
        }
    }

    LoadedSnapshot {
        using_demo_fallback: true,
        report,
        sessions,
        all_messages,
        moments: backend::MomentPage {
            items: build_sample_moments(base_ts, hour),
            ..Default::default()
        },
        run_summaries: Vec::new(),
    }
}

/// Sample Moments timeline entries used when `unified_moments` has no data.
#[must_use]
pub fn build_sample_moments(base_ts: i64, hour: i64) -> Vec<Moment> {
    vec![
        Moment {
            id: "demo_sns_1".to_string(),
            source: SourceKind::WeChat,
            author_id: "wxid_alice".to_string(),
            author_name: "林清禾".to_string(),
            timestamp_ms: base_ts + 2 * hour,
            content: "周末终于把纯 Rust 原生桌面端和只读 SQL 沙箱跑通了，零 WebView 启动秒开！"
                .to_string(),
            media: Vec::new(),
            likes: vec!["我".to_string(), "陈明远".to_string(), "周星辰".to_string()],
            comments: vec![
                MomentComment {
                    author_id: "wxid_me".to_string(),
                    author_name: Some("我".to_string()),
                    content: "Authorizer 硬件级只读拦截太稳了".to_string(),
                    timestamp_ms: Some(base_ts + 2 * hour + 300_000),
                },
                MomentComment {
                    author_id: "wxid_chen".to_string(),
                    author_name: Some("陈明远".to_string()),
                    content: "下午咖啡走起！".to_string(),
                    timestamp_ms: Some(base_ts + 2 * hour + 600_000),
                },
            ],
        },
        Moment {
            id: "demo_sns_2".to_string(),
            source: SourceKind::WeChat,
            author_id: "wxid_chen".to_string(),
            author_name: "陈明远".to_string(),
            timestamp_ms: base_ts + 9 * hour,
            content: "整理了过去一年的跨平台聊天关键词分布，深夜两点依然是最有创造力的时刻。"
                .to_string(),
            media: Vec::new(),
            likes: vec!["林清禾".to_string()],
            comments: Vec::new(),
        },
    ]
}

/// Builds a rich multi-level sample [`BranchTree`] covering delivered, adopted,
/// and unsettled nodes for Canvas swimlane visualization & headless tests.
#[must_use]
#[cfg(test)]
pub fn build_sample_branch_tree() -> BranchTree {
    let mut tree = BranchTree::new();
    let root_a = tree.spawn_root("微信高频联系人聚合统计");
    let root_b = tree.spawn_root("QQ NT 深夜时段活跃分析");
    let root_c = tree.spawn_root("跨平台关键词情绪核验");

    if let Some(child_a1) = tree.spawn_child(&root_a, "排查林清禾回复节奏") {
        if let Some(node) = tree.find_mut(&child_a1) {
            node.state = BranchState::Complete;
        }
        tree.mark_delivered(&child_a1, &root_a);
    }

    if let Some(child_b1) = tree.spawn_child(&root_b, "抽取凌晨 0-6 点原文")
        && let Some(node) = tree.find_mut(&child_b1)
    {
        node.state = BranchState::Running;
    }

    for id in [&root_a, &root_b, &root_c] {
        if let Some(node) = tree.find_mut(id) {
            node.state = BranchState::Complete;
        }
    }
    tree.mark_delivered(&root_a, "main");
    tree.mark_delivered(&root_c, "main");
    let _ = tree.apply_adopt_marks(&format!("mosu-accepted: {root_a} 口径核验通过"), "main");

    tree
}

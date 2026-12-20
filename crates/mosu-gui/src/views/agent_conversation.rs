//! Continuous, durable IM Butler conversations.
//!
//! Run JSON inspection and the original evidence/audit implementation remain in
//! `agent.rs`; this module only owns conversation navigation and message flow.

use iced::widget::canvas::Canvas;
use iced::widget::{
    Column, Row, Space, button, column, container, row, scrollable, text, text_editor, text_input,
};
use iced::{Alignment, Element, Length};
use mosu_agent::{EvidenceSource, VerbatimQuote};
use mosu_ai::{TaskRecord, TaskStepStatus, Turn, TurnStatus};

use crate::SourceFilter;
use crate::backend::{AgentActionChannel, AgentActionMediaKind};
use crate::demo;
use crate::state::{
    AgentPermissionMode, Message, MosuApp, format_timestamp_ms, scope_date, scope_end_date,
    source_filter_for_scope,
};
use crate::theme::{self, DesignTokens};

fn scope_subject(app: &MosuApp, scope: &mosu_ai::Scope) -> Option<String> {
    let id = scope.session_id.as_deref()?;
    let source = source_filter_for_scope(scope).as_source_kind()?;
    app.sessions
        .iter()
        .find(|s| s.source == source && s.id == id)
        .map(|s| s.title.chars().take(30).collect())
}

fn conversation_label(app: &MosuApp, conversation: &mosu_ai::Conversation) -> String {
    if conversation.title == "新会话" {
        if let Some(name) = scope_subject(app, &conversation.scope) {
            return name;
        }
        let day = scope_date(conversation.scope.start_at_ms);
        if !day.is_empty() && day == scope_end_date(conversation.scope.end_at_ms) {
            return format!("{day} 回顾");
        }
    }
    conversation.title.clone()
}

/// One navigation item per durable conversation; legacy run JSON stays separate.
#[must_use]
pub fn context_view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    if app.demo_mode {
        return super::library::hidden(t);
    }
    let mut list = Column::new().spacing(4);
    for conversation in &app.agent_conversations {
        let active = conversation.id == app.agent_conversation_id;
        let running = app.agent_executions.contains_key(&conversation.id);
        let subtitle = if running {
            "正在生成".to_string()
        } else if conversation.draft.trim().is_empty() {
            "已保存在本机".to_string()
        } else {
            format!(
                "草稿：{}",
                conversation.draft.chars().take(18).collect::<String>()
            )
        };
        list = list.push(
            button(
                column![
                    text(conversation_label(app, conversation))
                        .size(t.font_sm)
                        .color(t.text_primary),
                    text(subtitle).size(t.font_xs).color(t.text_muted),
                ]
                .spacing(3),
            )
            .width(Length::Fill)
            .padding([9, 12])
            .style(theme::button_tool(t, active))
            .on_press(Message::SelectAgentConversation(conversation.id.clone())),
        );
    }
    column![
        row![
            text("管家会话").size(t.font_xs).color(t.text_muted),
            Space::new().width(Length::Fill),
            button(text("＋ 新建").size(t.font_xs))
                .padding([5, 8])
                .style(theme::button_secondary(t))
                .on_press(Message::NewAgentConversation),
        ]
        .padding(iced::Padding {
            top: 16.0,
            right: 12.0,
            bottom: 8.0,
            left: 12.0
        })
        .align_y(Alignment::Center),
        scrollable(list).height(Length::Fill),
        container(
            button(text("历史运行记录").size(t.font_sm))
                .width(Length::Fill)
                .padding([9, 12])
                .style(theme::button_tool(t, app.agent_legacy_runs_open))
                .on_press(Message::ToggleAgentLegacyRuns),
        )
        .padding(8),
    ]
    .height(Length::Fill)
    .into()
}

#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    if app.demo_mode {
        return super::library::hidden(t);
    }
    let mut body = Column::new().spacing(t.space_md);
    body = body.push(scope_bar(app, t));
    if app.agent_legacy_runs_open {
        body = body.push(legacy_runs(app, t));
    }
    if let Some(record) = &app.agent_legacy_record {
        let mut legacy = column![
            row![
                text("旧运行记录").size(t.font_md).color(t.text_primary),
                Space::new().width(Length::Fill),
                button(text("导出 Markdown").size(t.font_xs))
                    .style(theme::button_secondary(t))
                    .on_press(Message::ExportSelectedAgentRun),
                button(text("关闭").size(t.font_xs))
                    .padding([4, 8])
                    .style(theme::button_secondary(t))
                    .on_press(Message::CloseAgentLegacyRun),
            ],
            text(format!("问题：{}", record.question)).size(t.font_sm),
            text(&record.answer).size(t.font_sm).color(t.text_secondary),
        ]
        .spacing(8);
        for notice in &record.context_notices {
            legacy = legacy.push(text(notice).size(t.font_xs).color(t.status_warn));
        }
        body = body.push(
            container(legacy)
                .padding(t.space_md)
                .style(theme::container_elevated(t)),
        );
    }
    if app.agent_turns.is_empty() {
        let subject = scope_subject(app, &app.agent_scope);
        let heading = subject.as_ref().map_or_else(
            || "想从聊天里找回什么？".to_owned(),
            |name| format!("回顾「{name}」"),
        );
        let mut start = column![
            text(heading)
                .font(theme::display_cjk_font())
                .size(25)
                .color(t.text_primary),
            text("在同一会话里继续追问，管家会保留前文和你选定的范围。")
                .size(t.font_sm)
                .color(t.text_secondary),
        ]
        .spacing(13);
        if subject.is_some() {
            let scope = &app.agent_scope;
            let belongs = |m: &&mosu_model::Message| {
                Some(m.session_id.as_str()) == scope.session_id.as_deref()
                    && Some(m.source) == source_filter_for_scope(scope).as_source_kind()
                    && scope.start_at_ms.is_none_or(|a| m.timestamp_ms >= a)
                    && scope.end_at_ms.is_none_or(|b| m.timestamp_ms < b)
                    && m.kind == mosu_model::MessageKind::Text
                    && !m.content.trim().is_empty()
            };
            let mut excerpt: Vec<_> = app.session_messages.iter().filter(belongs).collect();
            if excerpt.is_empty() {
                excerpt = app.all_messages.iter().filter(belongs).collect();
            }
            excerpt.sort_by_key(|m| std::cmp::Reverse(m.timestamp_ms));
            if !excerpt.is_empty() {
                start = start.push(
                    text("本机预览   ·   点击查看原文")
                        .size(t.font_xs)
                        .color(t.text_muted),
                );
            }
            for m in excerpt.into_iter().take(3) {
                let name = if m.is_self { "我" } else { &m.sender_name };
                start = start.push(
                    button(
                        column![
                            text(format!(
                                "{}   {}",
                                name,
                                format_timestamp_ms(m.timestamp_ms)
                            ))
                            .size(t.font_xs)
                            .color(t.text_muted),
                            text(
                                m.content
                                    .chars()
                                    .take(90)
                                    .collect::<String>()
                                    .replace('\n', " ")
                            )
                            .size(t.font_sm)
                            .color(t.text_primary)
                        ]
                        .spacing(6),
                    )
                    .padding([10, 14])
                    .width(Length::Fill)
                    .style(theme::button_secondary(t))
                    .on_press(crate::state::library::Clip::from_message(m).open()),
                );
            }
        }
        if app.agent_question.trim().is_empty() {
            for (title, description, prompt) in [
                (
                    "跟进待办",
                    "提取未完成的事项和负责人",
                    "最近讨论了哪些还没有完成的事情？请列出负责人、时间和原文依据。",
                ),
                (
                    "回顾决定",
                    "按时间还原讨论经过",
                    "按时间整理最近一次讨论，从最初提议到最后的决定，标出有分歧的地方并附上原文。",
                ),
                (
                    "准备回复",
                    "根据上下文拟一份草稿",
                    "根据最近的对话总结对方的诉求，拟一段简短回复。只写草稿，无需发送。",
                ),
            ] {
                start = start.push(
                    button(
                        row![
                            text(title).size(t.font_sm).color(t.text_primary),
                            text(description).size(t.font_xs).color(t.text_muted),
                            Space::new().width(Length::Fill),
                            theme::icon("link", t.accent_primary)
                        ]
                        .spacing(14)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([11, 14])
                    .style(theme::button_secondary(t))
                    .on_press(crate::state::library::Event::UsePrompt(prompt.into()).into()),
                );
            }
        }
        body = body.push(
            container(start)
                .padding(22)
                .width(Length::Fill)
                .style(theme::container_card(t)),
        );
    }
    for turn in &app.agent_turns {
        body = body.push(turn_view(app, turn, t));
    }
    if let Some(task) = &app.agent_active_task {
        body = body.push(task_progress(app, task, t));
    }
    if let Some(error) = &app.agent_error {
        body = body.push(text(error).size(t.font_sm).color(t.status_err));
    }
    let transcript = scrollable(
        container(body)
            .width(Length::Fill)
            .max_width(980.0)
            .padding([12, 20]),
    )
    .height(Length::Fill)
    .style(theme::scroll(t));

    let details_toggle = container(
        row![
            button(
                text(if app.agent_run_details_open {
                    "收起运行详情"
                } else {
                    "运行详情"
                })
                .size(t.font_xs),
            )
            .padding([6, 10])
            .style(theme::button_tool(t, app.agent_run_details_open))
            .on_press(Message::ToggleAgentRunDetails),
            Space::new().width(Length::Fill),
            text(app.agent_stream_status.as_deref().unwrap_or("就绪"))
                .size(t.font_xs)
                .color(t.text_muted),
        ]
        .align_y(Alignment::Center),
    )
    .padding([6, 16]);
    let mut main = column![details_toggle, transcript].height(Length::Fill);
    if app.agent_run_details_open {
        main = main.push(details_panel(app, t));
    }
    if let Some(request) = &app.pending_agent_action {
        main = main.push(super::agent::approval_card(request, app.demo_mode, t));
    }
    column![main, composer(app, t)].height(Length::Fill).into()
}

fn scope_bar<'a>(app: &'a MosuApp, t: DesignTokens) -> Element<'a, Message> {
    // The summary always describes the persisted scope, not unsubmitted form edits.
    let start = scope_date(app.agent_scope.start_at_ms);
    let end = scope_end_date(app.agent_scope.end_at_ms);
    let dates = match (start.as_str(), end.as_str()) {
        ("", "") => "全部日期".to_owned(),
        (a, "") => format!("自 {a} 起"),
        ("", b) => format!("截至 {b}"),
        (a, b) if a == b => a.to_owned(),
        (a, b) => format!("{a} 至 {b}"),
    };
    let subject = scope_subject(app, &app.agent_scope).unwrap_or_else(|| {
        if app.agent_scope.session_id.is_some() {
            "指定会话（当前索引未找到）".into()
        } else {
            "全部会话".into()
        }
    });
    let summary = format!(
        "下一轮范围   {}  ·  {subject}  ·  {dates}",
        source_filter_for_scope(&app.agent_scope).label()
    );
    let mut card = column![
        row![
            text(summary)
                .size(t.font_xs)
                .color(t.text_secondary)
                .width(Length::Fill),
            button(
                text(if app.agent_scope_editor_open {
                    "收起范围"
                } else {
                    "查看 / 修正"
                })
                .size(t.font_xs),
            )
            .padding([5, 9])
            .style(theme::button_secondary(t))
            .on_press(Message::ToggleAgentScopeEditor),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(8);
    if app.agent_scope_editor_open {
        let mut sources = Row::new().spacing(5);
        for source in [SourceFilter::All, SourceFilter::WeChat, SourceFilter::QqNt] {
            sources = sources.push(
                button(text(source.label()).size(t.font_xs))
                    .padding([5, 8])
                    .style(theme::button_chip(t, app.agent_scope_source == source))
                    .on_press(Message::AgentScopeSourceChanged(source)),
            );
        }
        card = card.push(sources);
        card = card.push(
            text_input("会话 ID（限定会话时必填）", &app.agent_scope_session_input)
                .on_input(Message::AgentScopeSessionChanged)
                .padding(7)
                .size(t.font_sm)
                .style(theme::text_input_style(t)),
        );
        card = card.push(
            row![
                text_input("开始 YYYY-MM-DD", &app.agent_scope_start_input)
                    .on_input(Message::AgentScopeStartChanged)
                    .padding(7)
                    .size(t.font_sm)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                text_input("结束 YYYY-MM-DD（含当天）", &app.agent_scope_end_input)
                    .on_input(Message::AgentScopeEndChanged)
                    .padding(7)
                    .size(t.font_sm)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
            ]
            .spacing(8),
        );
        card = card.push(
            row![
                button(text("保存范围").size(t.font_xs))
                    .padding([6, 10])
                    .style(theme::button_primary(t))
                    .on_press(Message::ApplyAgentScope),
                button(text("清除日期").size(t.font_xs))
                    .padding([6, 10])
                    .style(theme::button_secondary(t))
                    .on_press(Message::ClearAgentScopeDates),
                button(text("全部数据").size(t.font_xs))
                    .padding([6, 10])
                    .style(theme::button_secondary(t))
                    .on_press(Message::ClearAgentScope),
            ]
            .spacing(7),
        );
        if let Some(error) = &app.agent_scope_error {
            card = card.push(text(error).size(t.font_xs).color(t.status_err));
        }
    }
    container(card)
        .padding(10)
        .style(theme::container_elevated(t))
        .into()
}

fn task_progress<'a>(
    app: &'a MosuApp,
    task: &'a TaskRecord,
    t: DesignTokens,
) -> Element<'a, Message> {
    let total = task.steps.len();
    let done = task
        .steps
        .iter()
        .filter(|step| step.status == TaskStepStatus::Done)
        .count();
    let (label, color) = match task.status {
        mosu_ai::TaskStatus::Completed => ("已完成", t.status_ok),
        mosu_ai::TaskStatus::Running => ("进行中", t.status_warn),
        mosu_ai::TaskStatus::Stopped => ("已停止，可重试继续", t.text_muted),
        mosu_ai::TaskStatus::Interrupted => ("中断，可重试继续", t.status_warn),
        mosu_ai::TaskStatus::Failed => ("失败，可重试继续", t.status_err),
        mosu_ai::TaskStatus::Pending => ("待开始", t.text_muted),
    };
    let mut card = column![
        row![
            text("当前任务").size(t.font_sm).color(t.text_primary),
            Space::new().width(Length::Fill),
            text(format!("{done}/{total} 步"))
                .size(t.font_xs)
                .color(t.text_muted),
            text(label).size(t.font_xs).color(color),
        ]
        .align_y(Alignment::Center)
        .spacing(8),
    ]
    .spacing(5);
    for step in &task.steps {
        let (icon, scolor) = match step.status {
            TaskStepStatus::Done => ("✔", t.status_ok),
            TaskStepStatus::Doing => ("▶", t.status_warn),
            TaskStepStatus::Failed => ("✖", t.status_err),
            TaskStepStatus::Skipped => ("—", t.text_muted),
            TaskStepStatus::Todo => ("○", t.text_muted),
        };
        card = card.push(
            row![
                text(icon).size(t.font_xs).color(scolor),
                text(format!("{}. {}", step.index + 1, step.title))
                    .size(t.font_xs)
                    .color(t.text_secondary),
            ]
            .spacing(6),
        );
    }
    // Surface the delivered result (or failure reason) right in the task card so the
    // current outcome is visible without expanding any drawer.
    if let Some(delivery) = task
        .delivery
        .as_ref()
        .filter(|text| !text.trim().is_empty())
    {
        card = card.push(
            container(
                column![
                    text("最终结果").size(t.font_xs).color(t.status_ok),
                    text(demo::mask_content(delivery, app.demo_mode))
                        .size(t.font_sm)
                        .color(t.text_primary),
                ]
                .spacing(3),
            )
            .padding([7, 9])
            .style(theme::container_quote(t)),
        );
    }
    if let Some(error) = &task.error {
        card = card.push(text(error).size(t.font_xs).color(t.status_err));
    }
    container(card)
        .padding(t.space_md)
        .width(Length::Fill)
        .style(theme::container_elevated(t))
        .into()
}

fn turn_view<'a>(app: &'a MosuApp, turn: &'a Turn, t: DesignTokens) -> Element<'a, Message> {
    let (status, color) = match turn.status {
        TurnStatus::InProgress => ("生成中", t.status_warn),
        TurnStatus::Completed => ("已完成", t.status_ok),
        TurnStatus::Stopped => ("已停止", t.text_muted),
        TurnStatus::Failed => ("失败", t.status_err),
        TurnStatus::Interrupted => ("中断，已恢复", t.status_warn),
    };
    let assistant = if turn.assistant_text.is_empty() {
        match turn.status {
            TurnStatus::InProgress => "正在生成…",
            TurnStatus::Failed | TurnStatus::Interrupted => "本轮没有完整回答，可重试。",
            _ => "本轮没有文本回答。",
        }
    } else {
        &turn.assistant_text
    };
    let mut assistant_card = column![
        row![
            text("IM 管家").size(t.font_xs).color(t.text_muted),
            Space::new().width(Length::Fill),
            text(status).size(t.font_xs).color(color)
        ],
        text(assistant).size(t.font_sm).color(t.text_primary),
    ]
    .spacing(7);
    if turn.status == TurnStatus::Completed && !turn.assistant_text.trim().is_empty() {
        assistant_card = assistant_card.push(
            button(text(format!("追加到 {} 日记草稿", app.library.date)).size(t.font_xs))
                .padding([5, 10])
                .style(theme::button_secondary(t))
                .on_press(crate::state::library::Event::AddAnswer(turn.id.clone()).into()),
        );
    }
    if let Some(error) = &turn.error {
        assistant_card = assistant_card.push(text(error).size(t.font_xs).color(t.status_err));
    }
    if !turn.context_notices.is_empty() {
        let mut notices = column![].spacing(3);
        for notice in &turn.context_notices {
            notices = notices.push(text(notice).size(t.font_xs).color(t.status_warn));
        }
        assistant_card = assistant_card.push(
            container(notices)
                .padding([6, 8])
                .style(theme::container_bubble_other(t)),
        );
    }
    // On-demand evidence / source drawer. Only turns backed by a persisted run
    // can offer it; the drawer is collapsed by default to keep the transcript primary.
    if turn.run_id.is_some() {
        let open = app.agent_turn_detail_open.contains(&turn.id);
        let hint = app.agent_turn_runs.get(&turn.id).map_or_else(
            || "展开查看证据与原文".to_string(),
            |record| {
                let quotes = record
                    .evidence
                    .iter()
                    .map(|evidence| evidence.verbatim_quotes.len())
                    .sum::<usize>();
                if quotes > 0 {
                    format!("{} 项证据 · {} 条原文", record.evidence.len(), quotes)
                } else {
                    format!("{} 项证据", record.evidence.len())
                }
            },
        );
        assistant_card = assistant_card.push(
            button(
                row![
                    theme::icon("panel", t.text_secondary),
                    text(if open {
                        "收起证据与来源"
                    } else {
                        "证据与来源"
                    })
                    .size(t.font_xs)
                    .color(t.text_primary),
                    Space::new().width(Length::Fill),
                    text(hint).size(t.font_xs).color(t.text_muted),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([6, 9])
            .style(theme::button_tool(t, open))
            .on_press(Message::ToggleAgentTurnDetail(turn.id.clone())),
        );
        if open {
            assistant_card = assistant_card.push(turn_evidence(app, turn, t));
        }
    }
    if matches!(
        turn.status,
        TurnStatus::Failed | TurnStatus::Interrupted | TurnStatus::Stopped
    ) {
        assistant_card = assistant_card.push(
            button(text("重试本轮").size(t.font_xs))
                .padding([5, 9])
                .style(theme::button_secondary(t))
                .on_press(Message::RetryAgentTurn(turn.id.clone())),
        );
    }
    column![
        container(
            text(&turn.user_text)
                .size(t.font_sm)
                .color(t.bubble_self_text)
        )
        .padding([10, 14])
        .style(theme::container_bubble_self(t)),
        container(assistant_card)
            .padding([10, 14])
            .style(theme::container_bubble_other(t)),
    ]
    .spacing(8)
    .into()
}

fn truncate_chars(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        value.to_string()
    } else {
        format!("{}…", value.chars().take(max).collect::<String>())
    }
}

const fn evidence_source_label(source: EvidenceSource) -> &'static str {
    match source {
        EvidenceSource::DbComputed => "统计",
        EvidenceSource::Verbatim => "原文",
        EvidenceSource::SubagentRelay => "子代理转述",
        EvidenceSource::ModelClaim => "模型推断",
    }
}

fn evidence_source_color(source: EvidenceSource, t: DesignTokens) -> iced::Color {
    match source {
        EvidenceSource::DbComputed | EvidenceSource::Verbatim => t.status_ok,
        EvidenceSource::SubagentRelay => t.status_warn,
        EvidenceSource::ModelClaim => t.status_err,
    }
}

fn quote_row<'a>(
    quote: &'a VerbatimQuote,
    demo_mode: bool,
    t: DesignTokens,
) -> Element<'a, Message> {
    row![
        column![
            text(format!(
                "{} · {}",
                quote.sender_name,
                format_timestamp_ms(quote.timestamp_ms)
            ))
            .size(t.font_xs)
            .color(t.text_muted),
            text(demo::mask_content(&quote.content, demo_mode))
                .size(t.font_xs)
                .color(t.text_secondary),
        ]
        .spacing(2)
        .width(Length::Fill),
        button(text("跳到原文").size(t.font_xs))
            .padding([4, 8])
            .style(theme::button_secondary(t))
            .on_press(Message::OpenAgentEvidence {
                session_id: quote.session_id.clone(),
                source: quote.source,
                message_id: quote.message_id.clone(),
            }),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .padding([4, 6])
    .into()
}

fn turn_evidence<'a>(app: &'a MosuApp, turn: &'a Turn, t: DesignTokens) -> Element<'a, Message> {
    let mut card = column![].spacing(6);
    if let Some(error) = app.agent_turn_run_errors.get(&turn.id) {
        card = card.push(text(error).size(t.font_xs).color(t.status_err));
        return container(card)
            .padding([6, 8])
            .width(Length::Fill)
            .style(theme::container_bubble_other(t))
            .into();
    }
    let Some(record) = app.agent_turn_runs.get(&turn.id) else {
        return container(
            text("正在读取运行记录…")
                .size(t.font_xs)
                .color(t.text_muted),
        )
        .padding([6, 8])
        .width(Length::Fill)
        .style(theme::container_bubble_other(t))
        .into();
    };
    if !record.steps.is_empty() {
        card = card.push(text("工具与阶段").size(t.font_xs).color(t.text_muted));
        let mut steps = column![].spacing(2);
        for step in record.steps.iter().take(16) {
            let (mark, mark_color) = if step.ok {
                ("✔", t.status_ok)
            } else {
                ("✖", t.status_err)
            };
            steps = steps.push(
                row![
                    text(mark).size(t.font_xs).color(mark_color),
                    text(format!(
                        "#{} {} · {}",
                        step.index + 1,
                        step.tool,
                        truncate_chars(&step.summary, 90)
                    ))
                    .size(t.font_xs)
                    .color(t.text_secondary),
                    Space::new().width(Length::Fill),
                    text(format!("{}ms", step.elapsed_ms))
                        .size(t.font_xs)
                        .color(t.text_muted),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        card = card.push(steps);
    }
    if record.evidence.is_empty() {
        card = card.push(
            text("本轮没有可回放的证据")
                .size(t.font_xs)
                .color(t.text_muted),
        );
    } else {
        card = card.push(
            text(format!("证据与原文（{} 项）", record.evidence.len()))
                .size(t.font_xs)
                .color(t.text_muted),
        );
        for evidence in record.evidence.iter().take(12) {
            let source_color = evidence_source_color(evidence.source, t);
            let mut block = column![
                row![
                    text(evidence_source_label(evidence.source))
                        .size(t.font_xs)
                        .color(source_color),
                    text(evidence.id.clone())
                        .size(t.font_xs)
                        .color(t.text_muted),
                ]
                .spacing(6),
                text(demo::mask_content(&evidence.summary, app.demo_mode))
                    .size(t.font_xs)
                    .color(t.text_primary),
            ]
            .spacing(3);
            for quote in evidence.verbatim_quotes.iter().take(4) {
                block = block.push(quote_row(quote, app.demo_mode, t));
            }
            card = card.push(
                container(block)
                    .padding([6, 8])
                    .style(theme::container_elevated(t)),
            );
        }
        if !record.number_audit.unverified.is_empty() {
            card = card.push(
                text(format!(
                    "未验证数字：{}",
                    record.number_audit.unverified.join("、")
                ))
                .size(t.font_xs)
                .color(t.status_warn),
            );
        }
    }
    container(card)
        .padding([6, 8])
        .width(Length::Fill)
        .style(theme::container_bubble_other(t))
        .into()
}

fn composer<'a>(app: &'a MosuApp, t: DesignTokens) -> Element<'a, Message> {
    let action: Element<'a, Message> = if app.agent_loading {
        button(text("停止生成").size(t.font_sm))
            .padding([10, 14])
            .style(theme::button_secondary(t))
            .on_press(Message::StopAgent)
            .into()
    } else {
        button(text("发送").size(t.font_sm))
            .padding([10, 14])
            .style(theme::button_primary(t))
            .on_press(Message::AskAgent)
            .into()
    };
    container(
        column![
            row![
                text_editor(&app.agent_draft_content)
                    .placeholder("输入问题，或在这里继续追问…")
                    .on_action(Message::AgentDraftEdited)
                    .height(Length::Fixed(64.0)),
                action,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text("草稿按会话自动保存 · 切换会话不会停止后台轮次")
                .size(t.font_xs)
                .color(t.text_muted),
        ]
        .spacing(5),
    )
    .padding([9, 16])
    .style(theme::container_surface(t))
    .into()
}

fn legacy_runs<'a>(app: &MosuApp, t: DesignTokens) -> Element<'a, Message> {
    let mut list = Column::new().spacing(5);
    for run in &app.run_summaries {
        list = list.push(
            button(text(format!("{} · {:?}", run.question, run.status)).size(t.font_xs))
                .width(Length::Fill)
                .padding([7, 9])
                .style(theme::button_secondary(t))
                .on_press(Message::LoadRunRecord(run.id.clone())),
        );
    }
    if app.run_summaries.is_empty() {
        list = list.push(text("暂无旧运行记录").size(t.font_xs).color(t.text_muted));
    }
    container(scrollable(list).height(Length::Fixed(130.0)))
        .padding(10)
        .style(theme::container_card(t))
        .into()
}

fn details_panel<'a>(app: &'a MosuApp, t: DesignTokens) -> Element<'a, Message> {
    let sql = container(
        column![
            text("只读 SQL（不修改聊天索引）").size(t.font_sm),
            row![
                text_input("SELECT …", &app.sql_input)
                    .on_input(Message::SqlInputChanged)
                    .padding(7)
                    .size(t.font_xs)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                button(text("执行").size(t.font_xs))
                    .padding([7, 10])
                    .style(theme::button_secondary(t))
                    .on_press(Message::ExecuteSql),
            ]
            .spacing(7),
            text(app.sql_error.clone().unwrap_or_else(|| {
                app.sql_result.as_ref().map_or("尚未执行".to_string(), |r| {
                    format!("{} 行 · {} 列", r.row_count, r.columns.len())
                })
            }))
            .size(t.font_xs)
            .color(t.text_muted),
        ]
        .spacing(6),
    )
    .padding(10)
    .style(theme::container_card(t));
    let audit = container(
        column![
            text("数字审计与五环节契约").size(t.font_sm),
            text(format!(
                "主证据 {} · 转述 {} · 未验证 {} · 契约 {}",
                app.number_audit.primary_verified.len(),
                app.number_audit.relayed.len(),
                app.number_audit.unverified.len(),
                app.contract_report
                    .as_ref()
                    .map_or("未生成", |c| if c.ok_to_proceed {
                        "通过"
                    } else {
                        "拦截"
                    })
            ))
            .size(t.font_xs)
            .color(t.text_muted),
        ]
        .spacing(6),
    )
    .padding(10)
    .style(theme::container_card(t));
    let memories = container(
        column![
            text("记忆候选（需人工确认）").size(t.font_sm),
            row![
                text_input("添加候选", &app.memory_input)
                    .on_input(Message::MemoryInputChanged)
                    .padding(7)
                    .size(t.font_xs)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                button(text("保存").size(t.font_xs))
                    .padding([7, 9])
                    .style(theme::button_secondary(t))
                    .on_press(Message::AddMemoryCandidate),
                button(text("刷新").size(t.font_xs))
                    .padding([7, 9])
                    .style(theme::button_secondary(t))
                    .on_press(Message::RefreshMemories),
            ]
            .spacing(6),
            Column::from_iter(app.memory_candidates.iter().take(4).map(|memory| {
                row![
                    text(&memory.content).size(t.font_xs).width(Length::Fill),
                    button(text("确认").size(t.font_xs))
                        .padding([4, 7])
                        .style(theme::button_secondary(t))
                        .on_press(Message::ApproveMemory(memory.id)),
                    button(text("删除").size(t.font_xs))
                        .padding([4, 7])
                        .style(theme::button_secondary(t))
                        .on_press(Message::DeleteMemoryCandidate(memory.id)),
                ]
                .spacing(5)
                .into()
            })),
        ]
        .spacing(6),
    )
    .padding(10)
    .style(theme::container_card(t));
    let mut channels = Row::new().spacing(5);
    for channel in [
        AgentActionChannel::OneBotQq,
        AgentActionChannel::ILinkWeChat,
    ] {
        channels = channels.push(
            button(text(channel.label()).size(t.font_xs))
                .padding([5, 8])
                .style(theme::button_chip(t, app.agent_action_channel == channel))
                .on_press(Message::AgentActionChannelChanged(channel)),
        );
    }
    let mut media = Row::new().spacing(5);
    for kind in [
        AgentActionMediaKind::TextOnly,
        AgentActionMediaKind::Image,
        AgentActionMediaKind::File,
    ] {
        media = media.push(
            button(text(kind.label()).size(t.font_xs))
                .padding([5, 8])
                .style(theme::button_chip(t, app.agent_action_media_kind == kind))
                .on_press(Message::AgentActionMediaKindChanged(kind)),
        );
    }
    let mut permissions = Row::new().spacing(5);
    for mode in [
        AgentPermissionMode::AskEveryTime,
        AgentPermissionMode::SessionAllow,
        AgentPermissionMode::FullAllow,
    ] {
        permissions = permissions.push(
            button(text(mode.label()).size(t.font_xs))
                .padding([5, 8])
                .style(theme::button_chip(t, app.agent_permission_mode == mode))
                .on_press(Message::AgentPermissionChanged(mode)),
        );
    }
    let mut action_fields = column![channels, media, permissions].spacing(6);
    if app.agent_action_media_kind != AgentActionMediaKind::TextOnly {
        action_fields = action_fields.push(
            text_input("本地图片/文件绝对路径", &app.agent_action_media_path)
                .on_input(Message::AgentActionMediaPathChanged)
                .padding(7)
                .size(t.font_xs)
                .style(theme::text_input_style(t)),
        );
    }
    if app.agent_action_channel == AgentActionChannel::OneBotQq {
        action_fields = action_fields.push(
            row![
                text_input("OneBot WebSocket URL", &app.onebot_ws_url)
                    .on_input(Message::OneBotUrlChanged)
                    .padding(7)
                    .size(t.font_xs)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                text_input("Access Token", &app.onebot_access_token)
                    .secure(true)
                    .on_input(Message::OneBotTokenChanged)
                    .padding(7)
                    .size(t.font_xs)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
            ]
            .spacing(6),
        );
    }
    let actions = container(
        column![
            text("外部动作（审批后执行，不写入聊天索引）").size(t.font_sm),
            action_fields,
            row![
                text_input("目标", &app.agent_action_target)
                    .on_input(Message::AgentActionTargetChanged)
                    .padding(7)
                    .size(t.font_xs)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                text_input("正文", &app.agent_action_text)
                    .on_input(Message::AgentActionTextChanged)
                    .padding(7)
                    .size(t.font_xs)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                button(text("准备执行").size(t.font_xs))
                    .padding([7, 9])
                    .style(theme::button_secondary(t))
                    .on_press(Message::PrepareAgentAction),
            ]
            .spacing(6),
            text(
                app.agent_action_status
                    .as_deref()
                    .unwrap_or("动作需审批；iLink 仅支持已有 context_token 的联系人。",)
            )
            .size(t.font_xs)
            .color(t.text_muted),
        ]
        .spacing(6),
    )
    .padding(10)
    .style(theme::container_card(t));
    let sql_rows: Element<'_, Message> = app.sql_result.as_ref().map_or_else(
        || text("").size(t.font_xs).into(),
        |result| {
            let mut table = Column::new().spacing(3);
            table = table.push(text(result.columns.join(" | ")).size(t.font_xs));
            for values in result.rows.iter().take(20) {
                table = table.push(
                    text(
                        values
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(" | "),
                    )
                    .size(t.font_xs)
                    .color(t.text_secondary),
                );
            }
            container(table)
                .padding(10)
                .style(theme::container_card(t))
                .into()
        },
    );
    let tree = container(
        Canvas::new(super::agent::BranchTreeCanvas {
            tree: app.branch_tree.clone(),
            demo_mode: app.demo_mode,
            tokens: t,
        })
        .width(Length::Fill)
        .height(Length::Fixed(220.0)),
    )
    .style(theme::container_card(t));
    container(scrollable(
        column![sql, sql_rows, tree, audit, memories, actions].spacing(8),
    ))
    .height(Length::Fixed(250.0))
    .padding([8, 16])
    .style(theme::container_elevated(t))
    .into()
}

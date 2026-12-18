//! IM Butler Agent view:
//! - Natural-language Q&A input
//! - Unrestricted Read-Only SQL Sandbox panel (live table output + Authorizer denial alert)
//! - `iced::widget::canvas` multi-agent branch tree swimlanes & cubic Bezier curves
//! - Pooled number anti-hallucination audit & 5-stage contract badges
//! - `~/.mosu/runs/` history list

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{
    Column, Row, Space, button, column, container, row, scrollable, text, text_input,
};
use iced::{Alignment, Color, Element, Length, Pixels, Point, Rectangle, Renderer, Theme};
use mosu_agent::{BranchNode, BranchTree};

use crate::backend::{AgentActionChannel, AgentActionMediaKind};
use crate::demo;
use crate::state::{AgentPermissionMode, Message, MosuApp};
use crate::theme::{self, DesignTokens};

pub use super::agent_conversation::{context_view, view};

/// Flattened layout node computed from a [`BranchTree`] for Canvas rendering
/// and headless unit-test verification.
#[derive(Debug, Clone, PartialEq)]
pub struct BranchRenderNode {
    pub id: String,
    pub goal: String,
    pub lane: usize,
    pub depth: usize,
    pub parent_index: Option<usize>,
    pub delivered: bool,
    pub adopted: bool,
    pub settled: bool,
    pub x: f32,
    pub y: f32,
}

/// Computes deterministic swimlane coordinates for every node in `tree`.
#[must_use]
pub fn layout_branch_tree(tree: &BranchTree, width: f32, height: f32) -> Vec<BranchRenderNode> {
    let settlement = tree.settlement_report();
    let mut nodes = Vec::new();

    fn walk(
        node: &BranchNode,
        parent_idx: Option<usize>,
        settled_ids: &[String],
        out: &mut Vec<BranchRenderNode>,
    ) {
        let idx = out.len();
        out.push(BranchRenderNode {
            id: node.id.clone(),
            goal: node.goal.clone(),
            lane: node.lane,
            depth: node.depth,
            parent_index: parent_idx,
            delivered: node.delivered,
            adopted: node.adopted,
            settled: settled_ids.iter().any(|id| id == &node.id),
            x: 0.0,
            y: 0.0,
        });
        for child in &node.children {
            walk(child, Some(idx), settled_ids, out);
        }
    }

    for root in &tree.roots {
        walk(root, None, &settlement.settled_ids, &mut nodes);
    }

    if nodes.is_empty() {
        return nodes;
    }

    let max_depth = nodes.iter().map(|n| n.depth).max().unwrap_or(0).max(1);
    let max_lane = nodes.iter().map(|n| n.lane).max().unwrap_or(0);
    let lane_count = (max_lane + 1).max(1);

    let pad_x = 90.0_f32;
    let pad_y = 38.0_f32;
    let usable_w = (width - pad_x * 2.0).max(120.0);
    let usable_h = (height - pad_y * 2.0).max(80.0);

    let step_x = usable_w / (max_depth as f32 + 1.0);
    let step_y = if lane_count > 1 {
        usable_h / (lane_count as f32 - 1.0)
    } else {
        0.0
    };

    // Track per-(lane, depth) sibling offsets so children on the same lane do not overlap.
    let mut slot_counts = std::collections::HashMap::<(usize, usize), usize>::new();
    for item in &mut nodes {
        let count = slot_counts.entry((item.lane, item.depth)).or_insert(0);
        let sibling_offset = (*count as f32) * 26.0;
        *count += 1;

        item.x = pad_x + (item.depth as f32 + 1.0) * step_x;
        item.y = pad_y + (item.lane as f32) * step_y + sibling_offset;
    }

    nodes
}

/// Renders the IM Butler Agent workbench view.
#[allow(dead_code)]
#[must_use]
fn legacy_view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let user_bubble = container(
        column![
            text("你").size(t.font_xs).color(t.text_muted),
            text(demo::mask_content(&app.agent_question, app.demo_mode))
                .size(t.font_sm)
                .color(t.text_primary),
        ]
        .spacing(3)
        .max_width(640.0),
    )
    .padding([9, 12])
    .style(theme::container_elevated(t));
    let mut conversation = column![
        container(user_bubble)
            .width(Length::Fill)
            .align_x(Alignment::End),
        row![
            theme::icon("spark", t.accent_primary),
            text("IM 管家").size(t.font_sm).color(t.text_primary),
            text("全库只读取证").size(t.font_xs).color(t.text_muted),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    ]
    .spacing(10);

    if let Some(err) = &app.agent_error {
        conversation = conversation.push(
            container(text(err).size(t.font_xs).color(t.status_warn))
                .width(Length::Fill)
                .padding(t.space_sm)
                .style(theme::container_badge(
                    Color {
                        a: 0.14,
                        ..t.status_warn
                    },
                    t.status_warn,
                    t.radius_sm,
                )),
        );
    }

    if app.agent_answer.is_empty() && app.agent_loading {
        conversation = conversation.push(
            text(
                app.agent_stream_status
                    .as_deref()
                    .unwrap_or("正在读取证据并组织回答…"),
            )
            .size(t.font_sm)
            .color(t.text_muted),
        );
    } else {
        conversation = conversation.push(
            text(demo::mask_content(&app.agent_answer, app.demo_mode))
                .size(t.font_md)
                .color(t.text_primary),
        );
    }
    if let Some(status) = &app.agent_stream_status {
        conversation = conversation.push(text(status).size(t.font_xs).color(t.text_muted));
    }
    if !app.agent_reasoning.trim().is_empty() {
        conversation = conversation.push(
            container(
                text(format!(
                    "推理/思考流：{}",
                    demo::mask_content(&app.agent_reasoning, app.demo_mode)
                ))
                .size(t.font_xs)
                .color(t.text_muted),
            )
            .width(Length::Fill)
            .padding([8, 10])
            .style(theme::container_quote(t)),
        );
    }

    // 2. Unrestricted Read-Only SQL Sandbox panel
    let sql_presets = row![
        button(text("按平台统计").size(t.font_xs))
            .padding([4, 10])
            .style(theme::button_secondary(t))
            .on_press(Message::SelectSqlPreset(
                "SELECT source, COUNT(*) AS msg_count FROM unified_messages GROUP BY source ORDER BY msg_count DESC".to_string()
            )),
        button(text("会话 Top 10").size(t.font_xs))
            .padding([4, 10])
            .style(theme::button_secondary(t))
            .on_press(Message::SelectSqlPreset(
                "SELECT source, title, message_count FROM unified_sessions ORDER BY message_count DESC LIMIT 10".to_string()
            )),
        button(text("测试写入拦截 (DELETE)").size(t.font_xs))
            .padding([4, 10])
            .style(theme::button_secondary(t))
            .on_press(Message::SelectSqlPreset(
                "DELETE FROM unified_messages".to_string()
            )),
    ]
    .spacing(t.space_xs);

    let sql_output: Element<'_, Message> = if let Some(err) = &app.sql_error {
        container(text(err).size(t.font_sm).color(t.status_err))
            .width(Length::Fill)
            .padding(t.space_sm)
            .style(theme::container_badge(
                Color {
                    a: 0.14,
                    ..t.status_err
                },
                t.status_err,
                t.radius_sm,
            ))
            .into()
    } else if let Some(res) = &app.sql_result {
        let mut table = Column::new().spacing(4);
        let mut header = Row::new().spacing(t.space_md);
        for col_name in &res.columns {
            header = header.push(
                text(col_name.as_str())
                    .size(t.font_xs)
                    .color(t.accent_primary)
                    .width(Length::Fill),
            );
        }
        table = table.push(header);

        for row_vals in res.rows.iter().take(12) {
            let mut r = Row::new().spacing(t.space_md);
            for cell in row_vals {
                let rendered = match cell {
                    serde_json::Value::String(s) => demo::mask_content(s, app.demo_mode),
                    other => other.to_string(),
                };
                r = r.push(
                    text(rendered)
                        .size(t.font_xs)
                        .color(t.text_primary)
                        .width(Length::Fill),
                );
            }
            table = table.push(r);
        }

        container(
            column![
                text(format!(
                    "返回 {} 行 · 耗时 {} ms{}",
                    res.row_count,
                    res.elapsed_ms,
                    if res.truncated { " (已截断)" } else { "" }
                ))
                .size(t.font_xs)
                .color(t.status_ok),
                table,
            ]
            .spacing(t.space_xs),
        )
        .width(Length::Fill)
        .padding(t.space_sm)
        .style(theme::container_elevated(t))
        .into()
    } else {
        text("全放开只读 SQL 沙箱：任意 SELECT / JOIN / CTE 直接执行，所有写入/DDL/PRAGMA 均由 SQLite Authorizer 硬件级拒绝。")
            .size(t.font_xs)
            .color(t.text_muted)
            .into()
    };

    let sql_card = container(
        column![
            row![
                text("全放开只读 SQL 沙箱")
                    .size(t.font_md)
                    .color(t.text_primary)
                    .width(Length::Fill),
                sql_presets,
            ]
            .align_y(Alignment::Center),
            row![
                text_input("输入只读 SQL...", &app.sql_input)
                    .on_input(Message::SqlInputChanged)
                    .on_submit(Message::ExecuteSql)
                    .padding(10)
                    .size(t.font_sm)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                button(text("执行 SQL").size(t.font_sm))
                    .padding([10, 18])
                    .style(theme::button_primary(t))
                    .on_press(Message::ExecuteSql),
            ]
            .spacing(t.space_sm),
            sql_output,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 3. Multi-agent branch tree swimlane Canvas
    let settlement = app.branch_tree.settlement_report();
    let tree_canvas: Canvas<BranchTreeCanvas, Message> = Canvas::new(BranchTreeCanvas {
        tree: app.branch_tree.clone(),
        demo_mode: app.demo_mode,
        tokens: t,
    })
    .width(Length::Fill)
    .height(Length::Fixed(220.0));

    let tree_card = container(
        column![
            row![
                text("多代理分支树泳道可视化 (8 色泳道 + 贝塞尔连线)")
                    .size(t.font_md)
                    .color(t.text_primary)
                    .width(Length::Fill),
                text(format!(
                    "已结算 {} · 已采信 {} · 未结算 {}",
                    settlement.settled_ids.len(),
                    settlement.adopted_ids.len(),
                    settlement.unsettled_ids.len()
                ))
                .size(t.font_xs)
                .color(if settlement.settled {
                    t.status_ok
                } else {
                    t.status_warn
                }),
                button(text("重置示例树").size(t.font_xs))
                    .padding([4, 10])
                    .style(theme::button_secondary(t))
                    .on_press(Message::SimulateBranchTree),
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
            text("图例：实心绿环 = 已采信 (Adopted) · 实心泳道色 = 已回传 (Delivered) · 琥珀虚环 = 未结算 (Unsettled)")
                .size(t.font_xs)
                .color(t.text_muted),
            tree_canvas,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 4. Number audit & 5-stage contract badges
    let audit_row = row![
        audit_badge(
            "主证据池验证",
            app.number_audit.primary_verified.len(),
            t.status_ok,
            t
        ),
        audit_badge(
            "子代理转述 (Relayed)",
            app.number_audit.relayed.len(),
            t.status_warn,
            t
        ),
        audit_badge(
            "无出处数字 (Unverified)",
            app.number_audit.unverified.len(),
            t.status_err,
            t
        ),
    ]
    .spacing(t.space_sm);

    let mut stage_row = Row::new().spacing(t.space_xs);
    if let Some(contract) = &app.contract_report {
        for stage in &contract.stages {
            let color = if stage.ok_to_proceed {
                t.status_ok
            } else {
                t.status_err
            };
            stage_row = stage_row.push(
                container(
                    column![
                        text(&stage.label).size(t.font_xs).color(color),
                        text(format!("{:?}", stage.status))
                            .size(t.font_xs)
                            .color(t.text_muted),
                    ]
                    .spacing(2),
                )
                .width(Length::Fill)
                .padding([6, 8])
                .style(theme::container_elevated(t)),
            );
        }
    }

    let audit_card = container(
        column![
            text("数字反幻觉审计 & 五环节契约状态")
                .size(t.font_md)
                .color(t.text_primary),
            audit_row,
            stage_row,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let mut channel_row = row![text("动作通道").size(t.font_xs).color(t.text_muted)];
    for channel in [
        AgentActionChannel::OneBotQq,
        AgentActionChannel::ILinkWeChat,
    ] {
        channel_row = channel_row.push(
            button(text(channel.label()).size(t.font_xs))
                .padding([5, 10])
                .style(theme::button_chip(t, app.agent_action_channel == channel))
                .on_press(Message::AgentActionChannelChanged(channel)),
        );
    }
    let mut media_row = row![text("动作内容").size(t.font_xs).color(t.text_muted)];
    for kind in [
        AgentActionMediaKind::TextOnly,
        AgentActionMediaKind::Image,
        AgentActionMediaKind::File,
    ] {
        media_row = media_row.push(
            button(text(kind.label()).size(t.font_xs))
                .padding([5, 10])
                .style(theme::button_chip(t, app.agent_action_media_kind == kind))
                .on_press(Message::AgentActionMediaKindChanged(kind)),
        );
    }

    let target_hint = match app.agent_action_channel {
        AgentActionChannel::OneBotQq => "private:123456 或 group:987654",
        AgentActionChannel::ILinkWeChat => "iLink 联系人 user_id（需已有 context_token）",
    };
    let mut action_form = column![
        row![
            text("外部动作（审批后执行）")
                .size(t.font_md)
                .color(t.text_primary)
                .width(Length::Fill),
            channel_row,
            media_row,
        ]
        .spacing(t.space_md)
        .align_y(Alignment::Center),
        row![
            text_input(target_hint, &app.agent_action_target)
                .on_input(Message::AgentActionTargetChanged)
                .padding(8)
                .size(t.font_sm)
                .style(theme::text_input_style(t))
                .width(Length::Fill),
            text_input("消息正文（媒体可附说明）", &app.agent_action_text)
                .on_input(Message::AgentActionTextChanged)
                .padding(8)
                .size(t.font_sm)
                .style(theme::text_input_style(t))
                .width(Length::Fill),
        ]
        .spacing(t.space_sm),
    ]
    .spacing(t.space_sm);
    if app.agent_action_media_kind != AgentActionMediaKind::TextOnly {
        action_form = action_form.push(
            text_input("本地图片/文件绝对路径", &app.agent_action_media_path)
                .on_input(Message::AgentActionMediaPathChanged)
                .padding(8)
                .size(t.font_sm)
                .style(theme::text_input_style(t)),
        );
    }
    if app.agent_action_channel == AgentActionChannel::OneBotQq {
        action_form = action_form.push(
            row![
                text_input(
                    "OneBot 11 WebSocket URL（ws:// 或 wss://）",
                    &app.onebot_ws_url
                )
                .on_input(Message::OneBotUrlChanged)
                .padding(8)
                .size(t.font_sm)
                .style(theme::text_input_style(t))
                .width(Length::Fill),
                text_input("Access Token", &app.onebot_access_token)
                    .secure(true)
                    .on_input(Message::OneBotTokenChanged)
                    .padding(8)
                    .size(t.font_sm)
                    .style(theme::text_input_style(t))
                    .width(Length::Fixed(240.0)),
            ]
            .spacing(t.space_sm),
        );
    }
    let prepare_btn = if app.agent_action_loading {
        button(text("动作执行中...").size(t.font_xs))
            .padding([7, 14])
            .style(theme::button_secondary(t))
    } else {
        button(text("准备执行").size(t.font_xs))
            .padding([7, 14])
            .style(theme::button_primary(t))
            .on_press(Message::PrepareAgentAction)
    };
    action_form = action_form.push(
        row![
            prepare_btn,
            if app.pending_agent_action.is_some() {
                button(text("确认执行").size(t.font_xs))
                    .padding([7, 14])
                    .style(theme::button_primary(t))
                    .on_press(Message::ConfirmAgentAction)
            } else {
                button(text("").size(t.font_xs)).padding([7, 14])
            },
            if app.pending_agent_action.is_some() {
                button(text("取消").size(t.font_xs))
                    .padding([7, 14])
                    .style(theme::button_secondary(t))
                    .on_press(Message::CancelAgentAction)
            } else {
                button(text("").size(t.font_xs)).padding([7, 14])
            },
            text(app.agent_action_status.as_deref().unwrap_or(
                "动作不会写入 unified_messages；iLink 仅限已有最近 context_token 的联系人。"
            ))
            .size(t.font_xs)
            .color(t.text_muted),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
    );
    if !app.agent_action_audit.is_empty() {
        action_form = action_form.push(
            text(format!(
                "最近动作: {}",
                app.agent_action_audit
                    .iter()
                    .rev()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" | ")
            ))
            .size(t.font_xs)
            .color(t.text_muted),
        );
    }
    let action_card = container(action_form)
        .width(Length::Fill)
        .padding(t.space_md)
        .style(theme::container_card(t));

    let evidence = app.number_audit.primary_verified.len()
        + app.number_audit.relayed.len()
        + app.number_audit.unverified.len();
    let details_label = if app.agent_run_details_open {
        "收起运行详情"
    } else {
        "展开运行详情"
    };
    let details_toggle = container(
        row![
            button(
                row![
                    theme::icon("panel", t.text_secondary),
                    text("运行详情").size(t.font_sm).color(t.text_primary),
                    text(format!(
                        "{evidence} 项审计 · {} 个契约环节",
                        app.contract_report
                            .as_ref()
                            .map_or(0, |contract| contract.stages.len())
                    ))
                    .size(t.font_xs)
                    .color(t.text_muted),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([7, 10])
            .style(theme::button_tool(t, app.agent_run_details_open))
            .on_press(Message::ToggleAgentRunDetails),
            Space::with_width(Length::Fill),
            text(details_label).size(t.font_xs).color(t.text_muted),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([6, 16])
    .style(theme::container_canvas(t));

    let transcript = container(
        container(
            column![conversation, Space::with_height(16),]
                .width(Length::Fill)
                .max_width(900.0),
        )
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .align_x(Alignment::Center)
    .padding(iced::Padding {
        top: 20.0,
        right: 24.0,
        bottom: 12.0,
        left: 24.0,
    });

    let mut main = column![details_toggle, scrollable(transcript).height(Length::Fill),]
        .spacing(0)
        .height(Length::Fill);
    if app.agent_run_details_open {
        let panel = container(
            scrollable(column![sql_card, tree_card, audit_card, action_card,].spacing(10))
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fixed(330.0))
        .padding([10, 16])
        .style(theme::container_elevated(t));
        main = main.push(panel);
    }
    if let Some(request) = &app.pending_agent_action {
        main = main.push(approval_card(request, app.demo_mode, t));
    }

    let ask_button: Element<'_, Message> = if app.agent_loading {
        button(
            row![
                theme::icon("stop", t.text_secondary),
                text("停止").size(t.font_sm),
            ]
            .spacing(5),
        )
        .padding([9, 14])
        .style(theme::button_secondary(t))
        .on_press(Message::StopAgent)
        .into()
    } else {
        button(
            row![
                theme::icon("send", Color::WHITE),
                text("发送").size(t.font_sm),
            ]
            .spacing(5),
        )
        .padding([9, 14])
        .style(theme::button_primary(t))
        .on_press(Message::AskAgent)
        .into()
    };
    let input_row = row![
        text_input("继续追问，或粘贴新的分析任务…", &app.agent_question)
            .on_input(Message::AgentQuestionChanged)
            .on_submit_maybe((!app.agent_loading).then_some(Message::AskAgent))
            .padding([9, 6])
            .size(t.font_sm)
            .style(theme::text_input_style(t))
            .width(Length::Fill),
        ask_button,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut permission_row = row![text("权限").size(t.font_xs).color(t.text_muted)];
    for mode in [
        AgentPermissionMode::AskEveryTime,
        AgentPermissionMode::SessionAllow,
        AgentPermissionMode::FullAllow,
    ] {
        permission_row = permission_row.push(
            button(text(mode.label()).size(t.font_xs))
                .padding([4, 8])
                .style(theme::button_chip(t, app.agent_permission_mode == mode))
                .on_press(Message::AgentPermissionChanged(mode)),
        );
    }
    let model_label = format!(
        "取证 {} · 成文 {}",
        app.collect_model_input,
        if app.write_model_input.trim().is_empty() {
            "单模型"
        } else {
            app.write_model_input.as_str()
        }
    );
    let composer = container(
        column![
            input_row,
            row![
                permission_row.spacing(4).align_y(Alignment::Center),
                Space::with_width(Length::Fill),
                text(model_label).size(t.font_xs).color(t.text_muted),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(7),
    )
    .width(Length::Fill)
    .padding(iced::Padding {
        top: 9.0,
        right: 16.0,
        bottom: 10.0,
        left: 16.0,
    })
    .style(theme::container_surface(t));

    column![main, composer]
        .spacing(0)
        .height(Length::Fill)
        .into()
}

pub(super) fn approval_card(
    request: &crate::backend::AgentActionRequest,
    demo_mode: bool,
    t: DesignTokens,
) -> Element<'_, Message> {
    let media = request
        .media_path
        .as_deref()
        .map(|path| {
            format!(
                "{} · {}",
                request.media_kind.label(),
                demo::mask_path(path, demo_mode)
            )
        })
        .unwrap_or_else(|| request.media_kind.label().to_string());
    container(
        column![
            row![
                theme::icon("shield", t.status_warn),
                text("待审批外部动作").size(t.font_sm).color(t.status_warn),
                Space::with_width(Length::Fill),
                text(request.channel.label())
                    .size(t.font_xs)
                    .color(t.text_secondary),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            text(format!(
                "目标  {}",
                demo::mask_content(&request.target, demo_mode)
            ))
            .size(t.font_xs)
            .color(t.text_secondary),
            text(format!(
                "正文  {}",
                demo::mask_content(&request.text, demo_mode)
            ))
            .size(t.font_xs)
            .color(t.text_primary),
            text(format!("附件  {media}"))
                .size(t.font_xs)
                .color(t.text_muted),
            row![
                button(text("确认执行").size(t.font_xs))
                    .padding([6, 11])
                    .style(theme::button_primary(t))
                    .on_press(Message::ConfirmAgentAction),
                button(text("取消").size(t.font_xs))
                    .padding([6, 11])
                    .style(theme::button_secondary(t))
                    .on_press(Message::CancelAgentAction),
            ]
            .spacing(6),
        ]
        .spacing(5),
    )
    .width(Length::Fill)
    .padding([9, 16])
    .style(theme::container_overlay(t))
    .into()
}

#[allow(dead_code)]
fn audit_badge<'a>(
    label: &'a str,
    count: usize,
    color: Color,
    t: DesignTokens,
) -> Element<'a, Message> {
    container(
        row![
            text(label).size(t.font_xs).color(color),
            text(count.to_string())
                .size(t.font_md)
                .color(t.text_primary),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8, 12])
    .style(theme::container_elevated(t))
    .into()
}

/// Custom `iced::widget::canvas` program rendering the multi-agent branch tree
/// with 8-color swimlanes, cubic Bezier curves, and delivered/adopted/unsettled states.
pub struct BranchTreeCanvas {
    pub tree: BranchTree,
    pub demo_mode: bool,
    pub tokens: DesignTokens,
}

impl canvas::Program<Message> for BranchTreeCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let laid_out = layout_branch_tree(&self.tree, bounds.width, bounds.height);

        let root_origin = Point::new(42.0, bounds.height * 0.5);

        // Draw subtle horizontal swimlane guide lines
        let max_lane = laid_out.iter().map(|n| n.lane).max().unwrap_or(0);
        for lane in 0..=max_lane {
            if let Some(first_on_lane) = laid_out.iter().find(|n| n.lane == lane) {
                let lane_col = Color {
                    a: 0.14,
                    ..self.tokens.lane_color(lane)
                };
                let guide = Path::line(
                    Point::new(root_origin.x, first_on_lane.y),
                    Point::new(bounds.width - 16.0, first_on_lane.y),
                );
                frame.stroke(
                    &guide,
                    Stroke::default().with_color(lane_col).with_width(1.0),
                );
            }
        }

        // Draw cubic Bezier edges from Main (root_origin) or parent node -> child node
        for node in &laid_out {
            let from = node
                .parent_index
                .and_then(|pi| laid_out.get(pi))
                .map_or(root_origin, |p| Point::new(p.x, p.y));
            let to = Point::new(node.x, node.y);
            let mid_x = (from.x + to.x) * 0.5;
            let curve = Path::new(|b| {
                b.move_to(from);
                b.bezier_curve_to(Point::new(mid_x, from.y), Point::new(mid_x, to.y), to);
            });
            let stroke_color = if node.settled {
                self.tokens.lane_color(node.lane)
            } else {
                self.tokens.status_warn
            };
            frame.stroke(
                &curve,
                Stroke::default().with_color(stroke_color).with_width(2.2),
            );
        }

        // Draw Main coordinator root node
        frame.fill(&Path::circle(root_origin, 12.0), self.tokens.accent_primary);
        frame.fill_text(Text {
            content: "主代理".to_string(),
            position: Point::new(root_origin.x - 18.0, root_origin.y + 16.0),
            color: self.tokens.text_primary,
            size: Pixels(11.0),
            font: crate::theme::default_cjk_font(),
            ..Text::default()
        });

        // Draw branch nodes with distinct visual encodings for Adopted / Delivered / Unsettled
        for node in &laid_out {
            let center = Point::new(node.x, node.y);
            let lane_col = self.tokens.lane_color(node.lane);

            if node.adopted {
                // Outer green adoption halo
                frame.stroke(
                    &Path::circle(center, 12.0),
                    Stroke::default()
                        .with_color(self.tokens.status_ok)
                        .with_width(2.5),
                );
                frame.fill(&Path::circle(center, 8.0), lane_col);
            } else if node.delivered && node.settled {
                frame.fill(&Path::circle(center, 8.5), lane_col);
            } else {
                // Unsettled / in-flight ring
                frame.fill(&Path::circle(center, 8.5), self.tokens.bg_card);
                frame.stroke(
                    &Path::circle(center, 8.5),
                    Stroke::default()
                        .with_color(self.tokens.status_warn)
                        .with_width(2.5),
                );
            }

            let status_tag = if node.adopted {
                "已采信"
            } else if node.delivered {
                "已回传"
            } else {
                "未结算"
            };
            let goal_short = demo::mask_content(&node.goal, self.demo_mode);
            frame.fill_text(Text {
                content: format!("[{status_tag}] {goal_short}"),
                position: Point::new(center.x + 14.0, center.y - 7.0),
                color: self.tokens.text_primary,
                size: Pixels(11.0),
                font: crate::theme::default_cjk_font(),
                ..Text::default()
            });
        }

        vec![frame.into_geometry()]
    }
}

/// Conversation navigation, history and memory review — not another answer card.
#[allow(dead_code)]
fn legacy_context_view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let current = button(
        row![
            theme::icon("chat", t.accent_primary),
            column![
                text("新的取证分析").size(t.font_sm).color(t.text_primary),
                text("全库只读 · 已选会话")
                    .size(t.font_xs)
                    .color(t.text_muted)
            ]
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .padding([8, 16])
    .style(theme::button_nav(t, true))
    .on_press(Message::AskAgent);
    let mut runs = Column::new().spacing(2);
    for run in &app.run_summaries {
        runs = runs.push(
            button(text(demo::mask_content(&run.question, app.demo_mode)).size(t.font_xs))
                .width(Length::Fill)
                .padding([8, 16])
                .style(theme::button_nav(
                    t,
                    app.selected_run_id.as_deref() == Some(run.id.as_str()),
                ))
                .on_press(Message::LoadRunRecord(run.id.clone())),
        );
    }
    if app.run_summaries.is_empty() {
        runs = runs.push(
            container(
                text("运行记录会出现在这里")
                    .size(t.font_xs)
                    .color(t.text_muted),
            )
            .padding([8, 16]),
        );
    }
    let mut candidates = Column::new().spacing(2);
    if app.memory_candidates.is_empty() {
        candidates = candidates.push(
            container(text("暂无记忆候选").size(t.font_xs).color(t.text_muted)).padding([6, 16]),
        );
    } else {
        for candidate in app.memory_candidates.iter().take(12) {
            let action: Element<'_, Message> = if candidate.approved {
                text("已确认").size(10.0).color(t.status_ok).into()
            } else {
                button(theme::icon("check", t.status_ok))
                    .padding(5)
                    .style(theme::button_tool(t, false))
                    .on_press(Message::ApproveMemory(candidate.id))
                    .into()
            };
            candidates = candidates.push(
                row![
                    text(demo::mask_content(&candidate.content, app.demo_mode))
                        .size(t.font_xs)
                        .color(t.text_secondary)
                        .width(Length::Fill),
                    action,
                    button(theme::icon("trash", t.text_muted))
                        .padding(5)
                        .style(theme::button_tool(t, false))
                        .on_press(Message::DeleteMemoryCandidate(candidate.id)),
                ]
                .spacing(3)
                .align_y(Alignment::Start)
                .padding(iced::Padding {
                    top: 4.0,
                    right: 10.0,
                    bottom: 4.0,
                    left: 16.0,
                }),
            );
        }
    }
    let evidence = app.number_audit.primary_verified.len()
        + app.number_audit.relayed.len()
        + app.number_audit.unverified.len();
    let mut body = column![
        container(text("助手").size(t.font_lg).color(t.text_primary)).padding(iced::Padding {
            top: 16.0,
            right: 16.0,
            bottom: 8.0,
            left: 16.0
        }),
        current,
        container(text("运行记录").size(t.font_xs).color(t.text_muted)).padding(iced::Padding {
            top: 24.0,
            right: 16.0,
            bottom: 6.0,
            left: 16.0
        }),
        runs,
        container(
            row![
                text("记忆候选").size(t.font_xs).color(t.text_muted),
                Space::with_width(Length::Fill),
                button(theme::icon("refresh", t.text_muted))
                    .padding(5)
                    .style(theme::button_tool(t, false))
                    .on_press(Message::RefreshMemories),
                button(theme::icon("trash", t.text_muted))
                    .padding(5)
                    .style(theme::button_tool(t, false))
                    .on_press(Message::ClearMemories),
            ]
            .spacing(2)
            .align_y(Alignment::Center),
        )
        .padding(iced::Padding {
            top: 18.0,
            right: 10.0,
            bottom: 4.0,
            left: 16.0,
        }),
        candidates,
        container(
            row![
                text_input("添加记忆候选…", &app.memory_input)
                    .on_input(Message::MemoryInputChanged)
                    .on_submit(Message::AddMemoryCandidate)
                    .padding([6, 8])
                    .size(t.font_xs)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                button(theme::icon("plus", t.text_secondary))
                    .padding(6)
                    .style(theme::button_tool(t, false))
                    .on_press(Message::AddMemoryCandidate),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding(iced::Padding {
            top: 6.0,
            right: 10.0,
            bottom: 6.0,
            left: 16.0,
        }),
    ]
    .spacing(4);
    if let Some(status) = &app.memory_status {
        body =
            body.push(container(text(status).size(t.font_xs).color(t.text_muted)).padding([2, 16]));
    }
    body = body.push(
        container(
            text(format!("{evidence} 项数字审计 · 外部动作须审批"))
                .size(10.0)
                .color(t.text_muted),
        )
        .padding(16),
    );
    body.into()
}

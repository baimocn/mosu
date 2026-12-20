//! Digital Twin Bot & Channel view — strictly isolated from IM Butler Agent.
//!
//! Includes persona dialogue sandbox, AI-tone hard checker (`mosu-bot::StyleChecker`),
//! WeChat iLink channel heartbeat status light, and local `127.0.0.1` Dispatch status.

use iced::widget::{Column, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};

use super::components::sensitive_text;
use crate::state::{Message, MosuApp};
use crate::theme::{self, DesignTokens};

/// Renders the Digital Twin Bot & Channel management view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let isolation_banner = container(
        row![
            container(
                row![
                    theme::icon("shield", t.brand_qq),
                    text("本地调试").size(t.font_xs).color(t.brand_qq),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([3, 10])
            .style(theme::source_badge(t, t.brand_qq)),
            text("沙盒不会给联系人发消息。生成回复和提炼画像会请求模型。")
                .size(t.font_xs)
                .color(t.text_secondary),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10.0, 16.0])
    .style(theme::container_elevated(t));

    let clone_button = if app.clone_request.is_running() {
        button(text("正在提炼…").size(t.font_xs))
            .padding([7, 14])
            .style(theme::button_secondary(t))
    } else {
        button(text("提炼会话画像").size(t.font_xs))
            .padding([7, 14])
            .style(theme::button_primary(t))
            .on_press_maybe(
                (!app.demo_mode && !app.using_demo_fallback).then_some(Message::BuildCloneProfile),
            )
    };
    let clone_session_field: Element<'_, Message> = if app.demo_mode {
        super::readonly_sensitive_input(sensitive_text(&app.clone_session_id, true), "会话 ID", t)
    } else {
        text_input("会话名或 ID", &app.clone_session_id)
            .on_input(Message::CloneSessionChanged)
            .padding(8)
            .size(t.font_sm)
            .style(theme::text_input_style(t))
            .into()
    };
    let mut clone_col = column![
        row![
            theme::icon("copy", t.accent_primary),
            text("克隆会话画像")
                .font(theme::display_cjk_font())
                .size(21.0)
                .color(t.text_primary),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text("选取会话与日期，分批提炼双方风格；图片、文件和语音不会被发送。")
            .size(t.font_xs)
            .color(t.text_muted),
        row![
            clone_session_field,
            button(text("使用当前会话").size(t.font_xs))
                .padding([7, 12])
                .style(theme::button_secondary(t))
                .on_press_maybe(
                    app.selected_session
                        .as_ref()
                        .map(|_| Message::UseCurrentCloneSession)
                ),
            text_input("开始 YYYY-MM-DD", &app.clone_start_date)
                .on_input(Message::CloneStartChanged)
                .padding(8)
                .size(t.font_sm)
                .style(theme::text_input_style(t)),
            text_input("结束 YYYY-MM-DD", &app.clone_end_date)
                .on_input(Message::CloneEndChanged)
                .padding(8)
                .size(t.font_sm)
                .style(theme::text_input_style(t)),
            clone_button,
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
    ]
    .spacing(t.space_sm);
    if !app.demo_mode {
        if let Some(chosen) = app
            .sessions
            .iter()
            .find(|s| s.id == app.clone_session_id && Some(s.source) == app.clone_session_source)
        {
            clone_col = clone_col.push(
                text(format!("{}    {}", chosen.source.as_str(), chosen.title))
                    .size(t.font_sm)
                    .color(t.accent_primary),
            );
        } else {
            let needle = app.clone_session_id.trim().to_lowercase();
            let mut suggestions = row![].spacing(6);
            for session in app
                .sessions
                .iter()
                .filter(|s| {
                    s.title.to_lowercase().contains(&needle)
                        || s.id.to_lowercase().contains(&needle)
                })
                .take(5)
            {
                suggestions = suggestions.push(
                    button(
                        text(format!(
                            "{}  {}",
                            session.source.as_str(),
                            session.title.chars().take(12).collect::<String>()
                        ))
                        .size(t.font_xs),
                    )
                    .padding([5, 8])
                    .style(theme::button_tool(t, false))
                    .on_press(Message::PickCloneSession(
                        session.source,
                        session.id.clone(),
                    )),
                );
            }
            clone_col = clone_col.push(suggestions.wrap());
        }
    }
    if app.using_demo_fallback {
        clone_col = clone_col.push(
            text("接入本地聊天记录后可提炼画像。")
                .size(t.font_xs)
                .color(t.text_muted),
        );
    } else if app.selected_session.is_none() {
        clone_col = clone_col.push(
            text("尚未选择当前会话；可前往聊天选择，或手动输入会话 ID。 ")
                .size(t.font_xs)
                .color(t.text_muted),
        );
    }
    if app.demo_mode {
        clone_col = clone_col.push(
            text("演示脱敏开启：画像提炼与真实生成已禁用，本地校验仍可使用。 ")
                .size(t.font_xs)
                .color(t.text_muted),
        );
    }
    if let Some(error) = &app.clone_error {
        clone_col = clone_col.push(
            text(sensitive_text(error, app.demo_mode))
                .size(t.font_xs)
                .color(t.status_err),
        );
    }
    if let Some(profile) = &app.clone_profile {
        clone_col = clone_col
            .push(
                button(
                    text(if app.use_clone_context {
                        "停止在沙盒生成时附带画像并清空对话"
                    } else {
                        "在沙盒生成时附带画像并清空对话"
                    })
                    .size(t.font_xs),
                )
                .padding([7, 12])
                .style(theme::button_chip(t, app.use_clone_context))
                .on_press_maybe((!app.demo_mode).then_some(Message::ToggleCloneContext)),
            )
            .push(
                text(format!(
                    "已处理 {} 条消息，分 {} 批提炼",
                    profile.message_count, profile.chunk_count
                ))
                .size(t.font_xs)
                .color(t.status_ok),
            )
            .push(
                container(
                    text(sensitive_text(&profile.profile, app.demo_mode))
                        .size(t.font_sm)
                        .color(t.text_secondary),
                )
                .width(Length::Fill)
                .padding(t.space_sm)
                .style(theme::container_elevated(t)),
            );
    }
    let clone_card = container(clone_col)
        .width(Length::Fill)
        .padding(t.space_md)
        .style(theme::container_card(t));

    // Left column: Bot persona & AI-tone hard checker
    let persona_row = row![
        button(text("模仿者 (mimic)").size(t.font_xs))
            .padding([6, 12])
            .style(theme::button_chip(t, app.bot_persona_id == "mimic"))
            .on_press(Message::BotPersonaChanged("mimic".to_string())),
        button(text("倾听者 (listener)").size(t.font_xs))
            .padding([6, 12])
            .style(theme::button_chip(t, app.bot_persona_id == "listener"))
            .on_press(Message::BotPersonaChanged("listener".to_string())),
    ]
    .spacing(t.space_xs);

    let check_panel: Element<'_, Message> = if let Some(res) = &app.bot_check_result {
        let color = if res.passed {
            t.status_ok
        } else {
            t.status_err
        };
        let title = if res.passed {
            "AI 腔硬校验通过 (Passed)"
        } else {
            "AI 腔硬校验拦截 (Rejected)"
        };
        let mut violations_col = Column::new().spacing(4);
        if res.violations.is_empty() {
            violations_col = violations_col.push(
                text("未检测到助手套话、超长段落、过多感叹号或语料照抄。")
                    .size(t.font_xs)
                    .color(t.text_muted),
            );
        } else {
            for v in &res.violations {
                violations_col = violations_col.push(
                    text(format!("• {}", sensitive_text(v, app.demo_mode)))
                        .size(t.font_xs)
                        .color(t.status_err),
                );
            }
        }
        container(
            column![
                row![
                    theme::icon(if res.passed { "check" } else { "close" }, color),
                    text(title).size(t.font_sm).color(color),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                violations_col,
            ]
            .spacing(4),
        )
        .width(Length::Fill)
        .padding(t.space_sm)
        .style(theme::container_elevated(t))
        .into()
    } else {
        text("输入候选回复以实时运行 AI 腔硬校验")
            .size(t.font_xs)
            .color(t.text_muted)
            .into()
    };

    let mut log_col = Column::new().spacing(6);
    for (who, msg, passed) in &app.bot_chat_log {
        let badge_col = if *passed { t.status_ok } else { t.status_err };
        log_col = log_col.push(
            row![
                text(format!("{}:", sensitive_text(who, app.demo_mode)))
                    .size(t.font_xs)
                    .color(t.text_muted),
                text(sensitive_text(msg, app.demo_mode))
                    .size(t.font_sm)
                    .color(t.text_primary)
                    .width(Length::Fill),
                container(text(if *passed { "自然" } else { "AI腔" }).size(t.font_xs))
                    .padding([1, 6])
                    .style(theme::container_badge(
                        Color {
                            a: 0.16,
                            ..badge_col
                        },
                        badge_col,
                        t.radius_sm,
                    )),
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
        );
    }

    let live_btn = if app.bot_request.is_running() {
        button(text("AI 分身生成中...").size(t.font_xs))
            .padding([6, 12])
            .style(theme::button_secondary(t))
    } else {
        button(text("生成回复").size(t.font_xs))
            .padding([6, 12])
            .style(theme::button_primary(t))
            .on_press_maybe(
                (!app.demo_mode && !app.bot_input.trim().is_empty()).then_some(Message::AskBotLive),
            )
    };

    let bot_input_field: Element<'_, Message> = if app.demo_mode {
        super::readonly_sensitive_input(
            sensitive_text(&app.bot_input, true),
            "模拟对方发来的消息...",
            t,
        )
    } else {
        text_input("模拟对方发来的消息...", &app.bot_input)
            .on_input(Message::BotInputChanged)
            .padding(8)
            .size(t.font_sm)
            .style(theme::text_input_style(t))
            .into()
    };
    let bot_draft_field: Element<'_, Message> = if app.demo_mode {
        super::readonly_sensitive_input(
            sensitive_text(&app.bot_draft_reply, true),
            "候选分身回复（实时检测「很高兴为您」「总而言之」等禁用词）...",
            t,
        )
    } else {
        text_input(
            "候选分身回复（实时检测「很高兴为您」「总而言之」等禁用词）...",
            &app.bot_draft_reply,
        )
        .on_input(Message::BotDraftChanged)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t))
        .into()
    };
    let mut bot_col = column![
        row![
            column![
                text("对话沙盒")
                    .font(theme::display_cjk_font())
                    .size(21.0)
                    .color(t.text_primary),
                text(format!(
                    "模型: {}",
                    sensitive_text(&app.bot_model_input, app.demo_mode)
                ))
                .size(t.font_xs)
                .color(t.text_muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            persona_row,
        ]
        .align_y(Alignment::Center),
        text(if app.use_clone_context {
            "生成时将画像与最近 12 条模拟消息发给模型。切换角色会清空对话。"
        } else {
            "生成时将最近 12 条模拟消息发给模型。切换角色会清空对话。"
        })
        .size(t.font_xs)
        .color(t.text_muted),
        bot_input_field,
        bot_draft_field,
        row![
            live_btn,
            button(text("检查语气").size(t.font_xs))
                .padding([6, 12])
                .style(theme::button_secondary(t))
                .on_press(Message::RunBotStyleCheck),
            button(text("加入模拟对话").size(t.font_xs))
                .padding([6, 12])
                .style(theme::button_secondary(t))
                .on_press(Message::SendBotTestMessage),
        ]
        .spacing(t.space_sm),
    ]
    .spacing(t.space_sm);

    if let Some(err) = &app.bot_error {
        bot_col = bot_col.push(
            container(
                text(sensitive_text(err, app.demo_mode))
                    .size(t.font_xs)
                    .color(t.status_warn),
            )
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

    bot_col = bot_col.push(check_panel).push(
        container(
            column![
                row![
                    text(format!("模拟对话记录 · {} 条", app.bot_chat_log.len()))
                        .size(t.font_xs)
                        .color(t.text_secondary)
                        .width(Length::Fill),
                    button(text("清空记录").size(t.font_xs))
                        .padding([4, 9])
                        .style(theme::button_secondary(t))
                        .on_press(Message::ClearBotLog),
                ]
                .align_y(Alignment::Center),
                log_col,
            ]
            .spacing(t.space_xs),
        )
        .width(Length::Fill)
        .padding(t.space_sm)
        .style(theme::container_elevated(t)),
    );

    if app.bot_chat_log.is_empty() {
        bot_col = bot_col.push(
            text("尚无模拟记录；输入内容后可在本地校验并加入模拟对话。 ")
                .size(t.font_xs)
                .color(t.text_muted),
        );
    }
    let bot_card = container(bot_col)
        .width(Length::Fill)
        .padding([18.0, 20.0])
        .style(theme::container_card(t));

    // Right column: WeChat iLink heartbeat & Local Dispatch status
    let ilink_color = if app.ilink_alive {
        t.status_ok
    } else {
        t.status_err
    };
    let ilink_status_text = if app.ilink_alive {
        "心跳在线 (Alive)"
    } else {
        "未检测到活跃心跳 (Offline)"
    };

    let ilink_card = container(
        column![
            row![
                column![
                    text("微信 iLink 通道")
                        .size(t.font_sm)
                        .color(t.text_primary),
                    text("通道心跳").size(t.font_xs).color(t.text_muted),
                ]
                .spacing(1)
                .width(Length::Fill),
                container(text(ilink_status_text).size(t.font_xs))
                    .padding([3, 10])
                    .style(theme::container_badge(
                        Color {
                            a: 0.18,
                            ..ilink_color
                        },
                        ilink_color,
                        t.radius_pill,
                    )),
            ]
            .align_y(Alignment::Center),
            text(format!(
                "心跳文件: {}",
                sensitive_text(&app.ilink_heartbeat_path, app.demo_mode)
            ))
            .size(t.font_xs)
            .color(t.text_muted),
            button(text("刷新通道心跳").size(t.font_xs))
                .padding([6, 12])
                .style(theme::button_secondary(t))
                .on_press(Message::RefreshChannelStatus),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding([16.0, 18.0])
    .style(theme::container_card(t));

    let mut dispatch_logs = Column::new().spacing(4);
    if app.dispatch_recent_logs.is_empty() {
        dispatch_logs = dispatch_logs.push(
            text("暂无通道检查记录")
                .size(t.font_xs)
                .color(t.text_on_rail_muted),
        );
    }
    for line in &app.dispatch_recent_logs {
        dispatch_logs = dispatch_logs.push(
            text(sensitive_text(line, app.demo_mode))
                .size(t.font_xs)
                .color(t.text_on_rail),
        );
    }

    let dispatch_card = container(
        column![
            row![
                column![
                    text("本地 Dispatch 派活服务")
                        .size(t.font_sm)
                        .color(t.text_primary),
                    text("仅限 loopback 127.0.0.1")
                        .size(t.font_xs)
                        .color(t.text_muted),
                ]
                .spacing(1)
                .width(Length::Fill),
                container(text(sensitive_text(&app.dispatch_state, app.demo_mode)).size(t.font_xs))
                    .padding([3, 10])
                    .style(theme::container_badge(
                        Color {
                            a: 0.16,
                            ..t.status_ok
                        },
                        t.status_ok,
                        t.radius_pill,
                    )),
            ]
            .align_y(Alignment::Center),
            container(
                column![
                    text(format!(
                        "监听地址: {}",
                        sensitive_text(&app.dispatch_endpoint, app.demo_mode)
                    ))
                    .size(t.font_xs)
                    .color(t.text_muted),
                    container(dispatch_logs)
                        .width(Length::Fill)
                        .padding([8.0, 10.0])
                        .style(theme::container_badge(
                            t.bg_rail,
                            t.text_on_rail,
                            t.radius_sm,
                        )),
                ]
                .spacing(6),
            )
            .width(Length::Fill)
            .padding(10)
            .style(theme::container_elevated(t)),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding([16.0, 18.0])
    .style(theme::container_card(t));

    let channels =
        column![personal_wechat_card(app, t), ilink_card, dispatch_card].spacing(t.space_md);
    let console: Element<'_, Message> = if app.layout.workspace_width() < 850.0 {
        column![bot_card, channels].spacing(t.space_md).into()
    } else {
        row![bot_card, channels.width(Length::Fixed(340.0))]
            .spacing(t.space_md)
            .into()
    };
    let body = column![isolation_banner, clone_card, console]
        .spacing(t.space_md)
        .width(Length::Fill);

    scrollable(container(body).padding([18.0, 24.0]))
        .height(Length::Fill)
        .into()
}

fn personal_wechat_card(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let status = app.personal_wechat.as_ref();
    let (label, color) = match status {
        Err(_) => ("读取失败", t.status_err),
        Ok(s) if s.paused => ("已暂停", t.status_warn),
        Ok(s) if !s.running => ("未运行", t.text_muted),
        Ok(s) if s.fault.is_some() => ("等待处理", t.status_warn),
        Ok(s) if s.sending => ("自动发送中", t.status_warn),
        Ok(_) => ("仅预演", t.status_ok),
    };
    let mut content = column![
        row![
            text("个人微信 · Agent WeChat")
                .size(t.font_md)
                .color(t.text_primary)
                .width(Length::Fill),
            text(label).size(t.font_xs).color(color),
        ]
        .align_y(Alignment::Center),
        text("指定好友私聊 · 指定群聊仅在单独 @ 我时回复")
            .size(t.font_xs)
            .color(t.text_secondary),
    ]
    .spacing(t.space_sm);

    let mut actions = row![
        button(text("刷新").size(t.font_xs))
            .padding([6, 12])
            .style(theme::button_secondary(t))
            .on_press(Message::RefreshPersonalWechat)
    ]
    .spacing(t.space_sm);
    match status {
        Ok(s) => {
            if s.updated_at > 0 {
                content = content
                    .push(
                        text(format!(
                            "{} 位好友 · {} 个群 · 预演 {} · 微信接受 {}",
                            s.direct_count, s.group_count, s.previews, s.accepted
                        ))
                        .size(t.font_xs)
                        .color(t.text_secondary),
                    )
                    .push(
                        text(format!("跳过 {} · 拦截或失败 {}", s.skipped, s.declined))
                            .size(t.font_xs)
                            .color(t.text_muted),
                    );
            } else {
                content = content.push(
                    text("首次配置请运行 mosu-cli wechat agent init")
                        .size(t.font_xs)
                        .color(t.text_muted),
                );
            }
            if let Some(fault) = s.fault {
                content = content.push(text(fault.label()).size(t.font_xs).color(t.status_warn));
            }
            if s.running || s.paused {
                let action = match (s.paused, s.sending, s.running) {
                    (false, _, _) => "暂停处理",
                    (true, _, false) => "解除暂停",
                    (true, true, true) => "恢复自动发送",
                    (true, false, true) => "恢复预演",
                };
                actions = actions.push(
                    button(text(action).size(t.font_xs))
                        .padding([6, 12])
                        .style(theme::button_secondary(t))
                        .on_press(Message::PausePersonalWechat(!s.paused)),
                );
            }
        }
        Err(error) => {
            content = content.push(text(error.label()).size(t.font_xs).color(t.status_err))
        }
    }
    container(content.push(actions))
        .width(Length::Fill)
        .padding(t.space_md)
        .style(theme::container_card(t))
        .into()
}

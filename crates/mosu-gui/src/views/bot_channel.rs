//! Digital Twin Bot & Channel view — strictly isolated from IM Butler Agent.
//!
//! Includes persona dialogue sandbox, AI-tone hard checker (`mosu-bot::StyleChecker`),
//! WeChat iLink channel heartbeat status light, and local `127.0.0.1` Dispatch status.

use iced::widget::{Column, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};

use crate::demo;
use crate::state::{Message, MosuApp};
use crate::theme::{self, DesignTokens};

/// Renders the Digital Twin Bot & Channel management view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    iced::widget::responsive(move |size| channel_body(app, t, size.width < 820.0)).into()
}

fn channel_body(app: &MosuApp, t: DesignTokens, compact: bool) -> Element<'_, Message> {
    let isolation_banner = container(
        row![
            container(text("权限隔离").size(t.font_xs))
                .padding([3, 10])
                .style(theme::container_badge(
                    Color { a: 0.16, ..t.brand_qq },
                    t.brand_qq,
                    t.radius_pill,
                )),
            text("个人微信仅将放行的消息和近期对话交给所选模型。分身不调用 IM 管家的全库检索或执行工具。")
                .size(t.font_xs)
                .color(t.text_secondary),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let clone_button = if app.clone_loading {
        button(text("正在分批提炼克隆画像...").size(t.font_xs))
            .padding([7, 14])
            .style(theme::button_secondary(t))
    } else {
        button(text("构建会话级自画像").size(t.font_xs))
            .padding([7, 14])
            .style(theme::button_primary(t))
            .on_press(Message::BuildCloneProfile)
    };
    let session = text_input("会话 ID", &app.clone_session_id)
        .on_input(Message::CloneSessionChanged)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t))
        .width(Length::Fill);
    let start = text_input("开始 YYYY-MM-DD", &app.clone_start_date)
        .on_input(Message::CloneStartChanged)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t));
    let end = text_input("结束 YYYY-MM-DD", &app.clone_end_date)
        .on_input(Message::CloneEndChanged)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t));
    let fields: Element<'_, Message> = if compact {
        column![session, row![start, end].spacing(t.space_sm), clone_button]
            .spacing(t.space_sm)
            .into()
    } else {
        row![session, start, end, clone_button]
            .spacing(t.space_sm)
            .align_y(Alignment::Center)
            .into()
    };
    let mut clone_col = column![
        text("克隆自己 · 全局基础人设 + 会话级自画像")
            .size(t.font_md)
            .color(t.text_primary),
        text("对所选会话与日期范围内的双方文本做分批提炼；开始前请确认隐私范围。图片、文件、语音不会被发送。")
            .size(t.font_xs)
            .color(t.text_muted),
        fields,
    ]
    .spacing(t.space_sm);
    if let Some(error) = &app.clone_error {
        clone_col = clone_col.push(text(error).size(t.font_xs).color(t.status_err));
    }
    if let Some(profile) = &app.clone_profile {
        clone_col = clone_col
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
                    text(profile.profile.clone())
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
                violations_col =
                    violations_col.push(text(format!("• {v}")).size(t.font_xs).color(t.status_err));
            }
        }
        container(column![text(title).size(t.font_sm).color(color), violations_col,].spacing(4))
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
                text(format!("{who}:")).size(t.font_xs).color(t.text_muted),
                text(demo::mask_content(msg, app.demo_mode))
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

    let live_btn = if app.bot_loading {
        button(text("AI 分身生成中...").size(t.font_xs))
            .padding([6, 12])
            .style(theme::button_secondary(t))
    } else {
        button(text("AI 真实生成回复").size(t.font_xs))
            .padding([6, 12])
            .style(theme::button_primary(t))
            .on_press(Message::AskBotLive)
    };

    let mut bot_col = column![
        row![
            text(format!(
                "数字分身对话调试 & AI 腔硬校验（模型: {}）",
                app.bot_model_input
            ))
            .size(t.font_md)
            .color(t.text_primary)
            .width(Length::Fill),
            persona_row,
        ]
        .align_y(Alignment::Center),
        text_input("模拟对方发来的消息...", &app.bot_input)
            .on_input(Message::BotInputChanged)
            .padding(8)
            .size(t.font_sm)
            .style(theme::text_input_style(t)),
        text_input(
            "候选分身回复（实时检测「很高兴为您」「总而言之」等禁用词）...",
            &app.bot_draft_reply
        )
        .on_input(Message::BotDraftChanged)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t)),
        row![
            live_btn,
            button(text("运行 AI 腔校验").size(t.font_xs))
                .padding([6, 12])
                .style(theme::button_secondary(t))
                .on_press(Message::RunBotStyleCheck),
            button(text("写入模拟对话流").size(t.font_xs))
                .padding([6, 12])
                .style(theme::button_secondary(t))
                .on_press(Message::SendBotTestMessage),
        ]
        .spacing(t.space_sm),
    ]
    .spacing(t.space_sm);

    if let Some(err) = &app.bot_error {
        bot_col = bot_col.push(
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

    bot_col = bot_col.push(check_panel).push(
        container(log_col)
            .width(Length::Fill)
            .padding(t.space_sm)
            .style(theme::container_elevated(t)),
    );

    let bot_card = container(bot_col)
        .width(Length::Fill)
        .padding(t.space_md)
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
                text("微信 iLink 通道心跳")
                    .size(t.font_md)
                    .color(t.text_primary)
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
                demo::mask_path(&app.ilink_heartbeat_path, app.demo_mode)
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
    .padding(t.space_md)
    .style(theme::container_card(t));

    let mut dispatch_logs = Column::new().spacing(4);
    for line in &app.dispatch_recent_logs {
        dispatch_logs = dispatch_logs.push(text(line).size(t.font_xs).color(t.text_secondary));
    }

    let dispatch_card = container(
        column![
            row![
                text("本地 Dispatch 派活服务")
                    .size(t.font_md)
                    .color(t.text_primary)
                    .width(Length::Fill),
                container(text(&app.dispatch_state).size(t.font_xs))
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
            text(format!(
                "监听地址: {} (仅限 loopback 127.0.0.1)",
                app.dispatch_endpoint
            ))
            .size(t.font_xs)
            .color(t.text_muted),
            container(dispatch_logs)
                .width(Length::Fill)
                .padding(t.space_sm)
                .style(theme::container_elevated(t)),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let personal = personal_wechat_card(app, t);
    let body = if compact {
        column![
            isolation_banner,
            personal,
            bot_card,
            clone_card,
            ilink_card,
            dispatch_card
        ]
    } else {
        let channels = column![personal, ilink_card, dispatch_card]
            .spacing(t.space_md)
            .width(Length::Fixed(360.0));
        column![
            isolation_banner,
            clone_card,
            row![bot_card, channels].spacing(t.space_md)
        ]
    }
    .spacing(t.space_md)
    .width(Length::Fill);

    scrollable(body).height(Length::Fill).into()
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

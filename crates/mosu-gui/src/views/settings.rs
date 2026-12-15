//! Settings view:
//! - dsh-style Base URL / API Key / Protocol selector + async model detection
//! - 9-family model catalog with three-state availability badges and click-to-assign role buttons
//! - Collect/Write dual-model heterogeneous cross-check & Digital Twin Bot model assignment
//! - Persistent `~/.mosu/config.json` saving
//! - Light / Dark theme & Demo redaction switches

use iced::widget::{Column, Row, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};
use mosu_agent::{ALL_FAMILIES, ApiProtocol, ModelAvailability};

use crate::demo;
use crate::state::{Message, MosuApp};
use crate::theme::{self, DesignTokens};

/// Renders the Settings & dsh-style Model Catalog view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    // 1. dsh-style endpoint & protocol configuration card
    let mut proto_row = Row::new().spacing(t.space_xs);
    for proto in ApiProtocol::ALL {
        let active = app.llm_protocol == proto;
        let short_label = match proto {
            ApiProtocol::OpenAiChat => "OpenAI Chat",
            ApiProtocol::OpenAiResponses => "OpenAI Responses",
            ApiProtocol::AnthropicMessages => "Anthropic Messages",
            ApiProtocol::GeminiNative => "Gemini Native",
        };
        proto_row = proto_row.push(
            button(text(short_label).size(t.font_xs))
                .padding([6, 12])
                .style(theme::button_chip(t, active))
                .on_press(Message::LlmProtocolChanged(proto)),
        );
    }

    let detect_btn = if app.detecting_models {
        button(text("正在检测模型...").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_secondary(t))
    } else {
        button(text("自动检测模型").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_primary(t))
            .on_press(Message::DetectModels)
    };

    let save_btn = button(text("保存配置到 config.json").size(t.font_sm))
        .padding([8, 16])
        .style(theme::button_secondary(t))
        .on_press(Message::SaveConfig);

    let mut dsh_status_row = Row::new().spacing(t.space_md);
    if let Some(msg) = &app.detect_status {
        dsh_status_row = dsh_status_row.push(text(msg).size(t.font_xs).color(t.accent_primary));
    }
    if let Some(msg) = &app.settings_save_status {
        dsh_status_row = dsh_status_row.push(text(msg).size(t.font_xs).color(t.status_ok));
    }

    let dsh_card = container(
        column![
            row![
                text("dsh 风格模型接口接入（支持多协议与自动模型发现）")
                    .size(t.font_md)
                    .color(t.text_primary)
                    .width(Length::Fill),
                text(format!(
                    "配置文件: {}",
                    demo::mask_path(&app.config_path.display().to_string(), app.demo_mode)
                ))
                .size(t.font_xs)
                .color(t.text_muted),
            ]
            .align_y(Alignment::Center),
            row![
                column![
                    text("Base URL").size(t.font_xs).color(t.text_muted),
                    text_input("https://api.openai.com/v1", &app.llm_base_url)
                        .on_input(Message::LlmBaseUrlChanged)
                        .padding(8)
                        .size(t.font_sm)
                        .style(theme::text_input_style(t)),
                ]
                .spacing(4)
                .width(Length::Fill),
                column![
                    text("API Key").size(t.font_xs).color(t.text_muted),
                    text_input("sk-...", &app.llm_api_key)
                        .secure(true)
                        .on_input(Message::LlmApiKeyChanged)
                        .padding(8)
                        .size(t.font_sm)
                        .style(theme::text_input_style(t)),
                ]
                .spacing(4)
                .width(Length::Fill),
            ]
            .spacing(t.space_md),
            row![
                column![
                    text("输出协议 (Protocol)")
                        .size(t.font_xs)
                        .color(t.text_muted),
                    proto_row,
                ]
                .spacing(4)
                .width(Length::Fill),
                row![detect_btn, save_btn].spacing(t.space_sm),
            ]
            .spacing(t.space_md)
            .align_y(Alignment::End),
            dsh_status_row,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 2. 9-family model catalog (three-state display + click-to-assign)
    let mut catalog_grid = Column::new().spacing(t.space_sm);
    for chunk in ALL_FAMILIES.chunks(3) {
        let mut r = Row::new().spacing(t.space_sm);
        for &fam_id in chunk {
            let info = fam_id.info();
            let group = app
                .model_catalog
                .families
                .iter()
                .find(|g| g.family == Some(fam_id));

            let mut model_rows = Column::new().spacing(4);
            if let Some(g) = group {
                for item in g.models.iter().take(6) {
                    let (state_label, state_color) = match item.availability {
                        ModelAvailability::Available => ("可用", t.status_ok),
                        ModelAvailability::Disabled => ("已禁用", t.status_warn),
                        ModelAvailability::Unconfigured => ("未配 Key", t.text_muted),
                    };
                    let is_collect = app.collect_model_input == item.model_id;
                    let is_write = app.write_model_input == item.model_id;
                    let is_bot = app.bot_model_input == item.model_id;

                    model_rows = model_rows.push(
                        row![
                            text(&item.model_id)
                                .size(t.font_xs)
                                .color(t.text_primary)
                                .width(Length::Fill),
                            container(text(state_label).size(t.font_xs))
                                .padding([1, 5])
                                .style(theme::container_badge(
                                    Color {
                                        a: 0.16,
                                        ..state_color
                                    },
                                    state_color,
                                    t.radius_sm,
                                )),
                            button(text("取证").size(t.font_xs))
                                .padding([2, 6])
                                .style(theme::button_chip(t, is_collect))
                                .on_press(Message::AssignCollectModel(item.model_id.clone())),
                            button(text("成文").size(t.font_xs))
                                .padding([2, 6])
                                .style(theme::button_chip(t, is_write))
                                .on_press(Message::AssignWriteModel(item.model_id.clone())),
                            button(text("分身").size(t.font_xs))
                                .padding([2, 6])
                                .style(theme::button_chip(t, is_bot))
                                .on_press(Message::AssignBotModel(item.model_id.clone())),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    );
                }
            } else {
                model_rows = model_rows.push(
                    text("未检测到该家族模型")
                        .size(t.font_xs)
                        .color(t.text_muted),
                );
            }

            let fam_color = theme::hex_color(info.color);
            r = r.push(
                container(
                    column![
                        row![
                            container(text(info.badge).size(t.font_xs))
                                .padding([2, 6])
                                .style(theme::container_badge(
                                    fam_color,
                                    Color::WHITE,
                                    t.radius_sm
                                )),
                            text(info.label).size(t.font_sm).color(t.text_primary),
                        ]
                        .spacing(t.space_xs)
                        .align_y(Alignment::Center),
                        model_rows,
                    ]
                    .spacing(t.space_xs),
                )
                .width(Length::Fill)
                .padding(t.space_sm)
                .style(theme::container_elevated(t)),
            );
        }
        catalog_grid = catalog_grid.push(r);
    }

    let catalog_card = container(
        column![
            row![
                text("9 大家族模型目录（三态显示 · 点选指派角色）")
                    .size(t.font_md)
                    .color(t.text_primary)
                    .width(Length::Fill),
                text(format!(
                    "总计 {} 个模型 · 可用 {} 个",
                    app.model_catalog.total_models, app.model_catalog.available_models
                ))
                .size(t.font_xs)
                .color(t.text_muted),
            ]
            .align_y(Alignment::Center),
            catalog_grid,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 3. Collect / Write / Bot model assignment
    let routing_color = if app.stage_routing.distinct_configured_model() {
        t.status_ok
    } else if app.stage_routing.same_model_configured() {
        t.status_warn
    } else {
        t.text_muted
    };

    let routing_card = container(
        column![
            row![
                text("取证 / 成文双模型交叉核验 & 数字分身模型指定")
                    .size(t.font_md)
                    .color(t.text_primary)
                    .width(Length::Fill),
                container(text(app.stage_routing.status_label()).size(t.font_xs))
                    .padding([3, 10])
                    .style(theme::container_badge(
                        Color {
                            a: 0.16,
                            ..routing_color
                        },
                        routing_color,
                        t.radius_pill,
                    )),
            ]
            .align_y(Alignment::Center),
            row![
                column![
                    text("IM 管家取证模型 (Collect)")
                        .size(t.font_xs)
                        .color(t.text_muted),
                    text_input("例如 deepseek-chat", &app.collect_model_input)
                        .on_input(Message::CollectModelChanged)
                        .padding(8)
                        .size(t.font_sm)
                        .style(theme::text_input_style(t)),
                ]
                .spacing(4)
                .width(Length::Fill),
                column![
                    text("IM 管家成文模型 (Write，留空则单模型)")
                        .size(t.font_xs)
                        .color(t.text_muted),
                    text_input("例如 claude-sonnet-4", &app.write_model_input)
                        .on_input(Message::WriteModelChanged)
                        .padding(8)
                        .size(t.font_sm)
                        .style(theme::text_input_style(t)),
                ]
                .spacing(4)
                .width(Length::Fill),
                column![
                    text("数字分身模型 (Bot)")
                        .size(t.font_xs)
                        .color(t.text_muted),
                    text_input("例如 gpt-4o-mini", &app.bot_model_input)
                        .on_input(Message::BotModelChanged)
                        .padding(8)
                        .size(t.font_sm)
                        .style(theme::text_input_style(t)),
                ]
                .spacing(4)
                .width(Length::Fill),
                button(text("应用路由").size(t.font_sm))
                    .padding([8, 16])
                    .style(theme::button_primary(t))
                    .on_press(Message::ApplyStageRouting),
            ]
            .spacing(t.space_md)
            .align_y(Alignment::End),
            row![
                column![
                    text("回复建议模型 (Reply)")
                        .size(t.font_xs)
                        .color(t.text_muted),
                    text_input("例如 deepseek-chat", &app.reply_model_input)
                        .on_input(Message::ReplyModelChanged)
                        .padding(8)
                        .size(t.font_sm)
                        .style(theme::text_input_style(t)),
                ]
                .spacing(4)
                .width(Length::Fill),
                column![
                    text("分析摘要模型 (Analytics)")
                        .size(t.font_xs)
                        .color(t.text_muted),
                    text_input("例如 deepseek-chat", &app.analytics_model_input)
                        .on_input(Message::AnalyticsModelChanged)
                        .padding(8)
                        .size(t.font_sm)
                        .style(theme::text_input_style(t)),
                ]
                .spacing(4)
                .width(Length::Fill),
                column![
                    text("克隆画像模型 (Clone)")
                        .size(t.font_xs)
                        .color(t.text_muted),
                    text_input("例如 claude-sonnet-4", &app.clone_model_input)
                        .on_input(Message::CloneModelChanged)
                        .padding(8)
                        .size(t.font_sm)
                        .style(theme::text_input_style(t)),
                ]
                .spacing(4)
                .width(Length::Fill),
                button(text("保存配置").size(t.font_sm))
                    .padding([8, 16])
                    .style(theme::button_secondary(t))
                    .on_press(Message::SaveConfig),
            ]
            .spacing(t.space_md)
            .align_y(Alignment::End),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 4. Appearance & privacy controls
    let appearance_card = container(
        row![
            column![
                text("外观与隐私").size(t.font_md).color(t.text_primary),
                text("独立美术 Token 层支持一键明暗切换；演示模式可实时脱敏姓名、路径与聊天内容。")
                    .size(t.font_xs)
                    .color(t.text_muted),
            ]
            .spacing(4)
            .width(Length::Fill),
            button(text(app.theme_mode.label()).size(t.font_sm))
                .padding([8, 16])
                .style(theme::button_secondary(t))
                .on_press(Message::ToggleTheme),
            button(
                text(if app.demo_mode {
                    "演示脱敏: 开"
                } else {
                    "演示脱敏: 关"
                })
                .size(t.font_sm)
            )
            .padding([8, 16])
            .style(theme::button_chip(t, app.demo_mode))
            .on_press(Message::ToggleDemoMode),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let body = column![dsh_card, catalog_card, routing_card, appearance_card]
        .spacing(t.space_md)
        .width(Length::Fill);

    scrollable(body).height(Length::Fill).into()
}

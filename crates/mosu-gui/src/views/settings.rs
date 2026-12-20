//! Settings view:
//! - dsh-style Base URL / API Key / Protocol selector + async model detection
//! - Model assignments from the last discovery for the configured endpoint
//! - Collect/Write dual-model heterogeneous cross-check & Digital Twin Bot model assignment
//! - Persistent `~/.mosu/config.json` saving
//! - Light / Dark theme & Demo redaction switches

use iced::widget::{Column, Row, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};
use mosu_agent::ApiProtocol;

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

    let detect_btn = if app.detect_request.is_running() {
        button(text("正在检测模型...").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_secondary(t))
    } else {
        button(text("自动检测模型").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_primary(t))
            .on_press_maybe((!app.demo_mode).then_some(Message::DetectModels))
    };

    let save_btn = button(text("保存配置").size(t.font_sm))
        .padding([8, 16])
        .style(theme::button_secondary(t))
        .on_press(Message::SaveConfig);

    let mut dsh_status_row = Row::new().spacing(t.space_md);
    if let Some(msg) = &app.detect_status {
        dsh_status_row = dsh_status_row.push(
            text(if app.demo_mode {
                "演示脱敏已隐藏状态详情"
            } else {
                msg.as_str()
            })
            .size(t.font_xs)
            .color(settings_status_color(msg, t, t.accent_primary)),
        );
    }
    if let Some(msg) = &app.settings_save_status {
        dsh_status_row = dsh_status_row.push(
            text(if app.demo_mode {
                "演示脱敏已隐藏状态详情"
            } else {
                msg.as_str()
            })
            .size(t.font_xs)
            .color(settings_status_color(msg, t, t.status_ok)),
        );
    }

    let url_field: Element<'_, Message> = if app.demo_mode {
        super::readonly_sensitive_input(
            if app.llm_base_url.is_empty() {
                String::new()
            } else {
                "[演示脱敏已隐藏]".to_string()
            },
            "接口地址",
            t,
        )
    } else {
        text_input("https://api.openai.com/v1", &app.llm_base_url)
            .on_input(Message::LlmBaseUrlChanged)
            .padding(8)
            .size(t.font_sm)
            .style(theme::text_input_style(t))
            .into()
    };

    let api_key_field = super::components::credential_input(
        "API Key",
        &app.llm_api_key,
        app.demo_mode,
        Message::LlmApiKeyChanged,
        t,
    );

    let dsh_card = container(
        column![
            row![
                text("模型接口")
                    .font(theme::display_cjk_font())
                    .size(21.0)
                    .color(t.text_primary)
                    .width(Length::Fill),
                text(format!(
                    "配置文件: {}",
                    if app.demo_mode {
                        "[演示脱敏已隐藏]".to_string()
                    } else {
                        app.config_path.display().to_string()
                    }
                ))
                .size(t.font_xs)
                .color(t.text_muted),
            ]
            .align_y(Alignment::Center),
            row![
                column![
                    text("接口地址").size(t.font_xs).color(t.text_muted),
                    url_field,
                ]
                .spacing(4)
                .width(Length::FillPortion(3)),
                column![
                    text("API Key").size(t.font_xs).color(t.text_muted),
                    api_key_field,
                ]
                .spacing(4)
                .width(Length::FillPortion(2)),
            ]
            .spacing(t.space_md),
            row![
                column![
                    text("接口协议").size(t.font_xs).color(t.text_muted),
                    proto_row,
                ]
                .spacing(4)
                .width(Length::Fill),
            ]
            .spacing(t.space_md)
            .align_y(Alignment::End),
            row![
                text(if app.demo_mode {
                    "演示脱敏开启：模型检测已禁用，可继续保存本地配置"
                } else {
                    "密钥保存在本机配置文件中，界面只显示掩码。"
                })
                .size(t.font_xs)
                .color(t.text_muted)
                .width(Length::Fill),
                detect_btn,
                save_btn,
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
            dsh_status_row,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding([18.0, 20.0])
    .style(theme::container_card(t));

    // Show all results, including private aliases the family classifier cannot classify.
    let mut models = Column::new().spacing(4);
    if app.model_catalog.total_models == 0 {
        models = models.push(
            text("填写接口地址后点击“自动检测模型”，也可以直接在下方填写模型名称。")
                .size(t.font_sm)
                .color(t.text_secondary),
        );
    } else if app.demo_mode {
        models = models.push(
            text("已隐藏模型名称和角色指派。")
                .size(t.font_sm)
                .color(t.text_muted),
        );
    } else {
        for family in &app.model_catalog.families {
            for model in &family.models {
                let id = &model.model_id;
                let role = |label: &'static str, active: bool, message: Message| {
                    button(text(label).size(t.font_xs))
                        .padding([4, 10])
                        .style(theme::button_chip(t, active))
                        .on_press(message)
                };
                models = models.push(
                    row![
                        text(&family.label)
                            .size(t.font_xs)
                            .color(t.text_muted)
                            .width(76),
                        text(id)
                            .size(t.font_sm)
                            .color(t.text_primary)
                            .width(Length::Fill),
                        role(
                            "取证",
                            app.collect_model_input == *id,
                            Message::AssignCollectModel(id.clone())
                        ),
                        role(
                            "成文",
                            app.write_model_input == *id,
                            Message::AssignWriteModel(id.clone())
                        ),
                        role(
                            "分身",
                            app.bot_model_input == *id,
                            Message::AssignBotModel(id.clone())
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .padding([2, 8]),
                );
            }
        }
    }
    let catalog_card = container(
        column![
            row![
                text("模型目录")
                    .font(theme::display_cjk_font())
                    .size(20)
                    .color(t.text_primary)
                    .width(Length::Fill),
                text(format!("已检测 {} 个", app.model_catalog.total_models))
                    .size(t.font_xs)
                    .color(t.text_muted),
            ]
            .align_y(Alignment::Center),
            container(
                scrollable(models)
                    .width(Length::Fill)
                    .style(theme::scroll(t))
            )
            .max_height(196),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding([18, 20])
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
                text("角色模型路由")
                    .font(theme::display_cjk_font())
                    .size(20.0)
                    .color(t.text_primary)
                    .width(Length::Fill),
                container(
                    text(if app.demo_mode {
                        "模型名已隐藏".to_string()
                    } else if app.collect_model_input.trim().is_empty() {
                        "未设置取证模型".into()
                    } else if app.llm_base_url.trim().is_empty()
                        || app.llm_api_key.trim().is_empty()
                    {
                        "请先配置模型接口".into()
                    } else {
                        app.stage_routing.status_label()
                    })
                    .size(t.font_xs)
                )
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
                    text("IM 管家取证模型").size(t.font_xs).color(t.text_muted),
                    model_input(
                        &app.collect_model_input,
                        "例如 deepseek-chat",
                        app.demo_mode,
                        Message::CollectModelChanged,
                        t
                    ),
                ]
                .spacing(4)
                .width(Length::Fill),
                column![
                    text("IM 管家成文模型（留空为单模型）")
                        .size(t.font_xs)
                        .color(t.text_muted),
                    model_input(
                        &app.write_model_input,
                        "例如 claude-sonnet-4",
                        app.demo_mode,
                        Message::WriteModelChanged,
                        t
                    ),
                ]
                .spacing(4)
                .width(Length::Fill),
                column![
                    text("数字分身模型").size(t.font_xs).color(t.text_muted),
                    model_input(
                        &app.bot_model_input,
                        "例如 gpt-4o-mini",
                        app.demo_mode,
                        Message::BotModelChanged,
                        t
                    ),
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
                    text("回复建议模型").size(t.font_xs).color(t.text_muted),
                    model_input(
                        &app.reply_model_input,
                        "例如 deepseek-chat",
                        app.demo_mode,
                        Message::ReplyModelChanged,
                        t
                    ),
                ]
                .spacing(4)
                .width(Length::Fill),
                column![
                    text("分析摘要模型").size(t.font_xs).color(t.text_muted),
                    model_input(
                        &app.analytics_model_input,
                        "例如 deepseek-chat",
                        app.demo_mode,
                        Message::AnalyticsModelChanged,
                        t
                    ),
                ]
                .spacing(4)
                .width(Length::Fill),
                column![
                    text("克隆画像模型").size(t.font_xs).color(t.text_muted),
                    model_input(
                        &app.clone_model_input,
                        "例如 claude-sonnet-4",
                        app.demo_mode,
                        Message::CloneModelChanged,
                        t
                    ),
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
    .padding([18.0, 20.0])
    .style(theme::container_card(t));

    // 4. Appearance & privacy controls
    let appearance_card = container(
        row![
            column![
                text("外观与隐私")
                    .font(theme::display_cjk_font())
                    .size(21.0)
                    .color(t.text_primary),
                text("共享屏幕时可隐藏姓名、正文、路径和媒体，暂停向模型发送请求。")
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
    .padding([18.0, 20.0])
    .style(theme::container_card(t));

    use crate::state::{
        NavTab,
        library::{Event, Section::*},
    };
    let mut tabs = row![].spacing(5);
    for (label, section) in [
        ("模型接入", Models),
        ("任务分配", Roles),
        ("外观与隐私", Appearance),
        ("数据管理", Storage),
        ("关于", About),
    ] {
        tabs = tabs.push(
            button(text(label).size(t.font_sm))
                .padding([8, 13])
                .style(theme::button_chip(t, section == app.library.section))
                .on_press(Event::Section(section).into()),
        );
    }
    let action = |label: &'static str, msg: Message| {
        button(text(label).size(t.font_sm))
            .padding([9, 14])
            .style(theme::button_secondary(t))
            .on_press(msg)
    };
    let mut body = column![tabs.wrap()].spacing(t.space_md).width(Length::Fill);
    if let Some(problem) = &app.library.problem {
        body = body.push(text(problem).size(t.font_sm).color(t.status_err))
    }
    body=match app.library.section{
        Models=>body.push(dsh_card).push(catalog_card),
        Roles=>body.push(routing_card),
        Appearance=>body.push(appearance_card).push(container(column![
            text("导航与快捷键").font(theme::display_cjk_font()).size(21).color(t.text_primary),
            row![action(if app.library.book.dock{"改用左侧导航"}else{"改用底部 Dock"},Event::Dock.into()),
                action("隐藏全部窗口内容   Ctrl L",Event::Curtain.into())].spacing(10),
            text("Ctrl K 切换页面    ·    Ctrl F 搜索消息    ·    Ctrl L 恢复显示").size(t.font_sm).color(t.text_secondary),
            text("隐藏内容只遮挡画面，任何人都可以恢复显示。").size(t.font_xs).color(t.text_muted),
        ].spacing(15)).width(Length::Fill).padding(20).style(theme::container_card(t))),
        Storage=>body.push(container(column![
            text("本机数据").font(theme::display_cjk_font()).size(21).color(t.text_primary),
            text(format!("索引    {}",crate::demo::mask_path(&app.db_path.display().to_string(),app.demo_mode))).size(t.font_sm).color(t.text_secondary),
            text("日记、摘录和提醒以明文保存在本地笔记文件，样例和正式归档分开保存。导出文件保存在 exports 目录。").size(t.font_sm).color(t.text_secondary),
            row![action("接入与重建索引",Message::SelectTab(NavTab::DataCenter)),
                action("管理导出",Message::SelectTab(NavTab::Export)),action("查看日记",Message::SelectTab(NavTab::Diary))].spacing(9)
        ].spacing(15)).width(Length::Fill).padding(20).style(theme::container_card(t))),
        About=>body.push(container(column![
            text(concat!("Mosu    ",env!("CARGO_PKG_VERSION"))).font(theme::display_cjk_font()).size(27).color(t.text_on_hero),
            text("本地聊天归档、检索与回顾").size(t.font_md).color(t.text_on_hero),
            text("原始聊天库只读。配置模型后，发起模型请求时相关上下文可能传给所选服务。").size(t.font_sm).color(t.text_on_hero_muted),
        ].spacing(18)).width(Length::Fill).padding(26).style(theme::container_hero(t)))
    };

    scrollable(container(body).padding([18.0, 24.0]))
        .height(Length::Fill)
        .into()
}

fn settings_status_color(status: &str, t: DesignTokens, ok: Color) -> Color {
    if status.contains("失败")
        || status.contains("错误")
        || status.contains("无效")
        || status.starts_with("请先")
    {
        t.status_err
    } else {
        ok
    }
}

fn model_input<'a>(
    value: &'a str,
    placeholder: &'static str,
    redacted: bool,
    on_input: fn(String) -> Message,
    t: DesignTokens,
) -> Element<'a, Message> {
    if redacted {
        super::readonly_sensitive_input(
            if value.is_empty() {
                String::new()
            } else {
                "[模型名已隐藏]".to_string()
            },
            placeholder,
            t,
        )
    } else {
        text_input(placeholder, value)
            .on_input(on_input)
            .padding(8)
            .size(t.font_sm)
            .style(theme::text_input_style(t))
            .into()
    }
}

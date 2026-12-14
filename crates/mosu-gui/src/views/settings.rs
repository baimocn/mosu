//! Settings view:
//! - 9-family model catalog with three-state availability badges
//! - Collect/Write dual-model heterogeneous cross-check indicator
//! - WeChat / QQ NT read-only directory configuration
//! - Light / Dark theme & Demo redaction switches

use iced::widget::{Column, Row, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};
use mosu_agent::{ALL_FAMILIES, ModelAvailability};

use crate::demo;
use crate::state::{Message, MosuApp};
use crate::theme::{self, DesignTokens};

/// Renders the Settings & Model Catalog view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    // 1. 9-family model catalog (three-state display)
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
                for item in &g.models {
                    let (state_label, state_color) = match item.availability {
                        ModelAvailability::Available => ("可用", t.status_ok),
                        ModelAvailability::Disabled => ("已禁用", t.status_warn),
                        ModelAvailability::Unconfigured => ("未配 Key", t.text_muted),
                    };
                    model_rows = model_rows.push(
                        row![
                            text(&item.model_id)
                                .size(t.font_xs)
                                .color(t.text_primary)
                                .width(Length::Fill),
                            container(text(state_label).size(t.font_xs))
                                .padding([1, 6])
                                .style(theme::container_badge(
                                    Color { a: 0.16, ..state_color },
                                    state_color,
                                    t.radius_sm,
                                )),
                        ]
                        .align_y(Alignment::Center),
                    );
                }
            } else {
                model_rows = model_rows.push(
                    text("未配置模型").size(t.font_xs).color(t.text_muted),
                );
            }

            let fam_color = theme::hex_color(info.color);
            r = r.push(
                container(
                    column![
                        row![
                            container(text(info.badge).size(t.font_xs))
                                .padding([2, 6])
                                .style(theme::container_badge(fam_color, Color::WHITE, t.radius_sm)),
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
                text("9 大家族模型目录（三态显示）")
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

    // 2. Collect / Write dual-model heterogeneous cross-check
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
                text("取证 / 成文双模型交叉核验")
                    .size(t.font_md)
                    .color(t.text_primary)
                    .width(Length::Fill),
                container(text(app.stage_routing.status_label()).size(t.font_xs))
                    .padding([3, 10])
                    .style(theme::container_badge(
                        Color { a: 0.16, ..routing_color },
                        routing_color,
                        t.radius_pill,
                    )),
            ]
            .align_y(Alignment::Center),
            row![
                column![
                    text("取证模型 (Collect)").size(t.font_xs).color(t.text_muted),
                    text_input("例如 deepseek-chat", &app.collect_model_input)
                        .on_input(Message::CollectModelChanged)
                        .padding(8)
                        .size(t.font_sm)
                        .style(theme::text_input_style(t)),
                ]
                .spacing(4)
                .width(Length::Fill),
                column![
                    text("成文复核模型 (Write，留空则单模型)").size(t.font_xs).color(t.text_muted),
                    text_input("例如 claude-sonnet-4", &app.write_model_input)
                        .on_input(Message::WriteModelChanged)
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
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 3. WeChat / QQ NT read-only paths + Appearance controls
    let paths_card = container(
        column![
            text("微信 / QQ NT 只读数据源路径配置")
                .size(t.font_md)
                .color(t.text_primary),
            text("微信只读目录（仅读取解密副本，绝不修改客户端原始数据库）")
                .size(t.font_xs)
                .color(t.text_muted),
            text_input(
                "微信数据路径...",
                &demo::mask_path(&app.wechat_data_path, app.demo_mode)
            )
            .on_input(Message::WeChatPathChanged)
            .padding(8)
            .size(t.font_sm)
            .style(theme::text_input_style(t)),
            text("QQ NT 只读目录")
                .size(t.font_xs)
                .color(t.text_muted),
            text_input(
                "QQ NT 数据路径...",
                &demo::mask_path(&app.qqnt_data_path, app.demo_mode)
            )
            .on_input(Message::QqNtPathChanged)
            .padding(8)
            .size(t.font_sm)
            .style(theme::text_input_style(t)),
        ]
        .spacing(t.space_xs),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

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

    let body = column![catalog_card, routing_card, paths_card, appearance_card]
        .spacing(t.space_md)
        .width(Length::Fill);

    scrollable(body).height(Length::Fill).into()
}

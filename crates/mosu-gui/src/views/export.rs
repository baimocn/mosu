//! Export Center view (`NavTab::Export`):
//! - Select single session or all sessions
//! - Choose export format (`HTML` / `JSON` / `CSV` / `TXT`)
//! - Configure output directory and incremental `ExportState` toggle
//! - Invoke `mosu_analytics::export_messages` and report output path + message count

use iced::widget::{Column, Row, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};
use mosu_analytics::ExportFormat;

use crate::demo;
use crate::state::{Message, MosuApp};
use crate::theme::{self, DesignTokens};

/// Renders the Export Center view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let mut format_row = Row::new().spacing(t.space_xs);
    for (fmt, label) in [
        (ExportFormat::Html, "HTML (离线网页)"),
        (ExportFormat::Json, "JSON (结构化)"),
        (ExportFormat::Csv, "CSV (表格)"),
        (ExportFormat::Txt, "TXT (纯文本)"),
    ] {
        let active = app.export_format == fmt;
        format_row = format_row.push(
            button(text(label).size(t.font_xs))
                .padding([6, 12])
                .style(theme::button_chip(t, active))
                .on_press(Message::ExportFormatChanged(fmt)),
        );
    }

    let mut session_list = Column::new().spacing(4);
    session_list = session_list.push(
        button(text("全部会话 (跨平台合集)").size(t.font_xs))
            .width(Length::Fill)
            .padding([6, 10])
            .style(theme::button_chip(t, app.export_session_id == "__all__"))
            .on_press(Message::ExportSessionChanged("__all__".to_string())),
    );
    for s in app.sessions.iter().take(15) {
        let active = app.export_session_id == s.id;
        session_list = session_list.push(
            button(
                text(format!(
                    "{} ({} 条)",
                    demo::mask_name(&s.title, app.demo_mode),
                    s.message_count
                ))
                .size(t.font_xs),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(theme::button_chip(t, active))
            .on_press(Message::ExportSessionChanged(s.id.clone())),
        );
    }

    let incremental_btn = button(
        text(if app.export_incremental {
            "增量续跑 (ExportState): 开启"
        } else {
            "增量续跑 (ExportState): 关闭"
        })
        .size(t.font_xs),
    )
    .padding([8, 14])
    .style(theme::button_chip(t, app.export_incremental))
    .on_press(Message::ToggleExportIncremental);

    let config_card = container(
        column![
            text("离线聊天记录导出中心")
                .size(t.font_md)
                .color(t.text_primary),
            text("1. 选择导出格式").size(t.font_xs).color(t.text_muted),
            format_row,
            text("2. 输出目录").size(t.font_xs).color(t.text_muted),
            text_input(
                "输入导出目录...",
                &demo::mask_path(&app.export_dir_input, app.demo_mode)
            )
            .on_input(Message::ExportDirChanged)
            .padding(8)
            .size(t.font_sm)
            .style(theme::text_input_style(t)),
            row![
                incremental_btn,
                button(text("开始导出").size(t.font_sm))
                    .padding([8, 20])
                    .style(theme::button_primary(t))
                    .on_press(Message::StartExportCenter),
            ]
            .spacing(t.space_md)
            .align_y(Alignment::Center),
            if let Some(status) = &app.export_status {
                container(
                    text(demo::mask_path(status, app.demo_mode))
                        .size(t.font_xs)
                        .color(t.status_ok),
                )
                .width(Length::Fill)
                .padding(t.space_sm)
                .style(theme::container_badge(
                    Color {
                        a: 0.14,
                        ..t.status_ok
                    },
                    t.status_ok,
                    t.radius_sm,
                ))
            } else {
                container(
                    text("支持全量导出或基于 .mosu_export_state.json 的增量续跑。")
                        .size(t.font_xs)
                        .color(t.text_muted),
                )
            },
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let session_card = container(
        column![
            text("3. 选择导出范围（会话）")
                .size(t.font_md)
                .color(t.text_primary),
            scrollable(session_list).height(Length::Fixed(360.0)),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fixed(320.0))
    .padding(t.space_md)
    .style(theme::container_card(t));

    let body = row![config_card, session_card]
        .spacing(t.space_md)
        .width(Length::Fill);

    scrollable(body).height(Length::Fill).into()
}

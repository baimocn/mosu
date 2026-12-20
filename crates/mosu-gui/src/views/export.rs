//! Export Center view (`NavTab::Export`):
//! - Select single session or all sessions
//! - Choose export format (`HTML` / `JSON` / `CSV` / `TXT`)
//! - Configure output directory and incremental `ExportState` toggle
//! - Start a background export and report the exported message count

use iced::widget::{
    Column, Row, Space, button, column, container, row, scrollable, text, text_input,
};
use iced::{Alignment, Color, Element, Length};
use mosu_analytics::ExportFormat;

use crate::demo;
use crate::state::{Message, MosuApp};
use crate::theme::{self, DesignTokens};

/// Renders the Export Center view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let compact = app.layout.workspace_width() < 820.0;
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
        button(text("全部会话（跨平台合集）").size(t.font_sm))
            .width(Length::Fill)
            .padding([8, 10])
            .style(theme::button_nav(t, app.export_session.is_none()))
            .on_press(Message::ExportSessionChanged(None)),
    );
    let filter = app.export_session_filter.trim().to_lowercase();
    let matching_sessions: Vec<_> = app
        .sessions
        .iter()
        .filter(|session| {
            session.message_count > 0
                && (filter.is_empty()
                    || session.title.to_lowercase().contains(&filter)
                    || session.id.to_lowercase().contains(&filter))
        })
        .collect();
    for s in matching_sessions.iter().take(100) {
        let active = app
            .export_session
            .as_ref()
            .is_some_and(|key| key.id == s.id && key.source == s.source);
        let source = if s.source == mosu_model::SourceKind::WeChat {
            ("微信", t.brand_wechat)
        } else {
            ("QQ", t.brand_qq)
        };
        session_list = session_list.push(
            button(
                row![
                    container(text(source.0).size(11.0).color(source.1))
                        .padding([2, 6])
                        .style(theme::source_badge(t, source.1)),
                    text(demo::mask_name(&s.title, app.demo_mode))
                        .size(t.font_sm)
                        .color(if active {
                            t.accent_primary
                        } else {
                            t.text_primary
                        })
                        .width(Length::Fill),
                    text(format!("{} 条", s.message_count))
                        .size(t.font_xs)
                        .color(t.text_muted),
                ]
                .spacing(t.space_sm)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([7, 9])
            .style(theme::button_nav(t, active))
            .on_press(Message::ExportSessionChanged(Some(
                crate::state::SessionKey {
                    id: s.id.clone(),
                    source: s.source,
                },
            ))),
        );
    }

    let incremental_btn = button(
        text(if app.export_incremental {
            "已开启"
        } else {
            "已关闭"
        })
        .size(t.font_xs),
    )
    .padding([8, 14])
    .style(theme::button_chip(t, app.export_incremental))
    .on_press(Message::ToggleExportIncremental);

    let export_btn = if app.export_exporting {
        button(text("正在后台导出…").size(t.font_sm))
            .padding([8, 20])
            .style(theme::button_secondary(t))
    } else {
        button(
            text(if app.demo_mode {
                "导出脱敏副本"
            } else {
                "开始导出"
            })
            .size(t.font_sm),
        )
        .padding([8, 20])
        .style(theme::button_primary(t))
        .on_press(Message::StartExportCenter)
    };

    let dir_field: Element<'_, Message> = if app.demo_mode {
        container(
            text(demo::mask_path(&app.export_dir_input, true))
                .size(t.font_sm)
                .color(t.text_secondary),
        )
        .width(Length::Fill)
        .padding(8)
        .style(theme::container_input(t))
        .into()
    } else {
        text_input("输入导出目录...", &app.export_dir_input)
            .on_input(Message::ExportDirChanged)
            .padding(8)
            .size(t.font_sm)
            .style(theme::text_input_style(t))
            .into()
    };

    let status: Element<'_, Message> = if let Some(error) = &app.export_error {
        let display = if app.demo_mode {
            "导出失败；关闭演示脱敏后可查看详细原因".to_string()
        } else {
            error.clone()
        };
        container(text(display).size(t.font_xs).color(t.status_err))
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
    } else if let Some(status) = &app.export_status {
        let mut details = column![text(status).size(t.font_xs).color(t.status_ok)].spacing(3);
        if !app.demo_mode
            && let Some(path) = &app.last_export_path
        {
            details = details.push(
                text(path.display().to_string())
                    .size(t.font_xs)
                    .color(t.text_secondary),
            );
        }
        container(details)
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
            .into()
    } else {
        container(
            text("支持按会话或全库后台导出，可按日期筛选并增量续跑。")
                .size(t.font_xs)
                .color(t.text_muted),
        )
        .into()
    };

    let settings = column![
        row![
            column![
                text("离线记录导出")
                    .font(theme::display_cjk_font())
                    .size(22.0)
                    .color(t.text_primary),
                text(if app.using_demo_fallback {
                    "当前归档为演示样例"
                } else {
                    "读取完整本地索引，不依赖启动缓存"
                })
                .size(t.font_xs)
                .color(t.text_muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            container(
                row![
                    theme::icon("shield", t.accent_primary),
                    text("只读导出").size(t.font_xs).color(t.accent_primary),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([4, 10])
            .style(theme::source_badge(t, t.accent_primary)),
        ]
        .align_y(Alignment::Center),
        container(Space::new().width(1).height(1))
            .width(Length::Fill)
            .style(theme::container_badge(t.divider, t.divider, 0.0)),
        column![
            text("导出格式").size(t.font_xs).color(t.text_muted),
            format_row.wrap(),
        ]
        .spacing(6),
        column![
            text("日期范围（留空不限）")
                .size(t.font_xs)
                .color(t.text_muted),
            row![
                text_input("开始 YYYY-MM-DD", &app.export_start_date)
                    .on_input(Message::ExportStartDateChanged)
                    .on_submit(Message::StartExportCenter)
                    .padding(8)
                    .size(t.font_sm)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                text_input("结束 YYYY-MM-DD", &app.export_end_date)
                    .on_input(Message::ExportEndDateChanged)
                    .on_submit(Message::StartExportCenter)
                    .padding(8)
                    .size(t.font_sm)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
            ]
            .spacing(8),
        ]
        .spacing(6),
        column![
            text(match (app.using_demo_fallback, app.demo_mode) {
                (true, true) => "输出目录（演示数据/演示脱敏，不含媒体）",
                (true, false) => "输出目录（另存到「演示数据」子目录）",
                (false, true) => "输出目录（另存到「演示脱敏」子目录，不含媒体）",
                (false, false) => "输出目录",
            })
            .size(t.font_xs)
            .color(t.text_muted),
            dir_field,
        ]
        .spacing(6),
        column![
            text("增量续跑").size(t.font_xs).color(t.text_muted),
            incremental_btn,
        ]
        .spacing(6),
    ]
    .spacing(t.space_sm);
    let footer = column![
        status,
        row![
            column![
                text("当前范围").size(t.font_xs).color(t.text_muted),
                text(if app.export_session.is_none() {
                    format!(
                        "全部会话 · {} 个含消息会话",
                        app.sessions
                            .iter()
                            .filter(|session| session.message_count > 0)
                            .count()
                    )
                } else {
                    app.sessions
                        .iter()
                        .find(|session| {
                            app.export_session.as_ref().is_some_and(|key| {
                                key.id == session.id && key.source == session.source
                            })
                        })
                        .map_or_else(
                            || "已选会话".to_string(),
                            |session| {
                                format!(
                                    "{} · {} 条消息",
                                    demo::mask_name(&session.title, app.demo_mode),
                                    super::format_count(session.message_count)
                                )
                            },
                        )
                })
                .size(t.font_sm)
                .color(t.text_primary),
            ]
            .spacing(2)
            .width(Length::Fill),
            export_btn,
        ]
        .spacing(t.space_md)
        .align_y(Alignment::End)
    ]
    .spacing(t.space_sm);

    let config_card = |content| {
        container(content)
            .width(Length::Fill)
            .padding([20.0, 22.0])
            .style(theme::container_card(t))
    };

    let session_filter_field: Element<'_, Message> = if app.demo_mode {
        super::readonly_sensitive_input(
            demo::mask_content(&app.export_session_filter, true),
            "搜索会话标题或 ID…",
            t,
        )
    } else {
        text_input("搜索会话标题或 ID…", &app.export_session_filter)
            .on_input(Message::ExportSessionFilterChanged)
            .padding(8)
            .size(t.font_sm)
            .style(theme::text_input_style(t))
            .into()
    };
    let session_card = container(
        column![
            text("导出范围（会话）")
                .font(theme::display_cjk_font())
                .size(20.0)
                .color(t.text_primary),
            session_filter_field,
            text(format!(
                "匹配 {} 个会话 · 列表最多显示前 100 个",
                matching_sessions.len()
            ))
            .size(t.font_xs)
            .color(t.text_muted),
            scrollable(session_list)
                .height(if compact {
                    Length::Fixed(132.0)
                } else {
                    Length::Fill
                })
                .style(theme::scroll(t)),
        ]
        .spacing(t.space_sm),
    )
    .width(if compact {
        Length::Fill
    } else {
        Length::Fixed(366.0)
    })
    .height(if compact {
        Length::Shrink
    } else {
        Length::Fill
    })
    .padding([20.0, 18.0])
    .style(theme::container_card(t));

    if compact {
        let content = column![session_card, config_card(settings)]
            .width(Length::Fill)
            .spacing(t.space_md);
        column![
            scrollable(content)
                .height(Length::Fill)
                .width(Length::Fill)
                .style(theme::scroll(t)),
            container(footer)
                .width(Length::Fill)
                .padding([10.0, 16.0])
                .style(theme::container_card(t)),
        ]
        .spacing(t.space_sm)
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        let settings = settings
            .push(Space::new().height(Length::Fill))
            .push(footer);
        row![config_card(settings).height(Length::Fill), session_card]
            .spacing(t.space_md)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([18.0, 20.0])
            .into()
    }
}

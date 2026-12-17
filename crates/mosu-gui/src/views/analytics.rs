//! Offline analytics workbench: compact filters, KPI summary, activity chart,
//! AI insight panel, rankings, sentiment, profile and local export.

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Text};
use iced::widget::{
    Column, NativeSpace as Space, Row, button, column, container, row, scrollable, text, text_input,
};
use iced::{Alignment, Color, Element, Length, Pixels, Point, Rectangle, Renderer, Size, Theme};
use mosu_analytics::ExportFormat;
use mosu_model::SourceKind;

use crate::demo;
use crate::state::{AnalyticsKindFilter, AnalyticsScope, Message, MosuApp, SourceFilter};
use crate::theme::{self, DesignTokens};

/// Renders the analytics workspace. The first viewport leads with scan-friendly
/// KPIs and one primary chart; secondary panels follow below.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let overview = app
        .analytics_snapshot
        .as_ref()
        .map_or(&app.overview, |snapshot| &snapshot.overview);
    let total_messages = overview.total_messages;
    let active_sessions = overview.total_sessions;
    let peak = app
        .time_distribution
        .hourly
        .iter()
        .max_by_key(|bucket| bucket.count)
        .filter(|bucket| bucket.count > 0)
        .map_or_else(
            || "—".to_string(),
            |bucket| format!("{:02}:00", bucket.hour),
        );
    let primary_source = if app.analytics_source == SourceFilter::WeChat {
        format!("微信 · {}", overview.by_source.wechat)
    } else if app.analytics_source == SourceFilter::QqNt {
        format!("QQ NT · {}", overview.by_source.qqnt)
    } else if overview.by_source.wechat >= overview.by_source.qqnt {
        format!("微信 · {}", overview.by_source.wechat)
    } else {
        format!("QQ NT · {}", overview.by_source.qqnt)
    };

    let mut scope_filters = Row::new().spacing(4).align_y(Alignment::Center);
    for scope in [
        AnalyticsScope::Global,
        AnalyticsScope::Session,
        AnalyticsScope::Contact,
    ] {
        scope_filters = scope_filters.push(filter_chip(
            scope.label(),
            app.analytics_scope == scope,
            Message::AnalyticsScopeChanged(scope),
            t,
        ));
    }
    let mut source_filters = Row::new().spacing(4).align_y(Alignment::Center);
    for source in [SourceFilter::All, SourceFilter::WeChat, SourceFilter::QqNt] {
        source_filters = source_filters.push(filter_chip(
            source.label(),
            app.analytics_source == source,
            Message::AnalyticsSourceChanged(source),
            t,
        ));
    }
    let mut kind_filters = Row::new().spacing(4).align_y(Alignment::Center);
    for kind in [
        AnalyticsKindFilter::All,
        AnalyticsKindFilter::Text,
        AnalyticsKindFilter::Media,
    ] {
        kind_filters = kind_filters.push(filter_chip(
            kind.label(),
            app.analytics_kind_filter == kind,
            Message::AnalyticsKindChanged(kind),
            t,
        ));
    }
    let session_selector: Element<'_, Message> = if app.analytics_scope == AnalyticsScope::Global {
        text("全库范围").size(t.font_xs).color(t.text_muted).into()
    } else {
        text_input("会话或联系人 ID", &app.analytics_session_id)
            .on_input(Message::AnalyticsSessionChanged)
            .padding([6, 8])
            .size(t.font_xs)
            .style(theme::text_input_style(t))
            .width(Length::Fixed(178.0))
            .into()
    };
    let run_label = if app.analytics_loading {
        "计算中…"
    } else {
        "运行分析"
    };
    let run_button: Element<'_, Message> = button(text(run_label).size(t.font_xs))
        .padding([6, 12])
        .style(theme::button_primary(t))
        .on_press_maybe((!app.analytics_loading).then_some(Message::RunAnalytics))
        .into();
    let active_filter_summary = format!(
        "{} · {} · {} · {}~{}",
        app.analytics_scope.label(),
        app.analytics_source.label(),
        app.analytics_kind_filter.label(),
        if app.analytics_start_date.trim().is_empty() {
            "不限"
        } else {
            app.analytics_start_date.trim()
        },
        if app.analytics_end_date.trim().is_empty() {
            "不限"
        } else {
            app.analytics_end_date.trim()
        }
    );
    let filter_context_label: Element<'_, Message> = if app.analytics_filters_open {
        text("对象 / 来源 / 类型 / 日期")
            .size(t.font_xs)
            .color(t.text_muted)
            .into()
    } else {
        text(active_filter_summary)
            .size(t.font_xs)
            .color(t.text_muted)
            .into()
    };
    let filter_header = row![
        button(
            row![
                theme::icon("filter", t.text_secondary),
                text("筛选").size(t.font_xs).color(t.text_primary),
            ]
            .spacing(5),
        )
        .padding([5, 8])
        .style(theme::button_tool(t, app.analytics_filters_open))
        .on_press(Message::ToggleAnalyticsFilters),
        filter_context_label,
        Space::new().width(Length::Fill),
        run_button,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let filters = if app.analytics_filters_open {
        let context_row: Element<'_, Message> = if app.analytics_scope == AnalyticsScope::Global {
            column![].into()
        } else {
            row![
                text("范围").size(t.font_xs).color(t.text_muted),
                session_selector
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
        };
        column![
            row![
                text("对象").size(t.font_xs).color(t.text_muted),
                scope_filters,
                Space::new().width(Length::Fill),
                text("来源").size(t.font_xs).color(t.text_muted),
                source_filters,
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text("类型").size(t.font_xs).color(t.text_muted),
                kind_filters,
                text_input("开始 YYYY-MM-DD", &app.analytics_start_date)
                    .on_input(Message::AnalyticsStartChanged)
                    .padding([6, 7])
                    .size(t.font_xs)
                    .style(theme::text_input_style(t))
                    .width(Length::Fixed(118.0)),
                text_input("结束 YYYY-MM-DD", &app.analytics_end_date)
                    .on_input(Message::AnalyticsEndChanged)
                    .padding([6, 7])
                    .size(t.font_xs)
                    .style(theme::text_input_style(t))
                    .width(Length::Fixed(118.0)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            context_row,
        ]
        .spacing(7)
    } else {
        column![]
    };
    let mut filter_bar = column![filter_header].spacing(7);
    if app.analytics_filters_open {
        filter_bar = filter_bar.push(filters);
    }
    if let Some(error) = &app.analytics_error {
        filter_bar = filter_bar.push(text(error).size(t.font_xs).color(t.status_err));
    }
    let filter_bar = container(filter_bar)
        .width(Length::Fill)
        .padding([8, 12])
        .style(theme::container_elevated(t));

    let kpi_row = row![
        kpi_tile("消息总数", total_messages.to_string(), t.text_primary, t),
        kpi_tile("活跃会话", active_sessions.to_string(), t.text_primary, t),
        kpi_tile("峰值时段", peak, t.text_primary, t),
        kpi_tile("主要来源", primary_source, t.brand_wechat, t),
    ]
    .spacing(8);

    let hourly_counts = hourly_counts(app);
    let chart_widget = Canvas::new(HourlyBarChart {
        hourly: hourly_counts,
        tokens: t,
    })
    .width(Length::Fill)
    .height(Length::Fixed(226.0));
    let chart_column = column![
        row![
            text("24 小时活跃度").size(t.font_sm).color(t.text_primary),
            Space::new().width(Length::Fill),
            text(format!("{} 条消息", app.time_distribution.total))
                .size(t.font_xs)
                .color(t.text_muted),
        ]
        .align_y(Alignment::Center),
        chart_widget,
    ]
    .spacing(4)
    .width(Length::Fill);

    let summary_content: Element<'_, Message> = if app.analytics_ai_loading {
        text("正在生成摘要…")
            .size(t.font_xs)
            .color(t.text_muted)
            .into()
    } else if let Some(summary) = &app.analytics_ai_summary {
        text(demo::mask_content(summary, app.demo_mode))
            .size(t.font_sm)
            .color(t.text_secondary)
            .into()
    } else {
        button(
            row![
                theme::icon("spark", t.accent_primary),
                text("生成当前统计摘要")
                    .size(t.font_xs)
                    .color(t.accent_primary),
            ]
            .spacing(6),
        )
        .padding([6, 9])
        .style(theme::button_tool(t, false))
        .on_press_maybe(
            (!app.analytics_ai_loading && app.analytics_snapshot.is_some())
                .then_some(Message::SummarizeAnalytics),
        )
        .into()
    };
    let summary_refresh: Element<'_, Message> = if app.analytics_ai_summary.is_some() {
        button(theme::icon("refresh", t.text_muted))
            .padding(5)
            .style(theme::button_tool(t, false))
            .on_press_maybe(
                (!app.analytics_ai_loading && app.analytics_snapshot.is_some())
                    .then_some(Message::SummarizeAnalytics),
            )
            .into()
    } else {
        Space::new().width(0).into()
    };
    let insight_panel = container(
        column![
            row![
                text("AI 洞察").size(t.font_sm).color(t.text_primary),
                text("仅基于统计").size(10.0).color(t.text_muted),
                Space::new().width(Length::Fill),
                summary_refresh,
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            summary_content,
        ]
        .spacing(8),
    )
    .width(Length::Fixed(300.0))
    .padding(12)
    .style(theme::container_elevated(t));

    let headline_row = row![chart_column, insight_panel]
        .spacing(18)
        .align_y(Alignment::Start);

    let mut ranking = Column::new().spacing(5);
    if app.top_sessions.is_empty() {
        ranking = ranking.push(
            text("当前范围暂无活跃会话")
                .size(t.font_xs)
                .color(t.text_muted),
        );
    } else {
        for (idx, item) in app.top_sessions.iter().take(8).enumerate() {
            let src_color = match item.source {
                SourceKind::WeChat => t.brand_wechat,
                SourceKind::QqNt => t.brand_qq,
            };
            ranking = ranking.push(
                row![
                    text(format!("{:02}", idx + 1))
                        .size(t.font_xs)
                        .color(t.text_muted)
                        .width(Length::Fixed(20.0)),
                    container(
                        text(if item.source == SourceKind::WeChat {
                            "微信"
                        } else {
                            "QQ"
                        })
                        .size(10.0)
                        .color(src_color)
                    )
                    .padding([1, 5])
                    .style(theme::container_badge(
                        Color {
                            a: 0.12,
                            ..src_color
                        },
                        src_color,
                        t.radius_sm,
                    )),
                    text(demo::mask_name(&item.title, app.demo_mode))
                        .size(t.font_sm)
                        .color(t.text_primary)
                        .width(Length::Fill),
                    text(format!("{}", item.message_count))
                        .size(t.font_xs)
                        .color(t.text_muted),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            );
        }
    }
    let ranking_section = column![
        row![
            text("高频会话").size(t.font_sm).color(t.text_primary),
            Space::new().width(Length::Fill),
            app.top_sessions.first().map_or_else(
                || text("").size(t.font_xs),
                |top| text(format!("最高 {} 条", top.message_count))
                    .size(t.font_xs)
                    .color(t.text_muted),
            ),
        ]
        .align_y(Alignment::Center),
        ranking,
    ]
    .spacing(8)
    .width(Length::Fill);

    let mut keyword_rows = Column::new().spacing(5);
    if app.top_keywords.is_empty() {
        keyword_rows = keyword_rows.push(text("暂无关键词").size(t.font_xs).color(t.text_muted));
    } else {
        for chunk in app.top_keywords.chunks(2) {
            let mut row = Row::new().spacing(5);
            for keyword in chunk {
                row = row.push(
                    container(
                        row![
                            text(demo::mask_content(&keyword.word, app.demo_mode))
                                .size(t.font_xs)
                                .color(t.text_primary),
                            text(keyword.count.to_string())
                                .size(10.0)
                                .color(t.text_muted),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([4, 7])
                    .style(theme::container_badge(
                        t.bg_card_elevated,
                        t.text_primary,
                        t.radius_sm,
                    )),
                );
            }
            keyword_rows = keyword_rows.push(row);
        }
    }
    let keyword_section = column![
        text("高频词").size(t.font_sm).color(t.text_primary),
        keyword_rows,
    ]
    .spacing(8);

    let sentiment = &app.sentiment_summary;
    let neutral_rate = (1.0 - sentiment.positive_rate - sentiment.negative_rate).max(0.0);
    let sentiment_section = column![
        row![
            text("情感倾向").size(t.font_sm).color(t.text_primary),
            Space::new().width(Length::Fill),
            text(format!("均值 {:+.2}", sentiment.avg_score))
                .size(t.font_xs)
                .color(t.text_muted),
        ]
        .align_y(Alignment::Center),
        row![
            sentiment_pill(
                "正向",
                sentiment.positive,
                sentiment.positive_rate,
                t.status_ok,
                t
            ),
            sentiment_pill("中性", sentiment.neutral, neutral_rate, t.text_muted, t),
            sentiment_pill(
                "负向",
                sentiment.negative,
                sentiment.negative_rate,
                t.status_err,
                t
            ),
        ]
        .spacing(5),
    ]
    .spacing(8);

    let side_column = column![
        container(keyword_section)
            .width(Length::Fill)
            .padding(12)
            .style(theme::container_elevated(t)),
        container(sentiment_section)
            .width(Length::Fill)
            .padding(12)
            .style(theme::container_elevated(t)),
    ]
    .spacing(8)
    .width(Length::Fixed(300.0));
    let secondary_row = row![ranking_section, side_column]
        .spacing(18)
        .align_y(Alignment::Start);

    let mut body = column![
        column![
            text("分析概览").size(t.font_xl).color(t.text_primary),
            text("按范围、来源与类型查看本地归档")
                .size(t.font_sm)
                .color(t.text_muted),
        ]
        .spacing(t.space_xs),
        filter_bar,
        kpi_row,
        headline_row,
        secondary_row,
    ]
    .spacing(14)
    .width(Length::Fill);

    if let Some(profile) = &app.user_profile {
        let mut insights = Column::new().spacing(2);
        for insight in profile.insights.iter().take(3) {
            insights = insights.push(
                text(format!("· {}", demo::mask_content(insight, app.demo_mode)))
                    .size(t.font_xs)
                    .color(t.text_secondary),
            );
        }
        let profile_panel = container(
            row![
                column![
                    text("个人画像").size(t.font_sm).color(t.text_primary),
                    text(format!(
                        "{} 活跃天 · 夜猫指数 {:.0}% · 平均 {:.1} 字",
                        profile.active_days,
                        profile.rhythm.night_owl_index * 100.0,
                        profile.avg_message_length
                    ))
                    .size(t.font_xs)
                    .color(t.text_muted),
                ]
                .spacing(3)
                .width(Length::Fixed(280.0)),
                insights,
            ]
            .spacing(18)
            .align_y(Alignment::Start),
        )
        .width(Length::Fill)
        .padding(12)
        .style(theme::container_elevated(t));
        body = body.push(profile_panel);
    }

    let export_row = row![
        text("导出").size(t.font_xs).color(t.text_muted),
        Space::new().width(Length::Fill),
        export_btn("HTML", ExportFormat::Html, t),
        export_btn("JSON", ExportFormat::Json, t),
        export_btn("CSV", ExportFormat::Csv, t),
        export_btn("TXT", ExportFormat::Txt, t),
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    let mut export_section = column![export_row].spacing(3);
    if let Some(status) = &app.export_status {
        export_section = export_section.push(
            text(demo::mask_path(status, app.demo_mode))
                .size(10.0)
                .color(t.text_muted),
        );
    }
    body = body.push(export_section);

    container(
        scrollable(body)
            .height(Length::Fill)
            .style(theme::scroll(t)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(iced::Padding {
        top: 12.0,
        right: 16.0,
        bottom: 16.0,
        left: 16.0,
    })
    .style(theme::container_surface(t))
    .into()
}

fn hourly_counts(app: &MosuApp) -> [u64; 24] {
    let mut counts = [0u64; 24];
    for bucket in &app.time_distribution.hourly {
        if usize::from(bucket.hour) < 24 {
            counts[usize::from(bucket.hour)] = bucket.count;
        }
    }
    counts
}

fn filter_chip<'a>(
    label: &'a str,
    active: bool,
    message: Message,
    t: DesignTokens,
) -> Element<'a, Message> {
    button(text(label).size(t.font_xs))
        .padding([4, 8])
        .style(theme::button_chip(t, active))
        .on_press(message)
        .into()
}

fn kpi_tile<'a>(
    label: &'a str,
    value: String,
    color: Color,
    t: DesignTokens,
) -> Element<'a, Message> {
    container(
        column![
            text(label).size(t.font_xs).color(t.text_muted),
            text(value).size(t.font_lg).color(color),
        ]
        .spacing(2),
    )
    .width(Length::Fill)
    .padding([9, 11])
    .style(theme::container_elevated(t))
    .into()
}

fn sentiment_pill<'a>(
    label: &'a str,
    count: u64,
    rate: f64,
    color: Color,
    t: DesignTokens,
) -> Element<'a, Message> {
    container(
        column![
            text(label).size(10.0).color(color),
            text(format!("{} · {:.0}%", count, rate * 100.0))
                .size(t.font_xs)
                .color(t.text_primary),
        ]
        .spacing(1),
    )
    .width(Length::Fill)
    .padding([5, 7])
    .style(theme::container_badge(
        Color { a: 0.10, ..color },
        t.text_primary,
        t.radius_sm,
    ))
    .into()
}

fn export_btn<'a>(label: &'a str, fmt: ExportFormat, t: DesignTokens) -> Element<'a, Message> {
    button(text(label).size(t.font_xs))
        .padding([5, 9])
        .style(theme::button_secondary(t))
        .on_press(Message::ExportAnalytics(fmt))
        .into()
}

/// Saved filter context for the shell's adjustable sidebar.
pub fn context_view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let snapshot_label = if app.analytics_snapshot.is_some() {
        "已应用当前筛选"
    } else {
        "全局索引快照"
    };
    let total = app
        .analytics_snapshot
        .as_ref()
        .map_or(app.time_distribution.total, |snap| {
            snap.time_distribution.total
        });
    let top_hour = app
        .time_distribution
        .hourly
        .iter()
        .max_by_key(|bucket| bucket.count)
        .filter(|bucket| bucket.count > 0)
        .map_or_else(
            || "—".to_string(),
            |bucket| format!("{:02}:00", bucket.hour),
        );
    column![
        container(
            column![
                text("分析").size(t.font_lg).color(t.text_primary),
                text(snapshot_label).size(t.font_xs).color(t.text_muted),
            ]
            .spacing(3),
        )
        .padding(iced::Padding {
            top: 16.0,
            right: 16.0,
            bottom: 8.0,
            left: 16.0,
        }),
        container(
            column![
                text("当前范围").size(t.font_xs).color(t.text_muted),
                text(app.analytics_scope.label())
                    .size(t.font_sm)
                    .color(t.text_primary),
                text(format!(
                    "{} · {}",
                    app.analytics_source.label(),
                    app.analytics_kind_filter.label()
                ))
                .size(t.font_xs)
                .color(t.text_muted),
                button(
                    row![
                        theme::icon("filter", t.text_secondary),
                        text(if app.analytics_filters_open {
                            "收起筛选"
                        } else {
                            "展开筛选"
                        })
                        .size(t.font_xs),
                    ]
                    .spacing(5),
                )
                .padding([5, 8])
                .style(theme::button_tool(t, app.analytics_filters_open))
                .on_press(Message::ToggleAnalyticsFilters),
            ]
            .spacing(6),
        )
        .padding(iced::Padding {
            top: 10.0,
            right: 16.0,
            bottom: 10.0,
            left: 16.0,
        }),
        container(
            column![
                text("快照").size(t.font_xs).color(t.text_muted),
                row![
                    text(total.to_string())
                        .size(t.font_lg)
                        .color(t.text_primary),
                    text(" 条").size(t.font_xs).color(t.text_muted),
                ]
                .align_y(Alignment::End),
                text(format!("峰值 {top_hour}"))
                    .size(t.font_xs)
                    .color(t.text_muted),
                text(format!("{} 个高频会话", app.top_sessions.len()))
                    .size(t.font_xs)
                    .color(t.text_muted),
            ]
            .spacing(5),
        )
        .padding(iced::Padding {
            top: 8.0,
            right: 16.0,
            bottom: 10.0,
            left: 16.0,
        }),
        container(
            text("单联系人分析限定与其直接会话")
                .size(10.0)
                .color(t.text_muted),
        )
        .padding(16),
    ]
    .spacing(2)
    .into()
}

/// Custom `iced::widget::canvas` program drawing the 24-hour activity chart.
pub struct HourlyBarChart {
    pub hourly: [u64; 24],
    pub tokens: DesignTokens,
}

impl canvas::Program<Message> for HourlyBarChart {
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
        let pad_left = 28.0_f32;
        let pad_right = 8.0_f32;
        let pad_top = 16.0_f32;
        let pad_bottom = 28.0_f32;
        let plot_w = (bounds.width - pad_left - pad_right).max(24.0);
        let plot_h = (bounds.height - pad_top - pad_bottom).max(24.0);
        let max_val = self.hourly.iter().copied().max().unwrap_or(1).max(1);

        // Quiet horizontal guides help read bar height without competing with data.
        for step in 0..=2 {
            let y = pad_top + plot_h * (step as f32 / 2.0);
            frame.fill_rectangle(
                Point::new(pad_left, y),
                Size::new(plot_w, 1.0),
                Color {
                    a: if step == 2 { 1.0 } else { 0.5 },
                    ..self.tokens.divider
                },
            );
        }
        frame.fill_text(Text {
            content: max_val.to_string(),
            position: Point::new(2.0, pad_top - 5.0),
            color: self.tokens.text_muted,
            size: Pixels(10.0),
            ..Text::default()
        });

        let slot_w = plot_w / 24.0;
        let bar_w = (slot_w * 0.64).max(4.0);
        for (hour, &count) in self.hourly.iter().enumerate() {
            let ratio = count as f32 / max_val as f32;
            let bar_h = ratio * plot_h;
            let x = pad_left + hour as f32 * slot_w + (slot_w - bar_w) * 0.5;
            let y = pad_top + plot_h - bar_h;
            let bar_color = if hour < 6 {
                self.tokens.brand_qq
            } else {
                self.tokens.accent_primary
            };
            if bar_h > 0.0 {
                frame.fill_rectangle(Point::new(x, y), Size::new(bar_w, bar_h), bar_color);
            }
            if hour % 3 == 0 {
                frame.fill_text(Text {
                    content: format!("{hour:02}"),
                    position: Point::new(x, pad_top + plot_h + 6.0),
                    color: self.tokens.text_muted,
                    size: Pixels(10.0),
                    ..Text::default()
                });
            }
        }
        vec![frame.into_geometry()]
    }
}

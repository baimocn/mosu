//! Offline analytics workbench: compact filters, KPI summary, activity chart,
//! AI insight panel, rankings, sentiment, profile and local export.

use iced::widget::{
    Column, Row, Space, button, column, container, row, scrollable, text, text_input,
};
use iced::{Alignment, Color, Element, Length};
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
        .report()
        .time_distribution
        .hourly
        .iter()
        .max_by_key(|bucket| bucket.count)
        .filter(|bucket| bucket.count > 0)
        .map_or_else(
            || "—".to_string(),
            |bucket| format!("{:02}:00", bucket.hour),
        );
    let primary_source = if total_messages == 0 {
        "—".into()
    } else if app.analytics_snapshot.is_some() && app.analytics_source == SourceFilter::WeChat {
        format!("微信 · {}", super::format_count(overview.by_source.wechat))
    } else if app.analytics_snapshot.is_some() && app.analytics_source == SourceFilter::QqNt {
        format!("QQ NT · {}", super::format_count(overview.by_source.qqnt))
    } else if overview.by_source.wechat >= overview.by_source.qqnt {
        format!("微信 · {}", super::format_count(overview.by_source.wechat))
    } else {
        format!("QQ NT · {}", super::format_count(overview.by_source.qqnt))
    };

    let mut scope_filters = Row::new().spacing(4).align_y(Alignment::Center);
    for scope in [AnalyticsScope::Global, AnalyticsScope::Session] {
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
    } else if app.demo_mode {
        container(super::readonly_sensitive_input(
            demo::mask_content(&app.analytics_session_id, true),
            "会话 ID",
            t,
        ))
        .width(Length::Fixed(178.0))
        .into()
    } else {
        text_input("会话 ID", &app.analytics_session_id)
            .on_input(Message::AnalyticsSessionChanged)
            .padding([6, 8])
            .size(t.font_xs)
            .style(theme::text_input_style(t))
            .width(Length::Fixed(178.0))
            .into()
    };
    let analytics_wait = app
        .analytics_request
        .started_at
        .map_or_else(String::new, |started| {
            format!(" · {}s", started.elapsed().as_secs())
        });
    let run_label = if app.analytics_request.is_running() {
        format!("计算中{analytics_wait}")
    } else {
        "运行分析".to_string()
    };
    let run_button: Element<'_, Message> = button(text(run_label).size(t.font_xs))
        .padding([6, 12])
        .style(theme::button_primary(t))
        .on_press_maybe((!app.analytics_request.is_running()).then_some(Message::RunAnalytics))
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
        filter_bar = filter_bar.push(
            text(if app.demo_mode {
                "分析失败，请检查条件及索引。"
            } else {
                error.as_str()
            })
            .size(t.font_xs)
            .color(t.status_err),
        );
    }
    let filter_bar = container(filter_bar)
        .width(Length::Fill)
        .padding([8, 12])
        .style(theme::container_elevated(t));

    let annual_generate_btn = button(
        row![
            theme::icon("calendar", t.accent_primary),
            text(
                if app.analytics_request.is_running() && app.annual_report_active_year.is_some() {
                    "生成中…"
                } else {
                    "生成年度回顾"
                }
            )
            .size(t.font_xs)
            .color(t.accent_primary),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 11])
    .style(theme::button_tool(
        t,
        app.annual_report_active_year.is_some(),
    ))
    .on_press_maybe((!app.analytics_request.is_running()).then_some(Message::GenerateAnnualReport));
    let annual_export_btn: Element<'_, Message> = if app.annual_report_active_year.is_some()
        && app.analytics_snapshot.is_some()
        && !app.analytics_request.is_running()
    {
        button(
            row![
                theme::icon("folder", t.text_secondary),
                text("导出 HTML").size(t.font_xs)
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 11])
        .style(theme::button_secondary(t))
        .on_press(Message::ExportAnnualReport)
        .into()
    } else {
        Space::new().width(0).into()
    };
    let annual_control = container(
        row![
            theme::icon("spark", t.accent_primary),
            text("年度回顾").size(t.font_sm).color(t.text_primary),
            text_input("年份，例如 2026", &app.annual_report_year)
                .on_input(Message::AnnualYearChanged)
                .on_submit(Message::GenerateAnnualReport)
                .padding([6, 8])
                .size(t.font_xs)
                .style(theme::text_input_style(t))
                .width(Length::Fixed(96.0)),
            annual_generate_btn,
            annual_export_btn,
            if let Some(error) = &app.annual_report_error {
                text(if app.demo_mode {
                    "分析失败，请检查条件及索引。"
                } else {
                    error.as_str()
                })
                .size(t.font_xs)
                .color(t.status_err)
            } else {
                text("锁定全库、全年日期；生成后可离线打开或打印为 PDF")
                    .size(t.font_xs)
                    .color(t.text_muted)
            },
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([7, 11])
    .style(theme::container_elevated(t));

    let annual_showcase: Element<'_, Message> = if let Some(year) = &app.annual_report_active_year {
        if app.analytics_request.is_running() {
            container(
                row![
                    theme::icon("clock", t.accent_primary),
                    text(format!(
                        "正在计算 {year} 年度回顾，锁定全库与全年范围…{analytics_wait}"
                    ))
                    .size(t.font_sm)
                    .color(t.text_secondary),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(16)
            .style(theme::container_elevated(t))
            .into()
        } else if let Some(snapshot) = &app.analytics_snapshot {
            let overview = &snapshot.overview;
            let profile = snapshot.user_profile.as_ref();
            let peak_month = snapshot
                .time_distribution
                .monthly
                .iter()
                .max_by_key(|bucket| bucket.count)
                .filter(|bucket| bucket.count > 0);
            let peak_hour = snapshot
                .time_distribution
                .hourly
                .iter()
                .max_by_key(|bucket| bucket.count)
                .filter(|bucket| bucket.count > 0);
            let top_session = snapshot.top_sessions.first();
            let top_keywords = snapshot
                .top_keywords
                .iter()
                .take(5)
                .map(|keyword| demo::mask_content(&keyword.word, app.demo_mode))
                .collect::<Vec<_>>()
                .join(" · ");
            let mut card = column![
                row![
                    text(format!("{year} 年度回顾"))
                        .size(24.0)
                        .color(t.text_primary),
                    Space::new().width(Length::Fill),
                    text(if app.using_demo_fallback {
                        "内置演示数据"
                    } else if app.demo_mode {
                        "演示脱敏版"
                    } else {
                        "本地原文明细"
                    })
                    .size(t.font_xs)
                    .color(t.text_muted),
                ]
                .align_y(Alignment::Center),
                text(match overview.total_messages {
                    100_000.. => "这一年的对话，足以装下一整座个人记忆图书馆。",
                    10_000.. => "许多看似平常的句子，正在汇成只属于你的时间线。",
                    _ => "每一句被认真保存的话，都是可以回看的时光切片。",
                })
                .size(t.font_sm)
                .color(t.text_secondary),
                row![
                    annual_metric("消息总数", overview.total_messages.to_string(), t),
                    annual_metric("活跃会话", overview.total_sessions.to_string(), t),
                    annual_metric(
                        "活跃天数",
                        profile.map_or("—".to_string(), |value| value.active_days.to_string()),
                        t,
                    ),
                    annual_metric(
                        "夜猫指数",
                        profile.map_or("—".to_string(), |value| format!(
                            "{:.0}%",
                            value.rhythm.night_owl_index * 100.0
                        )),
                        t,
                    ),
                ]
                .spacing(8),
                row![
                    annual_metric(
                        "年度最高月",
                        peak_month.map_or("—".to_string(), |bucket| format!(
                            "{} · {}",
                            bucket.month, bucket.count
                        )),
                        t,
                    ),
                    annual_metric(
                        "最活跃时段",
                        peak_hour
                            .map_or("—".to_string(), |bucket| format!("{:02}:00", bucket.hour)),
                        t,
                    ),
                    annual_metric(
                        "最活跃会话",
                        top_session.map_or("—".to_string(), |session| format!(
                            "{} · {} 条",
                            demo::mask_name(&session.title, app.demo_mode),
                            session.message_count
                        )),
                        t,
                    ),
                    annual_metric(
                        "年度关键词",
                        if top_keywords.is_empty() {
                            "—".to_string()
                        } else {
                            top_keywords
                        },
                        t,
                    ),
                ]
                .spacing(8),
                row![
                    text(format!(
                        "正向情感 {:.1}% · 平均分 {:+.2}",
                        snapshot.sentiment_summary.positive_rate * 100.0,
                        snapshot.sentiment_summary.avg_score
                    ))
                    .size(t.font_xs)
                    .color(t.text_muted)
                    .width(Length::Fill),
                    if app.annual_report_path.is_some() {
                        text(if app.using_demo_fallback {
                            "HTML 已导出到演示数据目录"
                        } else if app.demo_mode {
                            "HTML 已导出（演示脱敏版）"
                        } else {
                            "HTML 已导出到导出目录"
                        })
                        .size(t.font_xs)
                        .color(t.status_ok)
                    } else {
                        text("点击上方「导出 HTML」生成可分享离线报告")
                            .size(t.font_xs)
                            .color(t.text_muted)
                    },
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(10);
            if let Some(error) = &app.annual_report_error {
                card = card.push(
                    text(if app.demo_mode {
                        "分析失败，请检查条件及索引。"
                    } else {
                        error.as_str()
                    })
                    .size(t.font_xs)
                    .color(t.status_err),
                );
            }
            container(card)
                .width(Length::Fill)
                .padding(18)
                .style(theme::container_badge(
                    Color {
                        a: 0.10,
                        ..t.accent_primary
                    },
                    t.text_primary,
                    t.radius_md,
                ))
                .into()
        } else {
            Space::new().height(0).into()
        }
    } else {
        Space::new().height(0).into()
    };

    let kpi_row = row![
        kpi_tile(
            "消息总数",
            super::format_count(total_messages),
            t.text_primary,
            t
        ),
        metric_rule(t),
        kpi_tile(
            "活跃会话",
            super::format_count(active_sessions),
            t.text_primary,
            t
        ),
        metric_rule(t),
        kpi_tile("峰值时段", peak, t.text_primary, t),
        metric_rule(t),
        kpi_tile(
            "主要来源",
            primary_source,
            if overview.by_source.wechat >= overview.by_source.qqnt {
                t.brand_wechat
            } else {
                t.brand_qq
            },
            t,
        ),
    ]
    .spacing(t.space_md)
    .align_y(Alignment::Center);
    let kpi_scope = if app.analytics_snapshot.is_some() {
        if app.using_demo_fallback {
            "当前分析结果 · 内置演示数据"
        } else {
            "当前分析结果"
        }
    } else if app.analytics_request.is_running() {
        "正在计算 · 消息总数和会话数为全库概览，其余图表为启动预览"
    } else {
        "消息总数和会话数为全库概览；其余图表为启动预览，运行分析后显示筛选结果"
    };
    let kpi_strip =
        container(column![text(kpi_scope).size(t.font_xs).color(t.text_muted), kpi_row].spacing(6))
            .width(Length::Fill)
            .padding([12.0, 18.0])
            .style(theme::container_card(t));

    let hourly_counts = hourly_counts(app);
    let chart_widget = hourly_chart(hourly_counts, t);
    let chart_column = column![
        row![
            text("24 小时活跃度")
                .font(theme::display_cjk_font())
                .size(19.0)
                .color(t.text_primary),
            Space::new().width(Length::Fill),
            text(format!("{} 条消息", app.report().time_distribution.total))
                .size(t.font_xs)
                .color(t.text_muted),
        ]
        .align_y(Alignment::Center),
        chart_widget,
    ]
    .spacing(4)
    .width(Length::Fill);

    let summary_content: Element<'_, Message> = if app.summary_request.is_running() {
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
            (!app.demo_mode
                && !app.summary_request.is_running()
                && app.analytics_snapshot.is_some())
            .then_some(Message::SummarizeAnalytics),
        )
        .into()
    };
    let summary_refresh: Element<'_, Message> = if app.analytics_ai_summary.is_some() {
        button(theme::icon("refresh", t.text_muted))
            .padding(5)
            .style(theme::button_tool(t, false))
            .on_press_maybe(
                (!app.demo_mode
                    && !app.summary_request.is_running()
                    && app.analytics_snapshot.is_some())
                .then_some(Message::SummarizeAnalytics),
            )
            .into()
    } else {
        Space::new().width(0).into()
    };
    let summary_copy: Element<'_, Message> = if app.analytics_ai_summary.is_some() {
        button(theme::icon("copy", t.text_muted))
            .padding(5)
            .style(theme::button_tool(t, false))
            .on_press(Message::CopyAnalyticsSummary)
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
                summary_copy,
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

    let max_month_count = app
        .report()
        .time_distribution
        .monthly
        .iter()
        .map(|bucket| bucket.count)
        .max()
        .unwrap_or(0)
        .max(1);
    let mut month_bars = Row::new().spacing(12).align_y(Alignment::End);
    if app.report().time_distribution.monthly.is_empty() {
        month_bars = month_bars.push(
            text("当前范围暂无按月趋势数据")
                .size(t.font_xs)
                .color(t.text_muted),
        );
    } else {
        for bucket in app
            .report()
            .time_distribution
            .monthly
            .iter()
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            let ratio = bucket.count as f32 / max_month_count as f32;
            let bar_height = 6.0 + ratio.sqrt() * 46.0;
            month_bars = month_bars.push(
                column![
                    container(
                        text(bucket.count.to_string())
                            .size(10.0)
                            .color(t.accent_primary),
                    )
                    .width(Length::Fixed(54.0))
                    .height(Length::Fixed(bar_height))
                    .align_x(Alignment::Center)
                    .style(theme::container_badge(
                        Color {
                            a: 0.18,
                            ..t.accent_primary
                        },
                        t.accent_primary,
                        t.radius_sm,
                    )),
                    text(bucket.month.clone()).size(10.0).color(t.text_muted),
                ]
                .spacing(3)
                .width(Length::Fixed(54.0))
                .align_x(Alignment::Center),
            );
        }
    }
    let monthly_section = container(
        column![
            row![
                text("月度活跃趋势").size(t.font_sm).color(t.text_primary),
                text("最近 12 个月").size(10.0).color(t.text_muted),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            month_bars,
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .padding(12)
    .style(theme::container_elevated(t));

    let mut ranking = Column::new().spacing(5);
    if app.report().top_sessions.is_empty() {
        ranking = ranking.push(
            text("当前范围暂无活跃会话")
                .size(t.font_xs)
                .color(t.text_muted),
        );
    } else {
        for (idx, item) in app.report().top_sessions.iter().take(8).enumerate() {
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
            app.report().top_sessions.first().map_or_else(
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
    if app.report().top_keywords.is_empty() {
        keyword_rows = keyword_rows.push(text("暂无关键词").size(t.font_xs).color(t.text_muted));
    } else {
        for chunk in app.report().top_keywords.chunks(2) {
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

    let sentiment = &app.report().sentiment_summary;
    let sentiment_count = sentiment.positive + sentiment.neutral + sentiment.negative;
    let neutral_rate = if sentiment_count == 0 {
        0.0
    } else {
        sentiment.neutral as f64 / sentiment_count as f64
    };
    let sentiment_section = column![
        row![
            text(if app.analytics_snapshot.is_some() {
                format!("情感倾向 · 分析范围内 {sentiment_count} 条文本")
            } else {
                format!("情感倾向 · 启动预览 {sentiment_count} 条评分")
            })
            .size(t.font_sm)
            .color(t.text_primary),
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
        filter_bar,
        annual_control,
        annual_showcase,
        kpi_strip,
        headline_row,
        monthly_section,
        secondary_row
    ]
    .spacing(14)
    .width(Length::Fill);

    if let Some(profile) = &app.report().user_profile {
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
                    text(if app.analytics_snapshot.is_none() {
                        format!("个人画像 · 预览 {} 条", app.report().sampled_messages)
                    } else {
                        "个人画像".to_string()
                    })
                    .size(t.font_sm)
                    .color(t.text_primary),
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
    .style(theme::container_canvas(t))
    .into()
}

fn hourly_counts(app: &MosuApp) -> [u64; 24] {
    let mut counts = [0u64; 24];
    for bucket in &app.report().time_distribution.hourly {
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
            text(value)
                .font(theme::display_cjk_font())
                .size(30.0)
                .color(color),
        ]
        .spacing(1),
    )
    .width(Length::Fill)
    .padding([3, 4])
    .into()
}

fn metric_rule<'a>(t: DesignTokens) -> Element<'a, Message> {
    container(Space::new().width(1).height(46))
        .style(theme::container_badge(t.divider, t.divider, 0.0))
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
        if app.using_demo_fallback {
            "已应用当前筛选 · 演示数据"
        } else {
            "已应用当前筛选"
        }
    } else {
        "启动预览 · 尚未应用筛选"
    };
    let total = app
        .analytics_snapshot
        .as_ref()
        .map_or(app.report().time_distribution.total, |snap| {
            snap.time_distribution.total
        });
    let top_hour = app
        .report()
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
                text(format!("{} 个高频会话", app.report().top_sessions.len()))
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
            text("跨平台会话 ID 相同时，请同时选择数据来源。")
                .size(t.font_xs)
                .color(t.text_muted),
        )
        .padding(16),
    ]
    .spacing(2)
    .into()
}

fn hourly_bar_heights(hourly: &[u64; 24]) -> [f32; 24] {
    let max = hourly.iter().copied().max().unwrap_or(0).max(1) as f32;
    std::array::from_fn(|hour| hourly[hour] as f32 / max * 180.0)
}

// Widget backgrounds use the same renderer path as the rest of the dashboard.
fn hourly_chart<'a>(hourly: [u64; 24], t: DesignTokens) -> Element<'a, Message> {
    let heights = hourly_bar_heights(&hourly);
    let peak = hourly.iter().copied().max().unwrap_or(0);
    let mut bars = Row::new().width(Length::Fill).align_y(Alignment::End);
    for (hour, height) in heights.into_iter().enumerate() {
        let color = if hourly[hour] == peak && peak > 0 {
            t.accent_primary
        } else if hour < 6 {
            Color {
                a: 0.46,
                ..t.brand_qq
            }
        } else {
            Color {
                a: 0.42,
                ..t.accent_primary
            }
        };
        let bar = container(Space::new().width(1).height(height))
            .width(Length::Fill)
            .style(theme::container_badge(color, color, 2.0));
        bars = bars.push(
            column![
                container(bar).width(Length::Fill).padding([0, 2]),
                text(if hour % 3 == 0 {
                    format!("{hour:02}")
                } else {
                    String::new()
                })
                .size(10.0)
                .color(t.text_muted),
            ]
            .width(Length::Fill)
            .align_x(Alignment::Center),
        );
    }
    column![
        text(peak.to_string()).size(10.0).color(t.text_muted),
        container(bars)
            .height(Length::Fixed(205.0))
            .align_y(Alignment::End),
    ]
    .width(Length::Fill)
    .height(Length::Fixed(226.0))
    .into()
}

fn annual_metric<'a>(label: &'static str, value: String, t: DesignTokens) -> Element<'a, Message> {
    container(
        column![
            text(label).size(10.0).color(t.text_muted),
            text(value).size(t.font_sm).color(t.text_primary),
        ]
        .spacing(3),
    )
    .width(Length::Fill)
    .padding([9, 11])
    .style(theme::container_elevated(t))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytics_hourly_bars_show_nonzero_counts() {
        let mut counts = [0; 24];
        counts[3] = 1;
        counts[23] = 2;
        let heights = hourly_bar_heights(&counts);
        assert_eq!(heights[0], 0.0);
        assert_eq!(heights[3], 90.0);
        assert_eq!(heights[23], 180.0);
        assert!(hourly_bar_heights(&[0; 24]).iter().all(|h| *h == 0.0));
    }
}

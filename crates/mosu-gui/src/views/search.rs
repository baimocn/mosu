//! Search view: cross-platform FTS5 millisecond search input,
//! source filters, exact count badge, and hit list.

use iced::widget::{Column, Space, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};
use mosu_model::SourceKind;

use crate::demo;
use crate::state::search::Event;
use crate::state::{AnalyticsKindFilter, Message, MosuApp, SourceFilter, format_timestamp_ms};
use crate::theme::{self, DesignTokens};

/// Renders the cross-platform FTS5 full-text search view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let loading = app.search.request.is_running();
    let query_field: Element<'_, Message> = if app.demo_mode {
        super::readonly_sensitive_input(
            demo::mask_content(&app.search.query, true),
            "演示脱敏中：关闭脱敏后可输入搜索关键词",
            t,
        )
    } else {
        text_input("输入消息关键词，支持跨平台检索", &app.search.query)
            .id(iced::widget::Id::new("mosu-search"))
            .on_input(|s| Message::Search(Event::Input(s)))
            .on_submit(Message::Search(Event::Execute))
            .padding(10)
            .size(t.font_sm)
            .style(theme::query_input_style(t, !app.search.query.is_empty()))
            .width(Length::Fill)
            .into()
    };
    let search_bar = row![
        theme::icon("search", t.text_muted),
        query_field,
        button(text("立即检索").size(t.font_sm))
            .padding([10, 22])
            .style(theme::button_primary(t))
            .on_press(Message::Search(Event::Execute)),
    ]
    .spacing(t.space_sm)
    .align_y(Alignment::Center);

    let kind_row = row![
        text("类型").size(t.font_xs).color(t.text_muted),
        kind_chip(AnalyticsKindFilter::All, app.search.kind, t),
        kind_chip(AnalyticsKindFilter::Text, app.search.kind, t),
        kind_chip(AnalyticsKindFilter::Media, app.search.kind, t),
    ]
    .spacing(t.space_xs)
    .align_y(Alignment::Center);

    let date_row = row![
        text("日期").size(t.font_xs).color(t.text_muted),
        text_input("开始 YYYY-MM-DD", &app.search.start_date)
            .on_input(|s| Message::Search(Event::Start(s)))
            .on_submit(Message::Search(Event::Execute))
            .padding([6, 8])
            .size(t.font_xs)
            .style(theme::text_input_style(t))
            .width(Length::Fixed(150.0)),
        text_input("结束 YYYY-MM-DD", &app.search.end_date)
            .on_input(|s| Message::Search(Event::End(s)))
            .on_submit(Message::Search(Event::Execute))
            .padding([6, 8])
            .size(t.font_xs)
            .style(theme::text_input_style(t))
            .width(Length::Fixed(150.0)),
        text("留空不限，输入后自动检索")
            .size(t.font_xs)
            .color(t.text_muted),
    ]
    .spacing(t.space_xs)
    .align_y(Alignment::Center);

    let source_row = row![
        text("来源").size(t.font_xs).color(t.text_muted),
        source_chip(SourceFilter::All, app.search.source, t),
        source_chip(SourceFilter::WeChat, app.search.source, t),
        source_chip(SourceFilter::QqNt, app.search.source, t),
        container(
            text(if loading {
                "正在检索…".to_string()
            } else if let Some(ms) = app.search.elapsed_ms {
                format!(
                    "已显示 {} / {} 条 · {ms} ms",
                    super::format_count(app.search.result.hits.len() as u64),
                    super::format_count(app.search.result.total as u64)
                )
            } else {
                String::new()
            })
            .size(t.font_xs)
            .color(t.text_muted),
        )
        .width(Length::Fill)
        .align_x(iced::alignment::Horizontal::Right),
    ]
    .spacing(t.space_xs)
    .align_y(Alignment::Center);

    let mut top_col = column![
        row![
            text("查找原话")
                .font(theme::display_cjk_font())
                .size(21.0)
                .color(t.text_primary),
            text(if app.using_demo_fallback {
                "搜索内置演示消息"
            } else {
                "搜索微信与 QQ NT 本地索引"
            })
            .size(t.font_xs)
            .color(t.text_muted),
        ]
        .spacing(10)
        .align_y(Alignment::End),
        search_bar,
        source_row,
        kind_row,
        date_row,
    ]
    .spacing(t.space_sm);
    if let Some(key) = &app.search.session {
        let title = app
            .sessions
            .iter()
            .find(|s| s.id == key.id && s.source == key.source)
            .map_or(&key.id, |s| &s.title);
        top_col = top_col.push(
            row![
                text(format!("仅搜索  {}", demo::mask_name(title, app.demo_mode)))
                    .size(t.font_sm)
                    .color(t.accent_primary),
                button(text("清除会话限制").size(t.font_xs))
                    .style(theme::button_secondary(t))
                    .on_press(Message::Search(Event::Session(None)))
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        );
    }
    if let Some(error) = &app.search.error {
        top_col = top_col.push(
            text(if app.demo_mode {
                "检索失败，请检查日期或本地索引。"
            } else {
                error.as_str()
            })
            .size(t.font_xs)
            .color(t.status_err),
        );
    }
    let top_card = container(top_col)
        .width(Length::Fill)
        .padding([18.0, 20.0])
        .style(theme::container_card(t));

    let mut list = Column::new().spacing(t.space_sm).width(Length::Fill);
    if app.search.result.hits.is_empty() {
        let has_criteria = app.search.has_criteria()
            || app.search.elapsed_ms.is_some()
            || app.search.error.is_some();
        let examples: Element<'_, Message> = if !has_criteria {
            row![
                text("试试").size(t.font_xs).color(t.text_muted),
                example_chip("项目", t),
                example_chip("会议", t),
                example_chip("晚安", t),
            ]
            .spacing(7)
            .align_y(Alignment::Center)
            .into()
        } else {
            Space::new().height(0).into()
        };
        list = list.push(
            container(
                column![
                    theme::icon("search", t.accent_primary),
                    text(if loading {
                        "正在查找消息…"
                    } else if !has_criteria {
                        "从一句还记得的话开始"
                    } else if app.search.error.is_some() {
                        "检索未完成"
                    } else {
                        "没有找到匹配原话"
                    })
                    .font(theme::display_cjk_font())
                    .size(20.0)
                    .color(t.text_primary),
                    text(if loading {
                        "你可以继续修改筛选条件。"
                    } else if !has_criteria {
                        "输入关键词，或直接从一个常用词开始。结果只在本机索引中产生。"
                    } else if app.search.error.is_some() {
                        "检查上方提示后重新检索。"
                    } else {
                        "尝试缩短关键词，放宽日期范围，或切换来源与消息类型。"
                    })
                    .size(t.font_sm)
                    .color(t.text_muted),
                    examples,
                ]
                .spacing(8)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([42.0, 28.0])
            .align_x(Alignment::Center)
            .style(theme::container_elevated(t)),
        );
    } else {
        for hit in &app.search.result.hits {
            let msg = &hit.message;
            let src_color = match msg.source {
                SourceKind::WeChat => t.brand_wechat,
                SourceKind::QqNt => t.brand_qq,
            };
            let src_label = match msg.source {
                SourceKind::WeChat => "微信",
                SourceKind::QqNt => "QQ NT",
            };
            let sender = demo::mask_name(&msg.sender_name, app.demo_mode);
            let content = demo::mask_content(&msg.content, app.demo_mode);
            let ts = format_timestamp_ms(msg.timestamp_ms);
            let kind_label = message_kind_label(msg.kind);
            let preview: String = if content.chars().count() > 360 {
                format!("{}…", content.chars().take(360).collect::<String>())
            } else {
                content
            };

            let card = container(
                column![
                    row![
                        container(text(src_label).size(t.font_xs))
                            .padding([2, 8])
                            .style(theme::container_badge(
                                Color {
                                    a: 0.16,
                                    ..src_color
                                },
                                src_color,
                                t.radius_sm,
                            )),
                        container(text(kind_label).size(t.font_xs))
                            .padding([2, 8])
                            .style(theme::container_badge(
                                t.bg_card_elevated,
                                t.text_secondary,
                                t.radius_sm,
                            )),
                        text(sender).size(t.font_sm).color(t.text_primary),
                        text(if app.demo_mode {
                            "会话: 已脱敏".to_string()
                        } else {
                            format!("会话: {}", msg.session_id)
                        })
                        .size(t.font_xs)
                        .color(t.text_muted),
                        container(text(ts).size(t.font_xs).color(t.text_muted))
                            .width(Length::Fill)
                            .align_x(iced::alignment::Horizontal::Right),
                        button(text("查看上下文").size(t.font_xs))
                            .padding([2, 8])
                            .style(theme::button_secondary(t))
                            .on_press(Message::OpenSearchHit(Box::new(hit.clone()))),
                    ]
                    .spacing(t.space_sm)
                    .align_y(Alignment::Center),
                    text(preview).size(t.font_sm).color(t.text_secondary),
                ]
                .spacing(t.space_xs),
            )
            .width(Length::Fill)
            .padding([16.0, 18.0])
            .style(theme::container_card(t));

            list = list.push(card);
        }
    }
    if app.search.result.truncated {
        list = list.push(
            container(
                button(
                    text(format!(
                        "{} · 已显示 {} / {} 条",
                        if app.search.error.is_some() {
                            "重试加载更多"
                        } else {
                            "加载更多"
                        },
                        app.search.result.hits.len(),
                        app.search.result.total
                    ))
                    .size(t.font_sm),
                )
                .padding([8, 18])
                .style(theme::button_secondary(t))
                .on_press_maybe((!loading).then_some(Message::Search(Event::More))),
            )
            .width(Length::Fill)
            .center_x(Length::Fill)
            .padding(t.space_sm),
        );
    }

    container(
        column![top_card, scrollable(list).height(Length::Fill)]
            .spacing(t.space_md)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding([18.0, 24.0])
    .style(theme::container_canvas(t))
    .into()
}

fn example_chip<'a>(label: &'a str, t: DesignTokens) -> Element<'a, Message> {
    button(text(label).size(t.font_xs))
        .padding([5, 10])
        .style(theme::button_secondary(t))
        .on_press(Message::Search(Event::Example(label.to_string())))
        .into()
}

fn source_chip<'a>(
    target: SourceFilter,
    current: SourceFilter,
    t: DesignTokens,
) -> Element<'a, Message> {
    button(text(target.label()).size(t.font_xs))
        .padding([5, 10])
        .style(theme::button_chip(t, target == current))
        .on_press(Message::Search(Event::Source(target)))
        .into()
}

fn kind_chip<'a>(
    target: AnalyticsKindFilter,
    current: AnalyticsKindFilter,
    t: DesignTokens,
) -> Element<'a, Message> {
    button(text(target.label()).size(t.font_xs))
        .padding([5, 10])
        .style(theme::button_chip(t, target == current))
        .on_press(Message::Search(Event::Kind(target)))
        .into()
}

fn message_kind_label(kind: mosu_model::MessageKind) -> &'static str {
    match kind {
        mosu_model::MessageKind::Text => "文本",
        mosu_model::MessageKind::Image => "图片",
        mosu_model::MessageKind::Voice => "语音",
        mosu_model::MessageKind::Video => "视频",
        mosu_model::MessageKind::File => "文件",
        mosu_model::MessageKind::Emoticon => "表情",
        mosu_model::MessageKind::Quote => "引用",
        mosu_model::MessageKind::System => "系统",
        mosu_model::MessageKind::Forward => "合并转发",
        mosu_model::MessageKind::Unknown => "其他",
    }
}

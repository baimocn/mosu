//! Search view: cross-platform FTS5 millisecond search input,
//! source filters, exact count badge, and hit list.

use iced::widget::{Column, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};
use mosu_model::SourceKind;

use crate::demo;
use crate::state::{Message, MosuApp, SourceFilter, format_timestamp_ms};
use crate::theme::{self, DesignTokens};

/// Renders the cross-platform FTS5 full-text search view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let search_bar = row![
        text_input(
            "输入关键词（支持中文 2 字及以上子串与跨平台 FTS5 检索）...",
            &app.search_query
        )
        .on_input(Message::SearchInputChanged)
        .on_submit(Message::ExecuteSearch)
        .padding(10)
        .size(t.font_sm)
        .style(theme::text_input_style(t))
        .width(Length::Fill),
        button(text("立即检索").size(t.font_sm))
            .padding([10, 20])
            .style(theme::button_primary(t))
            .on_press(Message::ExecuteSearch),
    ]
    .spacing(t.space_sm)
    .align_y(Alignment::Center);

    let filter_bar = row![
        source_chip(SourceFilter::All, app.search_source, t),
        source_chip(SourceFilter::WeChat, app.search_source, t),
        source_chip(SourceFilter::QqNt, app.search_source, t),
        container(
            text(format!(
                "精确命中 {} 条 · 耗时 {} ms{}",
                app.search_result.total,
                app.search_elapsed_ms,
                if app.search_result.truncated {
                    " (仅展示前 50 条)"
                } else {
                    ""
                }
            ))
            .size(t.font_xs)
            .color(t.text_muted),
        )
        .width(Length::Fill)
        .align_x(iced::alignment::Horizontal::Right),
    ]
    .spacing(t.space_xs)
    .align_y(Alignment::Center);

    let top_card = container(column![search_bar, filter_bar].spacing(t.space_sm))
        .width(Length::Fill)
        .padding(t.space_md)
        .style(theme::container_card(t));

    let mut list = Column::new().spacing(t.space_sm).width(Length::Fill);
    if app.search_result.hits.is_empty() {
        list = list.push(
            container(
                text(if app.search_query.trim().is_empty() {
                    "请输入关键词并按回车或点击「立即检索」开始跨平台搜索。"
                } else {
                    "未找到匹配记录，可尝试切换数据源或缩短关键词。"
                })
                .size(t.font_sm)
                .color(t.text_muted),
            )
            .width(Length::Fill)
            .padding(t.space_lg)
            .style(theme::container_card(t)),
        );
    } else {
        for hit in &app.search_result.hits {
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
                        text(sender).size(t.font_sm).color(t.text_primary),
                        text(format!(
                            "会话: {}",
                            demo::mask_name(&msg.session_id, app.demo_mode)
                        ))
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
                    text(content).size(t.font_sm).color(t.text_secondary),
                ]
                .spacing(t.space_xs),
            )
            .width(Length::Fill)
            .padding(t.space_md)
            .style(theme::container_card(t));

            list = list.push(card);
        }
    }

    column![top_card, scrollable(list).height(Length::Fill)]
        .spacing(t.space_md)
        .height(Length::Fill)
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
        .on_press(Message::SearchSourceChanged(target))
        .into()
}

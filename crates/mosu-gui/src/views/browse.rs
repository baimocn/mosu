//! Browse view: source filter (All / WeChat / QQ NT), session list search,
//! chat bubble stream, and pagination.

use iced::widget::{Column, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};
use mosu_model::SourceKind;

use crate::demo;
use crate::state::{Message, MosuApp, SourceFilter, format_timestamp_ms};
use crate::theme::{self, DesignTokens};

/// Renders the unified WeChat + QQ NT conversation browser.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let filter_chips = row![
        source_chip(SourceFilter::All, app.browse_source, t),
        source_chip(SourceFilter::WeChat, app.browse_source, t),
        source_chip(SourceFilter::QqNt, app.browse_source, t),
    ]
    .spacing(t.space_xs);

    let session_search = text_input("筛选会话名称或 ID...", &app.session_filter)
        .on_input(Message::SessionFilterChanged)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t));

    let filtered = app.filtered_sessions();
    let mut session_list = Column::new().spacing(t.space_xs);
    if filtered.is_empty() {
        session_list = session_list.push(
            text("暂无匹配会话")
                .size(t.font_sm)
                .color(t.text_muted),
        );
    } else {
        for sess in filtered {
            let active = app.selected_session_id.as_deref() == Some(sess.id.as_str());
            let src_color = match sess.source {
                SourceKind::WeChat => t.brand_wechat,
                SourceKind::QqNt => t.brand_qq,
            };
            let src_tag = match sess.source {
                SourceKind::WeChat => "微信",
                SourceKind::QqNt => "QQ",
            };
            let title = demo::mask_name(&sess.title, app.demo_mode);
            let preview = sess
                .last_message_preview
                .as_deref()
                .map(|p| demo::mask_content(p, app.demo_mode))
                .unwrap_or_default();

            let item = button(
                column![
                    row![
                        container(text(src_tag).size(t.font_xs))
                            .padding([1, 6])
                            .style(theme::container_badge(
                                Color { a: 0.16, ..src_color },
                                src_color,
                                t.radius_sm,
                            )),
                        text(title).size(t.font_sm).color(t.text_primary),
                    ]
                    .spacing(t.space_xs)
                    .align_y(Alignment::Center),
                    text(preview).size(t.font_xs).color(t.text_muted),
                    text(format!("{} 条消息", sess.message_count))
                        .size(t.font_xs)
                        .color(t.text_muted),
                ]
                .spacing(3),
            )
            .width(Length::Fill)
            .padding(10)
            .style(theme::button_nav(t, active))
            .on_press(Message::SelectSession(sess.id.clone()));

            session_list = session_list.push(item);
        }
    }

    let left_panel = container(
        column![
            filter_chips,
            session_search,
            scrollable(session_list).height(Length::Fill),
        ]
        .spacing(t.space_sm)
        .height(Length::Fill),
    )
    .width(Length::Fixed(300.0))
    .height(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // Right panel: bubble message stream
    let (visible_msgs, total_msgs) = app.selected_session_messages();
    let selected_title = app
        .selected_session_id
        .as_deref()
        .and_then(|sid| app.sessions.iter().find(|s| s.id == sid))
        .map(|s| demo::mask_name(&s.title, app.demo_mode))
        .unwrap_or_else(|| "请选择左侧会话".to_string());

    let mut stream = Column::new().spacing(t.space_md).width(Length::Fill);

    if total_msgs > visible_msgs.len() {
        stream = stream.push(
            container(
                button(
                    text(format!(
                        "加载更多历史消息（已显示 {}/{} 条）",
                        visible_msgs.len(),
                        total_msgs
                    ))
                    .size(t.font_xs),
                )
                .padding([6, 14])
                .style(theme::button_secondary(t))
                .on_press(Message::LoadMoreMessages),
            )
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Center),
        );
    }

    if visible_msgs.is_empty() {
        stream = stream.push(
            text("当前会话暂无可显示的消息")
                .size(t.font_sm)
                .color(t.text_muted),
        );
    } else {
        for msg in visible_msgs {
            let sender = if msg.is_self {
                "我".to_string()
            } else {
                demo::mask_name(&msg.sender_name, app.demo_mode)
            };
            let content = demo::mask_content(&msg.content, app.demo_mode);
            let ts = format_timestamp_ms(msg.timestamp_ms);

            let is_self = msg.is_self;
            let bubble = container(
                column![
                    text(format!("{sender} · {ts}"))
                        .size(t.font_xs)
                        .color(if is_self {
                            t.bubble_self_text
                        } else {
                            t.text_muted
                        }),
                    text(content).size(t.font_sm),
                ]
                .spacing(4),
            )
            .max_width(540.0)
            .padding([10, 14])
            .style(move |th| {
                if is_self {
                    theme::container_bubble_self(t)(th)
                } else {
                    theme::container_bubble_other(t)(th)
                }
            });

            let aligned = container(bubble)
                .width(Length::Fill)
                .align_x(if msg.is_self {
                    iced::alignment::Horizontal::Right
                } else {
                    iced::alignment::Horizontal::Left
                });

            stream = stream.push(aligned);
        }
    }

    let right_panel = container(
        column![
            row![
                text(selected_title).size(t.font_md).color(t.text_primary),
                text(format!("共 {total_msgs} 条"))
                    .size(t.font_xs)
                    .color(t.text_muted),
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
            scrollable(stream).height(Length::Fill),
        ]
        .spacing(t.space_md)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    row![left_panel, right_panel]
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
        .on_press(Message::BrowseSourceChanged(target))
        .into()
}

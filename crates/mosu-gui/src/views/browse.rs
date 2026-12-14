//! Browse view: source filter (All / WeChat / QQ NT), session list search,
//! chat bubble stream with real database pagination, quote cards, and image thumbnails.

use std::collections::HashSet;

use iced::widget::{
    Column, Row, button, column, container, image, row, scrollable, text, text_input,
};
use iced::{Alignment, Color, ContentFit, Element, Length};
use mosu_model::{MessageKind, SourceKind};

use crate::demo;
use crate::state::{
    Message, MosuApp, SourceFilter, builtin_emoji_tokens, format_timestamp_ms,
    strip_builtin_emoji_tokens,
};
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

    let show_empty_toggle = button(
        text(if app.show_empty_sessions {
            "会话范围：全部（含空会话与公众号）"
        } else {
            "会话范围：仅活跃私聊与群聊"
        })
        .size(t.font_xs),
    )
    .width(Length::Fill)
    .padding([5, 10])
    .style(theme::button_chip(t, app.show_empty_sessions))
    .on_press(Message::ToggleShowEmptySessions);

    let session_search = text_input("筛选会话名称或 ID...", &app.session_filter)
        .on_input(Message::SessionFilterChanged)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t));

    let filtered = app.filtered_sessions();
    let mut session_list = Column::new().spacing(t.space_xs);
    if filtered.is_empty() {
        session_list = session_list.push(text("暂无匹配会话").size(t.font_sm).color(t.text_muted));
    } else {
        for sess in filtered {
            let active = app.selected_session_id.as_deref() == Some(sess.id.as_str())
                && app
                    .selected_session_source
                    .is_none_or(|source| source == sess.source);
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
            let initial = title
                .chars()
                .next()
                .map_or_else(|| "?".to_string(), String::from);
            let avatar = container(text(initial).size(t.font_sm).color(Color::WHITE))
                .width(34)
                .height(34)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(theme::container_badge(
                    src_color,
                    Color::WHITE,
                    t.radius_pill,
                ));

            let item = button(
                row![
                    avatar,
                    column![
                        row![
                            container(text(src_tag).size(t.font_xs))
                                .padding([1, 6])
                                .style(theme::container_badge(
                                    Color {
                                        a: 0.16,
                                        ..src_color
                                    },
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
                    .spacing(3)
                    .width(Length::Fill),
                ]
                .spacing(t.space_sm)
                .align_y(Alignment::Start),
            )
            .width(Length::Fill)
            .padding(10)
            .style(theme::button_nav(t, active))
            .on_press(Message::SelectSession {
                session_id: sess.id.clone(),
                source: sess.source,
            });

            session_list = session_list.push(item);
        }
    }

    let left_panel = container(
        column![
            filter_chips,
            show_empty_toggle,
            session_search,
            scrollable(session_list).height(Length::Fill),
        ]
        .spacing(t.space_sm)
        .height(Length::Fill),
    )
    .width(Length::Fixed(320.0))
    .height(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // Right panel: true DB-backed message stream.
    let (visible_msgs, total_msgs) = app.selected_session_messages();
    let selected_title = app
        .selected_session_id
        .as_deref()
        .and_then(|sid| {
            app.sessions.iter().find(|s| {
                s.id == sid
                    && app
                        .selected_session_source
                        .is_none_or(|source| s.source == source)
            })
        })
        .map(|s| demo::mask_name(&s.title, app.demo_mode))
        .unwrap_or_else(|| "请选择左侧会话".to_string());

    let mut stream = Column::new().spacing(t.space_md).width(Length::Fill);

    if app.session_messages_loading {
        stream = stream.push(
            container(
                text("正在从本地索引加载消息…")
                    .size(t.font_xs)
                    .color(t.text_muted),
            )
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Center),
        );
    } else if total_msgs > visible_msgs.len() {
        stream = stream.push(
            container(
                button(
                    text(format!(
                        "加载更早的消息（已加载 {}/{} 条）",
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

    if let Some(error) = &app.session_messages_error {
        stream = stream.push(
            container(
                text(format!("消息加载失败: {error}"))
                    .size(t.font_xs)
                    .color(t.status_err),
            )
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Center),
        );
    }

    if visible_msgs.is_empty() && !app.session_messages_loading {
        stream = stream.push(
            text("当前会话暂无可显示的消息")
                .size(t.font_sm)
                .color(t.text_muted),
        );
    } else {
        let mut last_date: Option<String> = None;
        for msg in &visible_msgs {
            let sender = if msg.is_self {
                "我".to_string()
            } else {
                demo::mask_name(&msg.sender_name, app.demo_mode)
            };
            let content = demo::mask_content(&msg.content, app.demo_mode);
            let ts = format_timestamp_ms(msg.timestamp_ms);
            let date = ts.chars().take(10).collect::<String>();
            if last_date.as_deref() != Some(date.as_str()) {
                last_date = Some(date.clone());
                stream = stream.push(
                    container(text(date).size(t.font_xs).color(t.text_muted))
                        .width(Length::Fill)
                        .align_x(iced::alignment::Horizontal::Center),
                );
            }

            // System notices are rendered as centered muted text, not as a chat bubble.
            if msg.kind == MessageKind::System {
                stream = stream.push(
                    container(text(content).size(t.font_xs).color(t.text_muted))
                        .width(Length::Fill)
                        .align_x(iced::alignment::Horizontal::Center)
                        .padding([2, 8]),
                );
                continue;
            }

            let highlighted = app.highlighted_message_id.as_deref() == Some(msg.id.as_str());
            let is_self = msg.is_self;
            let mut bubble_content = Column::new().spacing(5);
            bubble_content = bubble_content.push(
                row![
                    text(format!("{sender} · {ts}"))
                        .size(t.font_xs)
                        .color(if is_self {
                            t.bubble_self_text
                        } else {
                            t.text_muted
                        }),
                    if highlighted {
                        text(" · 搜索结果").size(t.font_xs).color(t.accent_primary)
                    } else {
                        text("").size(t.font_xs)
                    },
                ]
                .spacing(2),
            );

            match msg.kind {
                MessageKind::Quote => {
                    let (reply, quote) = split_quote_content(&content);
                    if !reply.trim().is_empty() {
                        bubble_content = bubble_content.push(text(reply).size(t.font_sm));
                    }
                    if let Some(quote) = quote {
                        bubble_content = bubble_content.push(quote_block(&quote, t));
                    }
                }
                MessageKind::Image | MessageKind::Emoticon => {
                    let image_height = if msg.kind == MessageKind::Emoticon {
                        120.0
                    } else {
                        180.0
                    };
                    if let Some(handle) = app.image_cache.get(&msg.id).cloned() {
                        bubble_content = bubble_content.push(
                            image(handle)
                                .width(Length::Fixed(220.0))
                                .height(Length::Fixed(image_height))
                                .content_fit(ContentFit::Contain),
                        );
                    } else if let Some(error) = app.image_errors.get(&msg.id) {
                        bubble_content = bubble_content.push(
                            text(format!("[图片加载失败] {error}"))
                                .size(t.font_xs)
                                .color(t.status_err),
                        );
                    } else {
                        bubble_content = bubble_content.push(
                            container(text("图片解密加载中…").size(t.font_xs).color(t.text_muted))
                                .padding([18, 28])
                                .style(theme::container_quote(t)),
                        );
                    }
                }
                MessageKind::Text => {
                    let names = builtin_emoji_tokens(&content);
                    let known: HashSet<String> = names
                        .iter()
                        .filter(|name| {
                            app.builtin_emoji_cache.contains_key(*name)
                                || app.builtin_emoji_loading.contains(*name)
                                || app.builtin_emoji_errors.contains_key(*name)
                        })
                        .cloned()
                        .collect();
                    if known.is_empty() {
                        bubble_content = bubble_content.push(text(content).size(t.font_sm));
                    } else {
                        let mut emoji_row = Row::new().spacing(4).align_y(Alignment::Center);
                        for name in &names {
                            if !known.contains(name) {
                                continue;
                            }
                            if let Some(handle) = app.builtin_emoji_cache.get(name).cloned() {
                                emoji_row = emoji_row.push(
                                    image(handle)
                                        .width(Length::Fixed(30.0))
                                        .height(Length::Fixed(30.0))
                                        .content_fit(ContentFit::Contain),
                                );
                            } else {
                                emoji_row = emoji_row.push(
                                    text(format!("[{name}]"))
                                        .size(t.font_xs)
                                        .color(t.text_muted),
                                );
                            }
                        }
                        if !names.is_empty() {
                            bubble_content = bubble_content.push(emoji_row);
                        }
                        let plain = strip_builtin_emoji_tokens(&content, &known);
                        if !plain.trim().is_empty() {
                            bubble_content = bubble_content.push(text(plain).size(t.font_sm));
                        }
                    }
                }
                MessageKind::File | MessageKind::Voice | MessageKind::Video => {
                    bubble_content = bubble_content.push(
                        container(
                            column![
                                text(message_kind_label(msg.kind))
                                    .size(t.font_xs)
                                    .color(t.accent_primary),
                                text(content.clone())
                                    .size(t.font_sm)
                                    .color(t.text_secondary),
                            ]
                            .spacing(2),
                        )
                        .padding([7, 10])
                        .style(theme::container_quote(t)),
                    );
                }
                _ => {
                    bubble_content = bubble_content.push(text(content).size(t.font_sm));
                }
            }

            let bubble = container(bubble_content)
                .max_width(560.0)
                .padding([10, 14])
                .style(move |th| {
                    if is_self {
                        theme::container_bubble_self(t)(th)
                    } else {
                        theme::container_bubble_other(t)(th)
                    }
                });

            let avatar = container(
                text(avatar_initial(&sender))
                    .size(t.font_sm)
                    .color(Color::WHITE),
            )
            .width(34)
            .height(34)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(theme::container_badge(
                if is_self {
                    t.accent_primary
                } else {
                    t.brand_wechat
                },
                Color::WHITE,
                t.radius_pill,
            ));

            let aligned = if is_self {
                row![
                    iced::widget::Space::with_width(Length::Fill),
                    bubble,
                    avatar
                ]
            } else {
                row![
                    avatar,
                    bubble,
                    iced::widget::Space::with_width(Length::Fill)
                ]
            }
            .spacing(t.space_sm)
            .align_y(Alignment::Start)
            .width(Length::Fill);

            stream = stream.push(container(aligned).width(Length::Fill).padding([0, 12]));
        }
    }

    let loaded_label = if total_msgs > 0 {
        format!("已加载 {}/{} 条", visible_msgs.len(), total_msgs)
    } else {
        format!("共 {total_msgs} 条")
    };

    let right_panel = container(
        column![
            row![
                text(selected_title).size(t.font_md).color(t.text_primary),
                text(loaded_label).size(t.font_xs).color(t.text_muted),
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

fn quote_block(quote: &str, t: DesignTokens) -> Element<'static, Message> {
    let (sender, preview) = split_quote_sender(quote);
    let mut lines = Column::new().spacing(2);
    if let Some(sender) = sender {
        lines = lines.push(text(sender).size(t.font_xs).color(t.accent_primary));
    }
    lines = lines.push(text(preview).size(t.font_xs).color(t.text_secondary));
    container(lines)
        .padding([6, 9])
        .style(theme::container_quote(t))
        .into()
}

fn split_quote_content(content: &str) -> (String, Option<String>) {
    if let Some(pos) = content.find("\n> ") {
        (
            content[..pos].to_string(),
            Some(content[pos + 3..].to_string()),
        )
    } else if let Some(rest) = content.strip_prefix("> ") {
        (String::new(), Some(rest.to_string()))
    } else {
        (content.to_string(), None)
    }
}

fn split_quote_sender(quote: &str) -> (Option<String>, String) {
    if let Some(pos) = quote.find(": ")
        && pos <= 64
    {
        let sender = quote[..pos].trim();
        if !sender.is_empty() && !sender.contains('\n') {
            return (Some(sender.to_string()), quote[pos + 2..].to_string());
        }
    }
    (None, quote.to_string())
}

fn message_kind_label(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::File => "文件",
        MessageKind::Voice => "语音",
        MessageKind::Video => "视频",
        _ => "消息",
    }
}

fn avatar_initial(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map_or_else(|| "?".to_string(), String::from)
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

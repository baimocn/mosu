//! Conversation workspace. Selection and filters live in the context pane;
//! history, message grouping, media and the composer share one reading surface.
use crate::demo;
use crate::state::{
    Message, MosuApp, SourceFilter, builtin_emoji_tokens, format_timestamp_ms,
    strip_builtin_emoji_tokens,
};
use crate::theme::{self, DesignTokens};
use iced::widget::{
    Column, Row, Space, button, checkbox, column, container, image, mouse_area, row, scrollable,
    text, text_input,
};
use iced::{Alignment, Color, ContentFit, Element, Length};
use mosu_model::{Message as ChatMessage, MessageKind, SourceKind};
use std::collections::HashSet;

pub fn context_view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let filter_field: Element<'_, Message> = if app.demo_mode {
        super::readonly_sensitive_input(
            demo::mask_content(&app.session_filter, true),
            "搜索会话",
            t,
        )
    } else {
        text_input("搜索会话", &app.session_filter)
            .on_input(Message::SessionFilterChanged)
            .padding([7, 9])
            .size(t.font_sm)
            .style(theme::text_input_style(t))
            .into()
    };
    let tools = row![
        filter_field,
        button(theme::icon(
            if app.show_empty_sessions {
                "check"
            } else {
                "filter"
            },
            if app.show_empty_sessions {
                t.accent_primary
            } else {
                t.text_muted
            },
        ))
        .padding(7)
        .style(theme::button_tool(t, app.show_empty_sessions))
        .on_press(Message::ToggleShowEmptySessions),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut filters = row![];
    for target in [SourceFilter::All, SourceFilter::WeChat, SourceFilter::QqNt] {
        filters = filters.push(
            button(text(target.label()).size(t.font_xs))
                .padding([4, 8])
                .style(theme::button_chip(t, target == app.browse_source))
                .on_press(Message::BrowseSourceChanged(target)),
        );
    }
    let mut sessions = Column::new().spacing(0);
    let (visible, total) = app.session_list_page();
    let shown = visible.len();
    if visible.is_empty() {
        sessions = sessions.push(
            container(text("没有匹配的会话").size(t.font_sm).color(t.text_muted)).padding(22),
        );
    }
    for sess in visible {
        let selected = app
            .selected_session
            .as_ref()
            .is_some_and(|key| key.id == sess.id && key.source == sess.source);
        let title = demo::mask_name(&sess.title, app.demo_mode);
        let preview = sess
            .last_message_preview
            .as_deref()
            .map(|p| demo::mask_content(p, app.demo_mode))
            .unwrap_or_default();
        let src_color = if sess.source == SourceKind::WeChat {
            t.brand_wechat
        } else {
            t.brand_qq
        };
        let avatar = container(
            text(avatar_initial(&title))
                .size(t.font_sm)
                .color(src_color),
        )
        .width(34)
        .height(34)
        .center(34)
        .style(theme::source_badge(t, src_color));
        let item = button(
            row![
                avatar,
                column![
                    row![
                        text(title)
                            .size(t.font_sm)
                            .color(t.text_primary)
                            .width(Length::Fill),
                        text(if sess.source == SourceKind::WeChat {
                            "微信"
                        } else {
                            "QQ"
                        })
                        .size(10.0)
                        .color(src_color),
                    ]
                    .align_y(Alignment::Center),
                    text(if preview.is_empty() {
                        format!("{} 条消息", sess.message_count)
                    } else {
                        preview
                    })
                    .size(t.font_xs)
                    .color(t.text_muted)
                    .width(Length::Fill),
                ]
                .spacing(4)
                .width(Length::Fill),
            ]
            .spacing(9)
            .align_y(Alignment::Start),
        )
        .width(Length::Fill)
        .padding([8, 10])
        .style(theme::button_nav(t, selected))
        .on_press(Message::SelectSession {
            session_id: sess.id.clone(),
            source: sess.source,
        });
        // Shading part of a row, not a box around every thumbnail, helps scanning.
        sessions = sessions.push(item);
    }
    if shown < total {
        sessions = sessions.push(
            container(
                button(text("加载更多会话").size(t.font_xs))
                    .padding([5, 12])
                    .style(theme::button_secondary(t))
                    .on_press(Message::MoreSessions),
            )
            .center_x(Length::Fill)
            .padding([8, 10]),
        );
    }
    let count = if shown == total {
        total.to_string()
    } else {
        format!("{shown} / {total}")
    };
    column![
        container(
            column![
                container(
                    row![
                        text("会话").size(t.font_md).color(t.text_primary),
                        Space::new().width(Length::Fill),
                        text(count).size(t.font_xs).color(t.text_muted)
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                )
                .padding([16, 14]),
                tools,
                filters,
                {
                    use crate::state::library::{Event, Filter::*};
                    let mut chips = row![].spacing(2);
                    for (label, f) in [
                        ("全部", All),
                        ("私聊", Friends),
                        ("群聊", Groups),
                        ("置顶", Pinned),
                        ("未读", Unread),
                    ] {
                        chips = chips.push(
                            button(text(label).size(t.font_xs))
                                .padding([4, 7])
                                .style(theme::button_tool(t, app.library.filter == f))
                                .on_press(Event::Filter(f).into()),
                        );
                    }
                    container(chips.wrap()).padding([0, 5])
                }
            ]
            .spacing(9),
        )
        .padding(iced::Padding {
            top: 0.0,
            right: 4.0,
            bottom: 9.0,
            left: 4.0
        }),
        scrollable(sessions)
            .id(MosuApp::session_list_scroll_id())
            .height(Length::Fill)
            .style(theme::scroll(t)),
    ]
    .into()
}

/// Continuation heuristic depends on sender and time, never on alternating rows.
/// Date separators count as a break even when a conversation crosses midnight.
fn continues(previous: Option<&ChatMessage>, current: &ChatMessage) -> bool {
    previous.is_some_and(|prev| {
        prev.kind != MessageKind::System
            && current.kind != MessageKind::System
            && prev.is_self == current.is_self
            && prev.sender_id == current.sender_id
            && (0..=5 * 60 * 1000).contains(&(current.timestamp_ms - prev.timestamp_ms))
            && format_timestamp_ms(prev.timestamp_ms)
                .chars()
                .take(10)
                .eq(format_timestamp_ms(current.timestamp_ms).chars().take(10))
    })
}

pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let visible_msgs: &[ChatMessage] = &app.session_messages;
    let total_msgs = app.session_message_total;
    let Some(key) = app.selected_session.as_ref() else {
        return container(
            text("请选择会话或调整筛选条件")
                .size(t.font_sm)
                .color(t.text_muted),
        )
        .center(Length::Fill)
        .style(theme::container_surface(t))
        .into();
    };
    let session = selected_session(app);
    let title = session
        .map(|session| demo::mask_name(&session.title, app.demo_mode))
        .unwrap_or_else(|| "会话".into());
    let (source, source_color) = match key.source {
        SourceKind::WeChat => ("微信", t.brand_wechat),
        SourceKind::QqNt => ("QQ NT", t.brand_qq),
    };
    let outside_filter =
        !session.is_some_and(|session| app.session_matches_browse_filters(session));
    let avatar = container(
        text(avatar_initial(&title))
            .size(t.font_sm)
            .color(source_color),
    )
    .center(32)
    .style(theme::source_badge(t, source_color));
    let status = if app.session_messages_loading {
        "正在读取…".to_string()
    } else if app.session_messages_error.is_some() {
        "读取未完成".to_string()
    } else {
        format!("显示 {} / {} 条", visible_msgs.len(), total_msgs)
    };
    let mut session_status = row![
        container(text(source).size(10.0).color(source_color))
            .padding([1, 5])
            .style(theme::source_badge(t, source_color)),
        text(status).size(t.font_xs).color(t.text_muted),
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    if app.using_demo_fallback {
        session_status = session_status.push(text("演示数据").size(t.font_xs).color(t.text_muted));
    }
    if outside_filter {
        session_status =
            session_status.push(text("筛选外会话").size(t.font_xs).color(t.text_muted));
    }
    let topbar =
        container(
            row![
                avatar,
                column![
                    text(title.clone()).size(t.font_sm).color(t.text_primary),
                    session_status,
                ]
                .spacing(1),
                Space::new().width(Length::Fill),
                button(text("查找").size(t.font_xs))
                    .padding([6, 8])
                    .style(theme::button_tool(t, false))
                    .on_press_maybe(app.selected_session.clone().map(|key| Message::Search(
                        crate::state::search::Event::Session(Some(key))
                    ))),
                button(text("问管家").size(t.font_xs))
                    .padding([6, 8])
                    .style(theme::button_tool(t, false))
                    .on_press_maybe(
                        (app.selected_session.is_some() && !app.demo_mode)
                            .then_some(crate::state::library::Event::AskSession.into())
                    ),
                button(
                    text(if app.show_session_details {
                        "收起详情"
                    } else {
                        "详情"
                    })
                    .size(t.font_xs)
                )
                .padding([6, 8])
                .style(theme::button_tool(t, app.show_session_details))
                .on_press(Message::ToggleSessionDetails),
                button(text("多选").size(t.font_xs))
                    .padding([6, 8])
                    .style(theme::button_tool(t, app.message_selection_mode))
                    .on_press(Message::ToggleMessageSelectionMode),
                button(theme::icon("more", t.text_secondary))
                    .padding(7)
                    .style(theme::button_tool(t, app.message_menu_open))
                    .on_press(Message::ToggleMessageMenu),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .height(48)
        .padding([0, 16]);

    let mut stream = Column::new().spacing(2).width(Length::Fill);
    if app.session_messages_loading {
        stream = stream.push(notice("正在读取消息…", t));
    } else if app.can_load_older_messages() {
        stream = stream.push(
            container(
                button(text("查看更早消息").size(t.font_xs))
                    .padding([5, 12])
                    .style(theme::button_secondary(t))
                    .on_press(Message::LoadMoreMessages),
            )
            .width(Length::Fill)
            .center_x(Length::Fill)
            .padding([8, 16]),
        );
    }
    if let Some(error) = &app.session_messages_error {
        let message = if app.demo_mode {
            "消息读取未完成，请重试。".to_string()
        } else {
            error.clone()
        };
        stream = stream.push(notice(message, t));
    }
    if visible_msgs.is_empty()
        && !app.session_messages_loading
        && app.session_messages_error.is_none()
    {
        stream = stream.push(
            container(
                text("这里还没有可显示的消息")
                    .size(t.font_sm)
                    .color(t.text_muted),
            )
            .center(Length::Fill)
            .padding(60),
        );
    }
    for (index, msg) in visible_msgs.iter().enumerate() {
        let previous = index.checked_sub(1).and_then(|i| visible_msgs.get(i));
        let sender = if msg.is_self {
            "我".to_string()
        } else {
            demo::mask_name(&msg.sender_name, app.demo_mode)
        };
        let content = demo::mask_content(&msg.content, app.demo_mode);
        let ts = format_timestamp_ms(msg.timestamp_ms);
        let date = ts.chars().take(10).collect::<String>();
        if previous.map(|p| {
            format_timestamp_ms(p.timestamp_ms)
                .chars()
                .take(10)
                .collect::<String>()
        }) != Some(date.clone())
        {
            stream = stream.push(
                container(text(date).size(t.font_xs).color(t.text_muted))
                    .center_x(Length::Fill)
                    .padding(iced::Padding {
                        top: 20.0,
                        right: 0.0,
                        bottom: 8.0,
                        left: 0.0,
                    }),
            );
        }
        if msg.kind == MessageKind::System {
            stream = stream.push(
                container(text(content).size(t.font_xs).color(t.text_muted))
                    .center_x(Length::Fill)
                    .padding([5, 8]),
            );
            continue;
        }
        let grouped = continues(previous, msg);
        let highlighted = app.highlighted_message_id.as_deref() == Some(msg.id.as_str());
        let bubble_content = content_view(app, msg, content, t);
        let bubble = mouse_area(
            container(bubble_content)
                .max_width(580.0)
                .padding([9, 13])
                .style(move |theme| {
                    if msg.is_self {
                        theme::container_bubble_self(t)(theme)
                    } else {
                        theme::container_bubble_other(t)(theme)
                    }
                }),
        )
        .on_right_press(Message::SelectMessageContext(msg.id.clone()));
        let avatar_color = if msg.is_self {
            t.accent_primary
        } else if msg.source == SourceKind::WeChat {
            t.brand_wechat
        } else {
            t.brand_qq
        };
        let avatar: Element<'_, Message> = if grouped {
            Space::new().width(32).height(28).into()
        } else {
            container(
                text(avatar_initial(&sender))
                    .size(t.font_xs)
                    .color(avatar_color),
            )
            .width(32)
            .height(32)
            .center(32)
            .style(theme::source_badge(t, avatar_color))
            .into()
        };
        let author: Element<'_, Message> = if grouped {
            Space::new().height(0).into()
        } else {
            text(format!("{sender} · {}", ts.get(11..16).unwrap_or(&ts)))
                .size(t.font_xs)
                .color(t.text_muted)
                .into()
        };
        let message = column![author, bubble]
            .spacing(4)
            .max_width(580.0)
            .align_x(if msg.is_self {
                Alignment::End
            } else {
                Alignment::Start
            });
        let aligned: Element<'_, Message> = if msg.is_self {
            row![Space::new().width(Length::Fill), message, avatar]
                .spacing(6)
                .align_y(Alignment::Start)
                .into()
        } else {
            row![avatar, message, Space::new().width(Length::Fill)]
                .spacing(6)
                .align_y(Alignment::Start)
                .into()
        };
        let mut line = column![].push(aligned);
        if highlighted || app.selected_message_id.as_deref() == Some(msg.id.as_str()) {
            line = line.push(
                text(if highlighted {
                    "搜索结果  ·  已定位"
                } else {
                    "已选中 · 右侧可查看详情"
                })
                .size(10.0)
                .color(t.accent_primary),
            );
        }
        if app.message_selection_mode {
            line = line.push(
                checkbox(app.selected_message_ids.contains(&msg.id))
                    .label("")
                    .on_toggle({
                        let id = msg.id.clone();
                        move |_| Message::ToggleMessageSelected(id.clone())
                    }),
            );
        }
        stream = stream.push(container(line).width(Length::Fill).padding([3, 22]));
    }
    let scroll_area = scrollable(stream.height(Length::Shrink))
        .id(MosuApp::browse_scroll_id())
        .anchor_bottom()
        .height(Length::Fill)
        .style(theme::scroll(t));
    let conversation: Element<'_, Message> = container(scroll_area)
        .height(Length::Fill)
        .width(Length::Fill)
        .into();
    let mut main = column![topbar].height(Length::Fill).spacing(0);
    if app.message_menu_open {
        main = main.push(
            container(message_menu(app, t))
                .width(Length::Fill)
                .align_x(Alignment::End)
                .padding(iced::Padding {
                    top: 6.0,
                    right: 12.0,
                    bottom: 6.0,
                    left: 12.0,
                }),
        );
    }
    main = main
        .push(
            container(conversation)
                .height(Length::Fill)
                .width(Length::Fill),
        )
        .push(composer(app, t));
    if !app.demo_mode
        && let Some(status) = &app.voice_status
    {
        main = main.push(text(status).size(t.font_xs).color(t.text_muted));
    }

    let mut workspace: Element<'_, Message> = container(main)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::container_surface(t))
        .into();
    if app.show_session_details {
        let details = session_details(app, &title, t);
        workspace = row![
            workspace,
            container(details)
                .width(Length::Fixed(286.0))
                .height(Length::Fill)
                .style(theme::container_sidebar(t))
        ]
        .height(Length::Fill)
        .into();
    }
    workspace
}

fn notice(message: impl Into<String>, t: DesignTokens) -> Element<'static, Message> {
    container(text(message.into()).size(t.font_xs).color(t.text_muted))
        .center_x(Length::Fill)
        .padding(12)
        .into()
}

fn reply_popover<'a>(app: &'a MosuApp, t: DesignTokens) -> Element<'a, Message> {
    let mut styles: Row<'_, Message> = row![text("语气").size(t.font_xs).color(t.text_muted)];
    for style in ["自然", "简短", "正式", "温暖", "像我"] {
        styles = styles.push(
            button(text(style).size(t.font_xs))
                .padding([4, 8])
                .style(theme::button_chip(t, app.reply_style == style))
                .on_press(Message::ReplyStyleChanged(style.into())),
        );
    }
    let mut pop = column![
        row![
            theme::icon("spark", t.accent_primary),
            text("回复建议").size(t.font_sm).color(t.text_primary),
            Space::new().width(Length::Fill),
            button(
                text(if app.reply_request.is_running() {
                    "思考中…"
                } else if app.reply_suggestions.is_empty() {
                    "生成建议"
                } else {
                    "重新生成"
                })
                .size(t.font_xs)
            )
            .padding([5, 9])
            .style(theme::button_secondary(t))
            .on_press_maybe(
                (!app.reply_request.is_running() && !app.demo_mode && !app.using_demo_fallback)
                    .then_some(Message::GenerateReplySuggestions)
            ),
            button(theme::icon("close", t.text_secondary))
                .padding(5)
                .style(theme::button_tool(t, false))
                .on_press(Message::ToggleReplyPanel),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        styles,
    ]
    .spacing(10);
    if let Some(error) = &app.reply_error {
        let error = if app.demo_mode {
            "回复建议生成失败"
        } else {
            error.as_str()
        };
        pop = pop.push(text(error).size(t.font_xs).color(t.status_err));
    }
    for suggestion in &app.reply_suggestions {
        let suggestion_display = demo::mask_content(suggestion, app.demo_mode);
        pop = pop.push(
            button(
                row![
                    text(suggestion_display)
                        .size(t.font_sm)
                        .color(t.text_secondary)
                        .width(Length::Fill),
                    text("填入草稿").size(t.font_xs).color(t.accent_primary),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([8, 10])
            .style(theme::button_nav(t, false))
            .on_press_maybe(
                (!app.demo_mode).then(|| Message::UseReplySuggestion(suggestion.clone())),
            ),
        );
    }
    if app.reply_suggestions.is_empty()
        && !app.reply_request.is_running()
        && app.reply_error.is_none()
    {
        pop = pop.push(
            text("根据当前会话生成草稿。只会填入下方，不会发送。")
                .size(t.font_xs)
                .color(t.text_muted),
        );
    }
    container(pop)
        .padding([12, 14])
        .width(Length::Fixed(380.0))
        .style(theme::container_overlay(t))
        .into()
}

fn message_menu<'a>(app: &'a MosuApp, t: DesignTokens) -> Element<'a, Message> {
    let selection_button: Element<'_, Message> = if app.message_selection_mode {
        button(text(format!("复制已选 {}", app.selected_message_ids.len())).size(t.font_xs))
            .width(Length::Fill)
            .padding([7, 10])
            .style(theme::button_primary(t))
            .on_press_maybe(
                (!app.selected_message_ids.is_empty()).then_some(Message::CopySelectedMessages),
            )
            .into()
    } else {
        button(text("进入多选").size(t.font_xs))
            .width(Length::Fill)
            .padding([7, 10])
            .style(theme::button_tool(t, false))
            .on_press(Message::ToggleMessageSelectionMode)
            .into()
    };
    let details_label = if app.show_session_details {
        "隐藏会话详情"
    } else {
        "查看会话详情"
    };
    container(
        column![
            row![
                text_input("跳到 YYYY-MM-DD", &app.jump_date_input)
                    .on_input(Message::JumpDateChanged)
                    .on_submit(Message::JumpToDate)
                    .padding(7)
                    .size(t.font_xs)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                button(text("跳转").size(t.font_xs))
                    .padding([7, 10])
                    .style(theme::button_secondary(t))
                    .on_press(Message::JumpToDate),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            button(text(details_label).size(t.font_xs))
                .width(Length::Fill)
                .padding([7, 10])
                .style(theme::button_tool(t, app.show_session_details))
                .on_press(Message::ToggleSessionDetails),
            selection_button,
            button(text("摘录选中消息").size(t.font_xs))
                .width(Length::Fill)
                .padding([7, 10])
                .style(theme::button_tool(t, false))
                .on_press_maybe(
                    (!app.demo_mode
                        && (app.selected_message_id.is_some()
                            || !app.selected_message_ids.is_empty()))
                    .then_some(crate::state::library::Event::SaveSelection.into())
                ),
            button(text("在导出中心打开此会话").size(t.font_xs))
                .width(Length::Fill)
                .padding([7, 10])
                .style(theme::button_tool(t, false))
                .on_press_maybe(
                    app.selected_session
                        .clone()
                        .map(crate::state::library::Event::ExportSession)
                        .map(Into::into)
                ),
        ]
        .spacing(6),
    )
    .padding(10)
    .width(Length::Fixed(300.0))
    .style(theme::container_overlay(t))
    .into()
}

fn composer(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let suggestions: Element<'_, Message> = if app.reply_panel_open {
        container(reply_popover(app, t))
            .width(Length::Fill)
            .align_x(Alignment::End)
            .into()
    } else {
        Space::new().height(0).into()
    };
    let draft_field: Element<'_, Message> = if app.demo_mode {
        super::readonly_sensitive_input(
            demo::mask_content(&app.reply_draft, true),
            "输入消息草稿，或让 AI 帮你拟一句…",
            t,
        )
    } else {
        text_input("输入消息草稿，或让 AI 帮你拟一句…", &app.reply_draft)
            .on_input(Message::ReplyDraftChanged)
            .padding([9, 5])
            .size(t.font_sm)
            .style(theme::text_input_style(t))
            .into()
    };
    let input_row = row![
        button(theme::icon(
            "trash",
            if app.reply_draft.is_empty() {
                t.text_muted
            } else {
                t.status_err
            },
        ))
        .padding(8)
        .style(theme::button_tool(t, false))
        .on_press_maybe(
            (!app.demo_mode && !app.reply_draft.is_empty()).then_some(Message::ClearReplyDraft)
        ),
        draft_field,
        button(
            row![
                theme::icon("spark", t.accent_primary),
                text("建议").size(t.font_xs)
            ]
            .spacing(5)
        )
        .padding([8, 10])
        .style(theme::button_tool(t, app.reply_panel_open))
        .on_press(Message::ToggleReplyPanel),
        button(
            row![
                theme::icon("copy", Color::WHITE),
                text(if app.reply_draft.is_empty() {
                    "草稿"
                } else {
                    "复制草稿"
                })
                .size(t.font_xs)
            ]
            .spacing(5)
        )
        .padding([8, 10])
        .style(theme::button_primary(t))
        .on_press_maybe((!app.reply_draft.trim().is_empty()).then_some(Message::CopyReplyDraft)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    container(
        column![
            suggestions,
            input_row,
            text("草稿仅保存在本机。Mosu 不会向微信或 QQ 自动发送。")
                .size(10.0)
                .color(t.text_muted),
        ]
        .spacing(6),
    )
    .width(Length::Fill)
    .padding(iced::Padding {
        top: 8.0,
        right: 16.0,
        bottom: 12.0,
        left: 16.0,
    })
    .style(theme::container_canvas(t))
    .into()
}

fn content_view<'a>(
    app: &'a MosuApp,
    msg: &'a ChatMessage,
    content: String,
    t: DesignTokens,
) -> Column<'a, Message> {
    let mut bubble_content = Column::new().spacing(5);
    if app.demo_mode || app.using_demo_fallback {
        let placeholder = match msg.kind {
            MessageKind::Image => Some("图片"),
            MessageKind::Emoticon => Some("表情"),
            MessageKind::Video => Some("视频"),
            MessageKind::Voice => Some("语音"),
            MessageKind::File => Some("文件"),
            _ if msg.media.is_some() => Some("媒体"),
            _ => None,
        };
        if let Some(label) = placeholder {
            return bubble_content.push(
                text(format!("[{label}]"))
                    .size(t.font_sm)
                    .color(t.text_muted),
            );
        }
        if app.demo_mode {
            return bubble_content.push(text(content).size(t.font_sm));
        }
    }
    match msg.kind {
        MessageKind::Quote => {
            let (reply, quote) = split_quote_content(&content);
            if !reply.trim().is_empty() {
                bubble_content = bubble_content.push(text(reply).size(t.font_sm));
            }
            if let Some(q) = quote {
                bubble_content = bubble_content.push(quote_block(&q, t));
            }
        }
        MessageKind::Image | MessageKind::Emoticon => {
            let height = if msg.kind == MessageKind::Emoticon {
                116.0
            } else {
                180.0
            };
            let key = crate::state::MediaKey::chat(msg);
            if let Some(Ok(handle)) = app.chat_images.get(&key) {
                bubble_content = bubble_content.push(
                    button(
                        image(handle.clone())
                            .width(Length::Fixed(220.0))
                            .height(Length::Fixed(height))
                            .content_fit(ContentFit::Contain),
                    )
                    .padding(0)
                    .style(theme::button_tool(t, false))
                    .on_press(Message::OpenMediaPreview(msg.id.clone())),
                );
            } else if let Some(Err(error)) = app.chat_images.get(&key) {
                bubble_content = bubble_content.push(
                    text(format!("图片加载失败：{}", super::media_error_text(error)))
                        .size(t.font_xs)
                        .color(t.status_err),
                );
            } else {
                bubble_content = bubble_content.push(
                    container(
                        text(if msg.media.is_some() {
                            "图片解密加载中…"
                        } else {
                            "缺少本地媒体引用"
                        })
                        .size(t.font_xs)
                        .color(t.text_muted),
                    )
                    .padding([28, 46])
                    .style(theme::container_quote(t)),
                );
            }
        }
        MessageKind::Text => {
            if is_link_only(&content) {
                bubble_content = bubble_content.push(
                    button(
                        container(
                            row![
                                theme::icon("link", t.accent_primary),
                                column![
                                    text("链接").size(t.font_xs).color(t.accent_primary),
                                    text(content.clone())
                                        .size(t.font_sm)
                                        .color(t.text_secondary),
                                ]
                                .spacing(2),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        )
                        .width(Length::Fill)
                        .padding([8, 10])
                        .style(theme::container_quote(t)),
                    )
                    .width(Length::Fill)
                    .padding(0)
                    .style(theme::button_tool(t, false))
                    .on_press(Message::CopyMessage(msg.id.clone())),
                );
                return bubble_content;
            }
            // Unknown or unavailable [tags] are message text. Leave them in place.
            let names = if msg.source == SourceKind::WeChat && !app.demo_mode {
                builtin_emoji_tokens(&content)
            } else {
                Vec::new()
            };
            let known: HashSet<String> = names
                .iter()
                .filter(|name| app.builtin_emoji_cache.contains_key(*name))
                .cloned()
                .collect();
            if known.is_empty() {
                bubble_content = bubble_content.push(text(content).size(t.font_sm));
            } else {
                let mut emoji_row = Row::new().spacing(4).align_y(Alignment::Center);
                for handle in names
                    .iter()
                    .filter_map(|name| app.builtin_emoji_cache.get(name))
                {
                    emoji_row = emoji_row.push(
                        image(handle.clone())
                            .width(Length::Fixed(30.0))
                            .height(Length::Fixed(30.0))
                            .content_fit(ContentFit::Contain),
                    );
                }
                bubble_content = bubble_content.push(emoji_row);
                let plain = strip_builtin_emoji_tokens(&content, &known);
                if !plain.trim().is_empty() {
                    bubble_content = bubble_content.push(text(plain).size(t.font_sm));
                }
            }
        }
        MessageKind::Voice => {
            let playing = app.voice_playing_id.as_deref() == Some(msg.id.as_str());
            bubble_content = bubble_content.push(
                row![
                    button(
                        text(if playing {
                            "播放中…"
                        } else {
                            "▶  播放语音"
                        })
                        .size(t.font_xs)
                    )
                    .padding([7, 12])
                    .style(theme::button_primary(t))
                    .on_press_maybe((!playing).then(|| Message::PlayVoice(msg.id.clone()))),
                    text(content.clone())
                        .size(t.font_sm)
                        .color(t.text_secondary),
                ]
                .spacing(t.space_sm)
                .align_y(Alignment::Center),
            );
        }
        MessageKind::File | MessageKind::Video => {
            bubble_content = bubble_content.push(
                button(
                    container(
                        row![
                            theme::icon("folder", t.accent_primary),
                            column![
                                text(message_kind_label(msg.kind))
                                    .size(t.font_xs)
                                    .color(t.accent_primary),
                                text(content).size(t.font_sm).color(t.text_secondary),
                            ]
                            .spacing(2),
                            Space::new().width(Length::Fill),
                            text("打开").size(t.font_xs).color(t.text_muted),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([8, 10])
                    .style(theme::container_quote(t)),
                )
                .width(Length::Fill)
                .padding(0)
                .style(theme::button_tool(t, false))
                .on_press(Message::OpenMediaPreview(msg.id.clone())),
            );
        }
        _ => bubble_content = bubble_content.push(text(content).size(t.font_sm)),
    }
    bubble_content
}

fn is_link_only(content: &str) -> bool {
    let trimmed = content.trim();
    !trimmed.contains(char::is_whitespace)
        && (trimmed.starts_with("https://")
            || trimmed.starts_with("http://")
            || trimmed.starts_with("www."))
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

fn selected_session(app: &MosuApp) -> Option<&mosu_model::Session> {
    let key = app.selected_session.as_ref()?;
    app.sessions
        .iter()
        .find(|session| session.id == key.id && session.source == key.source)
}

fn session_details<'a>(app: &'a MosuApp, title: &str, t: DesignTokens) -> Element<'a, Message> {
    let session = selected_session(app);
    let mut lines = column![
        text("会话详情").size(t.font_md).color(t.text_primary),
        text(title.to_string())
            .size(t.font_sm)
            .color(t.text_secondary),
    ]
    .spacing(5);
    if let Some(session) = session {
        lines = lines
            .push(
                text(format!("来源: {}", session.source))
                    .size(t.font_xs)
                    .color(t.text_muted),
            )
            .push(
                text(if app.demo_mode {
                    "会话 ID 已隐藏".to_string()
                } else {
                    format!("会话 ID: {}", session.id)
                })
                .size(t.font_xs)
                .color(t.text_muted),
            )
            .push(
                text(format!("消息数: {}", session.message_count))
                    .size(t.font_xs)
                    .color(t.text_muted),
            );
    }

    if let Some(message) = app
        .selected_message_id
        .as_deref()
        .and_then(|id| app.session_messages.iter().find(|message| message.id == id))
    {
        lines = lines
            .push(text("选中消息").size(t.font_sm).color(t.accent_primary))
            .push(
                text(format!(
                    "发送者: {}",
                    demo::mask_name(&message.sender_name, app.demo_mode)
                ))
                .size(t.font_xs)
                .color(t.text_muted),
            )
            .push(
                text(format!(
                    "时间: {}",
                    format_timestamp_ms(message.timestamp_ms)
                ))
                .size(t.font_xs)
                .color(t.text_muted),
            )
            .push(
                text(format!("类型: {:?}", message.kind))
                    .size(t.font_xs)
                    .color(t.text_muted),
            )
            .push(
                text(demo::mask_content(&message.content, app.demo_mode))
                    .size(t.font_xs)
                    .color(t.text_secondary),
            )
            .push(
                row![
                    button(text("复制正文").size(t.font_xs))
                        .padding([5, 9])
                        .style(theme::button_secondary(t))
                        .on_press(Message::CopyMessage(message.id.clone())),
                    button(text("摘录").size(t.font_xs))
                        .padding([5, 9])
                        .style(theme::button_secondary(t))
                        .on_press_maybe((!app.demo_mode).then(|| {
                            crate::state::library::Event::Clip(
                                crate::state::library::Clip::from_message(message),
                            )
                            .into()
                        })),
                    button(text("查看媒体").size(t.font_xs))
                        .padding([5, 9])
                        .style(theme::button_secondary(t))
                        .on_press_maybe(
                            (!app.demo_mode && !app.using_demo_fallback && message.media.is_some())
                                .then(|| Message::OpenMediaPreview(message.id.clone()))
                        ),
                ]
                .spacing(t.space_xs)
                .align_y(Alignment::Center),
            );
    }

    container(scrollable(lines).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(16)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(minute: i64, sender: &str, kind: MessageKind) -> ChatMessage {
        ChatMessage {
            id: format!("m-{minute}"),
            session_id: "session".into(),
            source: SourceKind::WeChat,
            kind,
            timestamp_ms: 1_740_000_000_000 + minute * 60_000,
            is_self: false,
            sender_id: sender.into(),
            sender_name: sender.into(),
            content: "text".into(),
            media: None,
            raw_type: 1,
        }
    }

    #[test]
    fn groups_only_same_sender_within_five_minutes() {
        let first = message(0, "alice", MessageKind::Text);
        assert!(continues(
            Some(&first),
            &message(5, "alice", MessageKind::Text)
        ));
        assert!(!continues(
            Some(&first),
            &message(6, "alice", MessageKind::Text)
        ));
        assert!(!continues(
            Some(&first),
            &message(1, "bob", MessageKind::Text)
        ));
        assert!(!continues(
            Some(&first),
            &message(1, "alice", MessageKind::System)
        ));
        let date = chrono::Local::now().date_naive();
        let midnight = date
            .and_hms_opt(23, 59, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .single()
            .unwrap()
            .timestamp_millis();
        let mut before_midnight = message(0, "alice", MessageKind::Text);
        before_midnight.timestamp_ms = midnight;
        let mut after_midnight = message(1, "alice", MessageKind::Text);
        after_midnight.timestamp_ms = midnight + 60_000;
        assert!(!continues(Some(&before_midnight), &after_midnight));
    }
}

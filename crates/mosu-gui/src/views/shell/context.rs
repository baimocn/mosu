use crate::demo;
use crate::state::{Message, MosuApp, NavTab};
use crate::theme::{self, DesignTokens};
use crate::views::{agent, analytics, browse};
use iced::widget::{Column, Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length};

pub(in crate::views) fn build_context(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let body: Element<'_, Message> = match app.active_tab {
        NavTab::Diary => crate::views::library::calendar(app, t),
        NavTab::Browse => browse::context_view(app, t),
        NavTab::Agent => agent::context_view(app, t),
        NavTab::Analytics => analytics::context_view(app, t),
        NavTab::Search | NavTab::BotChannel if !app.demo_mode => {
            let searching = app.active_tab == NavTab::Search;
            let mut items = column![context_heading(
                if searching {
                    "在最近会话里查找"
                } else {
                    "选择画像来源"
                },
                t
            )]
            .spacing(4);
            if searching {
                items = items.push(
                    button(text("所有会话").size(t.font_sm))
                        .width(Length::Fill)
                        .padding([10, 16])
                        .style(theme::button_tool(t, app.search.session.is_none()))
                        .on_press(Message::Search(crate::state::search::Event::Session(None))),
                );
            }
            for s in app.sessions.iter().filter(|s| s.message_count > 0).take(40) {
                let selected = if searching {
                    app.search
                        .session
                        .as_ref()
                        .is_some_and(|key| key.id == s.id && key.source == s.source)
                } else {
                    app.clone_session_source == Some(s.source) && app.clone_session_id == s.id
                };
                let action = if searching {
                    Message::Search(crate::state::search::Event::Session(Some(
                        crate::state::SessionKey {
                            id: s.id.clone(),
                            source: s.source,
                        },
                    )))
                } else {
                    Message::PickCloneSession(s.source, s.id.clone())
                };
                items = items.push(
                    button(
                        row![
                            text(if s.source == mosu_model::SourceKind::WeChat {
                                "微信"
                            } else {
                                "QQ"
                            })
                            .size(t.font_xs)
                            .color(t.text_muted),
                            text(s.title.chars().take(16).collect::<String>())
                                .size(t.font_sm)
                                .width(Length::Fill),
                            text(crate::views::format_count(s.message_count))
                                .size(t.font_xs)
                                .color(t.text_muted)
                        ]
                        .spacing(9)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([10, 14])
                    .style(theme::button_tool(t, selected))
                    .on_press(action),
                );
            }
            items.into()
        }
        NavTab::Moments if !app.demo_mode => {
            let mut authors = std::collections::BTreeMap::new();
            for item in &app.moments {
                if !item.author_name.is_empty() {
                    *authors.entry(&item.author_name).or_insert(0u64) += 1;
                }
            }
            let mut items = column![
                context_heading("本页作者关键词", t),
                button(text("清除关键词").size(t.font_sm))
                    .padding([9, 16])
                    .width(Length::Fill)
                    .style(theme::button_tool(t, app.moment_filter.is_empty()))
                    .on_press(Message::MomentFilterChanged(String::new()))
            ]
            .spacing(4);
            for (author, n) in authors {
                items = items.push(
                    button(row![
                        text(author).width(Length::Fill).size(t.font_sm),
                        text(n.to_string()).size(t.font_xs).color(t.text_muted)
                    ])
                    .width(Length::Fill)
                    .padding([10, 16])
                    .style(theme::button_tool(t, author == &app.moment_filter))
                    .on_press(Message::MomentFilterChanged(author.clone())),
                );
            }
            items.into()
        }
        NavTab::Companion if !app.demo_mode => {
            let mut agenda = column![
                context_heading("提醒日程", t),
                nav_line("待办", app.library.book.reminders.len() as u64, t),
                nav_line("已到期", app.library.due() as u64, t)
            ]
            .spacing(5);
            for item in app.library.book.reminders.iter().take(30) {
                agenda = agenda.push(
                    container(
                        column![
                            text(crate::state::format_timestamp_ms(
                                item.when.saturating_mul(1000)
                            ))
                            .size(t.font_xs)
                            .color(t.text_muted),
                            text(&item.title).size(t.font_sm).color(t.text_primary)
                        ]
                        .spacing(4),
                    )
                    .padding([7, 16]),
                );
            }
            agenda.into()
        }
        _ => {
            let mut shortcuts = Column::new().spacing(4);
            for tab in [
                NavTab::Browse,
                NavTab::Search,
                NavTab::Diary,
                NavTab::Agent,
                NavTab::Export,
                NavTab::Settings,
            ] {
                if tab != app.active_tab {
                    shortcuts = shortcuts.push(crate::views::components::navigation_action(
                        tab,
                        tab.context_hint(),
                        t,
                    ));
                }
            }
            let archive_info = if app.using_demo_fallback {
                "这里展示内置样例。接入微信或 QQ NT 后，可在本机查看自己的记录。".to_string()
            } else {
                demo::mask_path(&app.db_path.display().to_string(), app.demo_mode)
            };
            column![
                context_heading("常用操作", t),
                container(shortcuts).padding([0, 6]),
                context_heading(
                    if app.using_demo_fallback {
                        "演示数据来源"
                    } else {
                        "本地索引"
                    },
                    t
                ),
                nav_line("微信消息", app.overview.by_source.wechat, t),
                nav_line("QQ NT 消息", app.overview.by_source.qqnt, t),
                container(text(archive_info).size(t.font_xs).color(t.text_muted)).padding([8, 16]),
                container(
                    button(
                        row![
                            theme::icon("database", t.accent_primary),
                            text("管理数据源").size(t.font_sm).color(t.accent_primary)
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center)
                    )
                    .padding([8, 12])
                    .style(theme::button_secondary(t))
                    .on_press(Message::SelectTab(NavTab::DataCenter))
                )
                .padding([4, 16])
            ]
            .spacing(4)
            .into()
        }
    };
    // Browse owns its session-list scroll area; other contexts are short
    // index/navigation summaries and scroll as one block.
    let context_body: Element<'_, Message> =
        if matches!(app.active_tab, NavTab::Browse | NavTab::Agent) {
            container(body)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            container(scrollable(body).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };
    container(
        column![
            container(
                text("墨溯  Mosu")
                    .font(theme::display_cjk_font())
                    .size(20.0)
                    .color(t.text_primary),
            )
            .height(52)
            .align_y(Alignment::Center)
            .padding([0, 16]),
            context_body
        ]
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::container_sidebar(t))
    .into()
}

fn context_heading<'a>(label: &'a str, t: DesignTokens) -> Element<'a, Message> {
    container(text(label).size(t.font_xs).color(t.text_muted))
        .padding(iced::Padding {
            top: 20.0,
            right: 16.0,
            bottom: 8.0,
            left: 16.0,
        })
        .into()
}

fn nav_line<'a>(label: &'a str, value: u64, t: DesignTokens) -> Element<'a, Message> {
    row![
        text(label).size(t.font_sm).color(t.text_secondary),
        Space::new().width(Length::Fill),
        text(crate::views::format_count(value))
            .size(t.font_xs)
            .color(t.text_muted)
    ]
    .padding([7, 16])
    .into()
}

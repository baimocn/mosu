//! Desktop shell, navigation and window router.

pub mod agent;
mod agent_conversation;
pub mod analytics;
pub mod bot_channel;
pub mod browse;
pub mod data_center;
pub mod export;
pub mod home;
pub mod layout;
pub mod mcp;
pub mod moments;
pub mod search;
pub mod settings;

use iced::widget::{
    Column, Space, button, column, container, image, row, scrollable, text, text_input,
};
use iced::{Alignment, Color, ContentFit, Element, Length};

use crate::demo;
use crate::state::{Message, MosuApp, NavTab, WindowKind};
use crate::theme::{self, DesignTokens, ThemeMode};

/// The main window has a quiet icon rail, a context pane and a single work pane.
/// All work tabs use the same 48px title bar; navigation never replaces the
/// window and never discards an open dataset or a running request.
#[must_use]
pub fn view(app: &MosuApp) -> Element<'_, Message> {
    let t = app.theme_mode.tokens();
    if app.command_open {
        return command_palette(app, t);
    }
    let grid = iced::widget::pane_grid(&app.layout.panes, |_, pane, _| match pane {
        crate::views::layout::WorkPane::Context => {
            iced::widget::pane_grid::Content::new(build_context(app, t))
        }
        crate::views::layout::WorkPane::Workspace => {
            let work = column![
                build_header(app, t),
                container(build_body(app, t))
                    .width(Length::Fill)
                    .height(Length::Fill)
            ]
            .width(Length::Fill)
            .height(Length::Fill);
            iced::widget::pane_grid::Content::new(work)
        }
    })
    .spacing(0)
    .on_resize(8, Message::PaneResized)
    .style(theme::pane(t));
    let shell = container(
        row![
            build_rail(app, t),
            container(grid.height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
        ]
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::container_canvas(t));
    shell.into()
}

fn build_body(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    match app.active_tab {
        NavTab::Home => home::view(app, t),
        NavTab::DataCenter => data_center::view(app, t),
        NavTab::Browse => browse::view(app, t),
        NavTab::Moments => moments::view(app, t),
        NavTab::Search => search::view(app, t),
        NavTab::Analytics => analytics::view(app, t),
        NavTab::Export => export::view(app, t),
        NavTab::Agent => agent::view(app, t),
        NavTab::BotChannel => bot_channel::view(app, t),
        NavTab::Mcp => mcp::view(app, t),
        NavTab::Settings => settings::view(app, t),
    }
}

fn rail_entry<'a>(tab: NavTab, active: NavTab, t: DesignTokens) -> Element<'a, Message> {
    let label = text(tab.label()).size(t.font_xs);
    let icon = button(theme::icon(
        tab.command_icon(),
        if tab == active {
            t.accent_primary
        } else {
            t.text_secondary
        },
    ))
    .width(Length::Fixed(36.0))
    .height(Length::Fixed(36.0))
    .padding(8)
    .style(theme::button_tool(t, tab == active))
    .on_press(Message::SelectTab(tab));
    let entry = column![
        icon,
        label.color(if tab == active {
            t.accent_primary
        } else {
            t.text_muted
        })
    ]
    .spacing(2)
    .align_x(Alignment::Center);
    button(entry)
        .width(Length::Fixed(52.0))
        .height(Length::Fixed(54.0))
        .padding(0)
        .style(theme::button_tool(t, tab == active))
        .on_press(Message::SelectTab(tab))
        .into()
}

fn build_rail(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let mut entries = Column::new().spacing(4).align_x(Alignment::Center);
    for tab in [
        NavTab::Home,
        NavTab::Browse,
        NavTab::Moments,
        NavTab::Analytics,
        NavTab::Agent,
        NavTab::DataCenter,
        NavTab::Settings,
    ] {
        entries = entries.push(rail_entry(tab, app.active_tab, t));
    }
    let logo = container(text("M").size(t.font_md).color(Color::WHITE))
        .width(32)
        .height(32)
        .center(32)
        .style(theme::container_badge(
            t.accent_primary,
            Color::WHITE,
            t.radius_md,
        ));
    let rail = container(
        column![
            container(logo).padding(iced::Padding {
                top: 16.0,
                right: 0.0,
                bottom: 14.0,
                left: 0.0
            }),
            button(theme::icon(
                "panel",
                if app.layout.context_open {
                    t.accent_primary
                } else {
                    t.text_secondary
                },
            ))
            .padding(8)
            .style(theme::button_tool(
                t,
                app.layout.context_open && app.layout.viewport >= 1000.0
            ))
            .on_press(Message::ToggleLayoutContext),
            scrollable(entries).height(Length::Fill),
        ]
        .align_x(Alignment::Center)
        .height(Length::Fill),
    )
    .width(Length::Fixed(56.0))
    .height(Length::Fill)
    .style(theme::container_sidebar(t));
    rail.into()
}

fn build_context(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let title = app.active_tab.label();
    let body: Element<'_, Message> = match app.active_tab {
        NavTab::Browse => browse::context_view(app, t),
        NavTab::Agent => agent::context_view(app, t),
        NavTab::Analytics => analytics::context_view(app, t),
        NavTab::Home => {
            let mut col = Column::new().spacing(2);
            for tab in [
                NavTab::Browse,
                NavTab::Analytics,
                NavTab::Agent,
                NavTab::DataCenter,
                NavTab::Search,
                NavTab::Moments,
            ] {
                col = col.push(
                    button(
                        row![
                            theme::icon(tab.command_icon(), t.text_secondary),
                            text(tab.label()).size(t.font_sm),
                            Space::with_width(Length::Fill),
                            text(tab.context_hint()).size(t.font_xs).color(t.text_muted)
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([10, 16])
                    .style(theme::button_tool(t, false))
                    .on_press(Message::SelectTab(tab)),
                );
            }
            column![
                context_heading("工作区", t),
                col,
                context_heading("本地索引", t),
                nav_line("消息", app.overview.total_messages, t),
                nav_line("会话", app.overview.total_sessions, t),
                nav_line("联系人", app.overview.total_contacts, t),
                container(
                    text(demo::mask_path(
                        &app.db_path.display().to_string(),
                        app.demo_mode
                    ))
                    .size(t.font_xs)
                    .color(t.text_muted)
                )
                .padding([12, 16]),
            ]
            .spacing(6)
            .into()
        }
        _ => {
            let hint = match app.active_tab {
                NavTab::DataCenter => "接入、同步、索引",
                NavTab::Moments => "朋友圈内容",
                NavTab::Search => "全文检索",
                NavTab::Export => "本地导出",
                NavTab::BotChannel => "分身与通道",
                NavTab::Mcp => "工具协议",
                NavTab::Settings => "模型与隐私",
                _ => "",
            };
            column![
                context_heading(title, t),
                container(text(hint).size(t.font_sm).color(t.text_muted)).padding([4, 16]),
                Space::with_height(16),
                container(text("常用工作区").size(t.font_xs).color(t.text_muted)).padding([0, 16]),
                Column::from_iter(
                    [NavTab::Browse, NavTab::Analytics, NavTab::Agent]
                        .into_iter()
                        .map(|tab| {
                            button(
                                row![
                                    theme::icon(tab.command_icon(), t.text_secondary),
                                    text(tab.label()).size(t.font_sm)
                                ]
                                .spacing(10),
                            )
                            .width(Length::Fill)
                            .padding([10, 16])
                            .style(theme::button_tool(t, false))
                            .on_press(Message::SelectTab(tab))
                            .into()
                        })
                ),
            ]
            .spacing(6)
            .into()
        }
    };
    // Browse owns its session-list scroll area; other contexts are short
    // index/navigation summaries and scroll as one block.
    let context_body: Element<'_, Message> = if app.active_tab == NavTab::Browse {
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
            container(text(title).size(t.font_md).color(t.text_primary))
                .height(48)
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
        Space::with_width(Length::Fill),
        text(value.to_string()).size(t.font_xs).color(t.text_muted)
    ]
    .padding([7, 16])
    .into()
}

fn build_header(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let search: Element<'_, Message> = if app.active_tab != NavTab::Search {
        let placeholder = if app.active_tab == NavTab::Browse {
            "搜索会话"
        } else {
            "搜索工作区  ⌘ K"
        };
        button(text(placeholder).size(t.font_xs).color(t.text_muted))
            .padding([7, 12])
            .style(theme::button_secondary(t))
            .on_press(Message::OpenCommand)
            .into()
    } else {
        button(text("返回聊天").size(t.font_xs))
            .padding([7, 12])
            .style(theme::button_tool(t, false))
            .on_press(Message::SelectTab(NavTab::Browse))
            .into()
    };
    let bar: Element<'_, Message> = row![
        text(app.active_tab.label())
            .size(t.font_md)
            .color(t.text_primary),
        Space::with_width(Length::Fill),
        search,
        button(theme::icon(
            if app.theme_mode == ThemeMode::Light {
                "moon"
            } else {
                "sun"
            },
            t.text_secondary,
        ))
        .padding(8)
        .style(theme::button_tool(t, false))
        .on_press(Message::ToggleTheme),
        button(text(if app.demo_mode { "脱敏" } else { "展示" }).size(t.font_xs))
            .padding([6, 8])
            .style(theme::button_tool(t, app.demo_mode))
            .on_press(Message::ToggleDemoMode),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into();
    let rule = container(Space::new(0, 0)).height(1);
    column![
        container(bar)
            .height(47)
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .padding([10, 16]),
        container(rule)
            .height(1)
            .width(Length::Fill)
            .style(theme::container_sidebar(t)),
    ]
    .into()
}

fn command_palette(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let mut options = Column::new().spacing(2);
    let filter = app.command_filter.trim().to_lowercase();
    let mut matches = 0usize;
    for tab in NavTab::ALL {
        let searchable = format!("{} {}", tab.label().to_lowercase(), tab.command_icon());
        if !filter.is_empty() && !searchable.contains(&filter) {
            continue;
        }
        matches += 1;
        let detail = match tab {
            NavTab::Browse => "搜索并浏览本地聊天",
            NavTab::Analytics => "统计活动、关键词与情感",
            NavTab::Agent => "只读取证与运行详情",
            NavTab::DataCenter => "导入、验证、同步及重建",
            _ => tab.label(),
        };
        options = options.push(
            button(
                row![
                    theme::icon(tab.command_icon(), t.text_secondary),
                    column![
                        text(tab.label()).size(t.font_sm).color(t.text_primary),
                        text(detail).size(t.font_xs).color(t.text_muted)
                    ]
                ]
                .spacing(12),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(theme::button_tool(t, false))
            .on_press(Message::SelectTab(tab)),
        );
    }
    if matches == 0 {
        options = options.push(
            container(text("没有匹配的工作区").size(t.font_sm).color(t.text_muted))
                .padding([24, 12]),
        );
    }
    let search_row = row![
        theme::icon("search", t.text_muted),
        text_input(
            "按名称或英文别名跳转，例如 agent、chat、analysis…",
            &app.command_filter
        )
        .id(iced::widget::text_input::Id::new("mosu-command"))
        .on_input(Message::CommandFilterChanged)
        .on_submit(Message::SelectTab(app.command_target()))
        .padding([9, 8])
        .size(t.font_md)
        .style(theme::text_input_style(t))
        .width(Length::Fill),
        button(theme::icon("close", t.text_secondary))
            .padding(7)
            .style(theme::button_tool(t, false))
            .on_press(Message::CloseCommand),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let palette = container(
        column![
            row![
                text("快速跳转").size(t.font_lg).color(t.text_primary),
                Space::with_width(Length::Fill),
                text(format!("{matches} 项"))
                    .size(t.font_xs)
                    .color(t.text_muted),
            ]
            .align_y(Alignment::Center),
            search_row,
            container(scrollable(options).style(theme::scroll(t)))
                .height(Length::Fixed(430.0))
                .width(Length::Fill),
            text("Enter 打开  ·  Esc 关闭")
                .size(t.font_xs)
                .color(t.text_muted),
        ]
        .spacing(12),
    )
    .width(Length::Fill)
    .max_width(620.0)
    .padding(16)
    .style(theme::container_surface(t));
    container(
        column![
            container(
                button(
                    row![
                        theme::icon("back", t.text_secondary),
                        text("返回工作台").size(t.font_xs).color(t.text_secondary),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([5, 8])
                .style(theme::button_tool(t, false))
                .on_press(Message::CloseCommand)
            )
            .width(Length::Fill)
            .padding([12, 16]),
            palette,
        ]
        .align_x(Alignment::Center)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::container_canvas(t))
    .into()
}

/// Renders a dedicated native window. The shared state is global, but each
/// window renders just its workflow instead of duplicating the main sidebar.
#[must_use]
pub fn window_view(app: &MosuApp, kind: WindowKind) -> Element<'_, Message> {
    if kind == WindowKind::Main {
        return view(app);
    }
    let t = app.theme_mode.tokens();
    let body: Element<'_, Message> = match kind {
        WindowKind::Chat => browse::compact_view(app, t),
        WindowKind::Moments => moments::view(app, t),
        WindowKind::Analytics => analytics::view(app, t),
        WindowKind::Agent => agent::view(app, t),
        WindowKind::CloneTwin => bot_channel::view(app, t),
        WindowKind::Media => media_view(app, t),
        WindowKind::Main => unreachable!(),
    };
    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(t.space_md)
        .style(theme::container_canvas(t))
        .into()
}

fn media_view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let Some(preview) = &app.media_preview else {
        return container(
            text("选择消息中的图片、视频或文件即可预览")
                .size(t.font_sm)
                .color(t.text_muted),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center(Length::Fill)
        .style(theme::container_surface(t))
        .into();
    };
    let message = app
        .session_messages
        .iter()
        .find(|message| message.id == preview.message_id);
    let mut body = column![
        text(demo::mask_content(&preview.caption, app.demo_mode))
            .size(t.font_sm)
            .color(t.text_secondary),
    ]
    .spacing(t.space_md)
    .align_x(Alignment::Center);
    if matches!(
        preview.kind,
        mosu_model::MediaKind::Image | mosu_model::MediaKind::Emoticon
    ) {
        if let Some(handle) = app.image_cache.get(&preview.message_id).cloned() {
            body = body.push(
                image(handle)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(ContentFit::Contain),
            );
        } else {
            body = body.push(
                text("图片尚未解密或加载失败")
                    .size(t.font_sm)
                    .color(t.status_err),
            );
        }
    } else if preview.kind == mosu_model::MediaKind::Voice {
        body = body.push(
            button(text("播放语音").size(t.font_sm))
                .padding([9, 16])
                .style(theme::button_primary(t))
                .on_press(Message::PlayVoice(preview.message_id.clone())),
        );
        if let Some(status) = &app.voice_status {
            body = body.push(text(status.clone()).size(t.font_xs).color(t.text_muted));
        }
    } else {
        if let Some(message) = message
            && let Some(media) = message.media.as_ref()
        {
            body = body.push(
                text(format!(
                    "本地引用: {} · 大小: {}",
                    media.local_path.as_deref().map_or_else(
                        || "未提供".to_string(),
                        |path| demo::mask_path(path, app.demo_mode)
                    ),
                    media
                        .size_bytes
                        .map(|bytes| format!("{bytes} bytes"))
                        .unwrap_or_else(|| "未知".to_string())
                ))
                .size(t.font_xs)
                .color(t.text_muted),
            );
        }
        body = body.push(
            button(text("用系统播放器打开").size(t.font_sm))
                .padding([9, 16])
                .style(theme::button_primary(t))
                .on_press(Message::OpenMediaExternal(preview.message_id.clone())),
        );
        if let Some(status) = &app.media_external_status {
            body = body.push(text(status.clone()).size(t.font_xs).color(t.text_muted));
        }
    }
    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(t.space_lg)
        .style(theme::container_surface(t))
        .into()
}

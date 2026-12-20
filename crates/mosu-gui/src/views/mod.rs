//! Desktop shell, navigation and window router.

pub mod agent;
mod agent_conversation;
pub mod analytics;
pub mod bot_channel;
pub mod browse;
mod components;
pub mod data_center;
pub mod export;
pub mod home;
pub mod layout;
mod library;
pub mod mcp;
pub mod moments;
pub mod search;
pub mod settings;
mod shell;

use iced::widget::{Space, button, column, container, image, mouse_area, opaque, row, stack, text};
use iced::{Alignment, Element, Length};

use crate::demo;
use crate::state::{Message, MosuApp, NavTab, WindowKind};
use crate::theme::{self, DesignTokens};

/// Converts low-level resolver failures into safe, actionable user-facing copy.
pub(crate) fn media_error_text(error: &str) -> &str {
    if error.contains("not found") || error.contains("未找到") || error.contains("不存在") {
        "媒体文件尚未缓存到本机；请先在原客户端下载或打开一次后重试"
    } else {
        "媒体暂时无法加载；请检查本地缓存后重试"
    }
}

/// Read-only, input-shaped field used when demo redaction is active. Keeping
/// masked text out of editable widgets prevents a later edit from feeding the
/// redacted placeholder back into application state.
pub(crate) fn readonly_sensitive_input<'a>(
    display: String,
    placeholder: &'static str,
    t: DesignTokens,
) -> Element<'a, Message> {
    let empty = display.is_empty();
    container(
        text(if empty {
            placeholder.to_string()
        } else {
            display
        })
        .size(t.font_sm)
        .color(if empty {
            t.text_muted
        } else {
            t.text_secondary
        }),
    )
    .width(Length::Fill)
    .padding([8, 9])
    .style(theme::container_input(t))
    .into()
}

/// Groups large counts with ASCII thousands separators so six-digit archive
/// totals remain scannable in dense desktop layouts.
pub(crate) fn format_count(value: u64) -> String {
    let raw = value.to_string();
    let mut out = String::with_capacity(raw.len() + raw.len() / 3);
    for (index, ch) in raw.chars().enumerate() {
        if index > 0 && (raw.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// The main window has a quiet icon rail, a context pane and a single work pane.
/// All work tabs use the same 52px title bar; navigation never replaces the
/// window and never discards an open dataset or a running request.
#[must_use]
pub fn view(app: &MosuApp) -> Element<'_, Message> {
    let t = app.theme_mode.tokens();
    if app.library.covered {
        return library::cover(t);
    }
    if app.command_open {
        return shell::command::command_palette(app, t);
    }
    let workspace = || {
        column![
            shell::header::build_header(app, t),
            container(build_body(app, t))
                .width(Length::Fill)
                .height(Length::Fill)
        ]
        .width(Length::Fill)
        .height(Length::Fill)
    };
    let content: Element<'_, Message> = if app.layout.compact() {
        let work = workspace();
        if app.layout.drawer_open {
            let drawer = row![
                opaque(
                    container(shell::context::build_context(app, t))
                        .width(app.layout.context_width)
                ),
                mouse_area(
                    container(Space::new().width(Length::Fill).height(Length::Fill)).style(|_| {
                        container::Style {
                            background: Some(iced::Color::BLACK.scale_alpha(0.20).into()),
                            ..Default::default()
                        }
                    })
                )
                .on_press(Message::ToggleLayoutContext)
            ]
            .height(Length::Fill);
            stack![work, opaque(drawer)].into()
        } else {
            work.into()
        }
    } else {
        iced::widget::pane_grid(&app.layout.panes, |_, pane, _| match pane {
            layout::WorkPane::Context => {
                iced::widget::pane_grid::Content::new(shell::context::build_context(app, t))
            }
            layout::WorkPane::Workspace => iced::widget::pane_grid::Content::new(workspace()),
        })
        .spacing(0)
        .on_resize(8, Message::PaneResized)
        .style(theme::pane(t))
        .height(Length::Fill)
        .into()
    };
    let inner: Element<Message> = if app.library.book.dock {
        column![content, shell::rail::dock(app, t)]
            .height(Length::Fill)
            .into()
    } else {
        row![
            shell::rail::build_rail(app, t),
            container(content).width(Length::Fill).height(Length::Fill)
        ]
        .height(Length::Fill)
        .into()
    };
    let shell = container(inner)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::container_canvas(t));
    shell.into()
}

fn build_body(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    match app.active_tab {
        NavTab::Home => home::view(app, t),
        NavTab::Diary => library::diary(app, t),
        NavTab::Companion => library::companion(app, t),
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

/// Independent windows share the same state and privacy curtain.
#[must_use]
pub fn window_view(app: &MosuApp, kind: WindowKind) -> Element<'_, Message> {
    if kind == WindowKind::Main {
        return view(app);
    }
    let t = app.theme_mode.tokens();
    if app.library.covered {
        return library::cover(t);
    }
    let body = match kind {
        WindowKind::Companion => library::companion(app, t),
        WindowKind::Main => view(app),
        WindowKind::Media => media_view(app, t),
        WindowKind::Chat => row![
            container(browse::context_view(app, t))
                .width(262)
                .height(Length::Fill)
                .style(theme::container_sidebar(t)),
            container(browse::view(app, t))
                .width(Length::Fill)
                .height(Length::Fill)
        ]
        .into(),
        WindowKind::Agent => row![
            container(agent::context_view(app, t))
                .width(262)
                .height(Length::Fill)
                .style(theme::container_sidebar(t)),
            container(agent::view(app, t))
                .width(Length::Fill)
                .height(Length::Fill)
        ]
        .into(),
        WindowKind::Analytics => analytics::view(app, t),
        WindowKind::Moments => moments::view(app, t),
        WindowKind::CloneTwin => bot_channel::view(app, t),
    };
    let mut frame = column![components::data_origin(app.using_demo_fallback, t)];
    if kind == WindowKind::Companion
        && !app.demo_mode
        && let Some(error) = &app.status_banner
        && (error.contains("提醒内容") || error.contains("笔记目录"))
    {
        frame = frame.push(text(error).size(t.font_xs).color(t.status_err));
    }
    container(frame.push(body).height(Length::Fill))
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
    if app.demo_mode {
        return container(
            text("演示脱敏已隐藏媒体预览")
                .size(t.font_sm)
                .color(t.text_muted),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center(Length::Fill)
        .style(theme::container_surface(t))
        .into();
    }
    let message = app
        .session_messages
        .iter()
        .find(|message| message.source == preview.key.source && message.id == preview.key.id);
    let mut body = column![
        text(demo::mask_content(&preview.caption, app.demo_mode))
            .size(t.font_sm)
            .color(t.text_secondary),
    ]
    .spacing(t.space_md)
    .align_x(Alignment::Center);
    if matches!(
        preview.kind,
        mosu_model::MediaKind::Image
            | mosu_model::MediaKind::Emoticon
            | mosu_model::MediaKind::Thumbnail
    ) {
        let images = if preview.key.moment_index.is_some() {
            &app.moment_images
        } else {
            &app.chat_images
        };
        if let Some(Ok(handle)) = images.get(&preview.key) {
            body = body.push(
                column![
                    text("滚轮缩放，拖动查看细节")
                        .size(t.font_xs)
                        .color(t.text_muted),
                    image::Viewer::<image::Handle>::new(handle.clone())
                        .min_scale(0.2)
                        .max_scale(10.0)
                        .width(Length::Fill)
                        .height(Length::Fill)
                ]
                .spacing(8)
                .height(Length::Fill),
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
                .on_press(Message::PlayVoice(preview.key.id.clone())),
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
                .on_press(Message::OpenMediaExternal(preview.key.id.clone())),
        );
        if let Some(status) = &app.media_external_status {
            body = body.push(
                text(if app.demo_mode {
                    "媒体打开状态已更新（演示脱敏已隐藏路径）".to_string()
                } else {
                    status.clone()
                })
                .size(t.font_xs)
                .color(t.text_muted),
            );
        }
    }
    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(t.space_lg)
        .style(theme::container_surface(t))
        .into()
}

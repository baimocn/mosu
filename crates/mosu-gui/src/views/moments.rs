//! Moments timeline view (`NavTab::Moments`):
//! - Displays `unified_moments` from the local SQLite index
//! - Renders indexed media cards and opens native image/media viewers
//! - Supports text/author filtering and media-only focus

use iced::widget::{
    Column, Row, Space, button, column, container, image, row, scrollable, text, text_input,
};
use iced::{Alignment, Color, ContentFit, Element, Length};
use mosu_model::{MediaKind, Moment};

use crate::demo;
use crate::state::{Message, MosuApp, format_timestamp_ms};
use crate::theme::{self, DesignTokens};

/// Renders the Moments timeline view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let using_sample = app.using_demo_fallback;
    let items = &app.moments;
    let page_size = crate::backend::MOMENT_PAGE_SIZE;
    let filtered: Vec<_> = app.visible_moments().collect();
    let filter_field: Element<'_, Message> = if app.demo_mode {
        super::readonly_sensitive_input(
            demo::mask_content(&app.moment_filter, true),
            "演示脱敏中：关闭脱敏后可搜索动态",
            t,
        )
    } else {
        text_input("搜索本页正文或作者…", &app.moment_filter)
            .on_input(Message::MomentFilterChanged)
            .padding([7, 9])
            .size(t.font_sm)
            .style(theme::text_input_style(t))
            .into()
    };

    let mut header_col = column![
        row![
            text("微信朋友圈时间线")
                .font(theme::display_cjk_font())
                .size(22.0)
                .color(t.text_primary)
                .width(Length::Fill),
            container(
                text(if using_sample {
                    "演示朋友圈样例"
                } else {
                    "本地真实朋友圈"
                })
                .size(t.font_xs),
            )
            .padding([3, 10])
            .style(theme::container_badge(
                Color {
                    a: 0.16,
                    ..if using_sample {
                        t.status_warn
                    } else {
                        t.status_ok
                    }
                },
                if using_sample {
                    t.status_warn
                } else {
                    t.status_ok
                },
                t.radius_pill,
            )),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
        row![
            filter_field,
            button(text("导出本页文字").size(t.font_xs))
                .padding([7, 12])
                .style(theme::button_secondary(t))
                .on_press_maybe(
                    (!app.demo_mode && !filtered.is_empty())
                        .then_some(crate::state::library::Event::ExportFeed.into())
                ),
            button(text("仅看含媒体").size(t.font_xs))
                .padding([7, 12])
                .style(theme::button_chip(t, app.moment_media_only))
                .on_press(Message::ToggleMomentMediaOnly),
            button(
                row![
                    theme::icon("refresh", t.text_secondary),
                    text(if app.moments_request.is_running() {
                        "刷新中…"
                    } else {
                        "刷新"
                    })
                    .size(t.font_xs)
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([7, 12])
            .style(theme::button_secondary(t))
            .on_press_maybe(
                (!using_sample && !app.moments_request.is_running())
                    .then_some(Message::RefreshMoments)
            ),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
        row![
            text(format!(
                "本页显示 {} / {} 条匹配 · 共 {} 条动态",
                filtered.len().min(app.moment_limit),
                filtered.len(),
                items.len()
            ))
            .size(t.font_xs)
            .color(t.text_muted)
            .width(Length::Fill),
            if app.moment_offset > 0 || app.moment_has_more {
                let ready = !app.moments_request.is_running();
                row![
                    button(text("较新一页").size(t.font_xs))
                        .padding([4, 8])
                        .style(theme::button_secondary(t))
                        .on_press_maybe((ready && app.moment_offset > 0).then_some(
                            Message::MomentPageChanged(app.moment_offset.saturating_sub(page_size))
                        )),
                    text(format!("第 {} 页", app.moment_offset / page_size + 1))
                        .size(t.font_xs)
                        .color(t.text_secondary),
                    button(text("更早一页").size(t.font_xs))
                        .padding([4, 8])
                        .style(theme::button_secondary(t))
                        .on_press_maybe((ready && app.moment_has_more).then_some(
                            Message::MomentPageChanged(app.moment_offset.saturating_add(page_size))
                        )),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
            } else {
                row![]
            }
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(t.space_sm);
    if let Some(status) = &app.moment_external_status {
        header_col = header_col.push(
            text(if app.demo_mode {
                "媒体打开状态已更新（演示脱敏已隐藏路径）".to_string()
            } else {
                status.clone()
            })
            .size(t.font_xs)
            .color(t.text_secondary),
        );
    }
    let header_card = container(header_col)
        .width(Length::Fill)
        .padding([18.0, 20.0])
        .style(theme::container_card(t));

    let mut feed_col = Column::new().spacing(t.space_md);
    if filtered.is_empty() {
        feed_col = feed_col.push(
            container(
                text(if items.is_empty() {
                    "索引中还没有朋友圈动态，可在数据接入中同步微信。"
                } else {
                    "当前筛选下没有匹配的朋友圈动态"
                })
                .size(t.font_sm)
                .color(t.text_muted),
            )
            .width(Length::Fill)
            .padding(t.space_lg)
            .style(theme::container_card(t)),
        );
    }
    for m in filtered.iter().take(app.moment_limit) {
        let (source_label, source_color) = match m.source {
            mosu_model::SourceKind::WeChat => ("微信", t.brand_wechat),
            mosu_model::SourceKind::QqNt => ("QQ NT", t.brand_qq),
        };
        let author = demo::mask_name(&m.author_name, app.demo_mode);
        let initial = author.chars().next().unwrap_or('•').to_string();
        let mut card_col = column![
            row![
                container(text(initial).size(t.font_md).color(source_color))
                    .width(38)
                    .height(38)
                    .center(38)
                    .style(theme::source_badge(t, source_color)),
                column![
                    text(author).size(t.font_md).color(t.text_primary),
                    row![
                        container(text(source_label).size(11.0).color(source_color))
                            .padding([1, 6])
                            .style(theme::source_badge(t, source_color)),
                        text(format_timestamp_ms(m.timestamp_ms))
                            .size(t.font_xs)
                            .color(t.text_muted),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                ]
                .spacing(3)
                .width(Length::Fill),
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
            text(demo::mask_content(&m.content, app.demo_mode))
                .size(t.font_sm)
                .color(t.text_primary),
        ]
        .spacing(t.space_sm);

        if app.demo_mode && !m.media.is_empty() {
            card_col = card_col.push(
                text("演示脱敏已隐藏媒体")
                    .size(t.font_xs)
                    .color(t.text_muted),
            );
        } else if !m.media.is_empty() {
            card_col = card_col.push(moment_media_row(app, m, t));
        }

        if !m.likes.is_empty() {
            let likes_str = m
                .likes
                .iter()
                .map(|name| demo::mask_name(name, app.demo_mode))
                .collect::<Vec<_>>()
                .join("、");
            card_col = card_col.push(
                container(
                    text(format!("赞: {likes_str}"))
                        .size(t.font_xs)
                        .color(t.accent_primary),
                )
                .width(Length::Fill)
                .padding([6, 10])
                .style(theme::container_elevated(t)),
            );
        }

        if !m.comments.is_empty() {
            let mut comments_col = Column::new().spacing(4);
            for c in &m.comments {
                let who = c.author_name.as_deref().unwrap_or(&c.author_id);
                comments_col = comments_col.push(
                    text(format!(
                        "{}: {}",
                        demo::mask_name(who, app.demo_mode),
                        demo::mask_content(&c.content, app.demo_mode)
                    ))
                    .size(t.font_xs)
                    .color(t.text_secondary),
                );
            }
            card_col = card_col.push(
                container(comments_col)
                    .width(Length::Fill)
                    .padding([9, 12])
                    .style(theme::container_elevated(t)),
            );
        }

        feed_col = feed_col.push(
            container(card_col)
                .width(Length::Fill)
                .padding([16.0, 18.0])
                .style(theme::container_card(t)),
        );
    }

    if app.moment_limit < filtered.len() {
        feed_col = feed_col.push(
            button(text("加载更多动态").size(t.font_sm))
                .style(theme::button_secondary(t))
                .on_press(Message::MoreMoments),
        );
    }
    let body = column![header_card, feed_col]
        .spacing(t.space_md)
        .width(Length::Fill);

    scrollable(container(body).padding([18.0, 24.0]))
        .id(iced::widget::Id::new("mosu-timeline"))
        .height(Length::Fill)
        .into()
}

fn moment_media_row<'a>(
    app: &'a MosuApp,
    moment: &Moment,
    t: DesignTokens,
) -> Element<'a, Message> {
    let mut media_row: Row<'a, Message> = Row::new().spacing(t.space_sm);
    for (index, media) in moment.media.iter().enumerate().take(4) {
        let key = crate::state::MediaKey::moment(moment, index);
        let card: Element<'a, Message> = match media.kind {
            MediaKind::Image | MediaKind::Thumbnail | MediaKind::Emoticon => {
                if let Some(Ok(handle)) = app.moment_images.get(&key) {
                    button(
                        image(handle.clone())
                            .width(Length::Fixed(164.0))
                            .height(Length::Fixed(112.0))
                            .content_fit(ContentFit::Cover),
                    )
                    .padding(0)
                    .style(theme::button_tool(t, false))
                    .on_press(Message::OpenMomentMedia {
                        key,
                        kind: media.kind,
                        caption: moment.content.clone(),
                    })
                    .into()
                } else if let Some(Err(error)) = app.moment_images.get(&key) {
                    container(
                        text(format!("图片未加载：{}", super::media_error_text(error)))
                            .size(t.font_xs)
                            .color(t.status_err),
                    )
                    .width(Length::Fixed(164.0))
                    .height(Length::Fixed(112.0))
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .padding(8)
                    .style(theme::container_quote(t))
                    .into()
                } else {
                    container(text("图片解密加载中…").size(t.font_xs).color(t.text_muted))
                        .width(Length::Fixed(164.0))
                        .height(Length::Fixed(112.0))
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center)
                        .style(theme::container_quote(t))
                        .into()
                }
            }
            MediaKind::Video => button(
                column![
                    theme::icon("image", t.accent_primary),
                    text("视频").size(t.font_sm).color(t.text_primary),
                    text(
                        media
                            .size_bytes
                            .map(|bytes| format!("{:.1} MB", bytes as f64 / 1_048_576.0))
                            .unwrap_or_else(|| "大小未知".to_string())
                    )
                    .size(t.font_xs)
                    .color(t.text_muted),
                    text("用系统播放器打开")
                        .size(t.font_xs)
                        .color(t.accent_primary),
                ]
                .spacing(4)
                .align_x(Alignment::Center),
            )
            .width(Length::Fixed(164.0))
            .height(Length::Fixed(112.0))
            .padding(8)
            .style(theme::button_secondary(t))
            .on_press(Message::OpenMomentMediaExternal {
                source: moment.source,
                moment_id: moment.id.clone(),
                media_index: index,
            })
            .into(),
            _ => button(
                column![
                    theme::icon("folder", t.accent_primary),
                    text("附件").size(t.font_sm).color(t.text_primary),
                    text("用系统查看器打开").size(t.font_xs).color(t.text_muted),
                ]
                .spacing(4)
                .align_x(Alignment::Center),
            )
            .width(Length::Fixed(164.0))
            .height(Length::Fixed(112.0))
            .padding(8)
            .style(theme::button_secondary(t))
            .on_press(Message::OpenMomentMediaExternal {
                source: moment.source,
                moment_id: moment.id.clone(),
                media_index: index,
            })
            .into(),
        };
        media_row = media_row.push(card);
    }
    if moment.media.len() > 4 {
        media_row = media_row.push(
            container(
                text(format!("+{}", moment.media.len() - 4))
                    .size(t.font_sm)
                    .color(t.text_secondary),
            )
            .width(Length::Fixed(54.0))
            .height(Length::Fixed(112.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(theme::container_elevated(t)),
        );
    }
    row![media_row, Space::new().width(Length::Fill)]
        .align_y(Alignment::Start)
        .into()
}

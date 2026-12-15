//! Moments timeline view (`NavTab::Moments`):
//! - Displays `unified_moments` from the local SQLite index
//! - Gracefully falls back to built-in sample Moments when no real data is indexed yet

use iced::widget::{Column, column, container, row, scrollable, text};
use iced::{Alignment, Color, Element, Length};

use crate::demo;
use crate::state::{Message, MosuApp, build_sample_moments, format_timestamp_ms};
use crate::theme::{self, DesignTokens};

/// Renders the Moments timeline view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let using_sample = app.moments.is_empty();
    let sample_fallback;
    let items = if using_sample {
        sample_fallback = build_sample_moments(1_742_000_000_000, 3_600_000);
        &sample_fallback
    } else {
        &app.moments
    };

    let header_card = container(
        row![
            text("微信朋友圈时间线")
                .size(t.font_md)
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
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let mut feed_col = Column::new().spacing(t.space_md);
    for m in items {
        let mut card_col = column![
            row![
                container(text("微信").size(t.font_xs))
                    .padding([2, 6])
                    .style(theme::container_badge(
                        t.brand_wechat,
                        Color::WHITE,
                        t.radius_sm
                    )),
                text(demo::mask_name(&m.author_name, app.demo_mode))
                    .size(t.font_md)
                    .color(t.text_primary)
                    .width(Length::Fill),
                text(format_timestamp_ms(m.timestamp_ms))
                    .size(t.font_xs)
                    .color(t.text_muted),
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
            text(demo::mask_content(&m.content, app.demo_mode))
                .size(t.font_sm)
                .color(t.text_secondary),
        ]
        .spacing(t.space_sm);

        if !m.likes.is_empty() {
            let likes_str = m
                .likes
                .iter()
                .map(|n| demo::mask_name(n, app.demo_mode))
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
                    .padding([8, 10])
                    .style(theme::container_elevated(t)),
            );
        }

        feed_col = feed_col.push(
            container(card_col)
                .width(Length::Fill)
                .padding(t.space_md)
                .style(theme::container_card(t)),
        );
    }

    let body = column![header_card, feed_col]
        .spacing(t.space_md)
        .width(Length::Fill);

    scrollable(body).height(Length::Fill).into()
}

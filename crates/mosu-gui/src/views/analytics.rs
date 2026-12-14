//! Analytics view: `iced::widget::canvas` 24-hour activity bar chart,
//! top contacts ranking, hot keywords, offline sentiment distribution,
//! user profile card, and one-click HTML/JSON/CSV/TXT export.

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Text};
use iced::widget::{Column, Row, button, column, container, row, scrollable, text};
use iced::{Alignment, Color, Element, Length, Pixels, Point, Rectangle, Renderer, Size, Theme};
use mosu_analytics::ExportFormat;
use mosu_model::SourceKind;

use crate::demo;
use crate::state::{Message, MosuApp};
use crate::theme::{self, DesignTokens};

/// Renders the offline analytics dashboard.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    // 1. 24-hour activity bar chart (Canvas)
    let hourly_counts: [u64; 24] = {
        let mut arr = [0u64; 24];
        for b in &app.time_distribution.hourly {
            if usize::from(b.hour) < 24 {
                arr[usize::from(b.hour)] = b.count;
            }
        }
        arr
    };

    let chart_widget: Canvas<HourlyBarChart, Message> = Canvas::new(HourlyBarChart {
        hourly: hourly_counts,
        tokens: t,
    })
    .width(Length::Fill)
    .height(Length::Fixed(210.0));

    let chart_card = container(
        column![
            row![
                text("24 小时活跃度分布").size(t.font_md).color(t.text_primary),
                container(
                    text(format!("样本总数: {} 条", app.time_distribution.total))
                        .size(t.font_xs)
                        .color(t.text_muted)
                )
                .width(Length::Fill)
                .align_x(iced::alignment::Horizontal::Right),
            ]
            .align_y(Alignment::Center),
            chart_widget,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 2. Top contacts / sessions + Hot keywords
    let mut rank_col = Column::new().spacing(t.space_xs);
    if app.top_sessions.is_empty() {
        rank_col = rank_col.push(text("暂无会话排行数据").size(t.font_sm).color(t.text_muted));
    } else {
        for (idx, item) in app.top_sessions.iter().take(8).enumerate() {
            let src_color = match item.source {
                SourceKind::WeChat => t.brand_wechat,
                SourceKind::QqNt => t.brand_qq,
            };
            let title = demo::mask_name(&item.title, app.demo_mode);
            rank_col = rank_col.push(
                row![
                    text(format!("#{}", idx + 1)).size(t.font_xs).color(t.text_muted),
                    container(
                        text(if item.source == SourceKind::WeChat { "微信" } else { "QQ" })
                            .size(t.font_xs)
                    )
                    .padding([1, 6])
                    .style(theme::container_badge(
                        Color { a: 0.16, ..src_color },
                        src_color,
                        t.radius_sm,
                    )),
                    text(title).size(t.font_sm).color(t.text_primary).width(Length::Fill),
                    text(format!("{} 条", item.message_count))
                        .size(t.font_xs)
                        .color(t.text_secondary),
                ]
                .spacing(t.space_sm)
                .align_y(Alignment::Center),
            );
        }
    }

    let ranking_card = container(
        column![
            text("高频联系榜").size(t.font_md).color(t.text_primary),
            rank_col,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let mut kw_col = Column::new().spacing(t.space_xs);
    if app.top_keywords.is_empty() {
        kw_col = kw_col.push(text("暂无关键词数据").size(t.font_sm).color(t.text_muted));
    } else {
        for chunk in app.top_keywords.chunks(3) {
            let mut r = Row::new().spacing(t.space_xs);
            for kw in chunk {
                let word = demo::mask_content(&kw.word, app.demo_mode);
                r = r.push(
                    container(text(format!("{word} ({})", kw.count)).size(t.font_xs))
                        .padding([4, 10])
                        .style(theme::container_badge(
                            t.bg_card_elevated,
                            t.text_primary,
                            t.radius_pill,
                        )),
                );
            }
            kw_col = kw_col.push(r);
        }
    }

    let keywords_card = container(
        column![
            text("热门关键词 (离线分词)").size(t.font_md).color(t.text_primary),
            kw_col,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 3. Offline sentiment distribution + User profile card
    let sent = &app.sentiment_summary;
    let sentiment_card = container(
        column![
            text("离线情感分布 (零外部 API)")
                .size(t.font_md)
                .color(t.text_primary),
            row![
                sentiment_pill("正向", sent.positive, sent.positive_rate, t.status_ok, t),
                sentiment_pill("中性", sent.neutral, (1.0 - sent.positive_rate - sent.negative_rate).max(0.0), t.text_muted, t),
                sentiment_pill("负向", sent.negative, sent.negative_rate, t.status_err, t),
            ]
            .spacing(t.space_sm),
            text(format!("综合情感均值: {:.2}", sent.avg_score))
                .size(t.font_xs)
                .color(t.text_secondary),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let profile_card = if let Some(prof) = &app.user_profile {
        let mut insights_col = Column::new().spacing(4);
        for insight in prof.insights.iter().take(3) {
            insights_col = insights_col.push(
                text(format!("• {insight}"))
                    .size(t.font_xs)
                    .color(t.text_secondary),
            );
        }
        container(
            column![
                text("个人画像摘要").size(t.font_md).color(t.text_primary),
                row![
                    text(format!("活跃天数: {} 天", prof.active_days)).size(t.font_xs).color(t.text_secondary),
                    text(format!("夜猫子指数: {:.0}%", prof.rhythm.night_owl_index * 100.0)).size(t.font_xs).color(t.text_secondary),
                    text(format!("平均字数: {:.1}", prof.avg_message_length)).size(t.font_xs).color(t.text_secondary),
                    text(format!("提问率: {:.0}%", prof.question_rate * 100.0)).size(t.font_xs).color(t.text_secondary),
                ]
                .spacing(t.space_md),
                insights_col,
            ]
            .spacing(t.space_sm),
        )
        .width(Length::Fill)
        .padding(t.space_md)
        .style(theme::container_card(t))
    } else {
        container(text("暂无足够消息生成个人画像").size(t.font_sm).color(t.text_muted))
            .width(Length::Fill)
            .padding(t.space_md)
            .style(theme::container_card(t))
    };

    // 4. One-click export bar
    let export_card = container(
        column![
            row![
                text("一键导出聊天记录").size(t.font_md).color(t.text_primary).width(Length::Fill),
                export_btn("导出 HTML", ExportFormat::Html, t),
                export_btn("导出 JSON", ExportFormat::Json, t),
                export_btn("导出 CSV", ExportFormat::Csv, t),
                export_btn("导出 TXT", ExportFormat::Txt, t),
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
            text(
                app.export_status
                    .as_deref()
                    .map(|s| demo::mask_path(s, app.demo_mode))
                    .unwrap_or_else(|| "支持 HTML（防 XSS 转义）/ JSON / CSV / TXT 四种格式输出至 ~/.mosu/exports/".to_string())
            )
            .size(t.font_xs)
            .color(t.text_muted),
        ]
        .spacing(t.space_xs),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let body = column![
        chart_card,
        row![ranking_card, keywords_card].spacing(t.space_md),
        row![sentiment_card, profile_card].spacing(t.space_md),
        export_card,
    ]
    .spacing(t.space_md)
    .width(Length::Fill);

    scrollable(body).height(Length::Fill).into()
}

fn sentiment_pill<'a>(
    label: &'a str,
    count: u64,
    rate: f64,
    color: Color,
    t: DesignTokens,
) -> Element<'a, Message> {
    container(
        column![
            text(label).size(t.font_xs).color(color),
            text(format!("{count} ({:.0}%)", rate * 100.0))
                .size(t.font_sm)
                .color(t.text_primary),
        ]
        .spacing(2),
    )
    .width(Length::Fill)
    .padding(t.space_sm)
    .style(theme::container_elevated(t))
    .into()
}

fn export_btn<'a>(label: &'a str, fmt: ExportFormat, t: DesignTokens) -> Element<'a, Message> {
    button(text(label).size(t.font_xs))
        .padding([6, 12])
        .style(theme::button_secondary(t))
        .on_press(Message::ExportAnalytics(fmt))
        .into()
}

/// Custom `iced::widget::canvas` program drawing the 24-hour activity bar chart.
pub struct HourlyBarChart {
    pub hourly: [u64; 24],
    pub tokens: DesignTokens,
}

impl canvas::Program<Message> for HourlyBarChart {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let pad_left = 28.0_f32;
        let pad_right = 12.0_f32;
        let pad_top = 18.0_f32;
        let pad_bottom = 26.0_f32;

        let plot_w = (bounds.width - pad_left - pad_right).max(24.0);
        let plot_h = (bounds.height - pad_top - pad_bottom).max(24.0);
        let max_val = self.hourly.iter().copied().max().unwrap_or(1).max(1);

        // Baseline divider
        frame.fill_rectangle(
            Point::new(pad_left, pad_top + plot_h),
            Size::new(plot_w, 1.0),
            self.tokens.divider,
        );

        let slot_w = plot_w / 24.0;
        let bar_w = (slot_w * 0.68).max(4.0);

        for (hour, &count) in self.hourly.iter().enumerate() {
            let ratio = count as f32 / max_val as f32;
            let bar_h = (ratio * plot_h).max(if count > 0 { 3.0 } else { 0.0 });
            let x = pad_left + hour as f32 * slot_w + (slot_w - bar_w) * 0.5;
            let y = pad_top + plot_h - bar_h;

            // Night hours (00..06) highlighted in QQ blue; daytime in WeChat green
            let bar_color = if hour < 6 {
                self.tokens.brand_qq
            } else {
                self.tokens.brand_wechat
            };

            if bar_h > 0.0 {
                frame.fill_rectangle(Point::new(x, y), Size::new(bar_w, bar_h), bar_color);
            }

            if hour % 3 == 0 {
                frame.fill_text(Text {
                    content: format!("{hour:02}"),
                    position: Point::new(x, pad_top + plot_h + 6.0),
                    color: self.tokens.text_muted,
                    size: Pixels(10.0),
                    ..Text::default()
                });
            }
        }

        vec![frame.into_geometry()]
    }
}

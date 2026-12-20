//! Home overview: a quiet personal-memory cover, one ledger strip of real
//! metrics, workflow entry points and the most recently active conversations.

use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Color, Element, Length};
use mosu_model::SourceKind;

use crate::demo;
use crate::state::{Message, MosuApp, NavTab, format_timestamp_ms};
use crate::theme::{self, DesignTokens};

/// Renders the Home dashboard view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    if let Some(error) = &app.archive_error {
        let detail = if app.demo_mode {
            "请检查索引文件或在数据接入页重新同步。"
        } else {
            error.as_str()
        };
        return container(
            column![
                text("无法读取本地归档")
                    .font(theme::display_cjk_font())
                    .size(24)
                    .color(t.text_primary),
                text(detail).size(t.font_sm).color(t.text_secondary),
                row![
                    button(text("重试"))
                        .style(theme::button_primary(t))
                        .on_press(Message::ReloadData),
                    button(text("管理数据源"))
                        .style(theme::button_secondary(t))
                        .on_press(Message::SelectTab(NavTab::DataCenter)),
                ]
                .spacing(10)
            ]
            .spacing(14)
            .max_width(480),
        )
        .center(Length::Fill)
        .into();
    }
    let hero = memory_cover(app, t);
    let metrics = metric_ledger(app, t);
    let recent = recent_sessions(app, t);
    let privacy = privacy_strip(app, t);

    let content = column![hero, metrics, recent, privacy]
        .spacing(t.space_lg)
        .width(Length::Fill);

    scrollable(container(content).width(Length::Fill).padding([20.0, 24.0]))
        .height(Length::Fill)
        .into()
}

fn memory_cover<'a>(app: &'a MosuApp, t: DesignTokens) -> Element<'a, Message> {
    let wechat = app.overview.by_source.wechat;
    let qqnt = app.overview.by_source.qqnt;
    let total = app.overview.total_messages.max(1);
    let updated = app
        .overview
        .last_ts_ms
        .map(format_timestamp_ms)
        .unwrap_or_else(|| "尚无消息".to_string());

    let source_ledger = column![
        text(format!(
            "共 {} 条消息",
            super::format_count(app.overview.total_messages)
        ))
        .size(t.font_xs)
        .color(t.text_on_hero_muted),
        source_share_row(
            "微信",
            wechat,
            wechat as f32 / total as f32,
            t.rail_accent,
            t
        ),
        source_share_row(
            "QQ NT",
            qqnt,
            qqnt as f32 / total as f32,
            theme::hex_color("#5FC8EE"),
            t
        ),
        container(
            row![
                text("最近消息").size(t.font_xs).color(t.text_on_hero_muted),
                text(updated).size(t.font_xs).color(t.text_on_hero),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ),
    ]
    .spacing(9);

    use crate::state::library::{Clip, Event};
    let mut copy = column![].spacing(13).width(Length::Fill);
    if let Some(m) = app.memory_message().filter(|_| !app.demo_mode) {
        let passage = m.content.trim().replace('\n', " ");
        let body = if passage.chars().count() > 64 {
            format!("{}…", passage.chars().take(64).collect::<String>())
        } else {
            passage.clone()
        };
        let who = if m.is_self { "我" } else { &m.sender_name };
        let saved = app.library.book.clips.iter().any(|c| c.matches(m));
        let clip = Clip::from_message(m);
        let action = |label: &'static str, msg: Message| {
            button(text(label).size(t.font_xs))
                .padding([7, 12])
                .style(theme::button_secondary(t))
                .on_press(msg)
        };
        let mut actions = row![
            action("换一条", Event::NextMemory.into()),
            action("回到原文", clip.open())
        ]
        .spacing(7);
        if saved {
            actions = actions.push(action("已摘录", Event::ViewClips.into()));
        } else {
            actions = actions.push(action("摘录", Event::Clip(clip).into()));
        }
        copy = copy
            .push(
                text(format!(
                    "聊天回忆   /   {}   ·   {}",
                    format_timestamp_ms(m.timestamp_ms),
                    who
                ))
                .size(t.font_xs)
                .color(t.text_on_hero_muted),
            )
            .push(
                text(format!("“{body}”"))
                    .font(theme::display_cjk_font())
                    .size(if passage.chars().count() > 30 { 21 } else { 26 })
                    .color(t.text_on_hero),
            )
            .push(actions.wrap());
    } else {
        copy = copy
            .push(text("聊天档案").size(22).color(t.text_on_hero))
            .push(
                text(super::format_count(app.overview.total_messages))
                    .font(theme::display_cjk_font())
                    .size(46)
                    .color(t.text_on_hero),
            )
            .push(
                text(if app.demo_mode {
                    "演示脱敏已隐藏聊天原文"
                } else {
                    "接入微信或 QQ NT 后，在这里回顾聊天。"
                })
                .size(t.font_sm)
                .color(t.text_on_hero_muted),
            );
    }
    container(
        row![
            copy,
            source_ledger.width(Length::Fixed(if app.layout.workspace_width() < 820.0 {
                194.0
            } else {
                248.0
            }))
        ]
        .spacing(28)
        .align_y(Alignment::End),
    )
    .width(Length::Fill)
    .padding([20.0, 24.0])
    .style(theme::container_hero(t))
    .into()
}

fn source_share_row<'a>(
    name: &'a str,
    count: u64,
    ratio: f32,
    color: Color,
    t: DesignTokens,
) -> Element<'a, Message> {
    let filled = ((ratio * 1000.0).round() as u16).min(1000);
    let rest = 1000 - filled;
    column![
        row![
            text(name).size(t.font_xs).color(t.text_on_hero),
            text(super::format_count(count))
                .size(t.font_xs)
                .color(t.text_on_hero)
                .width(Length::Fill)
                .align_x(iced::alignment::Horizontal::Right),
        ],
        {
            let mut bar = row![].spacing(2);
            for (length, shade) in [
                (filled, color),
                (
                    rest,
                    Color {
                        a: 0.32,
                        ..t.hero_line
                    },
                ),
            ] {
                if length > 0 {
                    bar = bar.push(
                        container(iced::widget::Space::new().width(Length::Fill).height(5))
                            .width(Length::FillPortion(length))
                            .style(theme::container_badge(shade, shade, t.radius_pill)),
                    );
                }
            }
            bar.width(Length::Fill)
        },
    ]
    .spacing(4)
    .width(Length::Fill)
    .into()
}

fn metric_ledger<'a>(app: &'a MosuApp, t: DesignTokens) -> Element<'a, Message> {
    let my_share = if app.overview.total_messages > 0 {
        app.overview.my_messages as f64 / app.overview.total_messages as f64 * 100.0
    } else {
        0.0
    };
    let mut ledger = row![].spacing(t.space_md).align_y(Alignment::Center);
    ledger = ledger.push(metric_cell(
        "本人发出",
        super::format_count(app.overview.my_messages),
        &format!("占全部消息 {my_share:.1}%"),
        t.text_primary,
        t,
    ));
    ledger = ledger.push(metric_divider(t));
    ledger = ledger.push(metric_cell(
        "会话总数",
        super::format_count(app.overview.total_sessions),
        "包含空会话",
        t.text_primary,
        t,
    ));
    ledger = ledger.push(metric_divider(t));
    ledger = ledger.push(metric_cell(
        "联系人",
        super::format_count(app.overview.total_contacts),
        if app.using_demo_fallback {
            "样例中的发言人"
        } else {
            "来自本地通讯录"
        },
        t.text_primary,
        t,
    ));

    container(ledger)
        .width(Length::Fill)
        .padding([14.0, 20.0])
        .style(theme::container_card(t))
        .into()
}

fn metric_cell<'a>(
    label: &'a str,
    value: String,
    note: &str,
    color: Color,
    t: DesignTokens,
) -> Element<'a, Message> {
    column![
        text(label).size(t.font_xs).color(t.text_muted),
        text(value)
            .font(theme::display_cjk_font())
            .size(31.0)
            .color(color),
        text(note.to_string()).size(t.font_xs).color(t.text_muted),
    ]
    .spacing(1)
    .width(Length::Fill)
    .into()
}

fn metric_divider<'a>(t: DesignTokens) -> Element<'a, Message> {
    container(iced::widget::Space::new().width(1).height(58))
        .style(theme::container_badge(t.divider, t.divider, 0.0))
        .into()
}

fn recent_sessions<'a>(app: &'a MosuApp, t: DesignTokens) -> Element<'a, Message> {
    let mut rows = column![].spacing(3);
    let mut recent: Vec<_> = app
        .sessions
        .iter()
        .filter(|s| s.message_count > 0)
        .collect();
    recent.sort_by_key(|s| std::cmp::Reverse(s.last_message_ts_ms));
    for session in recent.into_iter().take(6) {
        let (source, color) = match session.source {
            SourceKind::WeChat => ("微信", t.brand_wechat),
            SourceKind::QqNt => ("QQ NT", t.brand_qq),
        };
        let updated = session
            .last_message_ts_ms
            .map(|ts| format_timestamp_ms(ts).get(5..16).unwrap_or("").to_string())
            .unwrap_or_default();
        rows = rows.push(
            button(
                row![
                    container(text(source).size(11.0).color(color))
                        .width(52)
                        .align_x(Alignment::Center)
                        .padding([2, 4])
                        .style(theme::source_badge(t, color)),
                    text(demo::mask_name(&session.title, app.demo_mode))
                        .size(t.font_sm)
                        .color(t.text_primary)
                        .width(Length::Fill),
                    text(format!("{} 条", super::format_count(session.message_count)))
                        .size(t.font_xs)
                        .color(t.text_secondary),
                    text(updated)
                        .size(t.font_xs)
                        .color(t.text_muted)
                        .width(Length::Fixed(86.0))
                        .align_x(iced::alignment::Horizontal::Right),
                ]
                .spacing(t.space_sm)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([8, 9])
            .style(theme::button_tool(t, false))
            .on_press(Message::OpenRecentSession {
                session_id: session.id.clone(),
                source: session.source,
            }),
        );
    }
    if app
        .sessions
        .iter()
        .all(|session| session.message_count == 0)
    {
        rows = rows.push(
            text("索引中还没有可浏览的会话")
                .size(t.font_sm)
                .color(t.text_muted),
        );
    }

    let heading = row![
        text("最近会话")
            .font(theme::display_cjk_font())
            .size(20.0)
            .color(t.text_primary),
        iced::widget::Space::new().width(Length::Fill),
        button(text("打开聊天").size(t.font_xs))
            .padding([5, 10])
            .style(theme::button_secondary(t))
            .on_press(Message::SelectTab(NavTab::Browse)),
    ]
    .spacing(9)
    .align_y(Alignment::Center);

    container(column![heading, rows].spacing(9))
        .width(Length::Fill)
        .padding([18.0, 18.0])
        .style(theme::container_card(t))
        .into()
}

fn privacy_strip<'a>(app: &'a MosuApp, t: DesignTokens) -> Element<'a, Message> {
    container(
        row![
            theme::icon("shield", t.accent_primary),
            column![
                text("隐私与演示模式").size(t.font_sm).color(t.text_primary),
                text(if app.demo_mode {
                    "已隐藏媒体，复制和导出时会替换敏感内容。"
                } else {
                    "共享屏幕前可隐藏姓名、正文、路径和媒体。"
                })
                .size(t.font_xs)
                .color(t.text_muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            button(
                text(if app.demo_mode {
                    "关闭演示脱敏"
                } else {
                    "开启演示脱敏"
                })
                .size(t.font_xs),
            )
            .padding([7, 12])
            .style(theme::button_chip(t, app.demo_mode))
            .on_press(Message::ToggleDemoMode),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([12.0, 16.0])
    .style(theme::container_elevated(t))
    .into()
}

//! Local journal, excerpts and the small always-on-top reminder window.
use crate::state::{
    Message, MosuApp, format_timestamp_ms,
    library::{Clip, Event},
};
use crate::theme::{self, DesignTokens};
use chrono::{Datelike, Local, Months, TimeZone};
use iced::widget::{
    Space, button, column, container, row, scrollable, text, text_editor, text_input,
};
use iced::{Alignment, Element, Length};

fn tool<'a>(
    label: impl Into<String>,
    action: impl Into<Message>,
    active: bool,
    t: DesignTokens,
) -> Element<'a, Message> {
    button(text(label.into()).size(t.font_xs))
        .padding([7, 11])
        .style(theme::button_tool(t, active))
        .on_press(action.into())
        .into()
}

pub fn cover<'a>(t: DesignTokens) -> Element<'a, Message> {
    container(
        column![
            theme::icon("shield", t.text_on_hero),
            text("已隐藏工作区")
                .font(theme::display_cjk_font())
                .size(25)
                .color(t.text_on_hero),
            button(text("恢复显示   Ctrl L").size(t.font_sm))
                .padding([9, 17])
                .style(theme::button_primary(t))
                .on_press(Event::Curtain.into())
        ]
        .spacing(20)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .style(theme::container_hero(t))
    .into()
}

pub fn hidden<'a>(t: DesignTokens) -> Element<'a, Message> {
    container(
        text("演示脱敏已隐藏个人内容")
            .size(t.font_sm)
            .color(t.text_muted),
    )
    .padding(18)
    .center(Length::Fill)
    .into()
}

pub fn calendar(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    if app.demo_mode {
        return hidden(t);
    }
    let l = &app.library;
    let Some((date, offset, len)) = l.calendar() else {
        return text("日期无效").into();
    };
    let first = date.with_day(1).unwrap_or(date);
    let mut days = column![
        row![
            tool(
                "‹",
                Event::Go(
                    first
                        .checked_sub_months(Months::new(1))
                        .unwrap_or(date)
                        .to_string()
                ),
                false,
                t
            ),
            container(
                text(date.format("%Y 年 %m 月").to_string())
                    .size(t.font_sm)
                    .color(t.text_primary)
            )
            .center_x(Length::Fill),
            tool(
                "›",
                Event::Go(
                    first
                        .checked_add_months(Months::new(1))
                        .unwrap_or(date)
                        .to_string()
                ),
                false,
                t
            ),
        ]
        .align_y(Alignment::Center)
    ]
    .spacing(5);
    let mut week = row![].spacing(2);
    for label in ["一", "二", "三", "四", "五", "六", "日"] {
        week = week.push(
            container(text(label).size(t.font_xs).color(t.text_muted))
                .center_x(Length::FillPortion(1)),
        );
    }
    days = days.push(week);
    for w in 0..(offset + len as usize).div_ceil(7) {
        let mut week = row![].spacing(2);
        for cell in w * 7..w * 7 + 7 {
            let day = (cell + 1).saturating_sub(offset) as u32;
            if let Some(d) = date.with_day(day) {
                let noted = l.book.notes.contains_key(&d.to_string());
                let selected = d == date && !l.shelf;
                week = week.push(
                    button(
                        container(
                            column![
                                text(day.to_string()).size(t.font_xs),
                                container(Space::new().height(2).width(8)).style(
                                    theme::container_badge(
                                        if !noted {
                                            iced::Color::TRANSPARENT
                                        } else if selected {
                                            iced::Color::WHITE
                                        } else {
                                            t.accent_primary
                                        },
                                        t.text_primary,
                                        2.
                                    )
                                )
                            ]
                            .spacing(2)
                            .align_x(Alignment::Center),
                        )
                        .center_x(Length::Fill),
                    )
                    .width(Length::FillPortion(1))
                    .padding([5, 0])
                    .style(theme::button_chip(t, selected))
                    .on_press(Event::Go(d.to_string()).into()),
                );
            } else {
                week = week.push(Space::new().width(Length::FillPortion(1)))
            }
        }
        days = days.push(week)
    }
    let mut entries = column![
        text("日历")
            .font(theme::display_cjk_font())
            .size(21)
            .color(t.text_primary),
        days,
        tool(
            format!("全部摘录    {}", l.book.clips.len()),
            Event::Shelf(true),
            l.shelf,
            t
        ),
        text(format!("已写日记    {}", l.book.notes.len()))
            .size(t.font_xs)
            .color(t.text_muted),
    ]
    .spacing(15);
    for (date, note) in l.book.notes.iter().rev().take(100) {
        entries = entries.push(
            button(
                column![
                    text(date).size(t.font_xs).color(t.text_muted),
                    text(snippet(note, 16))
                        .size(t.font_sm)
                        .color(t.text_primary)
                ]
                .spacing(4),
            )
            .width(Length::Fill)
            .padding(8)
            .style(theme::button_tool(t, false))
            .on_press(Event::Go(date.clone()).into()),
        );
    }
    container(entries).width(Length::Fill).padding(16).into()
}

fn snippet(body: &str, limit: usize) -> String {
    let mut chars = body.trim().chars();
    let mut text = chars
        .by_ref()
        .take(limit)
        .collect::<String>()
        .replace('\n', " ");
    if chars.next().is_some() {
        text.push('…')
    }
    text
}

fn excerpt<'a>(
    c: Clip,
    index: Option<usize>,
    app: &MosuApp,
    t: DesignTokens,
) -> Element<'a, Message> {
    let mut actions = row![tool("回到原文", c.open(), false, t)].spacing(5);
    if let Some(i) = index {
        actions = actions.push(tool("移除", Event::Remove(i), false, t))
    } else if !app
        .library
        .book
        .clips
        .iter()
        .any(|x| x.id == c.id && x.session == c.session && x.source == c.source)
    {
        actions = actions.push(tool("摘录", Event::Clip(c.clone()), false, t))
    } else {
        actions = actions.push(text("已摘录").size(t.font_xs).color(t.accent_primary))
    }
    let source = match c.source {
        mosu_model::SourceKind::WeChat => "微信",
        mosu_model::SourceKind::QqNt => "QQ NT",
    };
    let title = app
        .sessions
        .iter()
        .find(|s| s.id == c.session && s.source == c.source)
        .map_or("", |s| s.title.as_str());
    container(
        column![
            row![
                text(snippet(&c.who, 16))
                    .size(t.font_sm)
                    .color(t.text_primary),
                text(format!(
                    "{}   {}   {}",
                    source,
                    snippet(title, 12),
                    format_timestamp_ms(c.at)
                ))
                .size(t.font_xs)
                .color(t.text_muted),
                Space::new().width(Length::Fill),
                actions.align_y(Alignment::Center)
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(snippet(&c.body, 320))
                .size(t.font_sm)
                .color(t.text_secondary)
        ]
        .spacing(4),
    )
    .padding([10, 16])
    .width(Length::Fill)
    .style(theme::container_surface(t))
    .into()
}

pub fn diary(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    if app.demo_mode {
        return hidden(t);
    }
    let l = &app.library;
    let mut body = column![
        row![
            tool("按日回顾", Event::Go(l.date.clone()), !l.shelf, t),
            tool(
                format!("摘录  {}", l.book.clips.len()),
                Event::Shelf(true),
                l.shelf,
                t
            ),
            Space::new().width(Length::Fill),
            tool("前一天", Event::Step(-1), false, t),
            text_input("年-月-日", &l.date_input)
                .padding(7)
                .width(120)
                .size(t.font_sm)
                .style(theme::text_input_style(t))
                .on_input(|s| Event::SetDate(s).into())
                .on_submit(Event::Go(l.date_input.clone()).into()),
            tool("跳转", Event::Go(l.date_input.clone()), false, t),
            tool("后一天", Event::Step(1), false, t),
            tool(
                "今天",
                Event::Go(Local::now().date_naive().to_string()),
                false,
                t
            )
        ]
        .spacing(4)
        .align_y(Alignment::Center)
    ]
    .spacing(14);
    if let Some(err) = l.problem.as_ref().or(l.page_error.as_ref()) {
        body = body.push(text(err).size(t.font_sm).color(t.status_err))
    }
    if l.shelf {
        body = body.push(
            text_input("搜索摘录正文或发言人", &l.clip_filter)
                .on_input(|s| Event::ClipFilter(s).into())
                .padding(11)
                .size(t.font_sm)
                .style(theme::text_input_style(t)),
        );
        let needle = l.clip_filter.trim().to_lowercase();
        let mut count = 0;
        for (i, c) in l.book.clips.iter().enumerate().rev().filter(|(_, c)| {
            c.body.to_lowercase().contains(&needle) || c.who.to_lowercase().contains(&needle)
        }) {
            if count >= l.clip_limit {
                body = body.push(tool("显示更多摘录", Event::MoreClips, false, t));
                break;
            }
            body = body.push(excerpt(c.clone(), Some(i), app, t));
            count += 1;
        }
        if count == 0 {
            body = body.push(
                text(if needle.is_empty() {
                    "右键选择聊天消息，点击「摘录」即可保存在这里。"
                } else {
                    "没有匹配的摘录。"
                })
                .size(t.font_sm)
                .color(t.text_muted),
            )
        }
    } else {
        let saved = l.book.notes.contains_key(&l.date);
        let mut controls = row![
            button(text("保存日记").size(t.font_sm))
                .padding([8, 16])
                .style(theme::button_primary(t))
                .on_press(Event::Save.into()),
            tool("复制", Event::Copy, false, t),
            tool("Markdown", Event::Export, false, t),
            tool("导出 SVG 图片", Event::Poster, false, t)
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        if saved || l.dirty {
            controls = controls.push(tool(
                if l.remove_note {
                    "确认删除正文"
                } else {
                    "删除"
                },
                Event::Delete,
                false,
                t,
            ))
        }
        if !l.day.hits.is_empty() {
            controls = controls.push(Space::new().width(Length::Fill)).push(tool(
                format!("插入 {} 条原文", l.day.hits.len().min(6)),
                Event::Compose,
                false,
                t,
            ))
        }
        body = body
            .push(
                container(
                    column![
                        row![
                            text(&l.date)
                                .font(theme::display_cjk_font())
                                .size(25)
                                .color(t.text_primary),
                            text(if l.dirty {
                                "修改未保存"
                            } else if saved {
                                "已存到本机"
                            } else {
                                "新日记"
                            })
                            .size(t.font_xs)
                            .color(t.text_muted)
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                        text_editor(&l.editor)
                            .placeholder("今天有什么值得记住？")
                            .on_action(|a| Event::Change(a).into())
                            .height(176)
                            .padding(14)
                            .size(16),
                        controls.wrap()
                    ]
                    .spacing(14),
                )
                .padding(18)
                .width(Length::Fill)
                .style(theme::container_card(t)),
            )
            .push(
                row![
                    text("当天的聊天").size(t.font_md).color(t.text_primary),
                    text("最多显示 50 条文字消息")
                        .size(t.font_xs)
                        .color(t.text_muted),
                    Space::new().width(Length::Fill),
                    button(text("请管家整理当天线索").size(t.font_xs))
                        .padding([6, 10])
                        .style(theme::button_secondary(t))
                        .on_press_maybe((!l.day.hits.is_empty()).then_some(Event::AskDay.into()))
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        if l.pending.is_running() || l.day.hits.is_empty() {
            body = body.push(
                text(if l.pending.is_running() {
                    "正在读取…"
                } else {
                    "这一天暂无可显示的文字消息。"
                })
                .size(t.font_sm)
                .color(t.text_muted),
            )
        }
        for hit in &l.day.hits {
            body = body.push(excerpt(Clip::from_message(&hit.message), None, app, t))
        }
    }
    scrollable(container(body).padding([18, 22]).width(Length::Fill))
        .height(Length::Fill)
        .style(theme::scroll(t))
        .into()
}

pub fn companion(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    if app.demo_mode {
        return hidden(t);
    }
    let l = &app.library;
    let cat = iced::widget::svg(iced::widget::svg::Handle::from_memory(
        &include_bytes!("../../assets/nap.svg")[..],
    ))
    .width(92)
    .height(76);
    let mut content = column![
        container(
            row![
                cat,
                column![
                    text(if l.due() > 0 {
                        "有待办到期了"
                    } else {
                        "桌面小憩"
                    })
                    .size(22)
                    .font(theme::display_cjk_font())
                    .color(t.text_on_hero),
                    text(format!(
                        "{} 项待办  ·  {} 项到期",
                        l.book.reminders.len(),
                        l.due()
                    ))
                    .size(t.font_xs)
                    .color(t.text_on_hero_muted)
                ]
                .spacing(6)
            ]
            .spacing(12)
            .align_y(Alignment::Center)
        )
        .width(Length::Fill)
        .padding(14)
        .style(theme::container_hero(t)),
        text_input("提醒我做什么", &l.reminder)
            .on_input(|s| Event::Reminder(s).into())
            .padding(10)
            .size(t.font_sm)
            .style(theme::text_input_style(t)),
        row![
            text_input("YYYY-MM-DD HH:MM", &l.when)
                .size(t.font_sm)
                .padding(9)
                .style(theme::text_input_style(t))
                .on_input(|s| Event::When(s).into())
                .on_submit(Event::AddReminder.into()),
            button(text("添加").size(t.font_sm))
                .padding([9, 14])
                .style(theme::button_primary(t))
                .on_press(Event::AddReminder.into())
        ]
        .spacing(8),
        {
            let mut repeats = row![].spacing(6);
            use crate::state::library::Repeat;
            for value in [Repeat::Once, Repeat::Daily, Repeat::Yearly] {
                repeats = repeats.push(tool(
                    value.label(),
                    Event::SetRepeat(value),
                    value == l.repeat,
                    t,
                ));
            }
            repeats
        },
        text("本地时间 · 仅在 Mosu 运行时提示")
            .size(t.font_xs)
            .color(t.text_muted)
    ]
    .spacing(12)
    .max_width(540);
    if let Some(reason) = &l.problem {
        content = content.push(text(reason).size(t.font_sm).color(t.status_err))
    }
    for (i, item) in l.book.reminders.iter().enumerate() {
        let when = Local.timestamp_opt(item.when, 0).single().map_or_else(
            || "时间无效".to_owned(),
            |d| d.format("%Y-%m-%d  %H:%M").to_string(),
        );
        content = content.push(
            container(
                row![
                    column![
                        text(&item.title).size(t.font_sm).color(t.text_primary),
                        text(format!("{}   {}", item.repeat.label(), when))
                            .size(t.font_xs)
                            .color(if item.when <= Local::now().timestamp() {
                                t.status_warn
                            } else {
                                t.text_muted
                            })
                    ]
                    .spacing(5)
                    .width(Length::Fill),
                    {
                        let mut actions = column![tool("完成", Event::DoneReminder(i), false, t)];
                        if item.repeat != crate::state::library::Repeat::Once {
                            actions =
                                actions.push(tool("取消", Event::RemoveReminder(i), false, t));
                        }
                        actions
                    }
                ]
                .align_y(Alignment::Center),
            )
            .padding(10)
            .width(Length::Fill)
            .style(theme::container_surface(t)),
        )
    }
    scrollable(container(content).padding(14).center_x(Length::Fill))
        .height(Length::Fill)
        .style(theme::scroll(t))
        .into()
}

use crate::state::{Message, MosuApp, NavTab};
use crate::theme::ThemeMode;
use crate::theme::{self, DesignTokens};
use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Color, Element, Length};

pub(in crate::views) fn build_header(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let search: Element<'_, Message> = if app.active_tab != NavTab::Search {
        let placeholder = "切换工作区";
        button(
            row![
                theme::icon("search", t.text_muted),
                text(placeholder).size(t.font_xs).color(t.text_secondary),
                container(
                    text(if cfg!(target_os = "macos") {
                        "⌘K"
                    } else {
                        "Ctrl K"
                    })
                    .size(10.0)
                    .color(t.text_muted),
                )
                .padding([2, 6])
                .style(theme::container_badge(
                    t.bg_card_elevated,
                    t.text_muted,
                    t.radius_sm,
                )),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([6, 9])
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
    let mut bar: iced::widget::Row<'_, Message> = row![
        text(app.active_tab.label())
            .font(theme::display_cjk_font())
            .size(22.0)
            .color(t.text_primary)
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if app.archive_error.is_some() {
        bar = bar.push(text("索引不可用").size(t.font_xs).color(t.status_err));
    } else if app.using_demo_fallback {
        bar = bar.push(crate::views::components::data_origin(true, t));
    }
    if let Some(kind) = app.active_tab.window_kind() {
        bar = bar.push(
            button(text("独立窗口").size(t.font_xs))
                .style(theme::button_tool(t, false))
                .on_press(Message::OpenWindow(kind)),
        );
    }
    if !app.demo_mode && app.library.due() > 0 {
        bar = bar.push(
            button(text(format!("{} 项到期", app.library.due())).size(t.font_xs))
                .style(theme::button_primary(t))
                .on_press(Message::SelectTab(NavTab::Companion)),
        );
    }
    if app.active_tab == NavTab::Home && app.using_demo_fallback {
        bar = bar.push(
            button(text("接入我的记录").size(t.font_xs))
                .style(theme::button_tool(t, false))
                .on_press(Message::SelectTab(NavTab::DataCenter)),
        );
    }
    let bar: Element<'_, Message> = bar
        .push(Space::new().width(Length::Fill))
        .push(search)
        .push(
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
        )
        .push(
            button(
                row![
                    container(Space::new().width(6).height(6)).style(theme::container_badge(
                        if app.demo_mode {
                            Color::WHITE
                        } else {
                            t.text_muted
                        },
                        t.text_on_hero,
                        t.radius_pill,
                    )),
                    text(if app.demo_mode {
                        "脱敏开启"
                    } else {
                        "原样显示"
                    })
                    .size(t.font_xs)
                    .color(if app.demo_mode {
                        Color::WHITE
                    } else {
                        t.text_secondary
                    }),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([6, 10])
            .style(theme::button_chip(t, app.demo_mode))
            .on_press(Message::ToggleDemoMode),
        )
        .into();
    let mut header = column![
        container(bar)
            .height(51)
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .padding([8, 16]),
        container(Space::new().width(Length::Fill).height(1)).style(theme::container_sidebar(t)),
    ];
    if let Some(status) = app.status_banner.as_deref() {
        let label = if app.demo_mode {
            if status.contains("已复制") {
                "已复制脱敏内容"
            } else if status.contains("已阻止") {
                "演示脱敏已阻止外部请求或媒体播放"
            } else if status.contains("失败") {
                "操作失败，请查看当前页面"
            } else {
                "状态已更新，详情已隐藏"
            }
        } else {
            status
        };
        let color = if status.contains("失败") {
            t.status_err
        } else {
            t.accent_primary
        };
        let message = row![
            text(label).size(t.font_xs).color(color).width(Length::Fill),
            button(theme::icon("close", t.text_secondary))
                .padding(4)
                .style(theme::button_tool(t, false))
                .on_press(Message::DismissStatus),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        header = header.push(
            container(message)
                .padding([2, 16])
                .max_height(60)
                .clip(true)
                .style(theme::container_badge(
                    Color { a: 0.08, ..color },
                    color,
                    0.,
                )),
        );
    }
    header.into()
}

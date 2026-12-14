//! Root layout shell (sidebar + top bar + active view router) and the 11 native views.

pub mod agent;
pub mod analytics;
pub mod bot_channel;
pub mod browse;
pub mod data_center;
pub mod export;
pub mod home;
pub mod mcp;
pub mod moments;
pub mod search;
pub mod settings;

use iced::widget::{Column, Row, button, column, container, row, scrollable, text};
use iced::{Alignment, Color, Element, Length};

use crate::state::{Message, MosuApp, NavTab};
use crate::theme::{self, DesignTokens};

/// Renders the full desktop shell: fixed left sidebar + top status bar + active view.
#[must_use]
pub fn view(app: &MosuApp) -> Element<'_, Message> {
    let t = app.theme_mode.tokens();

    let sidebar = build_sidebar(app, t);
    let header = build_header(app, t);

    let body: Element<'_, Message> = match app.active_tab {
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
    };

    let main_area = column![
        header,
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(t.space_lg)
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    container(row![sidebar, main_area].height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::container_canvas(t))
        .into()
}

fn build_sidebar(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let brand_header = column![
        text("Mosu")
            .size(t.font_xl)
            .color(t.text_primary),
        text("纯 Rust 跨平台聊天工作台")
            .size(t.font_xs)
            .color(t.text_muted),
    ]
    .spacing(2);

    let mut nav_col = Column::new().spacing(4);
    for tab in NavTab::ALL {
        let active = app.active_tab == tab;
        let badge_bg = if active {
            t.accent_primary
        } else {
            t.bg_card_elevated
        };
        let badge_fg = if active { Color::WHITE } else { t.text_muted };

        let item_content = row![
            container(text(tab.badge()).size(t.font_xs))
                .padding([2, 6])
                .style(theme::container_badge(badge_bg, badge_fg, t.radius_sm)),
            text(tab.label()).size(t.font_sm),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center);

        let nav_btn = button(item_content)
            .width(Length::Fill)
            .padding([7, 10])
            .style(theme::button_nav(t, active))
            .on_press(Message::SelectTab(tab));

        nav_col = nav_col.push(nav_btn);
    }

    let demo_label = if app.demo_mode {
        "演示脱敏: 已开启"
    } else {
        "演示脱敏: 关闭"
    };
    let footer_controls = column![
        button(text(demo_label).size(t.font_xs))
            .width(Length::Fill)
            .padding([8, 10])
            .style(theme::button_chip(t, app.demo_mode))
            .on_press(Message::ToggleDemoMode),
        button(text(app.theme_mode.label()).size(t.font_xs))
            .width(Length::Fill)
            .padding([8, 10])
            .style(theme::button_secondary(t))
            .on_press(Message::ToggleTheme),
    ]
    .spacing(t.space_sm);

    let sidebar_inner = column![
        brand_header,
        scrollable(nav_col).height(Length::Fill),
        footer_controls,
    ]
    .spacing(t.space_lg)
    .height(Length::Fill);

    container(sidebar_inner)
        .width(Length::Fixed(210.0))
        .height(Length::Fill)
        .padding(t.space_md)
        .style(theme::container_sidebar(t))
        .into()
}

fn build_header(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let title_block = column![
        text(app.active_tab.label())
            .size(t.font_lg)
            .color(t.text_primary),
        text(
            app.status_banner
                .as_deref()
                .unwrap_or("本地只读模式 · 零 WebView 原生渲染")
        )
        .size(t.font_xs)
        .color(t.text_muted),
    ]
    .spacing(2);

    let mode_badge = if app.using_demo_fallback {
        container(text("演示样例").size(t.font_xs))
            .padding([4, 10])
            .style(theme::container_badge(
                Color { a: 0.16, ..t.status_warn },
                t.status_warn,
                t.radius_pill,
            ))
    } else {
        container(text("本地真实索引").size(t.font_xs))
            .padding([4, 10])
            .style(theme::container_badge(
                Color { a: 0.16, ..t.status_ok },
                t.status_ok,
                t.radius_pill,
            ))
    };

    let reload_btn = button(text("刷新索引").size(t.font_xs))
        .padding([6, 12])
        .style(theme::button_secondary(t))
        .on_press(Message::ReloadData);

    let right_group: Row<'_, Message> = row![mode_badge, reload_btn]
        .spacing(t.space_sm)
        .align_y(Alignment::Center);

    let bar = row![
        container(title_block).width(Length::Fill),
        right_group,
    ]
    .align_y(Alignment::Center);

    container(bar)
        .width(Length::Fill)
        .padding([12, 20])
        .style(theme::container_card(t))
        .into()
}

use crate::state::{Message, MosuApp, NavTab};
use crate::theme::{self, DesignTokens};
use iced::widget::{Column, button, column, container, scrollable, text};
use iced::{Alignment, Element, Length};

fn rail_entry<'a>(tab: NavTab, active: NavTab, t: DesignTokens) -> Element<'a, Message> {
    let is_active = tab == active;
    button(
        container(
            column![
                theme::icon(
                    tab.command_icon(),
                    if is_active {
                        t.rail_accent
                    } else {
                        t.text_on_rail_muted
                    },
                ),
                text(tab.rail_label()).size(11.0).color(if is_active {
                    t.text_on_rail
                } else {
                    t.text_on_rail_muted
                })
            ]
            .spacing(3)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill),
    )
    .width(Length::Fixed(t.rail_width - 8.0))
    .height(Length::Fixed(46.0))
    .padding(4)
    .style(theme::button_rail(t, is_active))
    .on_press(Message::SelectTab(tab))
    .into()
}

pub(in crate::views) fn build_rail(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let mut entries = Column::new().spacing(2).align_x(Alignment::Center);
    for tab in NavTab::ALL {
        entries = entries.push(rail_entry(tab, app.active_tab, t));
    }
    let logo = iced::widget::svg(iced::widget::svg::Handle::from_memory(
        &include_bytes!("../../../assets/mosu.svg")[..],
    ))
    .width(36)
    .height(36);
    let rail = container(
        column![
            container(logo).padding(iced::Padding {
                top: 14.0,
                right: 0.0,
                bottom: 10.0,
                left: 0.0
            }),
            button(theme::icon(
                "panel",
                if app.layout.context_visible() {
                    t.rail_accent
                } else {
                    t.text_on_rail_muted
                },
            ))
            .padding(8)
            .style(theme::button_rail(t, app.layout.context_visible()))
            .on_press(Message::ToggleLayoutContext),
            scrollable(entries.width(Length::Fill))
                .style(theme::scroll(t))
                .width(Length::Fill)
                .height(Length::Fill),
            container(
                column![
                    theme::icon("shield", t.text_on_rail_muted),
                    text("只读").size(10.0).color(t.text_on_rail_muted),
                ]
                .spacing(3)
                .align_x(Alignment::Center),
            )
            .padding(iced::Padding {
                top: 8.0,
                right: 0.0,
                bottom: 12.0,
                left: 0.0,
            }),
        ]
        .align_x(Alignment::Center)
        .spacing(4)
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fixed(t.rail_width))
    .height(Length::Fill)
    .style(theme::container_rail(t));
    rail.into()
}

pub(in crate::views) fn dock(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let mut bar = iced::widget::row![
        button(theme::icon("panel", t.text_on_rail_muted))
            .padding(8)
            .style(theme::button_rail(t, app.layout.context_visible()))
            .on_press(Message::ToggleLayoutContext)
    ]
    .align_y(Alignment::Center);
    for tab in NavTab::ALL {
        bar = bar
            .push(container(rail_entry(tab, app.active_tab, t)).center_x(Length::FillPortion(1)));
    }
    container(container(bar).max_width(980))
        .center_x(Length::Fill)
        .padding(5)
        .style(theme::container_rail(t))
        .into()
}

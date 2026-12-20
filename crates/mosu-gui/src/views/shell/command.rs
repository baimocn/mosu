use crate::state::{Message, MosuApp, NavTab};
use crate::theme::{self, DesignTokens};
use iced::widget::{Column, Space, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length};

pub(in crate::views) fn command_palette(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let mut options = Column::new().spacing(2);
    let filter = app.command_filter.trim().to_lowercase();
    let mut matches = 0usize;
    for tab in NavTab::ALL {
        if !tab.matches_command(&filter) {
            continue;
        }
        matches += 1;
        let detail = tab.context_hint();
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
        text_input("输入页面名称或别名，如聊天、agent", &app.command_filter)
            .id(iced::widget::Id::new("mosu-command"))
            .on_input(Message::CommandFilterChanged)
            .on_submit(Message::SelectTab(app.command_target()))
            .padding([9, 8])
            .size(t.font_md)
            .style(theme::query_input_style(t, !app.command_filter.is_empty()))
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
                Space::new().width(Length::Fill),
                text(format!("{matches} 项"))
                    .size(t.font_xs)
                    .color(t.text_muted),
            ]
            .align_y(Alignment::Center),
            crate::views::components::data_origin(app.using_demo_fallback, t),
            search_row,
            container(scrollable(options).style(theme::scroll(t)))
                .max_height(430)
                .height(Length::Fill)
                .width(Length::Fill),
            text("Enter 打开 · Esc 关闭 · Ctrl+F 全局搜索 · F5 刷新 · Ctrl+1…7 直达")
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

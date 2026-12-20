//! Small, reusable workbench presentation primitives.
use crate::state::{Message, NavTab};
use crate::theme::{self, DesignTokens};
use iced::widget::{Space, button, container, row, text};
use iced::{Alignment, Element, Length};

/// Marks fallback sample content independently of the privacy toggle.
pub(crate) fn data_origin<'a>(fallback: bool, t: DesignTokens) -> Element<'a, Message> {
    if fallback {
        container(text("演示数据").size(t.font_xs).color(t.status_warn))
            .padding([4, 8])
            .style(theme::container_badge(
                t.bg_card_elevated,
                t.status_warn,
                t.radius_sm,
            ))
            .into()
    } else {
        Space::new().width(0).height(0).into()
    }
}

/// A compact navigation action shared by the home page and context pane.
pub(crate) fn navigation_action<'a>(
    tab: NavTab,
    detail: &'a str,
    t: DesignTokens,
) -> Element<'a, Message> {
    button(
        row![
            theme::icon(tab.command_icon(), t.text_secondary),
            text(tab.label()).size(t.font_sm).color(t.text_primary),
            Space::new().width(Length::Fill),
            text(detail).size(t.font_xs).color(t.text_muted),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([9, 12])
    .style(theme::button_tool(t, false))
    .on_press(Message::SelectTab(tab))
    .into()
}

/// Fully hide private free text when its structure can reveal credentials or metadata.
pub(super) fn sensitive_text(raw: &str, redacted: bool) -> String {
    if redacted && !raw.is_empty() {
        "[演示脱敏已隐藏]".to_string()
    } else {
        raw.to_string()
    }
}

/// Keep secrets out of interactive widgets while screen sharing.
pub(super) fn credential_input<'a>(
    placeholder: &'static str,
    value: &'a str,
    redacted: bool,
    changed: fn(String) -> Message,
    t: DesignTokens,
) -> Element<'a, Message> {
    if redacted {
        let label = if value.is_empty() {
            String::new()
        } else {
            "[已设置]".to_owned()
        };
        return super::readonly_sensitive_input(label, placeholder, t);
    }
    iced::widget::text_input(placeholder, value)
        .secure(true)
        .on_input(changed)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t))
        .into()
}

//! Temporary bridge for the desktop's remaining Iced 0.13 call sites.
//!
//! Only the app's existing daemon builder and focus names are adapted. All widget
//! rendering, input methods, tasks, and runtime behavior remain upstream Iced.
pub use iced::*;

pub mod widget {
    pub use iced::widget::Space as NativeSpace;
    pub use iced::widget::*;
    pub use legacy_space as Space;

    /// Factories returning a native Iced space, without a custom widget.
    pub mod legacy_space {
        use iced::{Length, widget};

        pub fn new(width: impl Into<Length>, height: impl Into<Length>) -> widget::Space {
            widget::Space::new().width(width).height(height)
        }

        pub fn with_width(width: impl Into<Length>) -> widget::Space {
            widget::Space::new().width(width)
        }

        pub fn with_height(height: impl Into<Length>) -> widget::Space {
            widget::Space::new().height(height)
        }
    }

    /// Iced 0.13 accepted the checkbox label as its first argument.
    pub fn checkbox<'a, Message, Theme, Renderer>(
        label: &'a str,
        checked: bool,
    ) -> iced::widget::Checkbox<'a, Message, Theme, Renderer>
    where
        Theme: iced::widget::checkbox::Catalog + 'a,
        Renderer: iced::advanced::text::Renderer,
    {
        let checkbox = iced::widget::checkbox(checked);
        if label.is_empty() {
            checkbox
        } else {
            checkbox.label(label)
        }
    }

    pub mod text_input {
        pub use iced::widget::text_input::*;
        pub use iced::widget::{Id, operation::focus};
    }
}

type View<S, M> = for<'a> fn(&'a S, window::Id) -> Element<'a, M>;

/// Configuration for the desktop daemon using default Iced theme and renderer.
pub struct DesktopDaemon<S, M> {
    title: fn(&S, window::Id) -> String,
    update: fn(&mut S, M) -> Task<M>,
    view: View<S, M>,
    theme: Option<fn(&S, window::Id) -> Theme>,
    subscription: Option<fn(&S) -> Subscription<M>>,
    default_font: Font,
    fonts: Vec<Vec<u8>>,
}

/// Records the existing entry point's callbacks; Iced needs boot at construction
/// time, so the upstream daemon is created when `run_with` receives it.
pub fn daemon<S, M>(
    title: fn(&S, window::Id) -> String,
    update: fn(&mut S, M) -> Task<M>,
    view: View<S, M>,
) -> DesktopDaemon<S, M> {
    DesktopDaemon {
        title,
        update,
        view,
        theme: None,
        subscription: None,
        default_font: Font::DEFAULT,
        fonts: Vec::new(),
    }
}

impl<S: 'static, M: Send + 'static> DesktopDaemon<S, M> {
    pub fn theme(mut self, theme: fn(&S, window::Id) -> Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn subscription(mut self, subscription: fn(&S) -> Subscription<M>) -> Self {
        self.subscription = Some(subscription);
        self
    }

    pub fn default_font(mut self, font: Font) -> Self {
        self.default_font = font;
        self
    }

    pub fn font(mut self, bytes: Vec<u8>) -> Self {
        self.fonts.push(bytes);
        self
    }

    pub fn run_with(self, boot: fn() -> (S, Task<M>)) -> Result {
        let theme = self.theme;
        let subscription = self.subscription.unwrap_or(|_| Subscription::none());
        let mut app = iced::daemon(boot, self.update, self.view)
            .title(self.title)
            .theme(move |state: &S, id| theme.map(|select| select(state, id)))
            .subscription(subscription)
            .default_font(self.default_font);

        for font in self.fonts {
            app = app.font(font);
        }
        app.run()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_builder_preserves_configuration_without_booting() {
        fn view(_: &(), _: window::Id) -> Element<'_, ()> {
            widget::text("fixture").into()
        }
        let daemon = daemon(|_, _| "fixture".to_owned(), |_, ()| Task::none(), view)
            .theme(|_, _| Theme::Dark)
            .subscription(|_| Subscription::none())
            .default_font(Font::MONOSPACE)
            .font(vec![1, 2, 3]);
        assert_eq!(daemon.default_font, Font::MONOSPACE);
        assert_eq!(daemon.fonts, [vec![1, 2, 3]]);
        assert!(daemon.theme.is_some());
        assert!(daemon.subscription.is_some());
    }
}

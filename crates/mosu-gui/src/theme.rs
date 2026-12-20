//! Independent visual design token layer for `mosu-gui`.
//!
//! All colors, typography scales, radii, spacing, and widget style builders live
//! here so visual polish can evolve independently of application business logic.

use iced::widget::{button, container, text_input};
use iced::{Background, Border, Color, Font, Length, Shadow, Theme, Vector};

/// Supported UI theme modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
}

impl ThemeMode {
    /// Toggles between [`Self::Light`] and [`Self::Dark`].
    pub fn toggle(&mut self) {
        *self = match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        };
    }

    /// Human-readable label for UI display.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "浅色模式",
            Self::Dark => "深色模式",
        }
    }

    /// Returns the matching [`DesignTokens`] palette.
    #[must_use]
    pub fn tokens(self) -> DesignTokens {
        match self {
            Self::Light => DesignTokens::light(),
            Self::Dark => DesignTokens::dark(),
        }
    }

    /// Converts this mode into an Iced [`Theme`] aligned with our tokens.
    #[must_use]
    pub fn to_iced_theme(self) -> Theme {
        let t = self.tokens();
        Theme::custom(
            format!("Mosu-{}", self.label()),
            iced::theme::Palette {
                background: t.bg_canvas,
                text: t.text_primary,
                primary: t.accent_primary,
                success: t.status_ok,
                danger: t.status_err,
                warning: t.status_warn,
            },
        )
    }
}

/// Complete design token specification for `mosu-gui`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesignTokens {
    pub mode: ThemeMode,

    // Surfaces
    pub bg_canvas: Color,
    pub bg_sidebar: Color,
    pub bg_rail: Color,
    pub rail_hover: Color,
    pub rail_selected: Color,
    pub text_on_rail: Color,
    pub text_on_rail_muted: Color,
    pub rail_accent: Color,
    pub bg_hero: Color,
    pub text_on_hero: Color,
    pub text_on_hero_muted: Color,
    pub hero_line: Color,
    pub bg_card: Color,
    pub bg_card_elevated: Color,
    pub bg_input: Color,
    pub surface_hover: Color,
    pub surface_selected: Color,

    // Brand & Accent
    pub brand_wechat: Color,
    pub brand_qq: Color,
    pub accent_primary: Color,
    pub accent_action: Color,

    // Text hierarchy
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,

    // Chat bubbles
    pub bubble_self_bg: Color,
    pub bubble_self_text: Color,
    pub bubble_other_bg: Color,
    pub bubble_other_text: Color,

    // Borders & dividers
    pub divider: Color,

    // Status indicators
    pub status_ok: Color,
    pub status_warn: Color,
    pub status_err: Color,

    // Multi-agent branch tree 8-color swimlane palette (mirrors mosu_agent::LANE_COLORS)
    pub lane_palette: [Color; 8],

    // Radii
    pub radius_sm: f32,
    pub radius_md: f32,
    pub radius_lg: f32,
    pub radius_pill: f32,

    /// Width of the primary navigation rail.
    pub rail_width: f32,

    // Spacing
    pub space_xs: f32,
    pub space_sm: f32,
    pub space_md: f32,
    pub space_lg: f32,
    pub space_xl: f32,

    // Typography sizes
    pub font_xs: f32,
    pub font_sm: f32,
    pub font_md: f32,
    pub font_lg: f32,
    pub font_xl: f32,
    pub font_kpi: f32,
}

impl DesignTokens {
    /// Light theme design tokens.
    #[must_use]
    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            bg_canvas: hex_color("#F3F6F2"),
            bg_sidebar: hex_color("#EBF0EB"),
            bg_rail: hex_color("#102B22"),
            rail_hover: hex_color("#1B3D31"),
            rail_selected: hex_color("#22493B"),
            text_on_rail: hex_color("#F1F5EC"),
            text_on_rail_muted: hex_color("#9CB7AA"),
            rail_accent: hex_color("#70DBAE"),
            bg_hero: hex_color("#173C2F"),
            text_on_hero: hex_color("#F7F3E8"),
            text_on_hero_muted: hex_color("#B9D0C3"),
            hero_line: hex_color("#2F5A4B"),
            bg_card: hex_color("#FFFFFF"),
            bg_card_elevated: hex_color("#EFF3EF"),
            bg_input: hex_color("#FCFDFB"),
            surface_hover: hex_color("#E8EFEA"),
            surface_selected: hex_color("#DCEEE3"),

            brand_wechat: hex_color("#087A50"),
            brand_qq: hex_color("#0B6E99"),
            accent_primary: hex_color("#087A50"),
            accent_action: hex_color("#087A50"),

            text_primary: hex_color("#14231D"),
            text_secondary: hex_color("#465D52"),
            text_muted: hex_color("#61756A"),

            bubble_self_bg: hex_color("#D8F2E1"),
            bubble_self_text: hex_color("#123C24"),
            bubble_other_bg: hex_color("#FFFFFF"),
            bubble_other_text: hex_color("#1F2937"),

            divider: hex_color("#D8E1DB"),

            status_ok: hex_color("#087A50"),
            status_warn: hex_color("#9A5809"),
            status_err: hex_color("#B63747"),

            lane_palette: default_lane_palette(),

            radius_sm: 8.0,
            radius_md: 10.0,
            radius_lg: 14.0,
            radius_pill: 999.0,

            rail_width: 64.0,

            space_xs: 4.0,
            space_sm: 8.0,
            space_md: 16.0,
            space_lg: 20.0,
            space_xl: 24.0,

            font_xs: 12.0,
            font_sm: 14.0,
            font_md: 16.0,
            font_lg: 21.0,
            font_xl: 28.0,
            font_kpi: 34.0,
        }
    }

    /// Dark theme design tokens.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            bg_canvas: hex_color("#0E1512"),
            bg_sidebar: hex_color("#131D18"),
            bg_rail: hex_color("#09100D"),
            rail_hover: hex_color("#12231C"),
            rail_selected: hex_color("#193329"),
            text_on_rail: hex_color("#ECF5EF"),
            text_on_rail_muted: hex_color("#8EAA9B"),
            rail_accent: hex_color("#62D4A1"),
            bg_hero: hex_color("#163D2E"),
            text_on_hero: hex_color("#F5F1E6"),
            text_on_hero_muted: hex_color("#AEC7BA"),
            hero_line: hex_color("#2D5C4B"),
            bg_card: hex_color("#17231D"),
            bg_card_elevated: hex_color("#202F27"),
            bg_input: hex_color("#1B2922"),
            surface_hover: hex_color("#22362D"),
            surface_selected: hex_color("#173D2D"),

            brand_wechat: hex_color("#57D3A0"),
            brand_qq: hex_color("#55B8DF"),
            accent_primary: hex_color("#62D4A1"),
            accent_action: hex_color("#0C7B57"),

            text_primary: hex_color("#EAF3ED"),
            text_secondary: hex_color("#B9CFC2"),
            text_muted: hex_color("#92AA9D"),

            bubble_self_bg: hex_color("#1B6E43"),
            bubble_self_text: hex_color("#F0FDF4"),
            bubble_other_bg: hex_color("#262E3D"),
            bubble_other_text: hex_color("#F1F5F9"),

            divider: hex_color("#304037"),

            status_ok: hex_color("#60D6A6"),
            status_warn: hex_color("#F0BC71"),
            status_err: hex_color("#FF9AA7"),

            lane_palette: default_lane_palette(),

            radius_sm: 8.0,
            radius_md: 10.0,
            radius_lg: 14.0,
            radius_pill: 999.0,

            rail_width: 64.0,

            space_xs: 4.0,
            space_sm: 8.0,
            space_md: 16.0,
            space_lg: 20.0,
            space_xl: 24.0,

            font_xs: 12.0,
            font_sm: 14.0,
            font_md: 16.0,
            font_lg: 21.0,
            font_xl: 28.0,
            font_kpi: 34.0,
        }
    }

    /// Returns the swimlane color for a given lane index (wrapping modulo 8).
    #[must_use]
    pub fn lane_color(&self, lane: usize) -> Color {
        self.lane_palette[lane % self.lane_palette.len()]
    }
}

/// Fixed 8-color swimlane palette aligned with [`mosu_agent::LANE_COLORS`].
#[must_use]
pub fn default_lane_palette() -> [Color; 8] {
    [
        hex_color("#3b82f6"),
        hex_color("#a855f7"),
        hex_color("#06b6d4"),
        hex_color("#f59e0b"),
        hex_color("#ec4899"),
        hex_color("#10b981"),
        hex_color("#8b5cf6"),
        hex_color("#ef4444"),
    ]
}

/// Parses a `#RRGGBB` hex color string into an Iced [`Color`].
/// Falls back to neutral gray on malformed inputs.
#[must_use]
pub fn hex_color(hex: &str) -> Color {
    let trimmed = hex.trim().trim_start_matches('#');
    if trimmed.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&trimmed[0..2], 16),
            u8::from_str_radix(&trimmed[2..4], 16),
            u8::from_str_radix(&trimmed[4..6], 16),
        )
    {
        return Color::from_rgb8(r, g, b);
    }
    Color::from_rgb8(128, 128, 128)
}

/// Cross-platform CJK default font family aligned with OS system fonts:
/// - Linux: `Noto Sans CJK SC`
/// - Windows: `Microsoft YaHei`
/// - macOS: `PingFang SC`
#[must_use]
pub const fn default_cjk_font() -> Font {
    #[cfg(target_os = "windows")]
    const FAMILY: &str = "Microsoft YaHei";
    #[cfg(target_os = "macos")]
    const FAMILY: &str = "PingFang SC";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    const FAMILY: &str = "Noto Sans CJK SC";

    Font::with_name(FAMILY)
}

/// Display companion used only for page titles, large figures and editorial
/// moments. Keeping it out of dense body copy gives Mosu an archival,
/// almanac-like voice without sacrificing scanability.
#[must_use]
pub const fn display_cjk_font() -> Font {
    #[cfg(target_os = "windows")]
    const FAMILY: &str = "SimSun";
    #[cfg(target_os = "macos")]
    const FAMILY: &str = "Songti SC";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    const FAMILY: &str = "Noto Serif CJK SC";

    Font::with_name(FAMILY)
}

/// Monospace companion reserved for code, SQL and protocol payloads.
#[must_use]
pub const fn mono_font() -> Font {
    #[cfg(target_os = "windows")]
    const FAMILY: &str = "Consolas";
    #[cfg(target_os = "macos")]
    const FAMILY: &str = "Menlo";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    const FAMILY: &str = "DejaVu Sans Mono";

    Font::with_name(FAMILY)
}

/// Loads available OS CJK font files (sans regular/bold + display serif) into
/// memory so Iced's `cosmic-text` backend renders Chinese glyphs reliably.
#[must_use]
pub fn load_system_cjk_font_bytes() -> Vec<Vec<u8>> {
    #[cfg(target_os = "windows")]
    let candidates: &[&str] = &[
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyhbd.ttc",
        r"C:\Windows\Fonts\simsun.ttc",
    ];
    #[cfg(target_os = "macos")]
    let candidates: &[&str] = &[
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/Supplemental/Songti.ttc",
    ];
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let candidates: &[&str] = &[
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/noto-cjk/NotoSerifCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc",
        "/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc",
    ];

    let mut loaded = Vec::new();
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            loaded.push(bytes);
            if loaded.len() >= 3 {
                break;
            }
        }
    }
    loaded
}

// ============================================================================
// Unified Container Style Builders
// ============================================================================

/// Root canvas container style.
pub fn container_canvas(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_canvas)),
        text_color: Some(t.text_primary),
        ..container::Style::default()
    }
}

/// Left navigation sidebar container style.
pub fn container_sidebar(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_sidebar)),
        text_color: Some(t.text_primary),
        border: Border {
            color: t.divider,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

/// Deep pine navigation rail that frames the paper-like work surface.
pub fn container_rail(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_rail)),
        text_color: Some(t.text_on_rail),
        border: Border {
            color: Color {
                a: 0.55,
                ..t.hero_line
            },
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

/// The single dark editorial surface used for the Overview cover.
pub fn container_hero(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_hero)),
        text_color: Some(t.text_on_hero),
        border: Border {
            color: Color {
                a: 0.82,
                ..t.hero_line
            },
            width: 1.0,
            radius: t.radius_lg.into(),
        },
        shadow: Shadow::default(),
        ..Default::default()
    }
}

/// Standard card surface container style.
pub fn container_card(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_card)),
        text_color: Some(t.text_primary),
        border: Border {
            color: Color {
                a: 0.88,
                ..t.divider
            },
            width: 1.0,
            radius: t.radius_lg.into(),
        },
        shadow: Shadow::default(),
        ..Default::default()
    }
}

/// Elevated / inset sub-card container style.
pub fn container_elevated(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_card_elevated)),
        text_color: Some(t.text_primary),
        border: Border {
            color: Color {
                a: 0.68,
                ..t.divider
            },
            width: 1.0,
            radius: t.radius_sm.into(),
        },
        ..container::Style::default()
    }
}

/// Chat bubble style for messages sent by self.
pub fn container_bubble_self(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bubble_self_bg)),
        text_color: Some(t.bubble_self_text),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: t.radius_md.into(),
        },
        ..container::Style::default()
    }
}

/// Chat bubble style for messages sent by others.
pub fn container_bubble_other(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bubble_other_bg)),
        text_color: Some(t.bubble_other_text),
        border: Border {
            color: t.divider,
            width: 1.0,
            radius: t.radius_md.into(),
        },
        ..container::Style::default()
    }
}

/// Quoted-message card style used inside chat bubbles.
pub fn container_quote(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(Color {
            a: 0.55,
            ..t.bg_card_elevated
        })),
        text_color: Some(t.text_secondary),
        border: Border {
            color: t.divider,
            width: 1.0,
            radius: t.radius_sm.into(),
        },
        ..container::Style::default()
    }
}

/// Read-only input-shaped surface used when demo redaction must not be fed
/// back into editable state.
pub fn container_input(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_input)),
        text_color: Some(t.text_secondary),
        border: Border {
            color: t.divider,
            width: 1.0,
            radius: t.radius_sm.into(),
        },
        ..container::Style::default()
    }
}

/// Pill badge container style with explicit accent color.
pub fn container_badge(bg: Color, text: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(text),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: radius.into(),
        },
        ..container::Style::default()
    }
}

/// Accessible source marker: a tinted neutral surface with the source colour
/// carried by text and a quiet hairline. Works in both themes without white
/// text on bright brand colours.
pub fn source_badge(t: DesignTokens, source: Color) -> impl Fn(&Theme) -> container::Style {
    let bg = Color {
        a: if t.mode == ThemeMode::Light {
            0.12
        } else {
            0.18
        },
        ..source
    };
    container_badge(bg, source, t.radius_sm)
}

// ============================================================================
// Unified Button & Input Style Builders
// ============================================================================

/// Sidebar navigation item button style.
pub fn button_nav(
    t: DesignTokens,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let base_bg = if active {
            t.surface_selected
        } else {
            Color::TRANSPARENT
        };
        let bg = match status {
            button::Status::Hovered if !active => t.surface_hover,
            button::Status::Pressed => t.surface_selected,
            _ => base_bg,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                t.accent_primary
            } else {
                t.text_secondary
            },
            border: Border {
                color: if active {
                    Color {
                        a: 0.35,
                        ..t.accent_primary
                    }
                } else {
                    Color::TRANSPARENT
                },
                width: if active { 1.0 } else { 0.0 },
                radius: t.radius_sm.into(),
            },
            shadow: Shadow::default(),
            ..Default::default()
        }
    }
}

/// Navigation-rail entry with a quiet selected plate and readable text on the
/// dark pine ground.
pub fn button_rail(
    t: DesignTokens,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            t.rail_selected
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            t.rail_hover
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                t.text_on_rail
            } else {
                t.text_on_rail_muted
            },
            border: Border {
                radius: t.radius_md.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            ..Default::default()
        }
    }
}

/// Primary call-to-action button style.
pub fn button_primary(t: DesignTokens) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let mut bg = t.accent_action;
        match status {
            button::Status::Hovered => bg = shade(bg, 0.86),
            button::Status::Pressed => bg = shade(bg, 0.72),
            button::Status::Disabled => bg = t.divider,
            button::Status::Active => {}
        }
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if status == button::Status::Disabled {
                t.text_muted
            } else {
                Color::WHITE
            },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: t.radius_sm.into(),
            },
            shadow: Shadow::default(),
            ..Default::default()
        }
    }
}

/// Secondary / neutral button style.
pub fn button_secondary(t: DesignTokens) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Hovered => t.bg_sidebar,
            button::Status::Pressed => t.divider,
            _ => t.bg_card_elevated,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if status == button::Status::Disabled {
                t.text_muted
            } else {
                t.text_primary
            },
            border: Border {
                color: t.divider,
                width: 1.0,
                radius: t.radius_sm.into(),
            },
            shadow: Shadow::default(),
            ..Default::default()
        }
    }
}

/// Filter chip toggle button style.
pub fn button_chip(
    t: DesignTokens,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            t.accent_action
        } else if matches!(status, button::Status::Hovered) {
            t.surface_hover
        } else {
            t.bg_card_elevated
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                Color::WHITE
            } else {
                t.text_secondary
            },
            border: Border {
                color: if active { t.accent_action } else { t.divider },
                width: 1.0,
                radius: t.radius_pill.into(),
            },
            shadow: Shadow::default(),
            ..Default::default()
        }
    }
}

fn shade(color: Color, factor: f32) -> Color {
    Color {
        r: (color.r * factor).clamp(0.0, 1.0),
        g: (color.g * factor).clamp(0.0, 1.0),
        b: (color.b * factor).clamp(0.0, 1.0),
        a: color.a,
    }
}

/// Unified text input style.
pub fn text_input_style(
    t: DesignTokens,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let border_color = match status {
            text_input::Status::Focused { .. } => t.accent_primary,
            text_input::Status::Hovered => t.text_muted,
            _ => t.divider,
        };
        text_input::Style {
            background: Background::Color(t.bg_input),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: t.radius_sm.into(),
            },
            icon: t.text_muted,
            placeholder: t.text_muted,
            value: t.text_primary,
            selection: Color {
                a: 0.28,
                ..t.accent_primary
            },
        }
    }
}

/// Highlight active filters. Redrawing the whole field when it changes from
/// empty to filled also clears long CJK placeholders on software renderers.
pub fn query_input_style(
    t: DesignTokens,
    has_query: bool,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    let standard = text_input_style(t);
    move |theme, status| {
        let mut style = standard(theme, status);
        if has_query {
            style.background = Background::Color(t.bg_card_elevated);
        }
        style
    }
}

// Lucide icons (ISC, see assets/lucide/LICENSE). Colour is applied as a mask
// because the checked-in SVGs use the standard `currentColor` stroke.
pub fn icon(name: &str, color: Color) -> iced::widget::Svg<'static> {
    let data: &'static [u8] = match name {
        "home" => include_bytes!("../assets/lucide/icons/home.svg"),
        "chat" => include_bytes!("../assets/lucide/icons/chat.svg"),
        "moments" => include_bytes!("../assets/lucide/icons/moments.svg"),
        "analytics" => include_bytes!("../assets/lucide/icons/analytics.svg"),
        "agent" | "spark" => include_bytes!("../assets/lucide/icons/spark.svg"),
        "database" => include_bytes!("../assets/lucide/icons/database.svg"),
        "settings" => include_bytes!("../assets/lucide/icons/settings.svg"),
        "search" => include_bytes!("../assets/lucide/icons/search.svg"),
        "calendar" => include_bytes!("../assets/lucide/icons/calendar.svg"),
        "more" => include_bytes!("../assets/lucide/icons/more.svg"),
        "attach" => include_bytes!("../assets/lucide/icons/attach.svg"),
        "panel" => include_bytes!("../assets/lucide/icons/panel.svg"),
        "copy" => include_bytes!("../assets/lucide/icons/copy.svg"),
        "image" => include_bytes!("../assets/lucide/icons/image.svg"),
        "moon" => include_bytes!("../assets/lucide/icons/moon.svg"),
        "sun" => include_bytes!("../assets/lucide/icons/sun.svg"),
        "close" => include_bytes!("../assets/lucide/icons/close.svg"),
        "folder" => include_bytes!("../assets/lucide/icons/folder.svg"),
        "send" => include_bytes!("../assets/lucide/icons/send.svg"),
        "run" => include_bytes!("../assets/lucide/icons/run.svg"),
        "clock" => include_bytes!("../assets/lucide/icons/clock.svg"),
        "command" => include_bytes!("../assets/lucide/icons/command.svg"),
        "back" => include_bytes!("../assets/lucide/icons/back.svg"),
        "link" => include_bytes!("../assets/lucide/icons/link.svg"),
        "stop" => include_bytes!("../assets/lucide/icons/stop.svg"),
        "check" => include_bytes!("../assets/lucide/icons/check.svg"),
        "trash" => include_bytes!("../assets/lucide/icons/trash.svg"),
        "refresh" => include_bytes!("../assets/lucide/icons/refresh.svg"),
        "plus" => include_bytes!("../assets/lucide/icons/plus.svg"),
        "filter" => include_bytes!("../assets/lucide/icons/filter.svg"),
        _ => include_bytes!("../assets/lucide/icons/shield.svg"),
    };
    iced::widget::svg(iced::widget::svg::Handle::from_memory(data))
        .style(move |_, _| iced::widget::svg::Style { color: Some(color) })
        .width(Length::Fixed(18.0))
        .height(Length::Fixed(18.0))
}

pub fn container_surface(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_card)),
        text_color: Some(t.text_primary),
        ..container::Style::default()
    }
}

pub fn container_overlay(t: DesignTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_card)),
        text_color: Some(t.text_primary),
        border: Border {
            color: t.divider,
            width: 1.0,
            radius: t.radius_lg.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(
                0.0,
                0.05,
                0.025,
                if t.mode == ThemeMode::Light {
                    0.12
                } else {
                    0.38
                },
            ),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 24.0,
        },
        ..container::Style::default()
    }
}

pub fn container_pill(t: DesignTokens, active: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if active {
            Color {
                a: 0.12,
                ..t.accent_primary
            }
        } else {
            t.bg_card_elevated
        })),
        text_color: Some(if active {
            t.accent_primary
        } else {
            t.text_secondary
        }),
        border: Border {
            radius: t.radius_pill.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// Square, low-emphasis chrome button; semantic controls use the same radius
/// and height rather than treating every action as a large card button.
pub fn button_tool(
    t: DesignTokens,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let background = if active {
            t.surface_selected
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            t.surface_hover
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: if active {
                t.accent_primary
            } else {
                t.text_secondary
            },
            border: Border {
                radius: t.radius_sm.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            ..Default::default()
        }
    }
}

/// Reusable vertical scroll area with a quiet gutter on macOS, Windows and X11.
pub fn scroll(
    t: DesignTokens,
) -> impl Fn(&Theme, iced::widget::scrollable::Status) -> iced::widget::scrollable::Style {
    let rail = iced::widget::scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: iced::widget::scrollable::Scroller {
            background: Background::Color(Color {
                a: 0.42,
                ..t.text_muted
            }),
            border: Border {
                radius: 2.0.into(),
                ..Border::default()
            },
        },
    };
    move |theme, status| iced::widget::scrollable::Style {
        gap: None,
        container: container::Style::default(),
        vertical_rail: iced::widget::scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: iced::widget::scrollable::Scroller {
                background: Background::Color(Color {
                    a: 0.42,
                    ..t.text_muted
                }),
                border: Border {
                    radius: 2.0.into(),
                    ..Border::default()
                },
            },
        },
        horizontal_rail: rail,
        ..iced::widget::scrollable::default(theme, status)
    }
}

pub fn pane(t: DesignTokens) -> impl Fn(&Theme) -> iced::widget::pane_grid::Style {
    move |_| iced::widget::pane_grid::Style {
        hovered_region: iced::widget::pane_grid::Highlight {
            background: Background::Color(Color::TRANSPARENT),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 0.0.into(),
            },
        },
        picked_split: iced::widget::pane_grid::Line {
            color: t.accent_primary,
            width: 2.0,
        },
        hovered_split: iced::widget::pane_grid::Line {
            color: t.accent_primary,
            width: 2.0,
        },
    }
}

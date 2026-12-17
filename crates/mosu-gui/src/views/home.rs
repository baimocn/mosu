//! Home overview view: dual-source (WeChat + QQ NT) status cards,
//! unified KPI metrics, quick navigation cards, and demo mode toggle.

use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Color, Element, Length};

use crate::demo;
use crate::state::{Message, MosuApp, NavTab};
use crate::theme::{self, DesignTokens};

/// Renders the Home dashboard view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let wc_card = source_status_card(
        "微信 WeChat",
        t.brand_wechat,
        app.overview.by_source.wechat,
        &demo::mask_path(&app.wechat_data_path, app.demo_mode),
        t,
    );
    let qq_card = source_status_card(
        "QQ NT",
        t.brand_qq,
        app.overview.by_source.qqnt,
        &demo::mask_path(&app.qqnt_data_path, app.demo_mode),
        t,
    );

    let source_row = row![wc_card, qq_card].spacing(t.space_md);

    let kpi_primary = row![
        kpi_card(
            "总消息数",
            app.overview.total_messages.to_string(),
            t.accent_primary,
            t
        ),
        kpi_card(
            "本人发出",
            app.overview.my_messages.to_string(),
            t.brand_wechat,
            t
        ),
    ]
    .spacing(t.space_md);
    let kpi_secondary = row![
        kpi_card(
            "会话总数",
            app.overview.total_sessions.to_string(),
            t.brand_qq,
            t
        ),
        kpi_card(
            "联系人",
            app.overview.total_contacts.to_string(),
            t.status_warn,
            t
        ),
    ]
    .spacing(t.space_md);

    let quick_actions = container(
        column![
            text("快速入口").size(t.font_md).color(t.text_primary),
            row![
                quick_entry_btn(
                    "浏览双源聊天",
                    "按微信 / QQ NT 筛选会话与气泡流",
                    NavTab::Browse,
                    t
                ),
                quick_entry_btn(
                    "FTS5 全文检索",
                    "跨平台毫秒级中文子串与精确计数",
                    NavTab::Search,
                    t
                ),
            ]
            .spacing(t.space_md),
            row![
                quick_entry_btn(
                    "离线数据分析",
                    "24h 活跃度 / 情感分布 / 四格式导出",
                    NavTab::Analytics,
                    t
                ),
                quick_entry_btn(
                    "IM 管家 Agent",
                    "只读 SQL 沙箱 / 多代理分支树 / 审计",
                    NavTab::Agent,
                    t
                ),
            ]
            .spacing(t.space_md),
            row![
                quick_entry_btn(
                    "数字分身与通道",
                    "AI 腔硬校验 / iLink 心跳 / Dispatch",
                    NavTab::BotChannel,
                    t
                ),
                quick_entry_btn(
                    "模型与系统设置",
                    "9 大家族目录 / 双模型交叉核验",
                    NavTab::Settings,
                    t
                ),
            ]
            .spacing(t.space_md),
        ]
        .spacing(t.space_md),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let demo_banner = container(
        row![
            column![
                text("隐私与演示模式 (MOSU_DEMO)")
                    .size(t.font_md)
                    .color(t.text_primary),
                text(format!(
                    "当前索引路径: {}",
                    demo::mask_path(&app.db_path.display().to_string(), app.demo_mode)
                ))
                .size(t.font_xs)
                .color(t.text_muted),
            ]
            .spacing(4)
            .width(Length::Fill),
            button(
                text(if app.demo_mode {
                    "关闭演示脱敏"
                } else {
                    "一键开启演示脱敏"
                })
                .size(t.font_sm)
            )
            .padding([8, 16])
            .style(theme::button_chip(t, app.demo_mode))
            .on_press(Message::ToggleDemoMode),
        ]
        .align_y(Alignment::Center)
        .spacing(t.space_md),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let content = column![
        column![
            text("归档概览").size(t.font_xl).color(t.text_primary),
            text("本地消息、会话与来源")
                .size(t.font_sm)
                .color(t.text_muted),
        ]
        .spacing(t.space_xs),
        column![kpi_primary, kpi_secondary].spacing(t.space_sm),
        source_row,
        quick_actions,
        demo_banner,
    ]
    .spacing(t.space_lg)
    .width(Length::Fill);

    scrollable(content).height(Length::Fill).into()
}

fn source_status_card<'a>(
    name: &'a str,
    accent: Color,
    msg_count: u64,
    path_display: &str,
    t: DesignTokens,
) -> Element<'a, Message> {
    let status_text = if msg_count > 0 {
        "已索引 · 只读"
    } else {
        "未检测到数据"
    };
    let status_color = if msg_count > 0 {
        t.status_ok
    } else {
        t.status_warn
    };

    container(
        column![
            row![
                text(name).size(t.font_lg).color(accent),
                container(text(status_text).size(t.font_xs))
                    .padding([3, 8])
                    .style(theme::container_badge(
                        Color {
                            a: 0.16,
                            ..status_color
                        },
                        status_color,
                        t.radius_pill,
                    )),
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
            text(format!("{msg_count} 条消息"))
                .size(t.font_kpi)
                .color(t.text_primary),
            text(format!("只读目录: {path_display}"))
                .size(t.font_xs)
                .color(t.text_muted),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t))
    .into()
}

fn kpi_card<'a>(
    label: &'a str,
    value: String,
    accent: Color,
    t: DesignTokens,
) -> Element<'a, Message> {
    container(
        column![
            text(label).size(t.font_xs).color(t.text_muted),
            text(value).size(t.font_kpi).color(accent),
        ]
        .spacing(4),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t))
    .into()
}

fn quick_entry_btn<'a>(
    title: &'a str,
    subtitle: &'a str,
    tab: NavTab,
    t: DesignTokens,
) -> Element<'a, Message> {
    button(
        column![
            text(title).size(t.font_sm).color(t.text_primary),
            text(subtitle).size(t.font_xs).color(t.text_muted),
        ]
        .spacing(4),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::button_secondary(t))
    .on_press(Message::SelectTab(tab))
    .into()
}

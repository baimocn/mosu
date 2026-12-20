//! MCP Integration & Channel Diagnostics view (`NavTab::Mcp`):
//! - Standard `mosu-cli mcp` JSON snippet for Claude Desktop / Cursor / Antigravity
//! - Lists all 8 read-only MCP tools (including `execute_readonly_sql`)
//! - Displays WeChat iLink heartbeat & Dispatch (`127.0.0.1`) diagnostics

use iced::widget::{Column, button, column, container, row, scrollable, text};
use iced::{Alignment, Color, Element, Length};

use crate::demo;
use crate::state::{Message, MosuApp};
use crate::theme::{self, DesignTokens};

const MCP_TOOLS: [(&str, &str); 8] = [
    ("describe_schema", "查看统一 SQLite 索引表结构与字段说明"),
    ("execute_readonly_sql", "在只读 SQL 沙箱中执行查询"),
    (
        "search_messages",
        "跨平台 FTS5 三元组全文检索（支持来源与时间过滤）",
    ),
    ("list_sessions", "列出会话列表、消息数与最近活跃时间"),
    ("chat_stats", "统计全库与各平台消息分布、会话概览"),
    ("user_profile", "生成个人聊天作息、活跃时段与风格画像"),
    ("contact_profile", "查询指定联系人或群聊的互动统计与摘要"),
    (
        "db_health_check",
        "检查索引库完整性、FTS5 同步状态与只读权限",
    ),
];

/// Renders the MCP Integration & Channel Diagnostics view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let mcp_json = demo::mcp_config(app.demo_mode);

    let snippet_card = container(
        column![
            row![
                text("MCP 接入配置")
                    .font(theme::display_cjk_font())
                    .size(21.0)
                    .color(t.text_primary)
                    .width(Length::Fill),
                button(
                    row![
                        theme::icon("copy", t.text_secondary),
                        text(if app.demo_mode {
                            "复制脱敏示例"
                        } else {
                            "复制配置"
                        })
                        .size(t.font_xs)
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([6, 12])
                .style(theme::button_secondary(t))
                .on_press(Message::CopyMcpConfig),
            ]
            .align_y(Alignment::Center),
            text(if app.demo_mode {
                "此示例已隐藏归档路径。使用前请将 MOSU_HOME 改为本机目录。"
            } else {
                "可将以下配置复制到支持 stdio 的客户端。接入后，客户端可读取本地索引。"
            })
            .size(t.font_xs)
            .color(t.text_muted),
            container(
                text(mcp_json)
                    .font(theme::mono_font())
                    .shaping(iced::widget::text::Shaping::Advanced)
                    .size(t.font_xs)
                    .color(t.text_on_rail),
            )
            .width(Length::Fill)
            .padding([15.0, 17.0])
            .style(theme::container_badge(
                t.bg_rail,
                t.text_on_rail,
                t.radius_md,
            )),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding([18.0, 20.0])
    .style(theme::container_card(t));

    let mut tools_col = Column::new().spacing(6);
    for (name, desc) in MCP_TOOLS {
        tools_col = tools_col.push(
            row![
                container(text(name).size(t.font_xs)).padding([2, 8]).style(
                    theme::container_badge(
                        Color {
                            a: 0.14,
                            ..t.accent_primary
                        },
                        t.accent_primary,
                        t.radius_sm,
                    )
                ),
                text(desc).size(t.font_xs).color(t.text_secondary),
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
        );
    }

    let tools_card = container(
        column![
            text("暴露的 8 个只读 MCP 工具")
                .font(theme::display_cjk_font())
                .size(20.0)
                .color(t.text_primary),
            tools_col,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding([18.0, 20.0])
    .style(theme::container_card(t));

    let ilink_color = if app.ilink_alive {
        t.status_ok
    } else {
        t.status_err
    };
    let diag_card = container(
        column![
            row![
                text("通道与本地 Dispatch 诊断")
                    .font(theme::display_cjk_font())
                    .size(20.0)
                    .color(t.text_primary)
                    .width(Length::Fill),
                button(text("刷新通道心跳").size(t.font_xs))
                    .padding([6, 12])
                    .style(theme::button_secondary(t))
                    .on_press(Message::RefreshChannelStatus),
            ]
            .align_y(Alignment::Center),
            row![
                container(
                    text(if app.ilink_alive {
                        "iLink 心跳在线"
                    } else {
                        "iLink 离线"
                    })
                    .size(t.font_xs),
                )
                .padding([3, 10])
                .style(theme::container_badge(
                    Color {
                        a: 0.16,
                        ..ilink_color
                    },
                    ilink_color,
                    t.radius_pill,
                )),
                text(format!(
                    "心跳路径: {}",
                    demo::mask_path(&app.ilink_heartbeat_path, app.demo_mode)
                ))
                .size(t.font_xs)
                .color(t.text_muted),
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
            text(format!(
                "Dispatch 服务状态: {} · 监听 {} (仅限 loopback 127.0.0.1)",
                app.dispatch_state, app.dispatch_endpoint
            ))
            .size(t.font_xs)
            .color(t.text_secondary),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding([18.0, 20.0])
    .style(theme::container_card(t));

    use crate::state::library::Event;
    let open = app.library.skills_open && !app.demo_mode;
    let mut body = column![
        row![
            button(text("只读工具").size(t.font_sm))
                .padding([8, 14])
                .style(theme::button_chip(t, !open))
                .on_press(Event::Skills(false).into()),
            button(text("Skills 文本模板").size(t.font_sm))
                .padding([8, 14])
                .style(theme::button_chip(t, open))
                .on_press_maybe((!app.demo_mode).then_some(Event::Skills(true).into()))
        ]
        .spacing(8)
    ];
    if open {
        body = body.push(templates(app, t))
    } else {
        body = body.push(snippet_card).push(tools_card).push(diag_card)
    }
    let body = body.spacing(t.space_md).width(Length::Fill);

    scrollable(container(body).padding([18.0, 24.0]))
        .height(Length::Fill)
        .into()
}

fn templates(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    use crate::state::library::Event;
    use iced::widget::{text_editor, text_input};
    let l = &app.library;
    let mut items = row![
        button(text("新建").size(t.font_xs))
            .style(theme::button_secondary(t))
            .on_press(Event::EditSkill(None).into())
    ]
    .spacing(8);
    for name in l.book.skills.keys() {
        items = items.push(
            button(text(name).size(t.font_xs))
                .style(theme::button_tool(t, l.loaded_skill.as_ref() == Some(name)))
                .on_press(Event::EditSkill(Some(name.clone())).into()),
        );
    }
    let tool = |label: &'static str, e: Event| {
        button(text(label).size(t.font_sm))
            .padding([8, 14])
            .style(theme::button_secondary(t))
            .on_press(e.into())
    };
    let mut tools = row![
        button(text("保存模板").size(t.font_sm))
            .padding([8, 14])
            .style(theme::button_primary(t))
            .on_press(Event::SaveSkill.into()),
        tool("导出 Markdown", Event::ExportSkill),
        tool("填入管家新会话", Event::ApplySkill)
    ]
    .spacing(8);
    if l.loaded_skill.is_some() {
        tools = tools.push(tool(
            if l.confirm_remove {
                "确认删除"
            } else {
                "删除"
            },
            Event::RemoveSkill,
        ))
    }
    container(
        column![
            text("常用任务模板")
                .font(theme::display_cjk_font())
                .size(23)
                .color(t.text_primary),
            text("粘贴 SKILL.md 或自行编写。这里只处理文本，不运行附带脚本。改名保存会创建副本。")
                .size(t.font_sm)
                .color(t.text_secondary),
            items.wrap(),
            text_input("模板名称", &l.skill_name)
                .padding(10)
                .size(t.font_sm)
                .style(theme::text_input_style(t))
                .on_input(|s| Event::SkillName(s).into()),
            text_editor(&l.skill_body)
                .placeholder("例如，把本周讨论整理为周报，列出已完成事项、待确认的问题及原文依据。")
                .on_action(|a| Event::SkillBody(a).into())
                .padding(12)
                .height(280)
                .size(t.font_sm),
            tools.wrap()
        ]
        .spacing(14),
    )
    .padding(20)
    .style(theme::container_card(t))
    .width(Length::Fill)
    .into()
}

//! MCP Integration & Channel Diagnostics view (`NavTab::Mcp`):
//! - Standard `mosu-cli mcp` JSON snippet for Claude Desktop / Cursor / Antigravity
//! - Lists all 8 read-only MCP tools (including `execute_readonly_sql`)
//! - Displays WeChat iLink heartbeat & Dispatch (`127.0.0.1`) diagnostics

use iced::widget::{Column, button, column, container, row, scrollable, text};
use iced::{Alignment, Color, Element, Length};

use crate::backend;
use crate::demo;
use crate::state::{Message, MosuApp};
use crate::theme::{self, DesignTokens};

const MCP_TOOLS: [(&str, &str); 8] = [
    ("describe_schema", "查看统一 SQLite 索引表结构与字段说明"),
    (
        "execute_readonly_sql",
        "在 SQLite Authorizer 硬件级只读沙箱中执行 SELECT/CTE/JOIN",
    ),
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
    let mosu_home_str = backend::mosu_home().display().to_string();
    let mcp_json = format!(
        r#"{{
  "mcpServers": {{
    "mosu": {{
      "command": "mosu-cli",
      "args": ["mcp"],
      "env": {{
        "MOSU_HOME": "{}"
      }}
    }}
  }}
}}"#,
        demo::mask_path(&mosu_home_str, app.demo_mode)
    );

    let snippet_card = container(
        column![
            text("标准 MCP 接入配置（适配 Claude Desktop / Cursor / Antigravity）")
                .size(t.font_md)
                .color(t.text_primary),
            text(
                "所有外部 AI 客户端均通过 stdio JSON-RPC 2.0 接入只读 MCP 服务，严禁任何写入操作。"
            )
            .size(t.font_xs)
            .color(t.text_muted),
            container(text(mcp_json).size(t.font_xs).color(t.text_primary))
                .width(Length::Fill)
                .padding(t.space_md)
                .style(theme::container_elevated(t)),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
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
                .size(t.font_md)
                .color(t.text_primary),
            tools_col,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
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
                    .size(t.font_md)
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
    .padding(t.space_md)
    .style(theme::container_card(t));

    let body = column![snippet_card, tools_card, diag_card]
        .spacing(t.space_md)
        .width(Length::Fill);

    scrollable(body).height(Length::Fill).into()
}

//! Data Onboarding Center view (`NavTab::DataCenter`):
//! - WeChat local directory scanner, key/passphrase & image key inputs, one-click sync
//! - QQ NT zero-process-interference `nt_msg.db` scanner, header/key inspector, one-click sync
//! - Shared unified SQLite index path aligned with `mosu-cli`

use std::time::Instant;

use iced::widget::{Column, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};

use crate::demo;
use crate::state::{Message, MosuApp};
use crate::theme::{self, DesignTokens};

/// Renders the Cross-Platform Data Center view.
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    let index_banner = container(
        row![
            container(text("CLI/GUI 共享索引").size(t.font_xs))
                .padding([3, 10])
                .style(theme::container_badge(
                    Color {
                        a: 0.16,
                        ..t.accent_primary
                    },
                    t.accent_primary,
                    t.radius_pill,
                )),
            text(format!(
                "{} · 同步写入本地索引，源数据库只读",
                demo::mask_path(&app.db_path.display().to_string(), app.demo_mode)
            ))
            .size(t.font_xs)
            .color(t.text_secondary),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([12.0, 16.0])
    .style(theme::container_elevated(t));

    // 1. WeChat Onboarding Card
    let mut wechat_scanned_col = Column::new().spacing(4);
    for p in app.wechat_scanned_dirs.iter().take(5) {
        let p_str = p.display().to_string();
        let active = app.wechat_data_path == p_str;
        wechat_scanned_col = wechat_scanned_col.push(
            button(text(demo::mask_path(&p_str, app.demo_mode)).size(t.font_xs))
                .width(Length::Fill)
                .padding([7, 10])
                .style(theme::button_nav(t, active))
                .on_press(Message::SelectScannedWeChatDir(p_str)),
        );
    }

    let wechat_sync_btn = if app.wechat_syncing {
        button(
            text(format!(
                "正在解密并同步微信…{}",
                elapsed_suffix(app.wechat_sync_started_at)
            ))
            .size(t.font_sm),
        )
        .padding([8, 16])
        .style(theme::button_secondary(t))
    } else if app.qqnt_syncing || app.index_rebuilding {
        button(text("一键解密并同步到统一索引").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_secondary(t))
    } else {
        button(text("一键解密并同步到统一索引").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_primary(t))
            .on_press(Message::SyncWeChat)
    };

    let wechat_path_input: Element<'_, Message> = if app.demo_mode {
        container(
            text(demo::mask_path(&app.wechat_data_path, true))
                .size(t.font_sm)
                .color(t.text_secondary),
        )
        .width(Length::Fill)
        .padding(8)
        .style(theme::container_input(t))
        .into()
    } else {
        text_input(
            "例如 ~/Documents/xwechat_files/wxid_xxx",
            &app.wechat_data_path,
        )
        .on_input(Message::WeChatPathChanged)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t))
        .into()
    };

    let mut wechat_col = column![
        row![
            container(text("WeChat").size(t.font_xs))
                .padding([2, 8])
                .style(theme::source_badge(t, t.brand_wechat)),
            text("微信数据接入（只读解密副本）")
                .font(theme::display_cjk_font())
                .size(20.0)
                .color(t.text_primary)
                .width(Length::Fill),
            button(text("扫描本机微信目录").size(t.font_xs))
                .padding([6, 12])
                .style(theme::button_secondary(t))
                .on_press(Message::ScanWeChatDirs),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
        text("微信账号目录或 db_path")
            .size(t.font_xs)
            .color(t.text_muted),
        wechat_path_input,
        row![
            column![
                text("SQLCipher 密钥 (64位 hex 或 passphrase)")
                    .size(t.font_xs)
                    .color(t.text_muted),
                super::components::credential_input(
                    "可选：key_hex 或 passphrase",
                    &app.wechat_key_input,
                    app.demo_mode,
                    Message::WeChatKeyChanged,
                    t
                ),
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                text("图片 V2 AES 密钥 (32位 hex)")
                    .size(t.font_xs)
                    .color(t.text_muted),
                super::components::credential_input(
                    "可选：img_key_hex",
                    &app.wechat_img_key_input,
                    app.demo_mode,
                    Message::WeChatImgKeyChanged,
                    t
                ),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(t.space_md),
    ]
    .spacing(t.space_xs);

    if !app.wechat_scanned_dirs.is_empty() {
        wechat_col = wechat_col.push(wechat_scanned_col);
    }
    wechat_col = wechat_col.push(
        row![
            wechat_sync_btn,
            text(
                app.wechat_sync_status
                    .as_deref()
                    .map_or_else(String::new, |status| data_status_text(
                        status,
                        app.demo_mode
                    )),
            )
            .size(t.font_xs)
            .color(
                app.wechat_sync_status
                    .as_deref()
                    .map_or(t.text_secondary, |status| data_status_color(status, t))
            ),
        ]
        .spacing(t.space_md)
        .align_y(Alignment::Center),
    );

    let wechat_card = container(wechat_col)
        .width(Length::Fill)
        .padding([18.0, 20.0])
        .style(theme::container_card(t));

    // 2. QQ NT Onboarding Card (Zero Process Interference)
    let mut qq_scanned_col = Column::new().spacing(4);
    for p in app.qqnt_scanned_dbs.iter().take(5) {
        let p_str = p.display().to_string();
        let active = app.qqnt_data_path == p_str;
        qq_scanned_col = qq_scanned_col.push(
            button(text(demo::mask_path(&p_str, app.demo_mode)).size(t.font_xs))
                .width(Length::Fill)
                .padding([7, 10])
                .style(theme::button_nav(t, active))
                .on_press(Message::SelectScannedQqNtDb(p_str)),
        );
    }

    let qq_sync_btn = if app.qqnt_syncing {
        button(
            text(format!(
                "正在解密并同步 QQ NT…{}",
                elapsed_suffix(app.qqnt_sync_started_at)
            ))
            .size(t.font_sm),
        )
        .padding([8, 16])
        .style(theme::button_secondary(t))
    } else if app.wechat_syncing || app.index_rebuilding {
        button(text("一键解密并同步到统一索引").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_secondary(t))
    } else {
        button(text("一键解密并同步到统一索引").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_primary(t))
            .on_press(Message::SyncQqNt)
    };

    let qq_path_input: Element<'_, Message> = if app.demo_mode {
        container(
            text(demo::mask_path(&app.qqnt_data_path, true))
                .size(t.font_sm)
                .color(t.text_secondary),
        )
        .width(Length::Fill)
        .padding(8)
        .style(theme::container_input(t))
        .into()
    } else {
        text_input(
            "例如 ~/.config/QQ/nt_qq_xxx/nt_db/nt_msg.db",
            &app.qqnt_data_path,
        )
        .on_input(Message::QqNtPathChanged)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t))
        .into()
    };

    let mut qq_col = column![
        row![
            container(text("QQ NT").size(t.font_xs))
                .padding([2, 8])
                .style(theme::source_badge(t, t.brand_qq)),
            text("QQ NT 数据接入（离线读取）")
                .font(theme::display_cjk_font())
                .size(20.0)
                .color(t.text_primary)
                .width(Length::Fill),
            button(text("扫描本机 QQ NT").size(t.font_xs))
                .padding([6, 12])
                .style(theme::button_secondary(t))
                .on_press(Message::ScanQqNtDbs),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
        row![
            column![
                text("nt_msg.db 路径").size(t.font_xs).color(t.text_muted),
                qq_path_input,
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                text("QQ NT 密钥 (qqnt_key)")
                    .size(t.font_xs)
                    .color(t.text_muted),
                super::components::credential_input(
                    "输入 passphrase 或 64 位 hex",
                    &app.qqnt_key_input,
                    app.demo_mode,
                    Message::QqNtKeyChanged,
                    t
                ),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(t.space_md),
    ]
    .spacing(t.space_xs);

    if !app.qqnt_scanned_dbs.is_empty() {
        qq_col = qq_col.push(qq_scanned_col);
    }

    qq_col = qq_col.push(
        row![
            button(text("识别库头 & 验真密钥").size(t.font_sm))
                .padding([8, 16])
                .style(theme::button_secondary(t))
                .on_press(Message::InspectQqNtDb),
            qq_sync_btn,
        ]
        .spacing(t.space_sm),
    );

    if let Some(info_msg) = &app.qqnt_inspect_status {
        qq_col = qq_col.push(
            text(data_status_text(info_msg, app.demo_mode))
                .size(t.font_xs)
                .color(data_status_color(info_msg, t)),
        );
    }
    if let Some(sync_msg) = &app.qqnt_sync_status {
        qq_col = qq_col.push(
            text(data_status_text(sync_msg, app.demo_mode))
                .size(t.font_xs)
                .color(data_status_color(sync_msg, t)),
        );
    }

    let qq_card = container(qq_col)
        .width(Length::Fill)
        .padding([18.0, 20.0])
        .style(theme::container_card(t));

    let rebuild_button = if app.index_rebuilding {
        button(
            text(format!(
                "正在全量重建并校验…{}",
                elapsed_suffix(app.index_rebuild_started_at)
            ))
            .size(t.font_sm),
        )
        .padding([8, 16])
        .style(theme::button_secondary(t))
    } else if app.wechat_syncing || app.qqnt_syncing {
        button(text("全量重建统一索引").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_secondary(t))
    } else {
        button(text("全量重建统一索引").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_primary(t))
            .on_press(Message::RebuildIndex)
    };
    let rebuild_card = container(
        column![
            text("可恢复全量重建")
                .font(theme::display_cjk_font())
                .size(20.0)
                .color(t.text_primary),
            text(
                "先写入临时索引，完成消息、会话、联系人与 XML 泄露校验后才替换当前库；旧库自动保存为 index.db.bak。"
            )
            .size(t.font_xs)
            .color(t.text_muted),
            row![
                rebuild_button,
                text(app.index_rebuild_status.as_deref().map_or_else(
                    || "当前索引可直接增量同步".to_string(),
                    |status| data_status_text(status, app.demo_mode),
                ))
                    .size(t.font_xs)
                    .color(app.index_rebuild_status.as_deref().map_or(
                        t.text_secondary,
                        |status| data_status_color(status, t),
                    )),
            ]
            .spacing(t.space_md)
            .align_y(Alignment::Center),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding([18.0, 20.0])
    .style(theme::container_card(t));

    let body = column![index_banner, wechat_card, qq_card, rebuild_card]
        .spacing(t.space_md)
        .width(Length::Fill);

    scrollable(container(body).padding([18.0, 24.0]))
        .height(Length::Fill)
        .into()
}

fn data_status_color(status: &str, t: DesignTokens) -> Color {
    if is_data_error(status) {
        t.status_err
    } else if status.contains("完成")
        || status.contains("成功")
        || status.contains("已保留")
        || status.contains("已选择")
    {
        t.status_ok
    } else {
        t.text_secondary
    }
}

fn is_data_error(status: &str) -> bool {
    status.contains("失败")
        || status.contains("不匹配")
        || status.contains("无效")
        || status.starts_with("请")
}

fn data_status_text(status: &str, demo_mode: bool) -> String {
    if demo_mode {
        if is_data_error(status) {
            "操作未成功，已隐藏详细错误".into()
        } else {
            "操作状态已更新，已隐藏路径和详细信息".into()
        }
    } else {
        status.to_string()
    }
}

fn elapsed_suffix(started_at: Option<Instant>) -> String {
    started_at.map_or_else(String::new, |started| {
        format!(" · 已等待 {} 秒", started.elapsed().as_secs())
    })
}

//! Data Onboarding Center view (`NavTab::DataCenter`):
//! - WeChat local directory scanner, key/passphrase & image key inputs, one-click sync
//! - QQ NT zero-process-interference `nt_msg.db` scanner, header/key inspector, one-click sync
//! - Shared unified SQLite index path aligned with `mosu-cli`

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
                    Color { a: 0.16, ..t.accent_primary },
                    t.accent_primary,
                    t.radius_pill,
                )),
            text(format!(
                "当前统一索引路径: {}（与 mosu-cli 共享同一份只读 FTS5 索引库，只读解密绝不修改原库）",
                demo::mask_path(&app.db_path.display().to_string(), app.demo_mode)
            ))
            .size(t.font_xs)
            .color(t.text_secondary),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 1. WeChat Onboarding Card
    let mut wechat_scanned_col = Column::new().spacing(4);
    for p in app.wechat_scanned_dirs.iter().take(5) {
        let p_str = p.display().to_string();
        let active = app.wechat_data_path == p_str;
        wechat_scanned_col = wechat_scanned_col.push(
            button(text(demo::mask_path(&p_str, app.demo_mode)).size(t.font_xs))
                .width(Length::Fill)
                .padding([5, 10])
                .style(theme::button_chip(t, active))
                .on_press(Message::SelectScannedWeChatDir(p_str)),
        );
    }

    let wechat_sync_btn = if app.wechat_syncing {
        button(text("正在解密并同步微信...").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_secondary(t))
    } else {
        button(text("一键解密并同步到统一索引").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_primary(t))
            .on_press(Message::SyncWeChat)
    };

    let mut wechat_col = column![
        row![
            container(text("WeChat").size(t.font_xs))
                .padding([2, 8])
                .style(theme::container_badge(
                    t.brand_wechat,
                    Color::WHITE,
                    t.radius_sm
                )),
            text("微信数据接入（只读解密副本）")
                .size(t.font_md)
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
        text_input(
            "例如 ~/Documents/xwechat_files/wxid_xxx",
            &demo::mask_path(&app.wechat_data_path, app.demo_mode)
        )
        .on_input(Message::WeChatPathChanged)
        .padding(8)
        .size(t.font_sm)
        .style(theme::text_input_style(t)),
        row![
            column![
                text("SQLCipher 密钥 (64位 hex 或 passphrase)")
                    .size(t.font_xs)
                    .color(t.text_muted),
                text_input("可选：key_hex 或 passphrase", &app.wechat_key_input)
                    .secure(true)
                    .on_input(Message::WeChatKeyChanged)
                    .padding(8)
                    .size(t.font_sm)
                    .style(theme::text_input_style(t)),
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                text("图片 V2 AES 密钥 (32位 hex)")
                    .size(t.font_xs)
                    .color(t.text_muted),
                text_input("可选：img_key_hex", &app.wechat_img_key_input)
                    .secure(true)
                    .on_input(Message::WeChatImgKeyChanged)
                    .padding(8)
                    .size(t.font_sm)
                    .style(theme::text_input_style(t)),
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
            text(app.wechat_sync_status.as_deref().unwrap_or(""))
                .size(t.font_xs)
                .color(t.text_secondary),
        ]
        .spacing(t.space_md)
        .align_y(Alignment::Center),
    );

    let wechat_card = container(wechat_col)
        .width(Length::Fill)
        .padding(t.space_md)
        .style(theme::container_card(t));

    // 2. QQ NT Onboarding Card (Zero Process Interference)
    let mut qq_scanned_col = Column::new().spacing(4);
    for p in app.qqnt_scanned_dbs.iter().take(5) {
        let p_str = p.display().to_string();
        let active = app.qqnt_data_path == p_str;
        qq_scanned_col = qq_scanned_col.push(
            button(text(demo::mask_path(&p_str, app.demo_mode)).size(t.font_xs))
                .width(Length::Fill)
                .padding([5, 10])
                .style(theme::button_chip(t, active))
                .on_press(Message::SelectScannedQqNtDb(p_str)),
        );
    }

    let qq_sync_btn = if app.qqnt_syncing {
        button(text("正在解密并同步 QQ NT...").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_secondary(t))
    } else {
        button(text("一键解密并同步到统一索引").size(t.font_sm))
            .padding([8, 16])
            .style(theme::button_primary(t))
            .on_press(Message::SyncQqNt)
    };

    let mut qq_col = column![
        row![
            container(text("QQ NT").size(t.font_xs))
                .padding([2, 8])
                .style(theme::container_badge(
                    t.brand_qq,
                    Color::WHITE,
                    t.radius_sm
                )),
            text("QQ NT 数据接入（零进程干涉 · 仅离线文件操作）")
                .size(t.font_md)
                .color(t.text_primary)
                .width(Length::Fill),
            button(text("扫描本机 QQ NT (nt_msg.db)").size(t.font_xs))
                .padding([6, 12])
                .style(theme::button_secondary(t))
                .on_press(Message::ScanQqNtDbs),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
        row![
            column![
                text("nt_msg.db 路径").size(t.font_xs).color(t.text_muted),
                text_input(
                    "例如 ~/.config/QQ/nt_qq_xxx/nt_db/nt_msg.db",
                    &demo::mask_path(&app.qqnt_data_path, app.demo_mode)
                )
                .on_input(Message::QqNtPathChanged)
                .padding(8)
                .size(t.font_sm)
                .style(theme::text_input_style(t)),
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                text("QQ NT 密钥 (qqnt_key)")
                    .size(t.font_xs)
                    .color(t.text_muted),
                text_input("输入 passphrase 或 64 位 hex", &app.qqnt_key_input)
                    .secure(true)
                    .on_input(Message::QqNtKeyChanged)
                    .padding(8)
                    .size(t.font_sm)
                    .style(theme::text_input_style(t)),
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
        qq_col = qq_col.push(text(info_msg).size(t.font_xs).color(t.accent_primary));
    }
    if let Some(sync_msg) = &app.qqnt_sync_status {
        qq_col = qq_col.push(text(sync_msg).size(t.font_xs).color(t.status_ok));
    }

    let qq_card = container(qq_col)
        .width(Length::Fill)
        .padding(t.space_md)
        .style(theme::container_card(t));

    let rebuild_button = if app.index_rebuilding {
        button(text("正在全量重建并校验...").size(t.font_sm))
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
            text("可恢复全量重建").size(t.font_md).color(t.text_primary),
            text(
                "先写入临时索引，完成消息、会话、联系人与 XML 泄露校验后才替换当前库；旧库自动保存为 index.db.bak。"
            )
            .size(t.font_xs)
            .color(t.text_muted),
            row![
                rebuild_button,
                text(app.index_rebuild_status.as_deref().unwrap_or("当前索引可直接增量同步"))
                    .size(t.font_xs)
                    .color(t.text_secondary),
            ]
            .spacing(t.space_md)
            .align_y(Alignment::Center),
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let body = column![index_banner, wechat_card, qq_card, rebuild_card]
        .spacing(t.space_md)
        .width(Length::Fill);

    scrollable(body).height(Length::Fill).into()
}

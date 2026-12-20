use super::*;

impl MosuApp {
    pub(super) fn update_data_center(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WeChatKeyChanged(k) => {
                self.wechat_key_input = k;
            }
            Message::WeChatImgKeyChanged(k) => {
                self.wechat_img_key_input = k;
            }
            Message::ScanWeChatDirs => {
                let dirs = backend::scan_wechat_dirs();
                let current_valid = !self.wechat_data_path.trim().is_empty()
                    && Path::new(self.wechat_data_path.trim()).exists();
                if !current_valid && let Some(first) = dirs.first() {
                    self.wechat_data_path = first.display().to_string();
                }
                self.wechat_sync_status = Some(if dirs.is_empty() {
                    "未扫描到默认微信数据目录，请手动填写路径".to_string()
                } else if current_valid {
                    format!("扫描到 {} 个微信候选目录，已保留当前有效路径", dirs.len())
                } else {
                    format!("扫描到 {} 个微信候选目录，已选择第一个", dirs.len())
                });
                self.wechat_scanned_dirs = dirs;
            }
            Message::SelectScannedWeChatDir(path) => {
                self.wechat_data_path = path;
            }
            Message::SyncWeChat => {
                if self.data_center_busy() {
                    return Task::none();
                }
                self.wechat_syncing = true;
                self.wechat_sync_started_at = Some(Instant::now());
                self.wechat_sync_status = Some("正在解密并同步微信数据到统一索引...".to_string());
                let dir = self.wechat_data_path.clone();
                let key = self.wechat_key_input.clone();
                let img_key = self.wechat_img_key_input.clone();
                let index_path = self.db_path.clone();
                return Task::perform(
                    backend::sync_wechat_source_async(dir, key, img_key, index_path),
                    move |result| Message::SourceSynced(mosu_model::SourceKind::WeChat, result),
                );
            }
            Message::QqNtKeyChanged(k) => {
                self.qqnt_key_input = k;
            }
            Message::ScanQqNtDbs => {
                let dbs = backend::scan_qqnt_dbs();
                let current_valid = !self.qqnt_data_path.trim().is_empty()
                    && Path::new(self.qqnt_data_path.trim()).exists();
                if !current_valid && let Some(first) = dbs.first() {
                    self.qqnt_data_path = first.display().to_string();
                }
                self.qqnt_inspect_status = Some(if dbs.is_empty() {
                    "未扫描到默认 nt_msg.db，请手动填写路径".to_string()
                } else if current_valid {
                    format!("扫描到 {} 个 QQ NT 数据库，已保留当前有效路径", dbs.len())
                } else {
                    format!("扫描到 {} 个 QQ NT 数据库，已选择第一个", dbs.len())
                });
                self.qqnt_scanned_dbs = dbs;
            }
            Message::SelectScannedQqNtDb(path) => {
                self.qqnt_data_path = path;
            }
            Message::InspectQqNtDb => {
                match backend::inspect_qqnt_db(&self.qqnt_data_path, &self.qqnt_key_input) {
                    Ok(summary) => self.qqnt_inspect_status = Some(summary),
                    Err(err) => self.qqnt_inspect_status = Some(err),
                }
            }
            Message::SyncQqNt => {
                if self.data_center_busy() {
                    return Task::none();
                }
                self.qqnt_syncing = true;
                self.qqnt_sync_started_at = Some(Instant::now());
                self.qqnt_sync_status = Some("正在解密并同步 QQ NT 数据到统一索引...".to_string());
                let path = self.qqnt_data_path.clone();
                let key = self.qqnt_key_input.clone();
                let index_path = self.db_path.clone();
                return Task::perform(
                    backend::sync_qqnt_source_async(path, key, index_path),
                    move |result| Message::SourceSynced(mosu_model::SourceKind::QqNt, result),
                );
            }
            Message::SourceSynced(source, res) => {
                let (syncing, started_at) = match source {
                    mosu_model::SourceKind::WeChat => {
                        (&mut self.wechat_syncing, &mut self.wechat_sync_started_at)
                    }
                    mosu_model::SourceKind::QqNt => {
                        (&mut self.qqnt_syncing, &mut self.qqnt_sync_started_at)
                    }
                };
                if !*syncing {
                    return Task::none();
                }
                *syncing = false;
                *started_at = None;
                match res {
                    Ok(sync) => {
                        let summary = format!(
                            "{} 同步完成: 联系人 {} · 会话 {} · 消息 {} · 朋友圈 {}",
                            sync.source_label,
                            sync.stats.contacts_upserted,
                            sync.stats.sessions_upserted,
                            sync.stats.messages_upserted,
                            sync.stats.moments_upserted
                        );
                        match source {
                            mosu_model::SourceKind::WeChat => {
                                self.wechat_sync_status = Some(summary.clone())
                            }
                            mosu_model::SourceKind::QqNt => {
                                self.qqnt_sync_status = Some(summary.clone())
                            }
                        }
                        self.status_banner = Some(summary);
                        self.save_current_config();
                        return self.update(Message::ReloadData);
                    }
                    Err(err) => match source {
                        mosu_model::SourceKind::WeChat => self.wechat_sync_status = Some(err),
                        mosu_model::SourceKind::QqNt => self.qqnt_sync_status = Some(err),
                    },
                }
            }
            Message::RebuildIndex => {
                if self.data_center_busy() {
                    return Task::none();
                }
                self.index_rebuilding = true;
                self.index_rebuild_started_at = Some(Instant::now());
                self.index_rebuild_status =
                    Some("正在构建临时索引并校验 XML 泄露、消息与会话计数...".to_string());
                return Task::perform(
                    backend::rebuild_index_async(
                        self.wechat_data_path.clone(),
                        self.wechat_key_input.clone(),
                        self.wechat_img_key_input.clone(),
                        self.qqnt_data_path.clone(),
                        self.qqnt_key_input.clone(),
                        self.db_path.clone(),
                    ),
                    Message::IndexRebuilt,
                );
            }
            Message::IndexRebuilt(res) => {
                if !self.index_rebuilding {
                    return Task::none();
                }
                self.index_rebuilding = false;
                self.index_rebuild_started_at = None;
                match res {
                    Ok(report) => {
                        self.index_rebuild_status = Some(format!(
                            "重建完成: 消息 {} · 会话 {} · 联系人 {} · XML 泄露 {} · 空发送者 {} · 备份 {}",
                            report.messages,
                            report.sessions,
                            report.contacts,
                            report.xml_leaks,
                            report.empty_senders,
                            report
                                .backup_path
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .and_then(|name| name.to_str())
                                .map(|name| format!("同目录 {name}"))
                                .unwrap_or_else(|| "无（首次创建）".to_string())
                        ));
                        return self.update(Message::ReloadData);
                    }
                    Err(err) => {
                        self.index_rebuild_status =
                            Some(format!("重建失败，现有索引未替换: {err}"));
                    }
                }
            }
            _ => unreachable!("invalid data_center event"),
        }
        Task::none()
    }
}

impl MosuApp {
    fn data_center_busy(&self) -> bool {
        self.wechat_syncing || self.qqnt_syncing || self.index_rebuilding
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_center_operations_share_one_busy_gate() {
        let tmp = tempfile::tempdir().unwrap();
        let mut app = MosuApp::with_paths(tmp.path().join("index.db"), tmp.path().join("runs"));
        assert!(!app.data_center_busy());
        app.wechat_syncing = true;
        assert!(app.data_center_busy());
        app.wechat_syncing = false;
        app.qqnt_syncing = true;
        assert!(app.data_center_busy());
        app.qqnt_syncing = false;
        app.index_rebuilding = true;
        assert!(app.data_center_busy());
    }

    #[test]
    fn stale_or_wrong_source_completion_does_not_clear_another_sync() {
        let tmp = tempfile::tempdir().unwrap();
        let mut app = MosuApp::with_paths(tmp.path().join("index.db"), tmp.path().join("runs"));
        app.qqnt_syncing = true;
        app.qqnt_sync_status = Some("QQ status retained".into());
        let _ = app.update(Message::SourceSynced(
            mosu_model::SourceKind::WeChat,
            Err("stale completion".into()),
        ));
        assert!(app.qqnt_syncing);
        assert_eq!(app.qqnt_sync_status.as_deref(), Some("QQ status retained"));
        assert!(!app.wechat_syncing);
    }
}

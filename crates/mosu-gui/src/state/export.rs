use super::*;

impl MosuApp {
    pub(super) fn update_export(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ExportSessionChanged(sid) => {
                self.export_session = sid;
            }
            Message::ExportSessionFilterChanged(value) => {
                self.export_session_filter = value;
            }
            Message::ExportStartDateChanged(value) => {
                self.export_start_date = value;
                self.export_error = None;
            }
            Message::ExportEndDateChanged(value) => {
                self.export_end_date = value;
                self.export_error = None;
            }
            Message::ExportFormatChanged(fmt) => {
                self.export_format = fmt;
            }
            Message::ExportDirChanged(dir) => {
                self.export_dir_input = dir;
            }
            Message::ToggleExportIncremental => {
                self.export_incremental = !self.export_incremental;
            }
            Message::StartExportCenter => {
                return self.execute_export_center();
            }
            Message::ExportCompleted(result) => {
                if !self.export_exporting {
                    return Task::none();
                }
                self.export_exporting = false;
                match result {
                    Ok(report) => {
                        self.export_error = None;
                        let summary = format!("已导出 {} 条消息", report.exported_count);
                        self.last_export_path =
                            (report.exported_count > 0).then_some(report.out_path);
                        self.export_status = Some(summary.clone());
                        self.status_banner = Some(summary);
                    }
                    Err(error) => {
                        self.export_status = None;
                        self.export_error = Some(error.clone());
                        self.status_banner = Some(if self.demo_mode {
                            "导出失败；关闭演示脱敏后查看详情".to_string()
                        } else {
                            format!("导出失败：{error}")
                        });
                    }
                }
            }
            _ => unreachable!("invalid export event"),
        }
        Task::none()
    }

    pub(super) fn execute_export(&mut self, format: ExportFormat) -> Task<Message> {
        if self.export_exporting {
            return Task::none();
        }
        let source = match self.analysis_source() {
            Ok(value) => value,
            Err(error) => {
                self.status_banner = Some(error);
                return Task::none();
            }
        };
        let mut query = SearchQuery::new("");
        query.source = source;
        query.session_id = (self.analytics_scope == AnalyticsScope::Session)
            .then(|| self.analytics_session_id.trim().to_string());
        query.kinds = self.analytics_kind_filter.kinds();
        let dates = analytics_date_bounds(&self.analytics_start_date, &self.analytics_end_date);
        let name = format!("export_{}", Local::now().format("%Y%m%d_%H%M%S"));
        self.begin_export(
            query,
            dates,
            name,
            format,
            default_mosu_home().join("exports"),
            false,
        )
    }

    pub fn execute_export_center(&mut self) -> Task<Message> {
        if self.export_exporting {
            return Task::none();
        }
        let mut query = SearchQuery::new("");
        let name = if let Some(key) = &self.export_session {
            let Some(session) = self
                .sessions
                .iter()
                .find(|s| s.id == key.id && s.source == key.source)
            else {
                self.export_error = Some("会话已不在索引中，请重新选择。".into());
                self.export_status = None;
                return Task::none();
            };
            query.session_id = Some(key.id.clone());
            query.source = Some(key.source);
            session.title.clone()
        } else {
            "全部会话".into()
        };
        let dates = analytics_date_bounds(&self.export_start_date, &self.export_end_date);
        self.begin_export(
            query,
            dates,
            name,
            self.export_format,
            PathBuf::from(self.export_dir_input.trim()),
            self.export_incremental,
        )
    }

    fn begin_export(
        &mut self,
        mut query: SearchQuery,
        dates: Result<(Option<i64>, Option<i64>), String>,
        name: String,
        format: ExportFormat,
        out_dir: PathBuf,
        incremental: bool,
    ) -> Task<Message> {
        if out_dir.as_os_str().is_empty() {
            self.export_error = Some("请先填写导出目录路径。".into());
            self.export_status = None;
            return Task::none();
        }
        match dates {
            Ok((start, end)) => {
                query.start_ts_ms = start;
                query.end_ts_ms = end;
            }
            Err(error) => {
                self.export_status = None;
                self.export_error = Some(error.clone());
                self.status_banner = Some(error);
                return Task::none();
            }
        }
        let job = crate::services::export::ExportJob {
            archive: self.archive(),
            query,
            name,
            format,
            out_dir,
            incremental,
            anonymize: self.demo_mode,
        };
        self.export_error = None;
        self.last_export_path = None;
        self.export_exporting = true;
        self.export_status = Some("正在后台导出…".into());
        self.status_banner = self.export_status.clone();
        Task::perform(job.run(), Message::ExportCompleted)
    }
}

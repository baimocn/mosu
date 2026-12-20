use super::*;

impl MosuApp {
    pub(super) fn update_analytics(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ExportAnalytics(format) => {
                return self.execute_export(format);
            }
            Message::AnalyticsScopeChanged(scope) => {
                self.analytics_scope = scope;
                self.clear_annual_report_mode();
            }
            Message::AnalyticsSourceChanged(source) => {
                self.analytics_source = source;
                self.clear_annual_report_mode();
            }
            Message::AnalyticsSessionChanged(session_id) => {
                self.analytics_session_id = session_id;
                self.clear_annual_report_mode();
            }
            Message::AnalyticsStartChanged(value) => {
                self.analytics_start_date = value;
                self.clear_annual_report_mode();
            }
            Message::AnalyticsEndChanged(value) => {
                self.analytics_end_date = value;
                self.clear_annual_report_mode();
            }
            Message::AnalyticsKindChanged(kind) => {
                self.analytics_kind_filter = kind;
                self.clear_annual_report_mode();
            }
            Message::RunAnalytics => {
                self.clear_annual_report_mode();
                return self.start_analytics_task();
            }
            Message::AnalyticsLoaded(id, result) => {
                if !self.analytics_request.finish(id) {
                    return Task::none();
                }
                match result {
                    Ok(snapshot) => {
                        self.analytics_error = None;
                        self.analytics_snapshot = Some(*snapshot);
                        if let Some(year) = &self.annual_report_active_year {
                            self.annual_report_error = None;
                            self.status_banner = Some(format!(
                                "{year} 年度回顾已生成{}，可继续导出 HTML",
                                if self.using_demo_fallback {
                                    "（演示数据）"
                                } else {
                                    ""
                                }
                            ));
                        } else {
                            self.status_banner = Some("分析快照已更新".to_string());
                        }
                    }
                    Err(error) => {
                        if self.annual_report_active_year.is_some() {
                            self.annual_report_error = Some(error.clone());
                        }
                        self.analytics_error = Some(error);
                    }
                }
            }
            Message::SummarizeAnalytics => {
                let Some(snapshot) = self.analytics_snapshot.clone() else {
                    self.analytics_error = Some("请先运行一次分析过滤。".to_string());
                    return Task::none();
                };
                if self.summary_request.is_running() {
                    return Task::none();
                }

                self.analytics_error = None;
                let scope_label = format!(
                    "{} · {} · 日期 {}~{} · {}",
                    self.analytics_scope.label(),
                    self.analytics_source.label(),
                    if self.analytics_start_date.trim().is_empty() {
                        "不限"
                    } else {
                        self.analytics_start_date.trim()
                    },
                    if self.analytics_end_date.trim().is_empty() {
                        "不限"
                    } else {
                        self.analytics_end_date.trim()
                    },
                    self.analytics_kind_filter.label()
                );
                return self.summary_request.perform(
                    backend::summarize_analytics_async(
                        self.llm_base_url.clone(),
                        self.llm_api_key.clone(),
                        self.analytics_model_input.clone(),
                        self.llm_protocol,
                        snapshot,
                        scope_label,
                    ),
                    Message::AnalyticsSummaryReady,
                );
            }
            Message::AnalyticsSummaryReady(id, result) => {
                if !self.summary_request.finish(id) {
                    return Task::none();
                }

                match result {
                    Ok(summary) => {
                        self.analytics_ai_summary = Some(summary);
                        self.status_banner = Some("AI 统计摘要已生成".to_string());
                    }
                    Err(error) => {
                        self.analytics_error = Some(error);
                    }
                }
            }
            Message::CopyAnalyticsSummary => {
                let Some(summary) = self.analytics_ai_summary.clone() else {
                    self.status_banner = Some("请先生成 AI 统计摘要".to_string());
                    return Task::none();
                };
                self.status_banner = Some("AI 统计摘要已复制".to_string());
                return demo::copy(demo::Clipboard::Text(&summary), self.demo_mode);
            }
            Message::AnnualYearChanged(value) => {
                if self.annual_report_active_year.is_some() {
                    self.clear_annual_report_mode();
                }
                self.annual_report_year = value;
                self.annual_report_error = None;
            }
            Message::GenerateAnnualReport => {
                let year = self.annual_report_year.trim().to_string();
                if year.len() != 4 || !year.chars().all(|ch| ch.is_ascii_digit()) {
                    self.annual_report_error = Some("请输入四位年份，例如 2026。".to_string());
                    return Task::none();
                }
                self.analytics_scope = AnalyticsScope::Global;
                self.analytics_source = SourceFilter::All;
                self.analytics_session_id.clear();
                self.analytics_kind_filter = AnalyticsKindFilter::All;
                self.analytics_start_date = format!("{year}-01-01");
                self.analytics_end_date = format!("{year}-12-31");
                self.analytics_ai_summary = None;
                self.annual_report_active_year = Some(year.clone());
                self.annual_report_path = None;
                self.annual_report_error = None;
                self.status_banner = Some(format!("正在生成 {year} 年度回顾…"));
                return self.start_analytics_task();
            }
            Message::ExportAnnualReport => {
                let Some(year) = self.annual_report_active_year.clone() else {
                    self.annual_report_error = Some("请先生成年度回顾，再导出 HTML。".to_string());
                    return Task::none();
                };
                let Some(snapshot) = self.analytics_snapshot.as_ref() else {
                    self.annual_report_error = Some("年度数据尚未加载完成，无法导出。".to_string());
                    return Task::none();
                };
                let out_dir = default_mosu_home().join("exports");
                match export_annual_report(
                    &year,
                    snapshot,
                    &out_dir,
                    self.demo_mode,
                    self.using_demo_fallback,
                ) {
                    Ok(path) => {
                        self.annual_report_error = None;
                        self.annual_report_path = Some(path);
                        self.status_banner = Some(format!(
                            "{year} 年度回顾 HTML 已导出到导出目录{}",
                            if self.using_demo_fallback {
                                "（演示数据）"
                            } else if self.demo_mode {
                                "（脱敏版）"
                            } else {
                                ""
                            }
                        ));
                    }
                    Err(error) => {
                        self.annual_report_error = Some(if self.demo_mode {
                            "年度报告导出失败（演示脱敏已隐藏详情）".to_string()
                        } else {
                            error.clone()
                        });
                        self.status_banner = Some(if self.demo_mode {
                            "年度报告导出失败".to_string()
                        } else {
                            format!("年度报告导出失败：{error}")
                        });
                    }
                }
            }
            _ => unreachable!("invalid analytics event"),
        }
        Task::none()
    }

    fn invalidate_analysis(&mut self) {
        self.analytics_request.cancel();
        self.summary_request.cancel();

        self.analytics_snapshot = None;
        self.analytics_ai_summary = None;
        self.analytics_error = None;
        if self.status_banner.as_deref().is_some_and(|status| {
            status == "分析快照已更新"
                || status == "AI 统计摘要已生成"
                || status == "AI 统计摘要已复制"
                || status.contains("年度回顾已生成")
                || status.contains("年度回顾 HTML 已导出")
                || (status.starts_with("正在生成 ") && status.contains("年度回顾"))
        }) {
            self.status_banner = None;
        }
    }

    pub(super) fn clear_annual_report_mode(&mut self) {
        self.invalidate_analysis();
        self.annual_report_active_year = None;
        self.annual_report_path = None;
        self.annual_report_error = None;
    }

    pub(super) fn analysis_source(&self) -> Result<Option<SourceKind>, String> {
        if self.analytics_scope == AnalyticsScope::Global {
            return Ok(self.analytics_source.as_source_kind());
        }
        let id = self.analytics_session_id.trim();
        if id.is_empty() {
            return Err("单会话分析需要选择具体会话。".into());
        }
        if let Some(source) = self.analytics_source.as_source_kind() {
            return self
                .sessions
                .iter()
                .any(|s| s.id == id && s.source == source)
                .then_some(Some(source))
                .ok_or_else(|| "所选来源中没有找到这个会话，请检查会话 ID 和来源。".into());
        }
        let mut sessions = self.sessions.iter().filter(|s| s.id == id);
        let source = sessions.next().map(|s| s.source);
        if sessions.next().is_some() {
            return Err("多个来源存在同名会话，请选择微信或 QQ NT。".into());
        }
        source
            .map(Some)
            .ok_or_else(|| "没有找到这个会话，请检查会话 ID。".into())
    }

    fn start_analytics_task(&mut self) -> Task<Message> {
        self.invalidate_analysis();
        let (start_ts_ms, end_ts_ms) =
            match analytics_date_bounds(&self.analytics_start_date, &self.analytics_end_date) {
                Ok(bounds) => bounds,
                Err(error) => {
                    self.analytics_error = Some(error);
                    if self.annual_report_active_year.is_some() {
                        self.annual_report_error = self.analytics_error.clone();
                    }
                    return Task::none();
                }
            };
        let source = match self.analysis_source() {
            Ok(source) => source,
            Err(error) => {
                self.analytics_error = Some(error);
                return Task::none();
            }
        };
        let session_id = (self.analytics_scope == AnalyticsScope::Session)
            .then(|| self.analytics_session_id.trim().to_string());

        let kinds = self.analytics_kind_filter.kinds();
        let sample = self.using_demo_fallback.then(|| self.all_messages.clone());
        let path = self.db_path.clone();
        self.analytics_request.perform(
            async move {
                if let Some(mut messages) = sample {
                    filter_sample(
                        &mut messages,
                        source,
                        session_id.as_deref(),
                        start_ts_ms,
                        end_ts_ms,
                        &kinds,
                    );
                    Ok(backend::analyze_messages(&messages))
                } else {
                    backend::compute_analytics_async(
                        path,
                        source,
                        session_id,
                        start_ts_ms,
                        end_ts_ms,
                        kinds,
                    )
                    .await
                }
            },
            |id, result| Message::AnalyticsLoaded(id, result.map(Box::new)),
        )
    }
}

fn filter_sample(
    messages: &mut Vec<ChatMessage>,
    source: Option<SourceKind>,
    session_id: Option<&str>,
    start: Option<i64>,
    end: Option<i64>,
    kinds: &[MessageKind],
) {
    messages.retain(|m| {
        source.is_none_or(|s| s == m.source)
            && session_id.is_none_or(|s| s == m.session_id)
            && start.is_none_or(|s| m.timestamp_ms >= s)
            && end.is_none_or(|e| m.timestamp_ms <= e)
            && (kinds.is_empty() || kinds.contains(&m.kind))
    });
}

fn export_annual_report(
    year: &str,
    snapshot: &backend::AnalyticsSnapshot,
    out_dir: &Path,
    anonymize: bool,
    sample: bool,
) -> Result<PathBuf, String> {
    let out_dir = if sample {
        out_dir.join("演示数据")
    } else {
        out_dir.to_path_buf()
    };
    backend::write_annual_report(year, snapshot, &out_dir, anonymize, sample)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> MosuApp {
        let dir =
            std::env::temp_dir().join(format!("mosu-analytics-missing-{}", std::process::id()));
        MosuApp::with_paths(dir.join("index.db"), dir.join("runs"))
    }

    #[test]
    fn analytics_stale_callbacks_cannot_restore_cancelled_results() {
        let mut app = app();
        let analysis_id = app.analytics_request.begin();
        let summary_id = app.summary_request.begin();

        app.analytics_snapshot = Some(backend::analyze_messages(&app.all_messages));
        app.analytics_ai_summary = Some("old".into());
        app.annual_report_active_year = Some("2026".into());
        app.annual_report_path = Some(PathBuf::from("old.html"));
        let old = app.analytics_snapshot.clone().unwrap();
        let _ = app.update_analytics(Message::AnalyticsKindChanged(AnalyticsKindFilter::Text));
        let new_id = app.analytics_request.begin();
        let _ = app.update_analytics(Message::AnalyticsLoaded(analysis_id, Ok(Box::new(old))));
        let _ = app.update_analytics(Message::AnalyticsSummaryReady(
            summary_id,
            Ok("stale".into()),
        ));
        assert!(app.analytics_snapshot.is_none());
        assert!(app.analytics_ai_summary.is_none());
        assert!(!app.summary_request.is_running());
        assert!(app.analytics_request.accepts(new_id));
        assert!(app.annual_report_active_year.is_none());
        assert!(app.annual_report_path.is_none());
        let _ = app.update_analytics(Message::AnalyticsLoaded(
            analysis_id,
            Err("stale error".into()),
        ));
        assert!(app.analytics_error.is_none());
    }

    #[test]
    fn analytics_year_change_rejects_old_annual_result() {
        let mut app = app();
        app.annual_report_active_year = Some("2026".into());
        let id = app.analytics_request.begin();
        let snapshot = backend::analyze_messages(&app.all_messages);
        let _ = app.update_analytics(Message::AnnualYearChanged("2025".into()));
        let _ = app.update_analytics(Message::AnalyticsLoaded(id, Ok(Box::new(snapshot))));
        assert_eq!(app.annual_report_year, "2025");
        assert!(app.annual_report_active_year.is_none());
        assert!(app.analytics_snapshot.is_none());
        assert!(app.annual_report_error.is_none());
    }

    #[test]
    fn analytics_session_source_and_date_validation() {
        let mut app = app();
        app.analytics_scope = AnalyticsScope::Session;
        let session = app.sessions[0].clone();
        app.analytics_session_id = session.id.clone();
        app.analytics_source = match session.source {
            SourceKind::WeChat => SourceFilter::QqNt,
            SourceKind::QqNt => SourceFilter::WeChat,
        };
        assert!(app.analysis_source().is_err());
        app.analytics_source = match session.source {
            SourceKind::WeChat => SourceFilter::WeChat,
            SourceKind::QqNt => SourceFilter::QqNt,
        };
        assert_eq!(app.analysis_source().unwrap(), Some(session.source));
        assert!(analytics_date_bounds("2026-02-30", "").is_err());
        assert!(analytics_date_bounds("2026-12-31", "2026-01-01").is_err());
    }

    #[test]
    fn analytics_sample_filter_matches_all_constraints() {
        let app = app();
        let first = &app.all_messages[0];
        let mut messages = app.all_messages.clone();
        filter_sample(
            &mut messages,
            Some(first.source),
            Some(&first.session_id),
            Some(first.timestamp_ms),
            Some(first.timestamp_ms),
            &[first.kind],
        );
        assert!(!messages.is_empty());
        assert!(messages.iter().all(|m| m.source == first.source
            && m.session_id == first.session_id
            && m.timestamp_ms == first.timestamp_ms
            && m.kind == first.kind));
        let snapshot = backend::analyze_messages(&messages);
        assert_eq!(snapshot.overview.total_messages as usize, messages.len());
        assert_eq!(snapshot.time_distribution.total as usize, messages.len());
    }

    #[test]
    fn analytics_sample_annual_export_is_isolated_and_labelled() {
        let app = app();
        let dir =
            std::env::temp_dir().join(format!("mosu-analytics-export-{}", std::process::id()));
        let snapshot = backend::analyze_messages(&app.all_messages);
        let path = export_annual_report("2026", &snapshot, &dir, false, true).unwrap();
        assert_eq!(path.parent().unwrap(), dir.join("演示数据"));
        let html = std::fs::read_to_string(&path).unwrap();
        assert!(html.contains("演示数据 · 此报告基于内置样例"));
        assert!(!dir.join("mosu_annual_report_2026.html").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

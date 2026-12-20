use super::*;

impl MosuApp {
    fn sandbox_context(&self) -> backend::SandboxContext {
        // Cap both message count and length before making the model request.
        let history = self
            .bot_chat_log
            .iter()
            .skip(self.bot_chat_log.len().saturating_sub(12))
            .map(|(who, body, _)| {
                mosu_bot::ChatMessage::new(
                    if who == "对方" { "user" } else { "assistant" },
                    body.chars().take(1500).collect::<String>(),
                )
            })
            .collect();
        let profile = self
            .clone_profile
            .as_ref()
            .filter(|_| self.use_clone_context)
            .map(|p| p.profile.clone());
        backend::SandboxContext { history, profile }
    }
    fn reset_sandbox(&mut self) {
        self.bot_request.cancel();
        self.bot_error = None;
        self.bot_chat_log.clear();
        self.bot_draft_reply.clear();
        self.bot_check_result = None;
    }
    pub(super) fn update_bot(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::BotPersonaChanged(id) => {
                self.bot_request.cancel();
                self.bot_error = None;
                if id != self.bot_persona_id {
                    self.reset_sandbox();
                }
                self.bot_persona_id = id;
                self.run_bot_style_check();
            }
            Message::BotInputChanged(text) => {
                self.bot_request.cancel();
                self.bot_error = None;
                self.bot_input = text;
            }
            Message::BotDraftChanged(text) => {
                self.bot_request.cancel();
                self.bot_error = None;
                self.bot_draft_reply = text;
                self.run_bot_style_check();
            }
            Message::RunBotStyleCheck => {
                self.run_bot_style_check();
            }
            Message::SendBotTestMessage => {
                self.send_bot_test_message();
            }
            Message::ClearBotLog => {
                self.bot_request.cancel();
                self.bot_error = None;
                self.bot_chat_log.clear();
                self.status_banner = Some("分身调试记录已清空".to_string());
            }
            Message::AskBotLive => {
                if self.bot_request.is_running() {
                    return Task::none();
                }
                if self.bot_input.trim().is_empty() {
                    self.bot_error = Some("请先输入对方发来的消息。".into());
                    return Task::none();
                }

                self.bot_error = None;
                let base_url = self.llm_base_url.clone();
                let api_key = self.llm_api_key.clone();
                let model = self.bot_model_input.clone();
                let protocol = self.llm_protocol;
                let persona_id = self.bot_persona_id.clone();
                let query = self.bot_input.clone();
                let context = self.sandbox_context();
                return self.bot_request.perform(
                    backend::chat_bot_live_async(
                        base_url, api_key, model, protocol, persona_id, query, context,
                    ),
                    Message::BotLiveCompleted,
                );
            }
            Message::BotLiveCompleted(id, res) => {
                if !self.bot_request.finish(id) {
                    return Task::none();
                }
                match res {
                    Ok(reply) => {
                        self.bot_error = None;
                        let incoming = self.bot_input.trim().to_string();
                        if !incoming.is_empty() {
                            self.bot_chat_log.push(("对方".to_string(), incoming, true));
                        }
                        self.bot_draft_reply = reply.reply.clone();
                        self.bot_check_result = Some(CheckResult {
                            passed: reply.passed,
                            violations: reply.violations.clone(),
                            feedback: if reply.passed {
                                String::new()
                            } else {
                                reply.violations.join("；")
                            },
                        });
                        self.bot_chat_log
                            .push(("数字分身".to_string(), reply.reply, reply.passed));
                        self.status_banner = Some(if reply.passed {
                            "数字分身回复已生成并通过 AI 腔校验".to_string()
                        } else {
                            "数字分身回复已生成，但未通过 AI 腔校验".to_string()
                        });
                    }
                    Err(err) => {
                        self.status_banner = Some(format!("数字分身生成失败：{err}"));
                        self.bot_error = Some(err);
                    }
                }
            }
            Message::ToggleCloneContext if self.clone_profile.is_some() && !self.demo_mode => {
                self.reset_sandbox();
                self.use_clone_context = !self.use_clone_context;
            }
            Message::ToggleCloneContext => {}
            Message::PickCloneSession(source, id) => {
                if !self.demo_mode
                    && self
                        .sessions
                        .iter()
                        .any(|s| s.id == id && s.source == source)
                {
                    self.invalidate_clone_profile();
                    self.clone_session_id = id;
                    self.clone_session_source = Some(source);
                }
            }
            Message::UseCurrentCloneSession => {
                if let Some(key) = &self.selected_session {
                    self.clone_session_id = key.id.clone();
                    self.clone_session_source = Some(key.source);
                    self.invalidate_clone_profile();
                }
            }
            Message::CloneSessionChanged(value) => {
                self.invalidate_clone_profile();
                self.clone_session_source = None;
                self.clone_session_id = value;
            }
            Message::CloneStartChanged(value) => {
                self.invalidate_clone_profile();
                self.clone_start_date = value;
            }
            Message::CloneEndChanged(value) => {
                self.invalidate_clone_profile();
                self.clone_end_date = value;
            }
            Message::BuildCloneProfile => {
                if self.clone_request.is_running() || self.using_demo_fallback {
                    return Task::none();
                }
                let session_id = self.clone_session_id.trim().to_string();
                if session_id.is_empty() {
                    self.clone_error = Some("请填写要克隆的会话 ID。".to_string());
                    return Task::none();
                }
                let mut matches = self.sessions.iter().filter(|s| {
                    s.id == session_id
                        && self
                            .clone_session_source
                            .is_none_or(|source| source == s.source)
                });
                let Some(session) = matches.next() else {
                    self.clone_error = Some("会话 ID 不在当前索引中。".to_string());
                    return Task::none();
                };
                if matches.next().is_some() {
                    self.clone_error =
                        Some("两个来源都有此会话，请在聊天中选中后使用当前会话。".into());
                    return Task::none();
                }
                let source = session.source;
                let (start_ts_ms, end_ts_ms) =
                    match analytics_date_bounds(&self.clone_start_date, &self.clone_end_date) {
                        Ok(bounds) => bounds,
                        Err(error) => {
                            self.clone_error = Some(error);
                            return Task::none();
                        }
                    };

                self.invalidate_clone_profile();
                return self.clone_request.perform(
                    backend::build_clone_profile_async(
                        self.db_path.clone(),
                        session_id,
                        source,
                        start_ts_ms,
                        end_ts_ms,
                        self.llm_base_url.clone(),
                        self.llm_api_key.clone(),
                        self.clone_model_input.clone(),
                        self.llm_protocol,
                    ),
                    Message::CloneProfileReady,
                );
            }
            Message::CloneProfileReady(id, result) => {
                if !self.clone_request.finish(id) {
                    return Task::none();
                }
                match result {
                    Ok(profile) => {
                        self.clone_error = None;
                        self.status_banner = Some(format!(
                            "克隆画像已生成 · {} 条消息 / {} 个片段",
                            profile.message_count, profile.chunk_count
                        ));
                        self.clone_profile = Some(profile);
                    }
                    Err(error) => {
                        self.status_banner = Some(format!("克隆画像失败：{error}"));
                        self.clone_profile = None;
                        self.clone_error = Some(error);
                    }
                }
            }
            Message::RefreshPersonalWechat => {
                self.personal_wechat =
                    agent_wechat::status(&default_mosu_home().join("agent-wechat"));
            }
            Message::PausePersonalWechat(paused) => {
                let dir = default_mosu_home().join("agent-wechat");
                self.personal_wechat =
                    agent_wechat::set_paused(&dir, paused).and_then(|_| agent_wechat::status(&dir));
            }
            Message::RefreshChannelStatus => {
                let hb = PathBuf::from(&self.ilink_heartbeat_path);
                self.ilink_alive = is_alive(&hb, 60);
                let ts = Local::now().format("%H:%M:%S");
                self.dispatch_recent_logs.push(redact_secrets(
                    &format!("[{ts}] 通道自检完成: iLink alive={}", self.ilink_alive),
                    &[],
                ));
                if self.dispatch_recent_logs.len() > 20 {
                    let drop_n = self.dispatch_recent_logs.len() - 20;
                    self.dispatch_recent_logs.drain(0..drop_n);
                }
            }
            _ => unreachable!("invalid bot event"),
        }
        Task::none()
    }

    pub(super) fn invalidate_clone_profile(&mut self) {
        if self.use_clone_context {
            self.reset_sandbox();
            self.use_clone_context = false;
        }
        self.clone_request.cancel();
        self.clone_profile = None;
        self.clone_error = None;
    }

    /// Runs `mosu-bot::StyleChecker` against the current draft reply and selected persona.
    pub fn run_bot_style_check(&mut self) {
        let persona = if self.bot_persona_id == "listener" {
            Persona::default_listener()
        } else {
            Persona::default_mimic()
        };
        let checker = StyleChecker::from_persona(&persona);
        self.bot_check_result = (!self.bot_draft_reply.trim().is_empty())
            .then(|| checker.check(&self.bot_draft_reply, &[]));
    }

    fn send_bot_test_message(&mut self) {
        let incoming = self.bot_input.trim().to_string();
        let reply = self.bot_draft_reply.trim().to_string();
        if incoming.is_empty() && reply.is_empty() {
            return;
        }
        self.run_bot_style_check();
        let passed = self.bot_check_result.as_ref().is_some_and(|r| r.passed);
        if !incoming.is_empty() {
            self.bot_chat_log.push(("对方".to_string(), incoming, true));
        }
        if !reply.is_empty() {
            self.bot_chat_log
                .push(("数字分身".to_string(), reply, passed));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_bounds_history_and_isolates_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = MosuApp::with_paths(dir.path().join("empty.db"), dir.path().join("runs"));
        app.demo_mode = false;
        app.bot_chat_log = (0..18)
            .map(|i| {
                (
                    if i % 2 == 0 { "对方" } else { "数字分身" }.into(),
                    i.to_string(),
                    true,
                )
            })
            .collect();
        app.clone_profile = Some(backend::CloneProfileReport {
            profile: "简短".into(),
            chunk_count: 1,
            message_count: 8,
        });
        let chat = app.sandbox_context();
        assert_eq!(chat.history.len(), 12);
        assert_eq!(chat.history[0], mosu_bot::ChatMessage::user("6"));
        assert_eq!(chat.history[11], mosu_bot::ChatMessage::assistant("17"));
        assert!(chat.profile.is_none());
        let _ = app.update(Message::ToggleCloneContext);
        assert!(app.bot_chat_log.is_empty());
        assert_eq!(app.sandbox_context().profile.as_deref(), Some("简短"));
        app.bot_chat_log.push(("对方".into(), "old".into(), true));
        let _ = app.update(Message::BotPersonaChanged("listener".into()));
        assert!(app.bot_chat_log.is_empty());
        let _ = app.update(Message::CloneStartChanged("2026-01-01".into()));
        assert!(app.sandbox_context().profile.is_none());
    }
}

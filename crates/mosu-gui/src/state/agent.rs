use super::*;

impl MosuApp {
    pub(super) fn update_agent(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::AgentQuestionChanged(q) => self.set_agent_draft(q),
            Message::AgentDraftEdited(action) => {
                self.agent_draft_content.perform(action);
                self.agent_question = self.agent_draft_content.text();
                self.persist_agent_draft();
            }
            Message::NewAgentConversation => {
                let scope = Scope {
                    time_zone: Some(Local::now().offset().to_string()),
                    ..Scope::default()
                };
                match AiStore::open(self.ai_db_path()).and_then(|store| {
                    let conversation = store.create_conversation(&make_run_id(), "新会话")?;
                    store.set_scope(&conversation.id, &scope)?;
                    Ok(Conversation {
                        scope,
                        ..conversation
                    })
                }) {
                    Ok(conversation) => {
                        self.agent_conversations.insert(0, conversation.clone());
                        self.select_agent_conversation(conversation.id);
                    }
                    Err(error) => self.agent_error = Some(format!("创建会话失败：{error}")),
                }
            }
            Message::SelectAgentConversation(id) => self.select_agent_conversation(id),
            Message::ToggleAgentLegacyRuns => {
                self.agent_legacy_runs_open = !self.agent_legacy_runs_open;
            }
            Message::CloseAgentLegacyRun => self.agent_legacy_record = None,
            Message::ToggleAgentScopeEditor => {
                self.agent_scope_editor_open = !self.agent_scope_editor_open;
                if !self.agent_scope_editor_open {
                    self.reset_agent_scope_inputs();
                    self.agent_scope_error = None;
                }
            }
            Message::AgentScopeSourceChanged(source) => {
                self.agent_scope_source = source;
                if source == SourceFilter::All {
                    self.agent_scope_session_input.clear();
                }
            }
            Message::AgentScopeSessionChanged(value) => self.agent_scope_session_input = value,
            Message::AgentScopeStartChanged(value) => self.agent_scope_start_input = value,
            Message::AgentScopeEndChanged(value) => self.agent_scope_end_input = value,
            Message::ApplyAgentScope => self.apply_agent_scope(),
            Message::ClearAgentScopeDates => {
                self.agent_scope_start_input.clear();
                self.agent_scope_end_input.clear();
                self.apply_agent_scope();
            }
            Message::ClearAgentScope => {
                self.agent_scope_source = SourceFilter::All;
                self.agent_scope_session_input.clear();
                self.agent_scope_start_input.clear();
                self.agent_scope_end_input.clear();
                self.apply_agent_scope();
            }
            Message::AskAgent => match self.prepare_new_agent_turn() {
                Ok(request) => return self.launch_agent_request(request),
                Err(error) => self.agent_error = Some(error),
            },
            Message::RetryAgentTurn(turn_id) => match self.prepare_agent_retry(&turn_id) {
                Ok(request) => return self.launch_agent_request(request),
                Err(error) => self.agent_error = Some(error),
            },
            Message::ToggleAgentTurnDetail(turn_id) => {
                // Second click collapses; first click expands and lazily loads evidence.
                if !self.agent_turn_detail_open.remove(&turn_id) {
                    self.agent_turn_detail_open.insert(turn_id.clone());
                    if !self.agent_turn_runs.contains_key(&turn_id) {
                        match self.load_turn_evidence(&turn_id) {
                            Ok(record) => {
                                self.agent_turn_runs.insert(turn_id.clone(), record);
                                self.agent_turn_run_errors.remove(&turn_id);
                            }
                            Err(error) => {
                                self.agent_turn_run_errors.insert(turn_id.clone(), error);
                            }
                        }
                    }
                }
            }
            Message::StopAgent => {
                if let Some(cancellation) = &self.agent_cancel {
                    cancellation.cancel();
                    self.agent_stream_status = Some("正在停止实际模型请求…".to_string());
                } else {
                    self.agent_loading = false;
                    self.agent_stream_status = Some("已停止：当前没有正在运行的轮次".to_string());
                }
            }
            Message::AgentStreamUpdate(update) => {
                let matches_execution = self
                    .agent_executions
                    .get(&update.conversation_id)
                    .is_some_and(|(turn_id, generation, _)| {
                        turn_id == &update.turn_id && *generation == update.generation
                    });
                if !matches_execution {
                    return Task::none();
                }
                let is_current = update.conversation_id == self.agent_conversation_id;
                match update.event {
                    AgentStreamEvent::TextDelta(delta) if is_current => {
                        self.agent_answer.push_str(&delta);
                        if let Some(turn) = self
                            .agent_turns
                            .iter_mut()
                            .find(|turn| turn.id == update.turn_id)
                        {
                            turn.assistant_text.push_str(&delta);
                        }
                    }
                    AgentStreamEvent::ReasoningDelta(delta) if is_current => {
                        self.agent_reasoning.push_str(&delta)
                    }
                    AgentStreamEvent::Progress(progress) if is_current => {
                        self.agent_stream_status = Some(progress)
                    }
                    AgentStreamEvent::TaskProgress(task) => {
                        if is_current {
                            self.agent_active_task = Some(*task);
                        }
                    }
                    AgentStreamEvent::Completed(result) => {
                        self.agent_executions.remove(&update.conversation_id);
                        if is_current {
                            self.agent_cancel = None;
                            self.agent_active_turn = None;
                            self.agent_loading = false;
                        }
                        match *result {
                            Ok(record) => {
                                if record.status == mosu_agent::RunStatus::Completed {
                                    let candidate = format!(
                                        "问题: {}\n结论: {}",
                                        record.question,
                                        record.answer.chars().take(800).collect::<String>()
                                    );
                                    if let Ok(store) = AiStore::open(self.ai_db_path()) {
                                        let _ = store.add_memory_candidate(
                                            &update.conversation_id,
                                            &candidate,
                                            "agent-auto",
                                        );
                                    }
                                }
                                if is_current {
                                    self.agent_error = record.error.clone();
                                    self.agent_stream_status = Some(match record.status {
                                        mosu_agent::RunStatus::Cancelled => {
                                            "已停止生成".to_string()
                                        }
                                        mosu_agent::RunStatus::Failed => {
                                            "本轮失败，可手动重试".to_string()
                                        }
                                        _ => "本轮已完成".to_string(),
                                    });
                                    self.apply_run_record(record);
                                }
                                self.run_summaries =
                                    RunStore::new(&self.runs_dir).list(20).unwrap_or_default();
                                if is_current {
                                    self.refresh_agent_turns();
                                }
                                let _ = self.update(Message::RefreshMemories);
                            }
                            Err(error) if is_current => {
                                self.agent_error = Some(error);
                                self.agent_stream_status = Some("本轮失败，可手动重试".to_string());
                                self.refresh_agent_turns();
                            }
                            Err(_) => {}
                        }
                    }
                    _ => {}
                }
            }
            Message::ExportSelectedAgentRun => {
                let run_id = self
                    .selected_run_id
                    .clone()
                    .or_else(|| self.run_summaries.first().map(|summary| summary.id.clone()));
                let Some(run_id) = run_id else {
                    self.agent_export_status =
                        Some("没有可导出的运行记录；请先完成一次运行。".to_string());
                    self.status_banner = Some("没有可导出的运行记录".to_string());
                    return Task::none();
                };
                match RunStore::new(&self.runs_dir).load(&run_id) {
                    Ok(Some(record)) => {
                        let out_dir = default_mosu_home().join("exports");
                        match backend::export_run_markdown(&record, &out_dir, self.demo_mode) {
                            Ok(_) => {
                                let message = if self.demo_mode {
                                    "运行记录 Markdown 已导出到导出目录（脱敏版）".to_string()
                                } else {
                                    "运行记录 Markdown 已导出到导出目录".to_string()
                                };
                                self.agent_export_status = Some(message.clone());
                                self.status_banner = Some(message);
                            }
                            Err(error) => {
                                let message = if self.demo_mode {
                                    "运行记录导出失败（演示脱敏已隐藏详情）".to_string()
                                } else {
                                    format!("运行记录导出失败：{error}")
                                };
                                self.agent_export_status = Some(message.clone());
                                self.status_banner = Some(message);
                            }
                        }
                    }
                    Ok(None) => {
                        self.agent_export_status = Some(format!("未找到运行记录: {run_id}"));
                        self.status_banner = Some("未找到所选运行记录".to_string());
                    }
                    Err(error) => {
                        self.agent_export_status = Some(format!("读取运行记录失败: {error}"));
                        self.status_banner = Some("读取运行记录失败".to_string());
                    }
                }
            }
            Message::SqlInputChanged(sql) => {
                self.invalidate_sql();
                self.sql_input = sql;
            }
            Message::SelectSqlPreset(sql) => {
                self.sql_input = sql;
                return self.execute_readonly_sql();
            }
            Message::ExecuteSql => {
                return self.execute_readonly_sql();
            }
            Message::SqlCompleted(id, result) => {
                if !self.sql_request.finish(id) {
                    return Task::none();
                }
                match result {
                    Ok(data) => self.sql_result = Some(data),
                    Err(error) => self.sql_error = Some(error),
                }
            }
            Message::LoadRunRecord(run_id) => {
                if self.agent_loading {
                    let _ = self.update(Message::StopAgent);
                }
                self.agent_stream_status = None;
                self.agent_reasoning.clear();
                self.agent_error = None;
                self.load_run_record(&run_id);
            }
            Message::AgentPermissionChanged(mode) => {
                self.pending_agent_action = None;
                self.approved_action_scopes.clear();
                self.agent_permission_mode = mode;
                self.agent_action_status = Some(format!(
                    "权限已切换为「{}」；聊天发送不会写入统一消息索引。",
                    mode.label()
                ));
            }
            Message::AgentActionChannelChanged(channel) => {
                self.agent_action_channel = channel;
                self.pending_agent_action = None;
            }
            Message::AgentActionMediaKindChanged(kind) => {
                self.agent_action_media_kind = kind;
                self.pending_agent_action = None;
            }
            Message::AgentActionTargetChanged(value) => {
                self.agent_action_target = value;
                self.pending_agent_action = None;
            }
            Message::AgentActionTextChanged(value) => {
                self.agent_action_text = value;
                self.pending_agent_action = None;
            }
            Message::AgentActionMediaPathChanged(value) => {
                self.agent_action_media_path = value;
                self.pending_agent_action = None;
            }
            Message::OneBotUrlChanged(value) => {
                self.pending_agent_action = None;
                self.approved_action_scopes.clear();
                self.onebot_ws_url = value;
            }
            Message::OneBotTokenChanged(value) => {
                self.pending_agent_action = None;
                self.approved_action_scopes.clear();
                self.onebot_access_token = value;
            }
            Message::PrepareAgentAction => {
                if self.agent_action_loading {
                    return Task::none();
                }
                let request = backend::AgentActionRequest {
                    channel: self.agent_action_channel,
                    target: self.agent_action_target.clone(),
                    text: self.agent_action_text.clone(),
                    media_path: non_empty_opt(&self.agent_action_media_path),
                    media_kind: self.agent_action_media_kind,
                    onebot: backend::GuiOneBotConfig {
                        ws_url: self.onebot_ws_url.clone(),
                        access_token: self.onebot_access_token.clone(),
                        self_id: self.onebot_self_id.clone(),
                    },
                    state_dir: default_mosu_home().join("ilink"),
                };
                if request.target.trim().is_empty() {
                    self.agent_action_status = Some("请填写动作目标。".to_string());
                    return Task::none();
                }
                let scope = agent_action_scope(&request);
                let approved = self.agent_permission_mode == AgentPermissionMode::FullAllow
                    || (self.agent_permission_mode == AgentPermissionMode::SessionAllow
                        && self.approved_action_scopes.contains(&scope));
                if approved {
                    return self.execute_agent_action(request);
                }
                let media = request
                    .media_path
                    .as_deref()
                    .map(|path| {
                        let size = std::fs::metadata(path)
                            .map(|meta| format!("{} bytes", meta.len()))
                            .unwrap_or_else(|_| "文件不可读".to_string());
                        format!(" · {} {}", request.media_kind.label(), size)
                    })
                    .unwrap_or_default();
                self.agent_action_status = Some(format!(
                    "待确认: {} → {}{} · 正文 {} 字。确认后才会执行。",
                    request.channel.label(),
                    request.target,
                    media,
                    request.text.chars().count()
                ));
                self.pending_agent_action = Some(request);
            }
            Message::ConfirmAgentAction => {
                let Some(request) = self.pending_agent_action.take() else {
                    return Task::none();
                };
                let scope = agent_action_scope(&request);
                if self.agent_permission_mode == AgentPermissionMode::SessionAllow {
                    self.approved_action_scopes.insert(scope);
                }
                return self.execute_agent_action(request);
            }
            Message::CancelAgentAction => {
                self.pending_agent_action = None;
                self.agent_action_status = Some("动作已取消。".to_string());
            }
            Message::AgentActionCompleted(result) => {
                self.agent_action_loading = false;
                match result {
                    Ok(message) => {
                        self.agent_action_status = Some(message.clone());
                        self.agent_action_audit.push(format!(
                            "{} · {}",
                            Local::now().format("%Y-%m-%d %H:%M:%S"),
                            message
                        ));
                    }
                    Err(error) => {
                        self.agent_action_status = Some(format!("动作失败: {error}"));
                        self.agent_action_audit.push(format!(
                            "{} · 失败: {}",
                            Local::now().format("%Y-%m-%d %H:%M:%S"),
                            error
                        ));
                    }
                }
            }
            Message::MemoryInputChanged(value) => {
                self.memory_input = value;
            }
            Message::RefreshMemories => {
                match AiStore::open(backend::mosu_home().join("ai.db"))
                    .and_then(|store| store.list_memory_candidates(true))
                {
                    Ok(candidates) => {
                        self.memory_candidates = candidates;
                        self.memory_status = Some("记忆列表已刷新".to_string());
                    }
                    Err(error) => {
                        self.memory_status = Some(format!("刷新记忆失败: {error}"));
                    }
                }
            }
            Message::AddMemoryCandidate => {
                let content = self.memory_input.trim();
                if content.is_empty() {
                    self.memory_status = Some("记忆候选不能为空".to_string());
                    return Task::none();
                }
                match AiStore::open(backend::mosu_home().join("ai.db"))
                    .and_then(|store| store.add_memory_candidate("agent-main", content, "manual"))
                {
                    Ok(_) => {
                        self.memory_input.clear();
                        self.memory_status =
                            Some("候选记忆已保存，需确认后才会进入长期记忆".to_string());
                        let _ = self.update(Message::RefreshMemories);
                    }
                    Err(error) => {
                        self.memory_status = Some(format!("保存候选记忆失败: {error}"));
                    }
                }
            }
            Message::ApproveMemory(id) => {
                match AiStore::open(backend::mosu_home().join("ai.db"))
                    .and_then(|store| store.approve_memory(id))
                {
                    Ok(()) => {
                        self.memory_status = Some("记忆候选已确认并写入长期记忆".to_string());
                        let _ = self.update(Message::RefreshMemories);
                    }
                    Err(error) => {
                        self.memory_status = Some(format!("确认记忆失败: {error}"));
                    }
                }
            }
            Message::DeleteMemoryCandidate(id) => {
                match AiStore::open(backend::mosu_home().join("ai.db"))
                    .and_then(|store| store.delete_memory_candidate(id))
                {
                    Ok(()) => {
                        self.memory_status = Some("记忆候选已删除".to_string());
                        let _ = self.update(Message::RefreshMemories);
                    }
                    Err(error) => {
                        self.memory_status = Some(format!("删除记忆失败: {error}"));
                    }
                }
            }
            Message::ClearMemories => {
                match AiStore::open(backend::mosu_home().join("ai.db"))
                    .and_then(|store| store.clear_memories())
                {
                    Ok(()) => {
                        self.memory_candidates.clear();
                        self.memory_status = Some("全部长期记忆与候选已清空".to_string());
                    }
                    Err(error) => {
                        self.memory_status = Some(format!("清空记忆失败: {error}"));
                    }
                }
            }
            _ => unreachable!("invalid agent event"),
        }
        Task::none()
    }

    fn execute_agent_action(&mut self, request: backend::AgentActionRequest) -> Task<Message> {
        self.agent_action_loading = true;
        self.agent_action_status = Some(format!(
            "正在通过 {} 向 {} 执行动作...",
            request.channel.label(),
            request.target
        ));
        Task::perform(
            backend::execute_agent_action_async(request),
            Message::AgentActionCompleted,
        )
    }

    pub(super) fn invalidate_sql(&mut self) {
        self.sql_request.cancel();
        self.sql_error = None;
        self.sql_result = None;
    }

    fn execute_readonly_sql(&mut self) -> Task<Message> {
        self.invalidate_sql();
        let sql = self.sql_input.trim();
        if sql.is_empty() {
            self.sql_error = Some("请输入只读 SQL 查询语句。".into());
            return Task::none();
        }
        let sessions = if self.using_demo_fallback {
            self.sessions.clone()
        } else {
            Vec::new()
        };
        let query = self.archive().query(sql.to_string(), sessions);
        self.sql_request.perform(query, Message::SqlCompleted)
    }

    fn load_run_record(&mut self, run_id: &str) {
        let store = RunStore::new(&self.runs_dir);
        match store.load(run_id) {
            Ok(Some(rec)) => {
                self.agent_legacy_record = Some(Box::new(rec.clone()));
                self.apply_run_record(rec);
            }
            Ok(None) => {
                self.status_banner = Some(format!("未找到运行记录: {run_id}"));
            }
            Err(err) => {
                self.status_banner = Some(format!("读取运行记录失败: {err}"));
            }
        }
    }

    pub(super) fn apply_run_record(&mut self, rec: RunRecord) {
        self.selected_run_id = Some(rec.id);
        self.agent_submitted_question = rec.question;
        self.agent_answer = rec.answer;
        self.branch_tree = rec.branches;
        self.number_audit = rec.number_audit;
        self.contract_report = Some(rec.contract);
    }
}

use super::*;

impl MosuApp {
    pub(super) fn update_chat(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MediaResolved {
                request,
                key,
                result,
            } => {
                let batch = if key.moment_index.is_some() {
                    &mut self.moment_images
                } else {
                    &mut self.chat_images
                };
                batch.resolve(request, key, result);
            }
            Message::BuiltinEmojisLoaded(items) => {
                for (name, result) in items {
                    self.builtin_emoji_loading.remove(&name);
                    match result {
                        Ok(bytes) => {
                            self.builtin_emoji_errors.remove(&name);
                            self.builtin_emoji_cache
                                .insert(name, iced::widget::image::Handle::from_bytes(bytes));
                        }
                        Err(error) => {
                            self.builtin_emoji_errors.insert(name, error);
                        }
                    }
                }
            }
            Message::SelectMessageContext(message_id) => {
                self.invalidate_reply();
                self.selected_message_id = Some(message_id);
                self.show_session_details = true;
            }
            Message::ClearMessageContext => {
                self.invalidate_reply();
                self.selected_message_id = None;
            }
            Message::ToggleMessageSelectionMode => {
                self.message_selection_mode = !self.message_selection_mode;
                if !self.message_selection_mode {
                    self.selected_message_ids.clear();
                }
            }
            Message::ToggleMessageSelected(message_id) => {
                if !self.selected_message_ids.remove(&message_id) {
                    self.selected_message_ids.insert(message_id);
                }
            }
            Message::CopyMessage(message_id) => {
                if let Some(message) = self.session_messages.iter().find(|m| m.id == message_id) {
                    self.status_banner = Some("消息正文已复制".to_string());
                    return demo::copy(demo::Clipboard::Text(&message.content), self.demo_mode);
                }
            }
            Message::CopySelectedMessages => {
                if self.selected_message_ids.is_empty() {
                    self.status_banner = Some("请先勾选需要复制的消息".to_string());
                    return Task::none();
                }
                let text = self
                    .session_messages
                    .iter()
                    .filter(|m| self.selected_message_ids.contains(&m.id))
                    .map(|m| {
                        format!(
                            "{} {}: {}",
                            format_timestamp_ms(m.timestamp_ms),
                            m.sender_name,
                            m.content
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.status_banner =
                    Some(format!("已复制 {} 条消息", self.selected_message_ids.len()));
                return demo::copy(demo::Clipboard::Text(&text), self.demo_mode);
            }
            Message::ToggleSessionDetails => {
                self.show_session_details = !self.show_session_details;
            }
            Message::OpenMediaPreview(message_id) => {
                let Some(message) = self.session_messages.iter().find(|m| m.id == message_id)
                else {
                    return Task::none();
                };
                let Some(media) = message.media.as_ref() else {
                    return Task::none();
                };
                self.media_preview = Some(MediaPreview {
                    key: MediaKey::chat(message),
                    kind: media.kind,
                    caption: message.content.clone(),
                });
                return self.open_window(WindowKind::Media);
            }
            Message::OpenMediaExternal(message_id) => {
                let Some(message) = self.session_messages.iter().find(|m| m.id == message_id)
                else {
                    return Task::none();
                };
                let Some(media) = message.media.clone() else {
                    self.media_external_status = Some("该消息没有可打开的媒体引用".to_string());
                    return Task::none();
                };
                self.media_external_status = Some("正在解密并交给系统媒体播放器...".to_string());

                return self.media_external_request.perform(
                    backend::open_media_external_async(message.source, media, message.id.clone()),
                    Message::MediaExternalOpened,
                );
            }
            Message::MediaExternalOpened(request, result) => {
                if !self.media_external_request.finish(request) {
                    return Task::none();
                }
                self.media_external_status = Some(match result {
                    Ok(path) => format!("已交给系统打开: {path}"),
                    Err(error) => format!("系统打开失败: {error}"),
                });
            }
            Message::PlayVoice(message_id) => {
                let Some(message) = self.session_messages.iter().find(|m| m.id == message_id)
                else {
                    return Task::none();
                };
                let Some(media) = message.media.clone() else {
                    return Task::none();
                };
                let source = message.source;
                self.voice_playing_id = Some(message_id);
                self.voice_status = Some("正在解码 SILK 语音…".to_string());

                return self.voice_request.perform(
                    backend::play_voice_message_async(source, media),
                    Message::VoicePlayed,
                );
            }
            Message::VoicePlayed(request, result) => {
                if !self.voice_request.finish(request) {
                    return Task::none();
                }
                self.voice_playing_id = None;
                match result {
                    Ok(duration_ms) => {
                        self.voice_status = Some(format!("语音播放完成（{duration_ms} ms）"));
                    }
                    Err(error) => {
                        self.voice_status = Some(format!("语音播放失败: {error}"));
                    }
                }
            }
            Message::ReplyStyleChanged(style) => {
                if style != self.reply_style {
                    self.invalidate_reply();
                }
                self.reply_style = style;
            }
            Message::GenerateReplySuggestions => {
                let Some(SessionKey {
                    id: session_id,
                    source,
                }) = self.selected_session.clone()
                else {
                    self.reply_error = Some("请先选择一个会话。".to_string());
                    return Task::none();
                };
                if self.reply_request.is_running() || self.using_demo_fallback {
                    return Task::none();
                }

                self.reply_error = None;
                return self.reply_request.perform(
                    backend::suggest_replies_async(
                        self.db_path.clone(),
                        session_id,
                        source,
                        self.selected_message_id.clone(),
                        self.reply_style.clone(),
                        self.llm_base_url.clone(),
                        self.llm_api_key.clone(),
                        self.reply_model_input.clone(),
                        self.llm_protocol,
                    ),
                    Message::ReplySuggestionsReady,
                );
            }
            Message::ReplySuggestionsReady(request, result) => {
                if !self.reply_request.finish(request) {
                    return Task::none();
                }
                match result {
                    Ok(suggestions) => {
                        self.reply_error = None;
                        self.reply_suggestions = suggestions;
                    }
                    Err(error) => {
                        self.reply_suggestions.clear();
                        self.reply_error = Some(error);
                    }
                }
            }
            Message::UseReplySuggestion(suggestion) => {
                self.reply_draft = suggestion.clone();
                self.reply_panel_open = false;
                self.status_banner = Some("AI 回复草稿已填入，不会自动发送".to_string());
            }
            Message::ReplyDraftChanged(value) => {
                self.reply_draft = value;
            }
            Message::CopyReplyDraft => {
                if self.reply_draft.trim().is_empty() {
                    self.status_banner = Some("回复草稿为空".to_string());
                    return Task::none();
                }
                self.status_banner = Some("回复草稿已复制".to_string());
                return demo::copy(demo::Clipboard::Text(&self.reply_draft), self.demo_mode);
            }
            Message::ClearReplyDraft => {
                if self.reply_draft.is_empty() {
                    self.status_banner = Some("回复草稿已经是空的".to_string());
                } else {
                    self.reply_draft.clear();
                    self.status_banner = Some("回复草稿已清空".to_string());
                }
            }
            _ => unreachable!("invalid chat event"),
        }
        Task::none()
    }

    pub(super) fn invalidate_reply(&mut self) {
        self.reply_request.cancel();
        self.reply_suggestions.clear();
        self.reply_error = None;
    }

    pub(super) fn queue_media_tasks(&mut self) -> Task<Message> {
        if self.demo_mode || self.using_demo_fallback {
            return Task::none();
        }
        let images = self.session_messages.iter().filter_map(|message| {
            message
                .media
                .clone()
                .map(|media| (MediaKey::chat(message), media))
        });
        let image_task = self.chat_images.load(images);
        let mut pending_builtin = Vec::new();
        for message in &self.session_messages {
            // Built-in WeChat emoji tiles are referenced as `[礼物]` etc. in text.
            if message.source != SourceKind::WeChat {
                continue;
            }
            for name in builtin_emoji_tokens(&message.content) {
                if self.builtin_emoji_cache.contains_key(&name)
                    || self.builtin_emoji_loading.contains(&name)
                    || self.builtin_emoji_errors.contains_key(&name)
                {
                    continue;
                }
                self.builtin_emoji_loading.insert(name.clone());
                pending_builtin.push(name);
            }
        }
        if pending_builtin.is_empty() {
            return image_task;
        }
        Task::batch([
            image_task,
            Task::perform(
                backend::resolve_builtin_emoticons_async(pending_builtin),
                Message::BuiltinEmojisLoaded,
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_only_wechat_message_schedules_emoji_task_and_settles_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let mut app = MosuApp::with_paths(tmp.path().join("index.db"), tmp.path().join("runs"));
        let mut message = build_sample_snapshot().all_messages.remove(0);
        message.source = SourceKind::WeChat;
        message.content = "[旺柴][旺柴][图片]".into();
        message.media = None;
        app.using_demo_fallback = false;
        app.demo_mode = false;
        app.session_messages = vec![message];
        // Inspect the scheduled effect without polling the real WeChat resolver.
        assert!(iced_runtime::task::into_stream(app.queue_media_tasks()).is_some());
        assert_eq!(
            app.builtin_emoji_loading,
            HashSet::from(["旺柴".to_owned()])
        );
        assert!(iced_runtime::task::into_stream(app.queue_media_tasks()).is_none());
        let _ = app.update(Message::BuiltinEmojisLoaded(vec![(
            "旺柴".into(),
            Err("uncached".into()),
        )]));
        assert!(app.builtin_emoji_loading.is_empty());
        assert_eq!(app.builtin_emoji_errors["旺柴"], "uncached");
        app.session_messages[0].source = SourceKind::QqNt;
        app.session_messages[0].content = "[礼物]".into();
        assert!(iced_runtime::task::into_stream(app.queue_media_tasks()).is_none());
    }
}

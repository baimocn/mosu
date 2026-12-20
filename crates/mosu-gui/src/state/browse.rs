use super::*;
use backend::{SessionMessagePage, SessionPageKind};
use iced::widget::scrollable;

const MAX_BROWSE_MESSAGES: usize = 600;
const SESSION_LIST_PAGE_SIZE: usize = 100;
const CONTEXT_BEFORE: usize = 4;
const CONTEXT_AFTER: usize = 19;

/// Identifies a conversation even when two sources reuse the same ID.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionKey {
    pub id: String,
    pub source: SourceKind,
}

impl SessionKey {
    fn from_session(session: &Session) -> Self {
        Self {
            id: session.id.clone(),
            source: session.source,
        }
    }

    fn matches(&self, id: &str, source: SourceKind) -> bool {
        self.id == id && self.source == source
    }
}

enum PageQuery {
    Latest,
    Older { timestamp_ms: i64, id: String },
    Context(String),
    Date { start_ms: i64, end_ms: i64 },
}

impl MosuApp {
    pub(super) fn update_browse(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::OpenRecentSession { session_id, source } => {
                self.active_tab = NavTab::Browse;
                return self.open_session(SessionKey {
                    id: session_id,
                    source,
                });
            }
            Message::BrowseSourceChanged(filter) => {
                self.browse_source = filter;
                return self.apply_browse_filters();
            }
            Message::SessionFilterChanged(text) => {
                self.session_filter = text;
                return self.apply_browse_filters();
            }
            Message::ToggleShowEmptySessions => {
                self.show_empty_sessions = !self.show_empty_sessions;
                return self.apply_browse_filters();
            }
            Message::MoreSessions => {
                self.session_list_limit = self
                    .session_list_limit
                    .saturating_add(SESSION_LIST_PAGE_SIZE);
            }
            Message::SelectSession { session_id, source } => {
                return self.open_session(SessionKey {
                    id: session_id,
                    source,
                });
            }
            Message::LoadMoreMessages if self.can_load_older_messages() => {
                let oldest = &self.session_messages[0];
                return self.request_session_page(PageQuery::Older {
                    timestamp_ms: oldest.timestamp_ms,
                    id: oldest.id.clone(),
                });
            }
            Message::LoadMoreMessages => {}
            Message::JumpDateChanged(value) => self.jump_date_input = value,
            Message::JumpToDate => {
                if self.selected_session.is_none() {
                    return Task::none();
                }
                match date_bounds(&self.jump_date_input) {
                    Ok((start_ms, end_ms)) => {
                        self.highlighted_message_id = None;
                        return self.request_session_page(PageQuery::Date { start_ms, end_ms });
                    }
                    Err(error) => self.session_messages_error = Some(error.into()),
                }
            }
            Message::SessionMessagesLoaded(request, page) => {
                return self.apply_session_page(request, *page);
            }
            Message::SessionMessagesLoadFailed(request, error) => {
                if request == self.browse_request && self.session_messages_loading {
                    self.session_messages_loading = false;
                    self.session_messages_error = Some(error);
                }
            }
            Message::OpenAgentEvidence {
                session_id,
                source,
                message_id,
            } => {
                self.active_tab = NavTab::Browse;
                self.layout.drawer_open = false;
                self.set_browse_selection(Some(SessionKey {
                    id: session_id,
                    source,
                }));
                self.highlighted_message_id = Some(message_id.clone());
                return self.request_session_page(PageQuery::Context(message_id));
            }
            Message::OpenSearchHit(hit) => {
                let message = hit.message;
                self.active_tab = NavTab::Browse;
                self.set_browse_selection(Some(SessionKey {
                    id: message.session_id,
                    source: message.source,
                }));
                self.highlighted_message_id = Some(message.id.clone());
                return self.request_session_page(PageQuery::Context(message.id));
            }
            _ => unreachable!("invalid browse event"),
        }
        Task::none()
    }

    /// Reconcile the selection against the new snapshot and reload its latest page.
    pub(super) fn reload_selection(&mut self) -> Task<Message> {
        self.set_browse_selection(self.visible_selection());
        self.request_session_page(PageQuery::Latest)
    }

    pub(super) fn apply_browse_filters(&mut self) -> Task<Message> {
        self.session_list_limit = SESSION_LIST_PAGE_SIZE;
        let scroll = iced::widget::operation::snap_to(
            Self::session_list_scroll_id(),
            scrollable::RelativeOffset::START,
        );
        let selection = self.visible_selection();
        if selection == self.selected_session {
            return scroll;
        }
        self.set_browse_selection(selection);
        Task::batch([scroll, self.request_session_page(PageQuery::Latest)])
    }

    fn visible_selection(&self) -> Option<SessionKey> {
        let mut sessions = self.filtered_sessions();
        let first = sessions.next()?;
        if let Some(key) = &self.selected_session
            && (key.matches(&first.id, first.source)
                || sessions.any(|session| key.matches(&session.id, session.source)))
        {
            return Some(key.clone());
        }
        Some(SessionKey::from_session(first))
    }

    fn open_session(&mut self, key: SessionKey) -> Task<Message> {
        if !self.sessions.iter().any(|s| key.matches(&s.id, s.source)) {
            return Task::none();
        }
        self.set_browse_selection(Some(key));
        self.request_session_page(PageQuery::Latest)
    }

    fn set_browse_selection(&mut self, selection: Option<SessionKey>) {
        if self.selected_session != selection {
            self.reply_draft.clear();
            self.selected_session = selection;
        }
        self.reset_session_stream();
    }

    fn request_session_page(&mut self, query: PageQuery) -> Task<Message> {
        let Some(key) = self.selected_session.clone() else {
            return Task::none();
        };
        self.browse_request = self.browse_request.wrapping_add(1);
        let request = self.browse_request;
        self.session_messages_loading = true;
        self.session_messages_error = None;

        if self.using_demo_fallback {
            let page = sample_session_page(&self.all_messages, key, query);
            return self.apply_session_page(request, page);
        }

        Task::perform(
            load_index_page(self.db_path.clone(), key, query),
            move |result| match result {
                Ok(page) => Message::SessionMessagesLoaded(request, Box::new(page)),
                Err(error) => Message::SessionMessagesLoadFailed(request, error),
            },
        )
    }

    fn apply_session_page(&mut self, request: u64, page: SessionMessagePage) -> Task<Message> {
        if request != self.browse_request
            || !self.session_messages_loading
            || !self
                .selected_session
                .as_ref()
                .is_some_and(|key| key.matches(&page.session_id, page.source))
        {
            return Task::none();
        }
        self.session_messages_loading = false;
        self.session_messages_error = None;
        self.session_message_total = page.total;

        let scroll_task = match page.kind {
            SessionPageKind::Older => {
                if page.messages.len() < self.message_page_limit {
                    self.message_page_limit = 0;
                }
                if page.messages.is_empty() {
                    return Task::none();
                }

                let mut messages = page.messages;
                messages.append(&mut self.session_messages);
                let mut seen = HashSet::new();
                messages.retain(|message| seen.insert(message.id.clone()));
                if messages.len() > MAX_BROWSE_MESSAGES {
                    messages.truncate(MAX_BROWSE_MESSAGES);
                    let visible: HashSet<_> = messages.iter().map(|m| &m.id).collect();
                    self.selected_message_ids.retain(|id| visible.contains(id));
                    if self
                        .selected_message_id
                        .as_ref()
                        .is_some_and(|id| !visible.contains(id))
                    {
                        self.invalidate_reply();
                        self.selected_message_id = None;
                    }
                }
                if messages.len() >= page.total {
                    self.message_page_limit = 0;
                }
                self.session_messages = messages;
                iced::widget::operation::snap_to(
                    Self::browse_scroll_id(),
                    scrollable::RelativeOffset::END,
                )
            }
            SessionPageKind::Latest | SessionPageKind::Context => {
                // A zero limit means the older stream has been exhausted.
                self.message_page_limit = if page.messages.len() < page.total {
                    DEFAULT_BROWSE_PAGE_SIZE
                } else {
                    0
                };
                self.session_messages = page.messages;
                self.clear_message_selection();
                // Offsets are relative to the stream's bottom anchor.
                let offset = if page.kind == SessionPageKind::Latest {
                    scrollable::RelativeOffset::START
                } else {
                    scrollable::RelativeOffset::END
                };
                iced::widget::operation::snap_to(Self::browse_scroll_id(), offset)
            }
        };
        if self.highlighted_message_id.as_ref().is_some_and(|id| {
            !self
                .session_messages
                .iter()
                .any(|message| message.id == *id)
        }) {
            self.highlighted_message_id = None;
            self.session_messages_error =
                Some("当前索引中找不到这条原文，请检查数据源或重新同步。".into());
        }
        let media_task = self.queue_media_tasks();
        Task::batch([scroll_task, media_task])
    }

    /// Whether the displayed window has a cursor from which to request earlier messages.
    pub(crate) fn can_load_older_messages(&self) -> bool {
        self.selected_session.is_some()
            && !self.session_messages_loading
            && self.message_page_limit > 0
            && !self.session_messages.is_empty()
    }

    /// Iterates matching sessions in list order without building a full list of rows.
    fn filtered_sessions(&self) -> impl Iterator<Item = &Session> {
        let needle = self.session_filter.trim().to_lowercase();
        self.sessions
            .iter()
            .filter(move |session| self.matches_session_filters(session, &needle))
    }

    fn matches_session_filters(&self, session: &Session, needle: &str) -> bool {
        self.browse_source
            .as_source_kind()
            .is_none_or(|source| session.source == source)
            && match self.library.filter {
                library::Filter::All => true,
                library::Filter::Groups => session.kind == SessionKind::Group,
                library::Filter::Friends => session.kind == SessionKind::Direct,
                library::Filter::Pinned => session.is_pinned,
                library::Filter::Unread => session.unread_count > 0,
            }
            && (self.show_empty_sessions
                || (session.message_count > 0 && !is_system_session(session)))
            && (needle.is_empty()
                || session.title.to_lowercase().contains(needle)
                || session.id.to_lowercase().contains(needle))
    }

    pub(crate) fn session_matches_browse_filters(&self, session: &Session) -> bool {
        self.matches_session_filters(session, &self.session_filter.trim().to_lowercase())
    }

    /// Returns display rows and the total number of matching sessions.
    pub(crate) fn session_list_page(&self) -> (Vec<&Session>, usize) {
        let limit = self.session_list_limit;
        let mut rows = Vec::new();
        let mut total = 0;
        let mut selected_after_page = None;
        for session in self.filtered_sessions() {
            total += 1;
            if rows.len() < limit {
                rows.push(session);
            } else if self
                .selected_session
                .as_ref()
                .is_some_and(|key| key.matches(&session.id, session.source))
            {
                selected_after_page = Some(session);
            }
        }
        // Keep the active matching session in view without growing the page.
        if let Some(selected) = selected_after_page
            && rows.pop().is_some()
        {
            rows.insert(0, selected);
        }
        (rows, total)
    }

    fn clear_message_selection(&mut self) {
        self.invalidate_reply();
        self.selected_message_id = None;
        self.selected_message_ids.clear();
        self.message_selection_mode = false;
    }

    fn reset_session_stream(&mut self) {
        self.browse_request = self.browse_request.wrapping_add(1);
        self.session_messages.clear();
        self.session_message_total = 0;
        self.session_messages_error = None;
        self.session_messages_loading = false;
        self.message_page_limit = 0;
        self.highlighted_message_id = None;
        self.clear_message_selection();
        self.media_preview = None;
        self.media_external_status = None;
        self.voice_playing_id = None;
        self.voice_status = None;
        self.chat_images.clear();
        self.voice_request.cancel();
        self.media_external_request.cancel();
        self.reply_panel_open = false;
        self.message_menu_open = false;
        self.show_session_details = false;
    }

    pub(crate) fn session_list_scroll_id() -> iced::widget::Id {
        iced::widget::Id::new("mosu-browse-sessions")
    }

    pub(crate) fn browse_scroll_id() -> iced::widget::Id {
        iced::widget::Id::new("mosu-browse-stream")
    }
}

fn date_bounds(input: &str) -> Result<(i64, i64), &'static str> {
    let date = chrono::NaiveDate::parse_from_str(input.trim(), "%Y-%m-%d")
        .map_err(|_| "日期格式无效，请使用 YYYY-MM-DD")?;
    let start = date.and_time(chrono::NaiveTime::MIN);
    let end = date
        .succ_opt()
        .ok_or("日期超出可查询范围")?
        .and_time(chrono::NaiveTime::MIN);
    let (Some(start), Some(end)) = (
        Local.from_local_datetime(&start).earliest(),
        Local.from_local_datetime(&end).earliest(),
    ) else {
        return Err("本地时区无法解析该日期");
    };
    Ok((start.timestamp_millis(), end.timestamp_millis()))
}

fn is_system_session(session: &Session) -> bool {
    if session.kind == SessionKind::Official {
        return true;
    }
    let service_ids = [
        "notifymessage",
        "fmessage",
        "floatbottle",
        "medianote",
        "newsapp",
        "weixin",
        "weixinreminder",
        "qqmail",
        "qmessage",
        "qqsync",
    ];
    if session.source == SourceKind::WeChat
        && service_ids
            .iter()
            .any(|id| session.id.eq_ignore_ascii_case(id))
    {
        return true;
    }
    session.source == SourceKind::QqNt
        && session.title == session.id
        && session.message_count <= 10
        && session.last_message_ts_ms.is_none()
}

async fn load_index_page(
    db_path: PathBuf,
    key: SessionKey,
    query: PageQuery,
) -> Result<SessionMessagePage, String> {
    let SessionKey { id, source } = key;
    match query {
        PageQuery::Latest => {
            backend::load_session_messages_async(
                db_path,
                id,
                source,
                0,
                DEFAULT_BROWSE_PAGE_SIZE,
                SessionPageKind::Latest,
            )
            .await
        }
        PageQuery::Older {
            timestamp_ms,
            id: cursor_id,
        } => tokio::task::spawn_blocking(move || {
            let store = IndexStore::open_readonly(&db_path)
                .map_err(|e| format!("打开只读索引失败：{e}"))?;
            let total = store
                .count_messages_for_session(source, &id)
                .map_err(|e| format!("统计会话消息失败：{e}"))?;
            let messages = store
                .messages_before(
                    source,
                    &id,
                    timestamp_ms,
                    &cursor_id,
                    DEFAULT_BROWSE_PAGE_SIZE,
                )
                .map_err(|e| format!("读取更早消息失败：{e}"))?;
            Ok(SessionMessagePage {
                session_id: id,
                source,
                messages,
                total,
                kind: SessionPageKind::Older,
            })
        })
        .await
        .map_err(|e| format!("消息加载任务异常：{e}"))?,
        PageQuery::Context(target) => {
            backend::load_message_context_async(
                db_path,
                id,
                source,
                target,
                CONTEXT_BEFORE,
                CONTEXT_AFTER,
            )
            .await
        }
        PageQuery::Date { start_ms, end_ms } => {
            backend::load_session_date_async(
                db_path,
                id,
                source,
                start_ms,
                end_ms,
                DEFAULT_BROWSE_PAGE_SIZE,
            )
            .await
        }
    }
}

fn sample_session_page(
    samples: &[ChatMessage],
    key: SessionKey,
    query: PageQuery,
) -> SessionMessagePage {
    let mut messages: Vec<_> = samples
        .iter()
        .filter(|m| key.matches(&m.session_id, m.source))
        .collect();
    messages.sort_unstable_by(|a, b| (a.timestamp_ms, &a.id).cmp(&(b.timestamp_ms, &b.id)));
    let total = messages.len();

    let (kind, messages) = match query {
        PageQuery::Latest => (
            SessionPageKind::Latest,
            &messages[total.saturating_sub(DEFAULT_BROWSE_PAGE_SIZE)..],
        ),
        PageQuery::Older { timestamp_ms, id } => {
            let end = messages.partition_point(|m| (m.timestamp_ms, &m.id) < (timestamp_ms, &id));
            let start = end.saturating_sub(DEFAULT_BROWSE_PAGE_SIZE);
            (SessionPageKind::Older, &messages[start..end])
        }
        PageQuery::Context(id) => {
            let (start, end) = messages.iter().position(|m| m.id == id).map_or(
                (
                    total.saturating_sub(CONTEXT_BEFORE + CONTEXT_AFTER + 1),
                    total,
                ),
                |i| {
                    (
                        i.saturating_sub(CONTEXT_BEFORE),
                        (i + CONTEXT_AFTER + 1).min(total),
                    )
                },
            );
            (SessionPageKind::Context, &messages[start..end])
        }
        PageQuery::Date { start_ms, end_ms } => {
            let start = messages.partition_point(|m| m.timestamp_ms < start_ms);
            let end = messages
                .partition_point(|m| m.timestamp_ms < end_ms)
                .min(start + DEFAULT_BROWSE_PAGE_SIZE);
            (SessionPageKind::Context, &messages[start..end])
        }
    };

    SessionMessagePage {
        session_id: key.id,
        source: key.source,
        messages: messages.iter().map(|message| (*message).clone()).collect(),
        total,
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mosu_model::SearchHit;

    fn fallback_app() -> MosuApp {
        let paths =
            std::env::temp_dir().join(format!("mosu-browse-missing-{}", std::process::id()));
        MosuApp::with_paths(paths.join("index.db"), paths.join("runs"))
    }

    fn sample_messages(key: &SessionKey) -> Vec<ChatMessage> {
        (0..450)
            .map(|i| ChatMessage {
                id: format!("m{i:03}"),
                session_id: key.id.clone(),
                source: key.source,
                kind: MessageKind::Text,
                timestamp_ms: 1000 + i64::from(i / 10),
                is_self: false,
                sender_id: "sender".into(),
                sender_name: "Sender".into(),
                content: "sample".into(),
                media: None,
                raw_type: 1,
            })
            .collect()
    }

    #[test]
    fn session_list_expands_in_batches_and_keeps_selection_after_filter_reset() {
        let mut app = fallback_app();
        let template = app.sessions[0].clone();
        app.sessions = (0..250)
            .map(|i| Session {
                id: format!("id-{i:03}"),
                title: format!("Conversation {i:03}"),
                kind: SessionKind::Direct,
                message_count: 1,
                ..template.clone()
            })
            .collect();
        let _ = app.reload_selection();

        let (rows, total) = app.session_list_page();
        assert_eq!((rows.len(), total), (100, 250));
        assert_eq!(rows[99].id, "id-099");

        let _ = app.update_browse(Message::MoreSessions);
        let (rows, total) = app.session_list_page();
        assert_eq!((rows.len(), total), (200, 250));
        assert_eq!(rows[199].id, "id-199");

        let _ = app.update_browse(Message::MoreSessions);
        let (rows, total) = app.session_list_page();
        assert_eq!((rows.len(), total), (250, 250));
        let key = SessionKey::from_session(rows[225]);
        let _ = app.update_browse(Message::SelectSession {
            session_id: key.id.clone(),
            source: key.source,
        });

        let _ = app.update_browse(Message::SessionFilterChanged("conversation".into()));
        let (rows, total) = app.session_list_page();
        assert_eq!((rows.len(), total), (100, 250));
        assert_eq!(app.selected_session.as_ref(), Some(&key));
        assert_eq!(rows[0].id, key.id);
        assert_eq!(rows[99].id, "id-098");

        let _ = app.update_browse(Message::SessionFilterChanged("conversation 00".into()));
        let (rows, total) = app.session_list_page();
        assert_eq!((rows.len(), total), (10, 10));
        assert_eq!(app.selected_session.as_ref().unwrap().id, "id-000");
    }

    #[test]
    fn draft_survives_refresh_and_is_cleared_when_the_session_changes() {
        let mut app = fallback_app();
        let _ = app.reload_selection();
        let key = app.selected_session.clone().unwrap();
        app.reply_draft = "unsent draft".into();
        app.selected_message_id = Some(app.session_messages[0].id.clone());
        app.sessions.reverse();

        let _ = app.reload_selection();
        assert_eq!(app.selected_session.as_ref(), Some(&key));
        assert_eq!(app.reply_draft, "unsent draft");
        assert!(app.selected_message_id.is_none());

        let _ = app.update_browse(Message::SelectSession {
            session_id: key.id.clone(),
            source: key.source,
        });
        assert_eq!(app.reply_draft, "unsent draft");

        app.sessions
            .retain(|session| !key.matches(&session.id, session.source));
        let _ = app.reload_selection();
        assert_ne!(app.selected_session.as_ref(), Some(&key));
        assert!(app.reply_draft.is_empty());
    }

    #[test]
    fn filters_keep_visible_keys_and_search_can_open_a_hidden_hit() {
        let mut app = fallback_app();
        let _ = app.reload_selection();
        assert!(app.using_demo_fallback);
        let key = app.selected_session.clone().unwrap();
        assert!(!app.session_messages.is_empty());
        let hit = SearchHit {
            message: app.session_messages[0].clone(),
            snippet: None,
            score: None,
        };
        app.reply_draft = "original draft".into();
        let _ = app.update_browse(Message::SessionFilterChanged(key.id.clone()));
        assert_eq!(app.selected_session.as_ref(), Some(&key));
        assert_eq!(app.reply_draft, "original draft");

        app.selected_message_id = Some(hit.message.id.clone());
        app.selected_message_ids.insert(hit.message.id.clone());
        app.message_selection_mode = true;
        let _ = app.update_browse(Message::SessionFilterChanged("no such session".into()));
        assert!(app.selected_session.is_none());
        assert!(app.session_messages.is_empty());
        assert!(app.selected_message_id.is_none());
        assert!(app.selected_message_ids.is_empty());
        assert!(!app.message_selection_mode);
        assert!(app.reply_draft.is_empty());

        let hit_id = hit.message.id.clone();
        let _ = app.update_browse(Message::OpenSearchHit(Box::new(hit)));
        assert_eq!(app.selected_session, Some(key));
        assert!(app.filtered_sessions().next().is_none());
        assert_eq!(app.highlighted_message_id.as_deref(), Some(hit_id.as_str()));
        assert!(app.session_messages.iter().any(|m| m.id == hit_id));
    }

    #[test]
    fn source_filter_resolves_same_id_to_the_matching_source() {
        let mut app = fallback_app();
        let _ = app.reload_selection();
        let key = app.selected_session.clone().unwrap();
        let mut duplicate = app
            .sessions
            .iter()
            .find(|s| key.matches(&s.id, s.source))
            .unwrap()
            .clone();
        let filter = match key.source {
            SourceKind::WeChat => SourceFilter::QqNt,
            SourceKind::QqNt => SourceFilter::WeChat,
        };
        duplicate.source = filter.as_source_kind().unwrap();
        let expected = SessionKey::from_session(&duplicate);
        let mut message = app.session_messages[0].clone();
        message.source = duplicate.source;
        app.sessions.insert(0, duplicate);
        app.all_messages.push(message.clone());

        let _ = app.update_browse(Message::BrowseSourceChanged(filter));
        assert_eq!(app.selected_session, Some(expected));
        assert_eq!(app.session_messages, [message]);
    }

    #[test]
    fn stale_same_session_responses_are_ignored_and_older_retry_keeps_cursor() {
        let mut app = fallback_app();
        let _ = app.reload_selection();
        let key = app.selected_session.clone().unwrap();
        app.all_messages = sample_messages(&key);

        let hit = SearchHit {
            message: app.all_messages[225].clone(),
            snippet: None,
            score: None,
        };
        let _ = app.update_browse(Message::OpenSearchHit(Box::new(hit)));
        assert_eq!(app.session_messages[0].id, "m221");

        // Leave an index request in flight and deliver results in reducer order.
        app.using_demo_fallback = false;
        let _ = app.update_browse(Message::LoadMoreMessages);
        let failed = app.browse_request;
        let _ = app.update_browse(Message::SessionMessagesLoadFailed(failed, "offline".into()));
        assert!(app.can_load_older_messages());
        assert_eq!(app.session_messages[0].id, "m221");

        let _ = app.update_browse(Message::LoadMoreMessages);
        let retry = app.browse_request;
        assert_ne!(failed, retry);
        let stale_page = sample_session_page(&app.all_messages, key.clone(), PageQuery::Latest);
        let _ = app.update_browse(Message::SessionMessagesLoaded(failed, Box::new(stale_page)));
        let _ = app.update_browse(Message::SessionMessagesLoadFailed(
            failed,
            "stale error".into(),
        ));
        assert!(app.session_messages_loading);
        assert!(app.session_messages_error.is_none());
        assert_eq!(app.session_messages[0].id, "m221");

        let oldest = &app.session_messages[0];
        let page = sample_session_page(
            &app.all_messages,
            key,
            PageQuery::Older {
                timestamp_ms: oldest.timestamp_ms,
                id: oldest.id.clone(),
            },
        );
        let _ = app.update_browse(Message::SessionMessagesLoaded(retry, Box::new(page)));
        assert_eq!(app.session_messages[0].id, "m021");
        assert_eq!(app.session_messages[199].id, "m220");
        assert_eq!(app.session_messages[200].id, "m221");

        app.using_demo_fallback = true;
        let _ = app.update_browse(Message::LoadMoreMessages);
        assert_eq!(app.session_messages[0].id, "m000");
        assert!(!app.can_load_older_messages());
    }

    #[test]
    fn date_window_and_older_page_are_contiguous() {
        let key = SessionKey {
            id: "s".into(),
            source: SourceKind::WeChat,
        };
        let samples = sample_messages(&key);
        let day = sample_session_page(
            &samples,
            key.clone(),
            PageQuery::Date {
                start_ms: 1022,
                end_ms: 1025,
            },
        );
        assert_eq!(day.messages[0].id, "m220");
        assert_eq!(day.messages.last().unwrap().id, "m249");
        let older = sample_session_page(
            &samples,
            key,
            PageQuery::Older {
                timestamp_ms: day.messages[0].timestamp_ms,
                id: day.messages[0].id.clone(),
            },
        );
        assert_eq!(older.messages[0].id, "m020");
        assert_eq!(older.messages.last().unwrap().id, "m219");
    }
}

//! Debounce the intent before touching SQLite. Only the latest generation
//! may publish results, including pagination and failures.
use super::*;
use crate::services::Archive;

#[derive(Default)]
pub struct SearchState {
    pub query: String,
    pub session: Option<SessionKey>,
    pub source: SourceFilter,
    pub kind: AnalyticsKindFilter,
    pub start_date: String,
    pub end_date: String,
    pub request: Request,
    pub result: SearchResult,
    pub error: Option<String>,
    pub elapsed_ms: Option<u64>,
    next_offset: usize,
}

#[derive(Debug, Clone)]
pub enum Event {
    Input(String),
    Session(Option<SessionKey>),
    Example(String),
    Source(SourceFilter),
    Kind(AnalyticsKindFilter),
    Start(String),
    End(String),
    Execute,
    More,
    Debounced(u64),
    Loaded(u64, Result<SearchResult, String>),
}

impl SearchState {
    pub fn has_criteria(&self) -> bool {
        self.session.is_some()
            || !self.query.trim().is_empty()
            || self.source != SourceFilter::All
            || self.kind != AnalyticsKindFilter::All
            || !self.start_date.trim().is_empty()
            || !self.end_date.trim().is_empty()
    }

    pub(super) fn invalidate(&mut self) {
        self.request.cancel();
        self.result = SearchResult::default();
        self.error = None;
        self.elapsed_ms = None;
        self.next_offset = 0;
    }

    fn prepare(&self) -> Result<SearchQuery, String> {
        let (start, end) = analytics_date_bounds(&self.start_date, &self.end_date)?;
        let mut query = SearchQuery::new(self.query.trim());
        query.source = self.source.as_source_kind();
        if let Some(key) = &self.session {
            query.session_id = Some(key.id.clone());
            query.source = Some(key.source);
        }
        query.kinds = self.kind.kinds();
        query.start_ts_ms = start;
        query.end_ts_ms = end;
        query.limit = 50;
        query.offset = self.next_offset;
        Ok(query)
    }

    fn complete(&mut self, id: u64, result: Result<SearchResult, String>) {
        let elapsed = self
            .request
            .started_at
            .map(|at| at.elapsed().as_millis() as u64);
        if !self.request.finish(id) {
            return;
        }
        match result {
            Ok(mut page) => {
                self.elapsed_ms = elapsed;
                self.next_offset = page.offset + page.hits.len();
                if page.offset > 0 {
                    let mut seen: HashSet<_> = self
                        .result
                        .hits
                        .iter()
                        .map(|hit| (hit.message.source, hit.message.id.clone()))
                        .collect();
                    page.hits
                        .retain(|hit| seen.insert((hit.message.source, hit.message.id.clone())));
                    self.result.hits.append(&mut page.hits);
                    page.hits = std::mem::take(&mut self.result.hits);
                }
                self.result = page;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
}

impl MosuApp {
    pub(super) fn archive(&self) -> Archive {
        if self.using_demo_fallback {
            Archive::Sample(self.all_messages.clone())
        } else {
            Archive::Index(self.db_path.clone())
        }
    }

    pub(super) fn update_search(&mut self, event: Event) -> Task<Message> {
        let search = &mut self.search;
        let debounce = matches!(event, Event::Input(_) | Event::Start(_) | Event::End(_));
        let append = matches!(event, Event::More);
        let explicit = matches!(event, Event::Execute);
        match event {
            Event::Input(value) | Event::Example(value) => search.query = value,
            Event::Session(key) => {
                self.active_tab = NavTab::Search;
                self.message_menu_open = false;
                self.layout.drawer_open = false;
                search.source = match key.as_ref().map(|s| s.source) {
                    None => SourceFilter::All,
                    Some(SourceKind::QqNt) => SourceFilter::QqNt,
                    Some(SourceKind::WeChat) => SourceFilter::WeChat,
                };
                search.session = key;
            }
            Event::Source(source) => {
                search.source = source;
                search.session = None;
            }
            Event::Kind(kind) => search.kind = kind,
            Event::Start(value) => search.start_date = value,
            Event::End(value) => search.end_date = value,
            Event::Execute => {}
            Event::More if search.request.is_running() || !search.result.truncated => {
                return Task::none();
            }
            Event::More => {}
            Event::Debounced(id) if !search.request.accepts(id) => return Task::none(),
            Event::Debounced(_) => {}
            Event::Loaded(id, result) => {
                search.complete(id, result);
                return Task::none();
            }
        }
        if !append {
            search.invalidate();
        }
        if !append && !explicit && !search.has_criteria() {
            return Task::none();
        }
        if debounce {
            return search.request.perform(
                async { tokio::time::sleep(std::time::Duration::from_millis(280)).await },
                |id, _| Message::Search(Event::Debounced(id)),
            );
        }
        let query = match search.prepare() {
            Ok(query) => query,
            Err(error) => {
                search.error = Some(error);
                return Task::none();
            }
        };
        search.error = None;
        let archive = self.archive();
        self.search
            .request
            .perform(archive.search(query), |id, result| {
                Message::Search(Event::Loaded(id, result))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_stale_completion_cannot_replace_current_result() {
        let mut state = SearchState::default();
        let old = state.request.begin();
        state.invalidate();
        let current = state.request.begin();
        state.complete(old, Err("old failure".into()));
        assert!(state.request.is_running());
        assert!(state.error.is_none());
        state.complete(
            current,
            Ok(SearchResult {
                total: 7,
                ..Default::default()
            }),
        );
        state.complete(old, Ok(SearchResult::default()));
        assert_eq!(state.result.total, 7);
    }

    #[test]
    fn search_failed_page_keeps_offset_for_retry() {
        let mut state = SearchState {
            next_offset: 50,
            result: SearchResult {
                total: 100,
                truncated: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let id = state.request.begin();
        state.complete(id, Err("failed".into()));
        assert_eq!(state.prepare().unwrap().offset, 50);
        assert!(state.result.truncated);
        let retry = state.request.begin();
        state.complete(
            retry,
            Ok(SearchResult {
                offset: 50,
                total: 100,
                ..Default::default()
            }),
        );
        assert!(state.error.is_none());
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    #[test]
    fn session_scope_is_source_qualified_and_clears_with_global_search() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = MosuApp::with_paths(temp.path().join("missing.db"), temp.path().join("runs"));
        let key = SessionKey {
            id: "common".into(),
            source: SourceKind::QqNt,
        };
        let _ = app.update(Message::Search(Event::Session(Some(key.clone()))));
        let q = app.search.prepare().unwrap();
        assert_eq!(q.session_id.as_deref(), Some("common"));
        assert_eq!(q.source, Some(SourceKind::QqNt));
        let _ = app.update(Message::OpenGlobalSearch);
        let q = app.search.prepare().unwrap();
        assert!(q.session_id.is_none() && q.source.is_none());
        let _ = app.update(library::Event::ExportSession(key.clone()).into());
        assert_eq!(app.export_session, Some(key));
        assert_eq!(app.active_tab, NavTab::Export);
        assert!(!app.export_exporting);
    }
}

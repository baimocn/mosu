//! Personal annotations are kept apart from both the read-only archive and agent runs.
use super::*;
use chrono::{Datelike, Duration};
use iced::widget::text_editor;
use std::{collections::BTreeMap, fs, io::Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Models,
    Roles,
    Appearance,
    Storage,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Friends,
    Groups,
    Pinned,
    Unread,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Clip {
    pub source: SourceKind,
    pub session: String,
    pub id: String,
    pub at: i64,
    pub who: String,
    pub body: String,
}

impl Clip {
    pub fn from_message(m: &ChatMessage) -> Self {
        Self {
            source: m.source,
            session: m.session_id.clone(),
            id: m.id.clone(),
            at: m.timestamp_ms,
            who: if m.is_self {
                "我".into()
            } else {
                m.sender_name.clone()
            },
            body: m.content.clone(),
        }
    }
    pub fn matches(&self, m: &ChatMessage) -> bool {
        self.id == m.id && self.source == m.source && self.session == m.session_id
    }
    pub fn open(&self) -> Message {
        Message::OpenAgentEvidence {
            source: self.source,
            session_id: self.session.clone(),
            message_id: self.id.clone(),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Once,
    Daily,
    Yearly,
}
impl Repeat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Once => "一次",
            Self::Daily => "每天",
            Self::Yearly => "每年",
        }
    }
}

/// Preserve wall time across DST. A leap day recurs on the next leap day.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reminder {
    #[serde(default)]
    pub repeat: Repeat,
    pub when: i64,
    pub title: String,
}

impl Reminder {
    fn next(&self, now: chrono::DateTime<Local>) -> Option<i64> {
        let start = Local.timestamp_opt(self.when, 0).single()?;
        let after = start.max(now);
        let mut date = match self.repeat {
            Repeat::Once => return None,
            Repeat::Daily => after.date_naive(),
            Repeat::Yearly => NaiveDate::from_ymd_opt(after.year(), start.month(), 1)?,
        };
        for _ in 0..10 {
            let target = if self.repeat == Repeat::Yearly {
                date.with_day(start.day())
            } else {
                Some(date)
            };
            if let Some(candidate) = target.and_then(|day| {
                Local
                    .from_local_datetime(&day.and_time(start.time()))
                    .earliest()
            }) && candidate > after
            {
                return Some(candidate.timestamp());
            }
            date = if self.repeat == Repeat::Daily {
                date.succ_opt()?
            } else {
                date.with_year(date.year() + 1)?
            };
        }
        None
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub skills: BTreeMap<String, String>,
    pub notes: BTreeMap<String, String>,
    pub clips: Vec<Clip>,
    pub reminders: Vec<Reminder>,
    pub dock: bool,
    pub night: bool,
}

pub struct Library {
    pub book: Book,
    path: PathBuf,
    pub problem: Option<String>,
    pub date: String,
    pub date_input: String,
    pub editor: text_editor::Content,
    pub dirty: bool,
    pub day: SearchResult,
    pub pending: Request,
    pub page_error: Option<String>,
    pub shelf: bool,
    pub filter: Filter,
    pub clip_filter: String,
    pub clip_limit: usize,
    pub memory: usize,
    pub section: Section,
    pub covered: bool,
    pub skills_open: bool,
    pub skill_name: String,
    pub skill_body: text_editor::Content,
    pub loaded_skill: Option<String>,
    pub confirm_remove: bool,
    pub repeat: Repeat,
    pub reminder: String,
    pub when: String,
    pub remove_note: bool,
}

#[derive(Debug, Clone)]
pub enum Event {
    NextMemory,
    Clip(Clip),
    Remove(usize),
    SaveSelection,
    ClipFilter(String),
    MoreClips,
    Shelf(bool),
    SetDate(String),
    Go(String),
    Step(i64),
    Loaded(u64, Result<SearchResult, String>),
    Change(text_editor::Action),
    Save,
    Delete,
    Export,
    ExportFeed,
    Poster,
    Copy,
    Compose,
    Filter(Filter),
    Section(Section),
    Dock,
    Curtain,
    Reminder(String),
    When(String),
    AddReminder,
    SetRepeat(Repeat),
    DoneReminder(usize),
    Skills(bool),
    SkillName(String),
    SkillBody(text_editor::Action),
    EditSkill(Option<String>),
    SaveSkill,
    RemoveSkill,
    ExportSkill,
    ApplySkill,
    RemoveReminder(usize),
    AskSession,
    ExportSession(SessionKey),
    AskDay,
    AddAnswer(String),
    ViewClips,
    UsePrompt(String),
}

impl From<Event> for Message {
    fn from(e: Event) -> Self {
        Message::Notebook(e)
    }
}

impl Library {
    pub fn open(home: &Path, sample: bool, latest: Option<i64>) -> Self {
        let path = home.join(if sample {
            "notebook-sample.json"
        } else {
            "notebook.json"
        });
        let mut problem = None;
        let book: Book = match fs::read(&path) {
            Ok(data) => serde_json::from_slice(&data).unwrap_or_else(|_| {
                problem = Some("笔记文件格式错误，已禁止覆盖。请检查本地文件。".into());
                Book::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Book::default(),
            Err(_) => {
                problem = Some("无法读取笔记，请检查本地目录的权限。".into());
                Book::default()
            }
        };
        let date = latest
            .and_then(|ts| Local.timestamp_millis_opt(ts).single())
            .unwrap_or_else(Local::now)
            .format("%Y-%m-%d")
            .to_string();
        let editor =
            text_editor::Content::with_text(book.notes.get(&date).map_or("", String::as_str));
        Self {
            book,
            path,
            problem,
            editor,
            date: date.clone(),
            date_input: date,
            dirty: false,
            day: SearchResult::default(),
            pending: Request::default(),
            page_error: None,
            shelf: false,
            filter: Filter::All,
            clip_filter: String::new(),
            clip_limit: 50,
            memory: 0,
            section: Section::default(),
            covered: false,
            skills_open: false,
            skill_name: String::new(),
            skill_body: text_editor::Content::new(),
            loaded_skill: None,
            confirm_remove: false,
            repeat: Repeat::Once,
            reminder: String::new(),
            when: (Local::now() + Duration::minutes(30))
                .format("%Y-%m-%d %H:%M")
                .to_string(),
            remove_note: false,
        }
    }

    /// Publish only after the private file has been atomically replaced.
    pub(super) fn commit(&mut self, change: impl FnOnce(&mut Book)) -> Result<(), String> {
        if let Some(reason) = &self.problem {
            return Err(reason.clone());
        }
        let mut book = self.book.clone();
        change(&mut book);
        let save = || -> std::io::Result<()> {
            let home = self.path.parent().unwrap_or(Path::new("."));
            fs::create_dir_all(home)?;
            let mut temp = tempfile::NamedTempFile::new_in(home)?;
            serde_json::to_writer(&mut temp, &book)?;
            temp.as_file().sync_all()?;
            temp.persist(&self.path)?;
            Ok(())
        };
        save().map_err(|_| "保存失败，请检查笔记目录和磁盘空间。".to_string())?;
        self.book = book;
        Ok(())
    }
    pub fn calendar(&self) -> Option<(NaiveDate, usize, u32)> {
        let date = NaiveDate::parse_from_str(&self.date, "%Y-%m-%d").ok()?;
        let first = date.with_day(1)?;
        let end = first
            .checked_add_months(chrono::Months::new(1))?
            .pred_opt()?;
        Some((
            date,
            first.weekday().num_days_from_monday() as usize,
            end.day(),
        ))
    }
    pub(super) fn save(&mut self) -> Result<(), String> {
        let date = self.date.clone();
        let note = self.editor.text();
        if note.trim().is_empty() {
            return Err("没有正文。如需删除已有日记，请使用删除按钮。".into());
        }
        self.commit(|book| {
            book.notes.insert(date, note);
        })?;
        self.dirty = false;
        Ok(())
    }
    fn write_out(&self, content: &str, name: &str, suffix: &str) -> Result<PathBuf, String> {
        let dir = self.path.parent().unwrap_or(Path::new(".")).join("exports");
        let write = || -> std::io::Result<PathBuf> {
            fs::create_dir_all(&dir)?;
            let mut file = tempfile::Builder::new()
                .prefix(name)
                .suffix(suffix)
                .tempfile_in(dir)?;
            file.write_all(content.as_bytes())?;
            file.as_file().sync_all()?;
            Ok(file.keep()?.1)
        };
        write().map_err(|_| "导出失败，请检查导出目录。".into())
    }
    pub fn due(&self) -> usize {
        let now = Local::now().timestamp();
        self.book.reminders.iter().filter(|r| r.when <= now).count()
    }
}

impl MosuApp {
    pub fn memory_message(&self) -> Option<&ChatMessage> {
        let items: Vec<_> = self
            .all_messages
            .iter()
            .rev()
            .filter(|m| m.kind == MessageKind::Text && !m.content.trim().is_empty())
            .collect();
        items.get(self.library.memory % items.len().max(1)).copied()
    }
    pub(super) fn open_day(&mut self, date: String) -> Task<Message> {
        let bounds = analytics_date_bounds(&date, &date);
        let Ok((Some(start), Some(end))) = bounds else {
            self.library.page_error = Some("请输入有效日期，例如 2026-03-15。".into());
            return Task::none();
        };
        let date = Local
            .timestamp_millis_opt(start)
            .single()
            .expect("validated local date")
            .format("%Y-%m-%d")
            .to_string();
        let lib = &mut self.library;
        if lib.date != date {
            if lib.dirty
                && let Err(error) = lib.save()
            {
                lib.page_error = Some(error);
                return Task::none();
            }
            lib.date = date.clone();
            lib.editor = text_editor::Content::with_text(
                lib.book.notes.get(&date).map_or("", String::as_str),
            );
        }
        lib.date_input = date;
        lib.page_error = None;
        lib.remove_note = false;
        lib.shelf = false;
        lib.day = SearchResult::default();
        let query = SearchQuery {
            start_ts_ms: Some(start),
            end_ts_ms: Some(end),
            kinds: vec![MessageKind::Text],
            limit: 50,
            ..Default::default()
        };
        let archive = self.archive();
        self.library
            .pending
            .perform(archive.search(query), |id, r| Event::Loaded(id, r).into())
    }
    pub(super) fn update_library(&mut self, event: Event) -> Task<Message> {
        use Event::*;
        if self.demo_mode
            && !matches!(
                event,
                Curtain
                    | NextMemory
                    | Dock
                    | Section(..)
                    | Filter(..)
                    | Loaded(..)
                    | Shelf(..)
                    | Go(..)
                    | Step(..)
                    | SetDate(..)
            )
        {
            self.status_banner = Some("脱敏期间已暂停编辑、复制和导出个人内容。".into());
            return Task::none();
        }
        match event {
            Curtain => {
                self.library.covered = !self.library.covered;
                self.command_open = false;
            }
            NextMemory => self.library.memory = self.library.memory.wrapping_add(1),
            Dock => {
                if let Err(e) = self.library.commit(|b| b.dock = !b.dock) {
                    self.status_banner = Some(e)
                }
            }
            Section(section) => self.library.section = section,
            Filter(value) => {
                self.library.filter = value;
                return self.apply_browse_filters();
            }
            MoreClips => self.library.clip_limit = self.library.clip_limit.saturating_add(50),
            ClipFilter(value) => {
                self.library.clip_filter = value;
                self.library.clip_limit = 50;
            }
            Shelf(on) => self.library.shelf = on,
            Clip(item) => {
                self.status_banner = Some(self.save_clips(vec![item]));
            }
            SaveSelection => {
                let clips = self
                    .session_messages
                    .iter()
                    .filter(|m| {
                        if self.message_selection_mode {
                            self.selected_message_ids.contains(&m.id)
                        } else {
                            self.selected_message_id.as_ref() == Some(&m.id)
                        }
                    })
                    .map(super::library::Clip::from_message)
                    .collect();
                self.status_banner = Some(self.save_clips(clips));
                self.message_menu_open = false;
            }
            Remove(i) => {
                if i < self.library.book.clips.len()
                    && let Err(e) = self.library.commit(|book| {
                        book.clips.remove(i);
                    })
                {
                    self.status_banner = Some(e);
                }
            }
            Go(date) => {
                self.active_tab = NavTab::Diary;
                self.layout.drawer_open = false;
                return self.open_day(date);
            }
            Step(n) => {
                if let Ok(old) = NaiveDate::parse_from_str(&self.library.date, "%Y-%m-%d")
                    && let Some(new) = old.checked_add_signed(Duration::days(n))
                {
                    return self.open_day(new.to_string());
                }
            }
            SetDate(date) => self.library.date_input = date,
            Loaded(id, result) => {
                if self.library.pending.finish(id) {
                    match result {
                        Ok(day) => self.library.day = day,
                        Err(e) => self.library.page_error = Some(e),
                    }
                }
            }
            Change(action) => {
                if action.is_edit() {
                    self.library.dirty = true;
                    self.library.remove_note = false;
                }
                self.library.editor.perform(action)
            }
            Save => {
                self.status_banner = Some(
                    self.library
                        .save()
                        .map_or_else(|e| e, |_| "已保存本地日记".into()),
                );
            }
            Delete => {
                if !self.library.remove_note {
                    self.library.remove_note = true;
                    return Task::none();
                }
                let date = self.library.date.clone();
                match self.library.commit(|book| {
                    book.notes.remove(&date);
                }) {
                    Ok(()) => {
                        self.library.dirty = false;
                        self.library.editor = text_editor::Content::new();
                        self.library.remove_note = false;
                    }
                    Err(e) => self.status_banner = Some(e),
                }
            }
            Compose => {
                let mut note = self.library.editor.text();
                for hit in self.library.day.hits.iter().take(6).rev() {
                    let m = &hit.message;
                    note.push_str(&format!(
                        "\n{}  {}\n{}\n",
                        format_timestamp_ms(m.timestamp_ms),
                        if m.is_self { "我" } else { &m.sender_name },
                        m.content
                    ));
                }
                self.library.editor = text_editor::Content::with_text(&note);
                self.library.dirty = true;
            }
            Copy => return iced::clipboard::write(self.library.editor.text()),
            Poster => {
                let result = crate::services::poster::journal(
                    &self.library.date,
                    &self.library.editor.text(),
                )
                .and_then(|svg| {
                    self.library
                        .write_out(&svg, &format!("日记-{}-", self.library.date), ".svg")
                });
                self.status_banner =
                    Some(result.map_or_else(|e| e, |p| format!("已导出到 {}", p.display())));
            }
            ExportFeed => {
                let mut out = String::new();
                for item in self.visible_moments() {
                    out.push_str(&format!(
                        "## {} · {}\n\n{}\n\n",
                        item.author_name,
                        format_timestamp_ms(item.timestamp_ms),
                        item.content
                    ));
                    if !item.likes.is_empty() {
                        out.push_str(&format!("点赞  {}\n\n", item.likes.join("、")))
                    }
                    for comment in &item.comments {
                        out.push_str(&format!(
                            "- {}  {}\n",
                            comment.author_name.as_deref().unwrap_or(&comment.author_id),
                            comment.content
                        ));
                    }
                    out.push('\n');
                }
                if !out.is_empty() {
                    self.status_banner =
                        Some(self.library.write_out(&out, "朋友圈-", ".md").map_or_else(
                            |e| e,
                            |p| format!("本页筛选结果已导出到 {}", p.display()),
                        ));
                }
            }
            Export => {
                let note = format!("# {}\n\n{}", self.library.date, self.library.editor.text());
                self.status_banner = Some(
                    self.library
                        .write_out(&note, &format!("日记-{}-", self.library.date), ".md")
                        .map_or_else(|e| e, |p| format!("已导出到 {}", p.display())),
                );
            }
            Reminder(v) => self.library.reminder = v,
            When(v) => self.library.when = v,
            Skills(open) => self.library.skills_open = open,
            SkillName(s) => {
                self.library.skill_name = s;
                self.library.confirm_remove = false;
            }
            SkillBody(a) => {
                self.library.skill_body.perform(a);
                self.library.confirm_remove = false;
            }
            EditSkill(key) => {
                let l = &mut self.library;
                l.skill_name = key.clone().unwrap_or_default();
                l.skill_body = text_editor::Content::with_text(
                    l.book.skills.get(&l.skill_name).map_or("", String::as_str),
                );
                l.loaded_skill = key;
                l.confirm_remove = false;
            }
            SaveSkill => {
                let l = &mut self.library;
                let key = l.skill_name.trim().to_owned();
                let body = l.skill_body.text();
                if key.is_empty()
                    || key.chars().count() > 60
                    || body.trim().is_empty()
                    || body.len() > 65536
                {
                    self.status_banner =
                        Some("请填写 1 到 60 字的名称和不超过 64 KiB 的正文。".into());
                } else if l.loaded_skill.as_ref() != Some(&key) && l.book.skills.contains_key(&key)
                {
                    self.status_banner = Some("已有同名模板，请先打开它再修改。".into());
                } else {
                    match l.commit(|b| {
                        b.skills.insert(key.clone(), body);
                    }) {
                        Ok(()) => {
                            l.loaded_skill = Some(key);
                            l.confirm_remove = false;
                            self.status_banner = Some("模板已保存到本机".into());
                        }
                        Err(e) => self.status_banner = Some(e),
                    }
                }
            }
            RemoveSkill => {
                let l = &mut self.library;
                if !l.confirm_remove {
                    l.confirm_remove = true;
                    return Task::none();
                }
                if let Some(key) = l.loaded_skill.clone() {
                    match l.commit(|b| {
                        b.skills.remove(&key);
                    }) {
                        Ok(()) => return self.update_library(EditSkill(None)),
                        Err(e) => self.status_banner = Some(e),
                    }
                }
            }
            ExportSkill => {
                let content = self.library.skill_body.text();
                if !content.trim().is_empty() {
                    self.status_banner = Some(
                        self.library
                            .write_out(&content, "SKILL-", ".md")
                            .map_or_else(|e| e, |p| format!("已导出到 {}", p.display())),
                    );
                }
            }
            ApplySkill => {
                let content = self.library.skill_body.text();
                if content.trim().is_empty() || content.len() > 65536 {
                    self.status_banner = Some("请先填写不超过 64 KiB 的模板正文。".into());
                    return Task::none();
                }
                let previous = self.agent_conversation_id.clone();
                let _ = self.update(Message::NewAgentConversation);
                if previous != self.agent_conversation_id {
                    self.set_agent_draft(content);
                    self.active_tab = NavTab::Agent;
                    self.status_banner =
                        Some("已填入新会话草稿，请审核内容和范围后再发送。".into());
                } else {
                    self.status_banner = Some("无法创建管家会话。".into());
                }
            }
            SetRepeat(repeat) => self.library.repeat = repeat,
            DoneReminder(i) => {
                if let Some(item) = self.library.book.reminders.get(i) {
                    let next = item.next(Local::now());
                    if let Err(e) = self.library.commit(|b| {
                        if let Some(next) = next {
                            b.reminders[i].when = next;
                            b.reminders.sort_by_key(|r| r.when);
                        } else {
                            b.reminders.remove(i);
                        }
                    }) {
                        self.status_banner = Some(e);
                    }
                }
            }
            AddReminder => {
                let input = self.library.when.trim();
                let title = self.library.reminder.trim().to_owned();
                let when = chrono::NaiveDateTime::parse_from_str(input, "%Y-%m-%d %H:%M")
                    .ok()
                    .and_then(|v| Local.from_local_datetime(&v).single());
                let Some(when) = when.filter(|v| *v > Local::now() && !title.is_empty()) else {
                    self.status_banner = Some("请填写提醒内容和未来的本地时间。".into());
                    return Task::none();
                };
                let repeat = self.library.repeat;
                match self.library.commit(|b| {
                    b.reminders.push(super::library::Reminder {
                        when: when.timestamp(),
                        repeat,
                        title,
                    });
                    b.reminders.sort_by_key(|v| v.when);
                }) {
                    Ok(()) => {
                        self.library.reminder.clear();
                        self.status_banner = None;
                    }
                    Err(e) => self.status_banner = Some(e),
                }
            }
            RemoveReminder(i) => {
                if i < self.library.book.reminders.len()
                    && let Err(e) = self.library.commit(|b| {
                        b.reminders.remove(i);
                    })
                {
                    self.status_banner = Some(e)
                }
            }
            UsePrompt(prompt) => {
                if self.agent_draft_content.text().trim().is_empty() {
                    self.set_agent_draft(prompt);
                }
                self.active_tab = NavTab::Agent;
                self.layout.drawer_open = false;
            }
            ViewClips => {
                self.library.shelf = true;
                self.active_tab = NavTab::Diary;
                self.library.clip_filter.clear();
            }
            AskDay => {
                let date = self.library.date.clone();
                let old = self.agent_conversation_id.clone();
                let _ = self.update(Message::NewAgentConversation);
                if old == self.agent_conversation_id {
                    self.status_banner = Some("无法创建管家会话，请检查本机存储。".into());
                    return Task::none();
                }
                self.agent_scope_start_input = date.clone();
                self.agent_scope_end_input = date.clone();
                self.apply_agent_scope();
                self.active_tab = NavTab::Agent;
                if self.agent_scope_error.is_none() {
                    self.set_agent_draft(format!("只根据 {date} 的聊天记录，按时间列出值得记下的事件和约定，附原文，再写一份简短的第一人称日记草稿。不要猜测我的感受。"));
                }
            }
            AddAnswer(id) => {
                if let Some(turn) = self.agent_turns.iter().find(|t| {
                    t.id == id
                        && t.status == TurnStatus::Completed
                        && !t.assistant_text.trim().is_empty()
                }) {
                    let mut note = self.library.editor.text();
                    if !note.trim().is_empty() {
                        note.push_str("\n\n");
                    }
                    note.push_str(&turn.assistant_text);
                    self.library.editor = text_editor::Content::with_text(&note);
                    self.library.dirty = true;
                    self.library.remove_note = false;
                    self.active_tab = NavTab::Diary;
                    return self.open_day(self.library.date.clone());
                }
            }
            ExportSession(key) => {
                self.export_session = Some(key);
                self.export_session_filter.clear();
                self.active_tab = NavTab::Export;
                self.message_menu_open = false;
                self.layout.drawer_open = false;
            }
            AskSession => {
                let Some(key) = self.selected_session.clone() else {
                    return Task::none();
                };
                let previous = self.agent_conversation_id.clone();
                let _ = self.update(Message::NewAgentConversation);
                if previous == self.agent_conversation_id {
                    self.status_banner = Some("无法创建管家会话，请检查本机存储。".into());
                    return Task::none();
                }
                self.agent_scope_source = match key.source {
                    SourceKind::WeChat => SourceFilter::WeChat,
                    SourceKind::QqNt => SourceFilter::QqNt,
                };
                self.agent_scope_session_input = key.id;
                self.apply_agent_scope();
                self.active_tab = NavTab::Agent;
                self.message_menu_open = false;
                if self.agent_scope_error.is_none() {
                    self.set_agent_draft(
                        "整理这个会话最近讨论的事项，列出尚未解决的问题并附原文。".into(),
                    );
                }
            }
        }
        Task::none()
    }

    fn save_clips(&mut self, items: Vec<Clip>) -> String {
        if items.is_empty() {
            return "先右键选择一条消息，或勾选需要的内容。".into();
        }
        let mut count = 0;
        self.library
            .commit(|book| {
                for item in items {
                    if !book.clips.iter().any(|c| {
                        c.id == item.id && c.session == item.session && c.source == item.source
                    }) {
                        book.clips.push(item);
                        count += 1;
                    }
                }
            })
            .map_or_else(
                |e| e,
                |_| {
                    if count == 0 {
                        "消息已在摘录中".into()
                    } else {
                        format!("已将 {count} 条消息保存到日记摘录")
                    }
                },
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn startup(dir: &tempfile::TempDir) -> MosuApp {
        let mut app = MosuApp::with_paths(dir.path().join("empty.db"), dir.path().join("runs"));
        app.demo_mode = false;
        app
    }
    fn dispatch(app: &mut MosuApp, event: Event) {
        let _ = app.update(event.into());
    }
    #[test]
    fn notebook_survives_restart_without_polluting_real_archive() {
        let d = tempfile::tempdir().unwrap();
        let mut app = startup(&d);
        dispatch(&mut app, Event::Go("2024-02-29".into()));
        assert_eq!(app.library.calendar().unwrap().2, 29);
        app.library.editor = text_editor::Content::with_text("闰日记录\n第二行");
        app.library.dirty = true;
        dispatch(&mut app, Event::Step(1));
        assert_eq!(app.library.date, "2024-03-01");
        assert!(app.library.editor.text().is_empty());
        dispatch(&mut app, Event::Dock);
        let mut app = startup(&d);
        assert!(app.library.book.dock);
        dispatch(&mut app, Event::Go("2024-02-29".into()));
        assert_eq!(app.library.editor.text(), "闰日记录\n第二行");
        dispatch(&mut app, Event::Go("2025-02-29".into()));
        assert!(app.library.page_error.is_some());
        assert_eq!(app.library.date, "2024-02-29");
        let private = Library::open(d.path(), false, None);
        assert!(private.book.notes.is_empty());
        assert!(!private.book.dock);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&app.library.path)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o077,
                0
            );
        }
        dispatch(&mut app, Event::Delete);
        assert_eq!(app.library.book.notes.len(), 1);
        dispatch(&mut app, Event::Delete);
        assert!(app.library.book.notes.is_empty());
    }

    #[test]
    fn malformed_notebook_remains_byte_identical() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notebook-sample.json");
        fs::write(&file, b"bad input").unwrap();
        let mut app = startup(&dir);
        assert!(app.library.problem.is_some());
        dispatch(&mut app, Event::Dock);
        assert!(!app.library.book.dock);
        assert_eq!(fs::read(&file).unwrap(), b"bad input");
    }

    #[test]
    fn clip_identity_includes_session_and_source_and_jumps_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = startup(&dir);
        let clip = Clip::from_message(app.memory_message().unwrap());
        let mut other = clip.clone();
        other.source = match clip.source {
            SourceKind::WeChat => SourceKind::QqNt,
            SourceKind::QqNt => SourceKind::WeChat,
        };
        dispatch(&mut app, Event::Clip(clip.clone()));
        dispatch(&mut app, Event::Clip(clip.clone()));
        dispatch(&mut app, Event::Clip(other));
        assert_eq!(app.library.book.clips.len(), 2);
        let mut app = startup(&dir);
        let _ = app.update(app.library.book.clips[0].open());
        assert_eq!(app.active_tab, NavTab::Browse);
        let key = app.selected_session.unwrap();
        assert_eq!(key.id, clip.session);
        assert_eq!(key.source, clip.source);
        assert_eq!(app.highlighted_message_id, Some(clip.id));
    }

    #[test]
    fn redaction_blocks_notebook_mutations_and_egress() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = startup(&dir);
        let clip = Clip::from_message(app.memory_message().unwrap());
        app.demo_mode = true;
        let previous = app.agent_conversation_id.clone();
        for event in [
            Event::Clip(clip),
            Event::Export,
            Event::ExportFeed,
            Event::Poster,
            Event::Copy,
            Event::AskSession,
            Event::AskDay,
            Event::UsePrompt("private".into()),
            Event::ApplySkill,
        ] {
            assert!(iced_runtime::task::into_stream(app.update(event.into())).is_none());
        }
        assert_eq!(app.agent_conversation_id, previous);
        assert!(!dir.path().join("exports").exists());
        assert!(app.library.book.clips.is_empty());
        dispatch(&mut app, Event::Curtain);
        assert!(app.library.covered);
        assert_eq!(app.title(window::Id::unique()), "Mosu");
    }

    #[test]
    fn source_filter_seeds_a_new_scoped_conversation_without_sending() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = startup(&dir);
        let original = app.agent_conversation_id.clone();
        dispatch(&mut app, Event::UsePrompt("保留的草稿".into()));
        dispatch(&mut app, Event::UsePrompt("不可覆盖".into()));
        dispatch(&mut app, Event::Filter(Filter::Groups));
        let group = app.selected_session.clone().unwrap();
        assert_eq!(group.source, SourceKind::QqNt);
        dispatch(&mut app, Event::AskSession);
        assert_ne!(app.agent_conversation_id, original);
        assert_eq!(
            app.agent_scope.source.as_deref(),
            Some(group.source.as_str())
        );
        assert_eq!(app.agent_scope.session_id, Some(group.id));
        assert!(app.agent_question.contains("原文"));
        assert!(app.agent_executions.is_empty());
        let _ = app.update(Message::SelectAgentConversation(original));
        assert_eq!(app.agent_question, "保留的草稿");
        dispatch(&mut app, Event::Go("2026-03-15".to_string()));
        dispatch(&mut app, Event::AskDay);
        assert_eq!(scope_date(app.agent_scope.start_at_ms), "2026-03-15");
        assert_eq!(scope_end_date(app.agent_scope.end_at_ms), "2026-03-15");
        assert!(app.agent_scope.session_id.is_none());
        assert!(app.agent_executions.is_empty());
    }

    #[tokio::test]
    async fn actual_day_query_filters_dates_and_ignores_stale_completions() {
        use futures_util::StreamExt;
        let dir = tempfile::tempdir().unwrap();
        let mut app = startup(&dir);
        let previous = app.library.pending.begin();
        let task = app.update(Event::Go("2026-03-15".into()).into());
        dispatch(&mut app, Event::Loaded(previous, Err("stale".into())));
        assert!(app.library.page_error.is_none());
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = stream.next().await {
            if let iced_runtime::Action::Output(message) = action {
                let _ = app.update(message);
            }
        }
        assert!(!app.library.day.hits.is_empty());
        for hit in &app.library.day.hits {
            assert_eq!(scope_date(Some(hit.message.timestamp_ms)), "2026-03-15");
            assert_eq!(hit.message.kind, MessageKind::Text);
        }
        dispatch(&mut app, Event::Compose);
        assert!(app.library.dirty);
        dispatch(&mut app, Event::Save);
        dispatch(&mut app, Event::Export);
        let path = fs::read_dir(dir.path().join("exports"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert!(
            fs::read_to_string(path)
                .unwrap()
                .contains(&app.library.day.hits[0].message.content)
        );
    }

    #[test]
    fn reminder_repeat_skips_missed_days_and_handles_leap_years() {
        let local = |y, m, d| Local.with_ymd_and_hms(y, m, d, 10, 20, 0).single().unwrap();
        let mut r = Reminder {
            when: local(2024, 2, 29).timestamp(),
            title: "提醒".into(),
            repeat: Repeat::Daily,
        };
        let now = local(2026, 12, 19);
        assert_eq!(r.next(now), Some(local(2026, 12, 20).timestamp()));
        r.repeat = Repeat::Yearly;
        assert_eq!(r.next(now), Some(local(2028, 2, 29).timestamp()));
        r.repeat = Repeat::Once;
        assert_eq!(r.next(now), None);
    }

    #[test]
    fn text_template_roundtrip_writes_a_draft_without_running_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = startup(&dir);
        dispatch(&mut app, Event::SkillName("周报".into()));
        app.library.skill_body = text_editor::Content::with_text("按时间整理。");
        dispatch(&mut app, Event::SaveSkill);
        let mut app = startup(&dir);
        dispatch(&mut app, Event::EditSkill(Some("周报".into())));
        dispatch(&mut app, Event::ApplySkill);
        assert_eq!(app.agent_question, "按时间整理。");
        assert!(app.agent_executions.is_empty());
        dispatch(&mut app, Event::RemoveSkill);
        assert_eq!(app.library.book.skills.len(), 1);
        dispatch(&mut app, Event::RemoveSkill);
        assert!(app.library.book.skills.is_empty());
    }
}

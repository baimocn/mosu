use std::{collections::VecDeque, path::Path, time::Duration};

use chrono::{DateTime, Utc};
use mosu_bot::{BotService, ChatMessage};
use uuid::Uuid;

use super::{
    Config, Fault, Outcome, Status,
    api::{Api, Event, Message, Receipt},
    store::{self, Attempt, Checkpoint, Pending, Store},
    valid_id,
};

struct Turn {
    thread: String,
    sender: String,
    question: String,
    answer: String,
}

pub struct Worker {
    config: Config,
    send: bool,
    api: Api,
    store: Store,
    state: Checkpoint,
    bot: BotService,
    history: VecDeque<Turn>,
    awaiting: Option<Turn>,
    previews: Vec<String>,
    last_fault: Option<Fault>,
}

fn now() -> i64 {
    Utc::now().timestamp()
}

fn fresh(timestamp: &str, age: i64) -> bool {
    DateTime::parse_from_rfc3339(timestamp)
        .is_ok_and(|ts| (-5..=age).contains(&(now() - ts.timestamp())))
}

fn cursor(raw: &str) -> Outcome<u64> {
    raw.parse().map_err(|_| Fault::Protocol)
}

impl Worker {
    pub fn open(dir: &Path, config: Config, send: bool, bot: BotService) -> Outcome<Self> {
        config.validate(send)?;
        let store = Store::acquire(dir)?;
        let state = store.load()?;
        let api = Api::new(&config, store::token(dir)?)?;
        Ok(Self {
            config,
            send,
            api,
            store,
            state,
            bot,
            history: VecDeque::new(),
            awaiting: None,
            previews: vec![],
            last_fault: None,
        })
    }

    /// Only the interactive preview command should consume these, never a journal.
    pub fn take_previews(&mut self) -> Vec<String> {
        std::mem::take(&mut self.previews)
    }

    fn publish(&self, running: bool) -> Outcome<Status> {
        let status = Status {
            running,
            paused: self.store.control()?.paused,
            sending: self.send,
            updated_at: now(),
            direct_count: self.config.direct_ids.len(),
            group_count: self.config.group_ids.len(),
            accepted: self.state.accepted,
            declined: self.state.declined,
            previews: self.state.previews,
            skipped: self.state.skipped,
            fault: self.last_fault,
        };
        self.store.publish(&status)?;
        Ok(status)
    }

    pub fn stop(&self) -> Outcome<()> {
        self.publish(false)?;
        Ok(())
    }

    /// One bounded page. Network and login faults are observable, retryable states.
    /// Storage errors stop the caller rather than risking another delivery.
    pub async fn tick(&mut self) -> Outcome<Status> {
        self.previews.clear();
        self.last_fault = self.poll().await.err();
        if self.last_fault == Some(Fault::Storage) {
            return Err(Fault::Storage);
        }
        self.publish(true)
    }

    async fn seed(&mut self) -> Outcome<()> {
        let page = self.api.events(None).await?;
        cursor(&page.next_cursor)?;
        self.state.cursor = Some(page.next_cursor);
        self.store.save(&self.state)
    }

    async fn poll(&mut self) -> Outcome<()> {
        let control = self.store.control()?;
        self.store.unchanged(&self.config, &control.revision)?;
        self.api.online(&self.config).await?;
        let binding = (self.config.clone(), control.revision.clone(), self.send);
        if let Some(pending) = &self.state.pending {
            // A restart or lost HTTP response must never result in a second POST.
            if !self.send
                || !self.state.binding.as_ref().is_some_and(|(c, _, _)| {
                    c.account_id == self.config.account_id
                        && c.own_username == self.config.own_username
                        && c.port == self.config.port
                })
            {
                return Err(Fault::Review);
            }
            let result = self.api.lookup(&pending.key).await;
            self.settle(result)?;
        }
        if self.state.binding.as_ref() != Some(&binding) {
            self.state.binding = Some(binding);
            self.state.cursor = None;
            self.history.clear();
        }
        let Some(after) = self.state.cursor.as_deref() else {
            return self.seed().await;
        };
        let mut prev = cursor(after)?;
        let page = match self.api.events(Some(after)).await {
            Err(Fault::Expired) => {
                self.history.clear();
                self.state.cursor = None;
                self.seed().await?;
                return Err(Fault::Expired);
            }
            result => result?,
        };
        for event in page.items {
            let position = cursor(&event.cursor)?;
            if position <= prev
                || event
                    .account_id
                    .as_ref()
                    .is_some_and(|id| id != &self.config.account_id)
            {
                return Err(Fault::Protocol);
            }
            prev = position;
            if event.kind == "message.committed" {
                self.store.unchanged(&self.config, &control.revision)?;
                match self.process(&event, &control.revision).await {
                    Ok(true) => continue, // already checkpointed before generation
                    Ok(false) | Err(Fault::Missing) => self.state.skipped += 1,
                    Err(fault) => return Err(fault),
                }
            }
            self.state.cursor = Some(event.cursor);
            self.store.save(&self.state)?;
        }
        Ok(())
    }

    fn admitted(&self, msg: &Message, group: bool) -> bool {
        let Some(sender) = msg.sender_id.as_deref().filter(|id| valid_id(id)) else {
            return false;
        };
        msg.account_id == self.config.account_id
            && sender != self.config.own_username
            && msg.direction.as_deref() == Some("incoming")
            && msg.r#type == 1
            && msg.recall.is_none()
            && msg
                .created_at
                .as_deref()
                .is_some_and(|ts| fresh(ts, self.config.max_age_secs))
            && msg
                .body
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty() && s.len() <= 4096)
            && if group {
                msg.mentions["state"] == "known"
                    && msg.mentions["self"] == true
                    && msg.mentions["all"] == false
            } else {
                sender == msg.thread_id
            }
    }

    fn context(&self, thread: &str, sender: &str) -> Vec<ChatMessage> {
        let mut selected = self
            .history
            .iter()
            .rev()
            .filter(|turn| turn.thread == thread && turn.sender == sender)
            .take(4)
            .collect::<Vec<_>>();
        selected.reverse();
        selected
            .into_iter()
            .flat_map(|turn| {
                [
                    ChatMessage::user(&turn.question),
                    ChatMessage::assistant(&turn.answer),
                ]
            })
            .collect()
    }

    async fn process(&mut self, event: &Event, revision: &str) -> Outcome<bool> {
        let data = &event.data;
        if data["origin"] != "live"
            || data["direction"] != "incoming"
            || !fresh(&event.created_at, self.config.max_age_secs)
        {
            return Ok(false);
        }
        let Some(id) = data["messageId"].as_str().filter(|id| valid_id(id)) else {
            return Ok(false);
        };
        let Some(thread) = data["threadId"].as_str() else {
            return Ok(false);
        };
        let group = self.config.group_ids.iter().any(|v| v == thread);
        if !group && !self.config.direct_ids.iter().any(|v| v == thread) {
            return Ok(false);
        }

        let time = now();
        self.state.recent.retain(|a| a.time > time - 3600);
        if self.state.recent.len() >= self.config.max_per_hour
            || self.state.recent.iter().any(|a| {
                a.thread == thread && (a.message == id || time - a.time < self.config.cooldown_secs)
            })
        {
            return Ok(false);
        }
        self.api.online(&self.config).await?;
        let msg = self.api.message(id).await?;
        if msg.id != id
            || msg.thread_id != thread
            || !self.admitted(&msg, group)
            || !self.api.current(&msg, group).await?
        {
            return Ok(false);
        }
        self.store.unchanged(&self.config, revision)?;
        // Reserve this attempt before invoking the model. A crash can skip an
        // answer, but will never replay an unfinished generation as a fresh turn.
        self.state.cursor = Some(event.cursor.clone());
        self.state.recent.push(Attempt {
            thread: thread.to_owned(),
            message: id.into(),
            time,
        });
        self.store.save(&self.state)?;
        self.last_fault = None;
        self.publish(true)?;
        let sender = msg.sender_id.as_deref().unwrap_or_default();
        let question = msg.body.as_deref().unwrap_or_default();
        let context = self.context(thread, sender);
        let draft =
            tokio::time::timeout(Duration::from_secs(35), self.bot.draft(question, &context))
                .await
                .ok()
                .and_then(Result::ok);
        let Some(reply) = draft.filter(|r| {
            r.passed
                && !r.reply.trim().is_empty()
                && !r.reply.chars().any(|c| c.is_control() && c != '\n')
        }) else {
            self.state.declined += 1;
            self.store.save(&self.state)?;
            return Err(Fault::Model);
        };
        self.store.unchanged(&self.config, revision)?;
        if !self.send {
            self.state.previews += 1;
            self.previews.push(reply.reply);
            self.store.save(&self.state)?;
            return Ok(true);
        }

        // Let a manual reply, new message, recall, pause or account change win.
        self.api.online(&self.config).await?;
        if self.api.message(id).await? != msg
            || !self.api.current(&msg, group).await?
            || !self.admitted(&msg, group)
            || !fresh(&event.created_at, self.config.max_age_secs)
        {
            return Ok(false);
        }
        self.store.unchanged(&self.config, revision)?;
        let key = Uuid::new_v4().to_string();
        self.state.pending = Some(Pending {
            key: key.clone(),
            thread: thread.into(),
        });
        self.store.save(&self.state)?;
        if let Err(fault) = self.store.unchanged(&self.config, revision) {
            // Still before POST, so there is no ambiguity to resolve.
            self.state.pending = None;
            self.store.save(&self.state)?;
            return Err(fault);
        }
        self.awaiting = Some(Turn {
            thread: thread.into(),
            sender: sender.into(),
            question: question.into(),
            answer: reply.reply.clone(),
        });
        let result = self.api.send(&key, thread, &reply.reply).await;
        self.settle(result)?;
        Ok(true)
    }

    fn settle(&mut self, result: Outcome<Receipt>) -> Outcome<()> {
        let pending = self.state.pending.as_ref().ok_or(Fault::Storage)?;
        let receipt = result.map_err(|_| Fault::Review)?;
        if receipt.account_id != self.config.account_id || receipt.destination != pending.thread {
            return Err(Fault::Review);
        }
        match receipt.state.as_str() {
            "queued" | "submitting" => return Err(Fault::Pending),
            "accepted" => {
                self.state.accepted += 1;
                if let Some(turn) = self.awaiting.take() {
                    self.history.push_back(turn);
                    if self.history.len() > 64 {
                        self.history.pop_front();
                    }
                }
            }
            "failed" | "cancelled" => {
                self.state.declined += 1;
                self.awaiting = None;
            }
            _ => return Err(Fault::Review),
        }
        self.state.pending = None;
        self.store.save(&self.state)
    }
}

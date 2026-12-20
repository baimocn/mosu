//! One generation per operation. Finishing a superseded or cancelled task is a no-op.
use std::time::Instant;

#[derive(Debug, Default)]
pub struct Request {
    generation: u64,
    handle: Option<iced::task::Handle>,
    pub started_at: Option<Instant>,
}

impl Request {
    /// Drop superseded futures promptly. An already-running blocking worker
    /// can still finish, so its completion must also pass the generation check.
    pub(super) fn perform<T: Send + 'static>(
        &mut self,
        future: impl Future<Output = T> + Send + 'static,
        done: impl Fn(u64, T) -> super::Message + Send + 'static,
    ) -> iced::Task<super::Message> {
        let id = self.begin();
        let (task, handle) =
            iced::Task::perform(future, move |result| done(id, result)).abortable();
        self.handle = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn begin(&mut self) -> u64 {
        self.cancel();
        self.generation = self.generation.wrapping_add(1);
        self.started_at = Some(Instant::now());
        self.generation
    }

    pub fn is_running(&self) -> bool {
        self.started_at.is_some()
    }

    pub(super) fn accepts(&self, id: u64) -> bool {
        self.is_running() && self.generation == id
    }

    pub(super) fn finish(&mut self, id: u64) -> bool {
        if !self.accepts(id) {
            return false;
        }
        self.cancel();
        true
    }

    pub(super) fn cancel(&mut self) {
        self.handle = None;
        self.started_at = None;
    }
}

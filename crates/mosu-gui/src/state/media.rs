//! Cache only media in the displayed page. Loading a different conversation
//! or a new timeline replaces its batch, independently of the other stream.
use super::*;
use futures_util::{StreamExt, stream};
use iced::widget::image::Handle;
use mosu_model::MediaRef;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MediaKey {
    pub source: SourceKind,
    pub id: String,
    pub moment_index: Option<usize>,
}

impl MediaKey {
    pub fn chat(message: &ChatMessage) -> Self {
        Self {
            source: message.source,
            id: message.id.clone(),
            moment_index: None,
        }
    }

    pub fn moment(moment: &Moment, index: usize) -> Self {
        Self {
            source: moment.source,
            id: moment.id.clone(),
            moment_index: Some(index),
        }
    }
}

#[derive(Default)]
pub(crate) struct ImageBatch {
    generation: u64,
    active: Option<iced::task::Handle>,
    cache: HashMap<MediaKey, Result<Handle, String>>,
}

impl ImageBatch {
    pub fn clear(&mut self) {
        self.active = None;
        self.generation = self.generation.wrapping_add(1);
        self.cache.clear();
    }

    pub fn get(&self, key: &MediaKey) -> Option<&Result<Handle, String>> {
        self.cache.get(key)
    }

    pub(super) fn load(
        &mut self,
        items: impl IntoIterator<Item = (MediaKey, MediaRef)>,
    ) -> Task<Message> {
        self.active = None;
        self.generation = self.generation.wrapping_add(1);
        let request = self.generation;
        let mut retained = HashMap::new();
        let mut pending = Vec::new();
        for (key, media) in items {
            if !matches!(
                media.kind,
                MediaKind::Image | MediaKind::Emoticon | MediaKind::Thumbnail
            ) {
                continue;
            }
            if let Some(entry) = self.cache.remove(&key) {
                retained.insert(key, entry);
            } else {
                pending.push((key, media));
            }
        }
        self.cache = retained;
        if pending.is_empty() {
            return Task::none();
        }
        let stream = stream::iter(pending)
            .map(move |(key, media)| async move {
                let result = backend::resolve_media_bytes_async(key.source, media).await;
                Message::MediaResolved {
                    request,
                    key,
                    result,
                }
            })
            .buffer_unordered(4);
        let (task, handle) = Task::stream(stream).abortable();
        self.active = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn resolve(&mut self, request: u64, key: MediaKey, result: Result<Vec<u8>, String>) {
        if self.generation == request && self.active.is_some() {
            self.cache.insert(key, result.map(Handle::from_bytes));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_media_and_errors_cannot_replace_the_new_page() {
        let key = MediaKey {
            source: SourceKind::WeChat,
            id: "same".into(),
            moment_index: None,
        };
        let page = [(key.clone(), MediaRef::new(MediaKind::Image))];
        let mut images = ImageBatch::default();
        let _old = images.load(page.clone());
        let old = images.generation;
        images.clear();
        let _new = images.load(page);
        images.resolve(old, key.clone(), Ok(vec![1]));
        assert!(images.get(&key).is_none());
        images.resolve(images.generation, key.clone(), Ok(vec![2]));
        images.resolve(old, key.clone(), Err("late".into()));
        assert!(matches!(images.get(&key), Some(Ok(_))));
        let _ = images.load([]);
        assert!(images.get(&key).is_none());
    }
}

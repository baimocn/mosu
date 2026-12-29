//! Async archive services executed off the UI thread.
pub mod export;
pub mod poster;
pub mod search;
pub mod snapshot;
pub mod sql;

use mosu_model::Message;
use std::path::PathBuf;

/// The archive type is explicit so a failed index read cannot return preview records.
#[derive(Debug, Clone)]
pub enum Archive {
    Index(PathBuf),
    Sample(Vec<Message>),
}

//! Blocking index work runs outside the Iced update loop.
pub(crate) mod export;
pub(crate) mod poster;
pub(crate) mod search;
pub(crate) mod snapshot;
pub(crate) mod sql;

use mosu_model::Message;
use std::path::PathBuf;

/// The archive type is explicit so a failed index read cannot return preview records.
pub(crate) enum Archive {
    Index(PathBuf),
    Sample(Vec<Message>),
}

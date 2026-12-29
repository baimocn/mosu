//! Data source trait abstractions decoupling platform storage from upper layers.

use crate::error::Result;
use crate::query::MessageQuery;
use crate::types::{
    Account, Contact, MediaRef, Message, Moment, ResolvedMedia, Session, SourceKind,
};

/// Capability trait for resolving media references into bytes or local paths.
pub trait MediaResolver: Send + Sync {
    /// Resolves or decrypts a [`MediaRef`] into an accessible payload.
    fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia>;
}

/// Unified read-only data source abstraction implemented by WeChat and QQ NT adapters.
pub trait ChatDataSource: Send + Sync {
    /// Returns the platform kind represented by this data source.
    fn source_kind(&self) -> SourceKind;

    /// Lists available chat sessions ordered according to the backend.
    fn list_sessions(&self) -> Result<Vec<Session>>;

    /// Lists known contacts and groups for this data source.
    fn list_contacts(&self) -> Result<Vec<Contact>>;

    /// Queries messages matching the specified [`MessageQuery`] criteria.
    fn query_messages(&self, query: &MessageQuery) -> Result<Vec<Message>>;

    /// Resolves or decrypts a [`MediaRef`] into bytes and/or a local file path.
    fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia>;

    /// Returns metadata for the current account, if known.
    fn account(&self) -> Result<Option<Account>> {
        Ok(None)
    }

    /// Lists social Moments entries, if supported by this data source.
    fn list_moments(&self, _limit: usize, _offset: usize) -> Result<Vec<Moment>> {
        Ok(Vec::new())
    }
}

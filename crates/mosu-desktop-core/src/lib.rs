//! Shared pure-Rust desktop business logic for Mosu (index queries, dual-source sync,
//! freshness tracking, attachment organization, notebook persistence, streaming agent,
//! media/voice decoding, analytics and export).

pub mod attachments;
pub mod backend;
pub mod demo;
pub mod diagnostics;
pub mod diary;
pub mod moments_archive;
pub mod notebook;
pub mod samples;
pub mod services;

pub use attachments::{
    AttachmentCategory, AttachmentDirection, AttachmentEntry, AttachmentManifest,
    AttachmentManifestSummary, AttachmentQuery, AttachmentStatus, CopyExecutionReport,
    CopyPlanItem, CopyPlanPreview, execute_attachment_copy, preview_attachment_copy,
    query_attachments_async,
};
pub use diagnostics::{
    CacheBucketStat, CacheCleanupReport, CacheStorageStats, DiagnosticItem, DiagnosticReport,
    DuoInteractionReport, DuoMonthlyPoint, MediaGalleryItem, cleanup_stale_caches,
    compute_cache_storage_stats, compute_duo_report, export_duo_report_html,
    load_session_media_gallery, run_system_diagnostics_async,
};
pub use moments_archive::{
    MomentsArchiveReport, MomentsVaultStats, archive_moments_media_async,
    compute_moments_vault_stats, decrypt_wechat_sns_media, export_moments_html_album,
    moments_media_root, resolve_archived_moment_media, resolve_avatar_bytes_async,
};
pub use notebook::{
    Book, Clip, NotebookLoadResult, Reminder, Repeat, load_notebook, save_notebook,
};
pub use services::{
    Archive,
    export::ExportJob,
    poster,
    snapshot::{LightweightSyncUpdate, LoadedSnapshot, load_lightweight_sessions_update},
};

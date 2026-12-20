//! Export both the analytics selection and the export center through one path.
use super::Archive;
use crate::demo;
use mosu_analytics::exporter::write_incremental_export;
use mosu_analytics::{ExportFormat, ExportReport, SessionExportState, export_messages};
use mosu_index::IndexStore;
use mosu_model::{Message, SearchQuery};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::SystemTime;

const PAGE_SIZE: usize = 5_000;
const STATE_FILE: &str = ".mosu_export_state.json";

pub(crate) struct ExportJob {
    pub archive: Archive,
    pub query: SearchQuery,
    pub name: String,
    pub format: ExportFormat,
    pub out_dir: PathBuf,
    pub incremental: bool,
    pub anonymize: bool,
}

impl ExportJob {
    pub async fn run(self) -> Result<ExportReport, String> {
        tokio::task::spawn_blocking(move || self.write())
            .await
            .map_err(|e| format!("导出任务中断，请重试。{e}"))?
    }

    fn write(self) -> Result<ExportReport, String> {
        let Self {
            archive,
            mut query,
            name,
            format,
            mut out_dir,
            incremental,
            anonymize,
        } = self;
        query.kinds.sort_by_key(|kind| *kind as u8);
        query.kinds.dedup();

        let (archive_id, mut messages) = match archive {
            Archive::Sample(mut sample) => {
                out_dir.push("演示数据");
                sample.retain(|m| {
                    query.source.is_none_or(|source| m.source == source)
                        && query
                            .session_id
                            .as_ref()
                            .is_none_or(|id| &m.session_id == id)
                        && query
                            .start_ts_ms
                            .is_none_or(|start| m.timestamp_ms >= start)
                        && query.end_ts_ms.is_none_or(|end| m.timestamp_ms <= end)
                        && (query.kinds.is_empty() || query.kinds.contains(&m.kind))
                });
                (None, sample)
            }
            Archive::Index(path) => {
                let path = path
                    .canonicalize()
                    .map_err(|e| format!("定位索引失败：{e}"))?;
                let store = IndexStore::open_readonly(&path)
                    .map_err(|e| format!("打开只读索引失败：{e}"))?;
                let messages = read_messages(&store, &query)?;
                (Some(path), messages)
            }
        };
        let scope = serde_json::json!([
            archive_id
                .as_deref()
                .map(|p| p.as_os_str().as_encoded_bytes()),
            anonymize,
            query.source,
            query.session_id,
            query.start_ts_ms,
            query.end_ts_ms,
            query.kinds,
            format,
            name
        ]);
        let key = alias("导出", &scope.to_string());

        let name = if anonymize {
            out_dir.push("演示脱敏");
            for message in &mut messages {
                anonymize_message(message);
            }
            alias("脱敏归档", &key)
        } else {
            name
        };
        messages.sort_by(|a, b| {
            (a.timestamp_ms, a.source, &a.id).cmp(&(b.timestamp_ms, b.source, &b.id))
        });

        write_artifact(&out_dir, &key, &name, format, &messages, incremental)
    }
}

fn read_messages(store: &IndexStore, query: &SearchQuery) -> Result<Vec<Message>, String> {
    let read_error = |e| format!("读取导出数据失败：{e}");
    // Keep the count, pages and boundary lookups on the same SQLite snapshot.
    let _snapshot = store
        .connection()
        .unchecked_transaction()
        .map_err(|e| format!("开启索引读取快照失败：{e}"))?;
    let mut page_query = query.clone();
    page_query.limit = PAGE_SIZE;
    page_query.offset = 0;
    let mut all = Vec::new();
    loop {
        let page = store.search(&page_query).map_err(read_error)?;
        if !page.truncated {
            all.extend(page.hits.into_iter().map(|hit| hit.message));
            return Ok(all);
        }

        // Read the entire boundary timestamp once, even when it spans pages,
        // then advance by a disjoint time range without large OFFSET scans.
        let boundary = page
            .hits
            .last()
            .ok_or("导出分页未返回消息")?
            .message
            .timestamp_ms;
        all.extend(
            page.hits
                .into_iter()
                .map(|hit| hit.message)
                .filter(|m| m.timestamp_ms > boundary),
        );
        all.extend(
            store
                .messages_for_analytics(
                    query.source,
                    query.session_id.as_deref(),
                    Some(boundary),
                    Some(boundary),
                    &query.kinds,
                )
                .map_err(read_error)?,
        );
        match boundary.checked_sub(1) {
            Some(end) if query.start_ts_ms.is_none_or(|start| end >= start) => {
                page_query.end_ts_ms = Some(end);
            }
            _ => return Ok(all),
        }
    }
}

fn anonymize_message(message: &mut Message) {
    let source = message.source.as_str();
    message.id = alias("消息", &format!("{source}:{}", message.id));
    message.session_id = alias("会话", &format!("{source}:{}", message.session_id));
    if !message.sender_id.is_empty() {
        message.sender_id = alias("成员", &format!("{source}:id:{}", message.sender_id));
    }
    if !message.sender_name.is_empty() {
        message.sender_name = if message.sender_id.is_empty() {
            alias("成员", &format!("{source}:name:{}", message.sender_name))
        } else {
            message.sender_id.clone()
        };
    }
    if !message.content.is_empty() {
        // Free-form text may consist entirely of characters retained by the UI mask.
        message.content = "[内容已脱敏]".into();
    }
    message.media = None;
    message.raw_type = 0;
}

fn alias(kind: &str, value: &str) -> String {
    format!("{kind}_{:016x}", demo::pseudonym(value))
}

#[derive(Default, Serialize, Deserialize)]
struct DirectoryState {
    // Keep legacy checkpoints readable, but they do not establish ownership of
    // any file because their keys omitted filters, source and format.
    #[serde(default)]
    sessions: BTreeMap<String, SessionExportState>,
    #[serde(default)]
    artifacts: BTreeMap<String, Artifact>,
}

#[derive(Serialize, Deserialize)]
struct Artifact {
    filename: String,
    checkpoint: Checkpoint,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous: Option<Checkpoint>,
}

#[derive(Serialize, Deserialize)]
struct Checkpoint {
    version: FileVersion,
    cursors: BTreeMap<String, Cursor>,
}

#[derive(PartialEq, Serialize, Deserialize)]
struct FileVersion {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    inode: u64,
}

impl FileVersion {
    fn read(path: &Path) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "导出产物应为普通文件",
            ));
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?,
            #[cfg(unix)]
            inode: metadata.ino(),
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Cursor {
    timestamp_ms: i64,
    ids: BTreeSet<String>,
}

fn record_message(cursors: &mut BTreeMap<String, Cursor>, message: &Message) -> bool {
    let stream = format!("{}:{}", message.source, message.session_id);
    let cursor = cursors.entry(stream).or_insert_with(|| Cursor {
        timestamp_ms: message.timestamp_ms,
        ids: BTreeSet::new(),
    });
    match message.timestamp_ms.cmp(&cursor.timestamp_ms) {
        Ordering::Less => false,
        Ordering::Equal => cursor.ids.insert(message.id.clone()),
        Ordering::Greater => {
            cursor.timestamp_ms = message.timestamp_ms;
            cursor.ids.clear();
            cursor.ids.insert(message.id.clone());
            true
        }
    }
}

fn write_artifact(
    out_dir: &Path,
    key: &str,
    name: &str,
    format: ExportFormat,
    messages: &[Message],
    incremental: bool,
) -> Result<ExportReport, String> {
    let output_error = |e| format!("写入导出产物失败：{e}");
    fs::create_dir_all(out_dir).map_err(output_error)?;
    // Serialize read/modify/write across jobs and GUI processes sharing this directory.
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(out_dir.join(".mosu_export.lock"))
        .map_err(output_error)?;
    lock.lock().map_err(output_error)?;

    let state_path = out_dir.join(STATE_FILE);
    let mut state: DirectoryState = match fs::read(&state_path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("读取增量状态失败：{e}"))?
        }
        Err(e) if e.kind() == ErrorKind::NotFound => DirectoryState::default(),
        Err(e) => return Err(format!("读取增量状态失败：{e}")),
    };
    let owned = state.artifacts.remove(key);
    let free_filename = || available_filename(out_dir, &state, name, key, format);
    let (filename, previous) = if let Some(artifact) = owned {
        if !artifact.filename.starts_with("mosu_")
            || Path::new(&artifact.filename).file_name() != Some(artifact.filename.as_ref())
        {
            return Err("增量状态包含无效文件名".into());
        }
        match FileVersion::read(&out_dir.join(&artifact.filename)) {
            Ok(version) if version == artifact.checkpoint.version => {
                (artifact.filename, Some(artifact.checkpoint))
            }
            Ok(version) => match artifact.previous.filter(|old| version == old.version) {
                Some(old) => (artifact.filename, Some(old)),
                None => (free_filename().map_err(output_error)?, None),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => (artifact.filename, None),
            Err(e) if e.kind() == ErrorKind::InvalidData => {
                (free_filename().map_err(output_error)?, None)
            }
            Err(e) => return Err(output_error(e)),
        }
    } else {
        (free_filename().map_err(output_error)?, None)
    };
    let out_path = out_dir.join(&filename);
    let tracked = incremental && previous.is_some();
    let mut cursors = previous
        .as_ref()
        .filter(|_| incremental)
        .map(|checkpoint| checkpoint.cursors.clone())
        .unwrap_or_default();

    let mut new_messages = Vec::new();
    for message in messages {
        if record_message(&mut cursors, message) && tracked {
            new_messages.push(message.clone());
        }
    }
    let exported_count = if tracked {
        new_messages.len()
    } else {
        messages.len()
    };
    let last_ts_ms = cursors.values().map(|cursor| cursor.timestamp_ms).max();
    if incremental && exported_count == 0 {
        return Ok(ExportReport {
            format,
            out_path,
            exported_count,
            last_ts_ms,
        });
    }

    let staging = StagingDir::new(out_dir).map_err(output_error)?;
    let staged_output = staging.0.join("output");
    if tracked {
        if format != ExportFormat::Html {
            fs::copy(&out_path, &staged_output).map_err(output_error)?;
        }
        write_incremental_export(messages, &new_messages, name, format, &staged_output)
            .map_err(|e| format!("增量导出失败：{e}"))?;
    } else {
        export_messages(messages, name, format, &staged_output)
            .map_err(|e| format!("导出失败：{e}"))?;
    }

    let version = FileVersion::read(&staged_output).map_err(output_error)?;
    state.artifacts.insert(
        key.into(),
        Artifact {
            filename,
            checkpoint: Checkpoint { version, cursors },
            previous,
        },
    );
    let staged_state = staging.0.join("state");
    let bytes = serde_json::to_vec_pretty(&state).map_err(|e| format!("编码增量状态失败：{e}"))?;
    fs::write(&staged_state, bytes).map_err(|e| format!("保存增量状态失败：{e}"))?;
    // Save both checkpoints before replacing the file. After an interruption,
    // the file still selects the checkpoint that actually produced it.
    fs::rename(staged_state, state_path).map_err(|e| format!("保存增量状态失败：{e}"))?;
    fs::rename(&staged_output, &out_path).map_err(output_error)?;
    Ok(ExportReport {
        format,
        out_path,
        exported_count,
        last_ts_ms,
    })
}

fn available_filename(
    dir: &Path,
    state: &DirectoryState,
    name: &str,
    key: &str,
    format: ExportFormat,
) -> io::Result<String> {
    let ext = match format {
        ExportFormat::Html => "html",
        ExportFormat::Json => "json",
        ExportFormat::Csv => "csv",
        ExportFormat::Txt => "txt",
    };
    let mut safe_name = String::new();
    for ch in name.chars() {
        let ch = if ch.is_alphanumeric() || matches!(ch, '_' | '-') {
            ch
        } else {
            '_'
        };
        if safe_name.len() + ch.len_utf8() > 180 {
            break;
        }
        safe_name.push(ch);
    }
    if safe_name.is_empty() {
        safe_name.push_str("export");
    }
    for i in 0u64.. {
        let filename = match i {
            0 => format!("mosu_{safe_name}.{ext}"),
            1 => format!("mosu_{safe_name}_{key}.{ext}"),
            _ => format!("mosu_{safe_name}_{key}_{i}.{ext}"),
        };
        if state
            .artifacts
            .values()
            .any(|artifact| artifact.filename == filename)
        {
            continue;
        }
        match fs::symlink_metadata(dir.join(&filename)) {
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(filename),
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

struct StagingDir(PathBuf);

impl StagingDir {
    fn new(dir: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let seq = NEXT.fetch_add(1, Relaxed);
            let path = dir.join(format!(".mosu_export_{}_{seq}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mosu_model::{MediaKind, MediaRef, MessageKind, SourceKind};
    use serde_json::Value;

    const TITLE: &str = "Private/Session/Title";
    const SESSION: &str = "private-session-id";
    const ID: &str = "private-message-id";
    const SENDER: &str = "private-sender-id";
    const SENDER_NAME: &str = "private-sender-name";
    const CONTENT: &str = "🙈🙊";
    const MEDIA_PATH: &str = "/private-profile/media.dat";
    const MEDIA_HASH: &str = "private-media-checksum";

    fn temp() -> StagingDir {
        StagingDir::new(&std::env::temp_dir()).unwrap()
    }

    fn message(source: SourceKind, id: &str, timestamp_ms: i64) -> Message {
        Message {
            id: id.into(),
            session_id: SESSION.into(),
            source,
            kind: MessageKind::Text,
            timestamp_ms,
            is_self: false,
            sender_id: SENDER.into(),
            sender_name: SENDER_NAME.into(),
            content: CONTENT.into(),
            media: Some(
                MediaRef::new(MediaKind::File)
                    .with_md5(MEDIA_HASH)
                    .with_local_path(MEDIA_PATH),
            ),
            raw_type: 7314039,
        }
    }

    fn insert(store: &IndexStore, message: &Message) {
        let kind = serde_json::to_value(message.kind).unwrap();
        let media = message
            .media
            .as_ref()
            .map(|media| serde_json::to_string(media).unwrap());
        store
            .connection()
            .execute(
                "INSERT INTO unified_messages (source, id, session_id, kind, timestamp_ms,
                is_self, sender_id, sender_name, content, media_json, raw_type)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                (
                    message.source.as_str(),
                    &message.id,
                    &message.session_id,
                    kind.as_str().unwrap(),
                    message.timestamp_ms,
                    message.is_self,
                    &message.sender_id,
                    &message.sender_name,
                    &message.content,
                    media,
                    message.raw_type,
                ),
            )
            .unwrap();
    }

    fn job(archive: Archive, out_dir: &Path) -> ExportJob {
        ExportJob {
            archive,
            query: SearchQuery::new(""),
            name: TITLE.into(),
            format: ExportFormat::Json,
            out_dir: out_dir.into(),
            incremental: true,
            anonymize: false,
        }
    }

    fn json(path: &Path) -> Value {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn export_regression_separates_source_session_date_kind_and_format() {
        let temp = temp();
        let db = temp.0.join("messages.db");
        let store = IndexStore::open(&db).unwrap();
        use SourceKind::{QqNt, WeChat};

        insert(&store, &message(WeChat, ID, 300));
        insert(&store, &message(QqNt, ID, 10));
        let mut other = message(WeChat, "same-title-other-chat", 20);
        other.session_id = "another-chat".into();
        insert(&store, &other);
        let mut image = message(WeChat, "older-image", 20);
        image.kind = MessageKind::Image;
        insert(&store, &image);
        let out = temp.0.join("out");
        let run = |source, session: &str, bounds: (Option<i64>, Option<i64>), kinds, format| {
            let mut job = job(Archive::Index(db.clone()), &out);
            job.query.source = source;
            job.query.session_id = Some(session.into());
            (job.query.start_ts_ms, job.query.end_ts_ms) = bounds;
            job.query.kinds = kinds;
            job.format = format;
            job.write().unwrap()
        };
        let unrestricted = (None, None);
        let full = run(
            Some(WeChat),
            SESSION,
            unrestricted,
            vec![],
            ExportFormat::Json,
        );
        assert_eq!(full.exported_count, 2);
        let qq = run(
            Some(QqNt),
            SESSION,
            unrestricted,
            vec![],
            ExportFormat::Json,
        );
        assert_eq!(qq.exported_count, 1);
        assert_eq!(json(&qq.out_path)["messages"][0]["source"], "qqnt");
        let same_title = run(
            Some(WeChat),
            "another-chat",
            unrestricted,
            vec![],
            ExportFormat::Json,
        );
        assert_eq!(same_title.exported_count, 1);
        let old_dates = run(
            Some(WeChat),
            SESSION,
            (Some(20), Some(20)),
            vec![],
            ExportFormat::Json,
        );
        assert_eq!(old_dates.exported_count, 1);
        let images = run(
            Some(WeChat),
            SESSION,
            unrestricted,
            vec![MessageKind::Image],
            ExportFormat::Json,
        );
        assert_eq!(images.exported_count, 1);
        let csv = run(
            Some(WeChat),
            SESSION,
            unrestricted,
            vec![],
            ExportFormat::Csv,
        );
        assert_eq!(csv.exported_count, 2);
        assert_eq!(
            [&full, &qq, &same_title, &old_dates, &images, &csv]
                .map(|r| &r.out_path)
                .into_iter()
                .collect::<BTreeSet<_>>()
                .len(),
            6
        );
        assert_eq!(json(&full.out_path)["exported_count"], 2);
        assert_eq!(
            run(
                Some(WeChat),
                SESSION,
                unrestricted,
                vec![MessageKind::Image, MessageKind::Image],
                ExportFormat::Json
            )
            .exported_count,
            0
        );
        assert_eq!(
            run(
                Some(WeChat),
                SESSION,
                (Some(20), Some(20)),
                vec![],
                ExportFormat::Json
            )
            .exported_count,
            0
        );

        let all = || job(Archive::Index(db.clone()), &out).write().unwrap();
        assert_eq!(all().exported_count, 4);
        // QQ is below the WeChat high-water mark and one new ID sorts before
        // the already-exported ID at the exact same millisecond.
        insert(&store, &message(QqNt, "a", 10));
        insert(&store, &message(QqNt, "b", 11));
        let delta = all();
        assert_eq!(delta.exported_count, 2);
        assert_eq!(json(&delta.out_path)["exported_count"], 6);
        assert_eq!(all().exported_count, 0);
        assert_eq!(
            run(
                Some(QqNt),
                SESSION,
                unrestricted,
                vec![],
                ExportFormat::Json
            )
            .exported_count,
            2
        );
    }

    #[test]
    fn export_regression_masks_artifacts_and_checkpoints_in_each_directory() {
        let temp = temp();
        let db = temp.0.join("messages.db");
        let store = IndexStore::open(&db).unwrap();
        let shared = message(SourceKind::WeChat, ID, 100);
        let other = message(SourceKind::QqNt, ID, 100);
        insert(&store, &shared);
        insert(&store, &other);
        let out = temp.0.join("out");
        let raw = job(Archive::Index(db.clone()), &out).write().unwrap();
        assert_eq!(raw.exported_count, 2);
        assert!(
            fs::read_to_string(&raw.out_path)
                .unwrap()
                .contains(MEDIA_PATH)
        );

        let make_sample = || Archive::Sample(vec![shared.clone(), other.clone()]);
        let sample = job(make_sample(), &out).write().unwrap();
        assert_eq!(
            sample.out_path.parent(),
            Some(out.join("演示数据").as_path())
        );
        assert_eq!(sample.exported_count, 2);

        let masked_root = out.join("演示脱敏");
        let sample_masked_root = out.join("演示数据").join("演示脱敏");
        let mut masked_json = None;
        for format in [
            ExportFormat::Json,
            ExportFormat::Html,
            ExportFormat::Csv,
            ExportFormat::Txt,
        ] {
            for (archive, parent) in [
                (Archive::Index(db.clone()), &masked_root),
                (make_sample(), &sample_masked_root),
            ] {
                let mut job = job(archive, &out);
                job.anonymize = true;
                job.format = format;
                let report = job.write().unwrap();
                assert_eq!(report.exported_count, 2);
                assert_eq!(report.out_path.parent(), Some(parent.as_path()));
                let content = fs::read_to_string(&report.out_path).unwrap();
                let state = fs::read_to_string(parent.join(STATE_FILE)).unwrap();
                let filename = report.out_path.file_name().unwrap().to_str().unwrap();
                assert!(filename.starts_with("mosu_脱敏归档_"));
                assert!(content.contains("[内容已脱敏]"));
                for secret in [
                    TITLE,
                    "Private_Session_Title",
                    SESSION,
                    ID,
                    SENDER,
                    SENDER_NAME,
                    CONTENT,
                    MEDIA_PATH,
                    MEDIA_HASH,
                    "7314039",
                ] {
                    assert!(!filename.contains(secret), "{filename} contains {secret}");
                    assert!(!content.contains(secret), "artifact contains {secret}");
                    assert!(!state.contains(secret), "checkpoint contains {secret}");
                }
                if format == ExportFormat::Json {
                    let data = json(&report.out_path);
                    let messages = data["messages"].as_array().unwrap();
                    assert_ne!(messages[0]["id"], messages[1]["id"]);
                    assert_ne!(messages[0]["session_id"], messages[1]["session_id"]);
                    assert_eq!(messages[0]["raw_type"], 0);
                    assert!(messages[0].get("media").is_none());
                    if parent == &masked_root {
                        masked_json = Some(report.out_path);
                    }
                }
            }
        }
        insert(&store, &message(SourceKind::WeChat, "masked-delta", 100));
        for format in [
            ExportFormat::Json,
            ExportFormat::Html,
            ExportFormat::Csv,
            ExportFormat::Txt,
        ] {
            let run = || {
                let mut masked = job(Archive::Index(db.clone()), &out);
                masked.anonymize = true;
                masked.format = format;
                masked.write().unwrap()
            };
            let delta = run();
            assert_eq!(delta.exported_count, 1);
            let content = fs::read_to_string(&delta.out_path).unwrap();
            assert_eq!(content.matches("[内容已脱敏]").count(), 3);
            if format == ExportFormat::Json {
                assert_eq!(Some(&delta.out_path), masked_json.as_ref());
                assert_eq!(json(&delta.out_path)["exported_count"], 3);
            }
            assert_eq!(run().exported_count, 0);
        }
        assert!(
            !fs::read_to_string(masked_root.join(STATE_FILE))
                .unwrap()
                .contains("masked-delta")
        );
        assert_eq!(json(&raw.out_path)["exported_count"], 2);
    }

    #[test]
    fn export_regression_reads_all_pages_with_shared_boundary_timestamps() {
        let temp = temp();
        let db = temp.0.join("messages.db");
        let store = IndexStore::open(&db).unwrap();
        let tx = store.connection().unchecked_transaction().unwrap();
        let mut expected = BTreeSet::new();
        for i in 0..(2 * PAGE_SIZE + 15) {
            let source = if i % 2 == 0 {
                SourceKind::WeChat
            } else {
                SourceKind::QqNt
            };
            let ts = if i < PAGE_SIZE - 5 {
                30
            } else if i < PAGE_SIZE + 10 {
                20
            } else {
                10
            };
            let id = format!("batch-{}", i / 2);
            insert(&store, &message(source, &id, ts));
            expected.insert((source.as_str().to_owned(), id));
        }
        insert(&store, &message(SourceKind::WeChat, "outside-start", 9));
        insert(&store, &message(SourceKind::WeChat, "outside-end", 31));
        tx.commit().unwrap();

        let mut job = job(Archive::Index(db), &temp.0.join("out"));
        job.query.start_ts_ms = Some(10);
        job.query.end_ts_ms = Some(30);
        // Export must ignore preview pagination settings.
        job.query.offset = 80;
        job.query.limit = 20;
        job.incremental = false;
        let report = job.write().unwrap();

        let data = json(&report.out_path);
        let messages = data["messages"].as_array().unwrap();
        assert_eq!(report.exported_count, expected.len());
        assert_eq!(messages.len(), expected.len());
        assert_eq!(messages.first().unwrap()["timestamp_ms"], 10);
        assert_eq!(messages.last().unwrap()["timestamp_ms"], 30);
        let actual = messages
            .iter()
            .map(|m| {
                (
                    m["source"].as_str().unwrap().to_owned(),
                    m["id"].as_str().unwrap().to_owned(),
                )
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, expected);
    }

    #[test]
    fn export_regression_keeps_legacy_files_and_recovers_matching_checkpoints() {
        let temp = temp();
        let root = &temp.0;
        let out = root.join("演示数据");
        fs::create_dir(&out).unwrap();
        let legacy = out.join("mosu_Private_Session_Title.txt");
        fs::write(&legacy, "old ambiguous artifact").unwrap();
        let state_path = out.join(STATE_FILE);
        let old_state = serde_json::json!({
            "sessions": { SESSION: { "last_ts_ms": 999, "exported_count": 3, "updated_at": "" } }
        });
        fs::write(&state_path, old_state.to_string()).unwrap();
        let mut first = message(SourceKind::WeChat, ID, 100);
        first.content = "first row".into();
        let mut second = message(SourceKind::WeChat, "later-id", 101);
        second.content = "second row".into();
        let run = |messages, incremental| {
            let mut job = job(Archive::Sample(messages), root);
            job.format = ExportFormat::Txt;
            job.incremental = incremental;
            job.write().unwrap()
        };

        let initial = run(vec![first.clone()], false);
        assert_ne!(initial.out_path, legacy);
        assert_eq!(
            fs::read_to_string(&legacy).unwrap(),
            "old ambiguous artifact"
        );
        assert_eq!(json(&state_path)["sessions"], old_state["sessions"]);
        assert_eq!(run(vec![first.clone()], true).exported_count, 0);
        assert_eq!(
            run(vec![first.clone(), second.clone()], true).exported_count,
            1
        );
        let content = fs::read_to_string(&initial.out_path).unwrap();
        assert_eq!(content.matches("first row").count(), 1);
        assert_eq!(content.matches("second row").count(), 1);

        // A newer checkpoint was saved, but its staged file never replaced the artifact.
        let pending = root.join("pending");
        fs::write(&pending, "staged artifact").unwrap();
        let mut state: DirectoryState = serde_json::from_value(json(&state_path)).unwrap();
        let artifact = state.artifacts.values_mut().next().unwrap();
        let staged_cursor = Checkpoint {
            version: FileVersion::read(&pending).unwrap(),
            cursors: BTreeMap::new(),
        };
        artifact.previous = Some(std::mem::replace(&mut artifact.checkpoint, staged_cursor));
        fs::write(&state_path, serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(
            run(vec![first.clone(), second.clone()], true).exported_count,
            0
        );

        fs::remove_file(&initial.out_path).unwrap();
        let rebuilt = run(vec![first.clone(), second.clone()], true);
        assert_eq!(rebuilt.out_path, initial.out_path);
        assert_eq!(rebuilt.exported_count, 2);
        let content = fs::read_to_string(&rebuilt.out_path).unwrap();
        assert_eq!(content.matches("first row").count(), 1);
        assert_eq!(content.matches("second row").count(), 1);

        fs::write(&rebuilt.out_path, "edited by the user").unwrap();
        let fresh = run(vec![first, second], true);
        assert_ne!(fresh.out_path, rebuilt.out_path);
        assert_eq!(fresh.exported_count, 2);
        assert_eq!(
            fs::read_to_string(rebuilt.out_path).unwrap(),
            "edited by the user"
        );
    }
}

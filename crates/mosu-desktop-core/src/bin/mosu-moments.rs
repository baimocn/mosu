//! Headless Moments-only worker. Never advance chat sync cursors or log source data.
#[path = "mosu-moments/health.rs"]
mod health;
use mosu_desktop_core::{
    backend::{self, GuiConfig},
    demo,
    moments_archive::{MomentsArchiveQueue, watcher_lease},
};
use mosu_index::IndexStore;
use mosu_source_wechat::{WeChatConfig, WeChatDataSource};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

fn stamp(p: &Path) -> Option<(SystemTime, u64)> {
    let m = p.metadata().ok()?;
    Some((m.modified().ok()?, m.len()))
}
#[derive(PartialEq)]
struct Snapshot {
    db: PathBuf,
    main: (SystemTime, u64),
    wal: Option<(SystemTime, u64)>,
}
fn snapshot(dir: &Path) -> Option<Snapshot> {
    let user = if dir.ends_with("db_storage") {
        dir.parent()?
    } else {
        dir
    };
    for rel in ["sns/sns.db", "sns.db"] {
        for db in [user.join("db_storage").join(rel), user.join(rel)] {
            if let Some(main) = stamp(&db) {
                return Some(Snapshot {
                    wal: stamp(&db.with_extension("db-wal")),
                    db,
                    main,
                });
            }
        }
    }
    None
}
fn desktop_active(home: &Path) -> bool {
    // Probe only. Never hold the lease across IO or block the desktop at launch.
    watcher_lease(home).map_or(true, |file| file.try_lock().is_err())
}
fn sync(cfg: &GuiConfig, dir: &Path, index: &Path) -> Option<usize> {
    let mut source = WeChatConfig::new(dir);
    if let Some(key) = cfg
        .key_hex
        .as_ref()
        .or(cfg.passphrase.as_ref())
        .filter(|k| !k.trim().is_empty())
    {
        source = source.with_db_key(key.trim());
    }
    let rows = WeChatDataSource::open(source)
        .ok()?
        .list_moments(usize::MAX, 0)
        .ok()?;
    IndexStore::open(index).ok()?.ingest_moments(&rows).ok()
}
#[derive(Default)]
struct Worker {
    previous: Option<Snapshot>,
    config_stamp: Option<(SystemTime, u64)>,
    queue: MomentsArchiveQueue,
    due: Option<Instant>,
}
impl Worker {
    async fn tick(&mut self, home: &Path) -> (&'static str, u64) {
        if desktop_active(home) {
            *self = Self::default();
            return ("desktop", 3);
        }
        let path = backend::default_config_path();
        let version = stamp(&path);
        if self.config_stamp != version {
            *self = Self {
                config_stamp: version,
                ..Self::default()
            };
        }
        let Ok(cfg) = GuiConfig::load_from(&path) else {
            return ("invalid config", 15);
        };
        let interval = cfg.auto_sync_interval_secs.clamp(3, 30);
        if version.is_none() || !cfg.moments_download_media || demo::is_demo_env_enabled() {
            return ("paused", interval);
        }
        let index = cfg.effective_index_path();
        if !index.is_file() {
            self.previous = None;
            return ("waiting for index", interval);
        }
        let mut state = "watching";
        if cfg.auto_sync_enabled {
            let dir = cfg
                .db_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(Path::new);
            match dir.and_then(|d| Some((d, snapshot(d)?))) {
                None => {
                    self.previous = None;
                    state = "waiting for WeChat data";
                }
                Some((dir, current)) if self.previous.as_ref() != Some(&current) => {
                    if let Some(n) = sync(&cfg, dir, &index) {
                        self.previous = Some(current);
                        self.due = None;
                        eprintln!("moments scanned={n}");
                    } else {
                        state = "source sync failed";
                    }
                }
                _ => {}
            }
        } else {
            state = "archive only";
        }
        if self.due.is_none_or(|t| Instant::now() >= t) {
            if desktop_active(home) || stamp(&path) != version {
                return ("handoff", 1);
            }
            match self.queue.run(index, home.to_owned(), true, 3).await {
                Ok(r) => {
                    if r.archived_files + r.cached_files + r.failed_files + r.updated_moments > 0 {
                        eprintln!(
                            "saved={} cached={} failed={} updated={}",
                            r.archived_files, r.cached_files, r.failed_files, r.updated_moments
                        );
                    }
                    if self.queue.more {
                        self.due = None;
                        return (state, 1);
                    }
                    self.due = Some(Instant::now() + self.queue.next_wait());
                }
                Err(_) => return ("archive busy or failed", interval),
            }
        }
        (state, interval)
    }
}
fn inspect_local(args: &[String], home: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if demo::is_demo_env_enabled() {
        return Err("演示模式下不读取私人归档".into());
    }
    match args {
        [cmd] if cmd == "--status" => {
            print!("{}", fs::read_to_string(home.join("moments-health.json"))?)
        }
        [cmd, ..] if cmd == "--history" && args.len() <= 2 => {
            let db = GuiConfig::load_from(backend::default_config_path())?.effective_index_path();
            let conn = rusqlite::Connection::open_with_flags(
                db,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?;
            if !conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='moment_history')",[],|r|r.get::<_,bool>(0))? {
                println!("[]");
                return Ok(());
            }
            let mut stmt=conn.prepare("SELECT json_object('id',id,'revision',revision,'replaced_at_ms',replaced_at_ms,
              'author',author_name,'timestamp_ms',timestamp_ms,'content',content,'media',json(media_json),
              'likes',json(likes_json),'comments',json(comments_json),'meta',json(meta_json))
              FROM moment_history WHERE source='wechat' AND (?1 IS NULL OR id=?1) ORDER BY revision DESC LIMIT 100")?;
            let rows = stmt
                .query_map([args.get(1)], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            println!("[{}]", rows.join(",\n"));
        }
        _ => return Err("用法 mosu-moments [--status | --history [动态ID]]".into()),
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    let home = backend::mosu_home();
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if !args.is_empty() {
        return inspect_local(&args, &home).map_err(|e| std::io::Error::other(e.to_string()));
    }
    fs::create_dir_all(&home)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join(".moments-service.lock"))?;
    lock.try_lock()?;
    let mut worker = Worker::default();
    let mut last = "";
    let mut health = serde_json::Value::Null;
    let mut check = Instant::now();
    loop {
        let (state, delay) = worker.tick(&home).await;
        if state != last || Instant::now() >= check {
            if health::record(&home, state, &mut health).is_err() {
                eprintln!("health report write failed");
            }
            check = Instant::now() + Duration::from_secs(300);
        }
        if state != last {
            eprintln!("state={state}");
            last = state;
        }
        tokio::time::sleep(Duration::from_secs(delay)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_exit_returns_control() {
        let home = tempfile::tempdir().unwrap();
        let lease = watcher_lease(home.path()).unwrap();
        lease.lock_shared().unwrap();
        assert!(desktop_active(home.path()));
        drop(lease);
        assert!(!desktop_active(home.path()));
    }
    #[test]
    fn only_sns_and_its_wal_trigger_sync() {
        let root = tempfile::tempdir().unwrap();
        let storage = root.path().join("db_storage");
        let sns = storage.join("sns");
        fs::create_dir_all(&sns).unwrap();
        assert!(snapshot(root.path()).is_none());
        fs::write(sns.join("sns.db"), b"test").unwrap();
        let first = snapshot(root.path()).unwrap();
        fs::write(storage.join("session.db"), b"change").unwrap();
        assert!(snapshot(&storage).as_ref() == Some(&first));
        fs::write(sns.join("sns.db-wal"), b"new").unwrap();
        assert!(snapshot(root.path()).as_ref() != Some(&first));
    }
}

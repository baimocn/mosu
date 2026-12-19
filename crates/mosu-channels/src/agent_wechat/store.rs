//! Private, single-writer checkpoint. Never put tokens or message bodies here.
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use chrono::Utc;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uuid::Uuid;

use super::{Config, Fault, Outcome, Status};

#[derive(Serialize, Deserialize, Default, PartialEq, Eq)]
pub(super) struct Control {
    pub paused: bool,
    pub revision: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Attempt {
    pub thread: String,
    pub message: String,
    pub time: i64,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Pending {
    pub key: String,
    pub thread: String,
}

#[derive(Serialize, Deserialize, Default)]
pub(super) struct Checkpoint {
    pub binding: Option<(Config, String, bool)>,
    pub cursor: Option<String>,
    pub recent: Vec<Attempt>,
    pub pending: Option<Pending>,
    pub accepted: u64,
    pub declined: u64,
    pub previews: u64,
    pub skipped: u64,
}

fn create_private(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn private_file(path: &Path) -> Outcome<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() {
        return Err(Fault::Configuration);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(Fault::Permissions);
        }
    }
    Ok(fs::read(path)?)
}

pub(super) struct Store {
    dir: PathBuf,
    _lease: File,
}

impl Store {
    pub fn acquire(dir: &Path) -> Outcome<Self> {
        let path = dir.join("worker.lock");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        file.try_lock().map_err(|_| Fault::Busy)?;
        Ok(Self {
            dir: dir.to_owned(),
            _lease: file,
        })
    }

    pub fn load(&self) -> Outcome<Checkpoint> {
        let path = self.dir.join("checkpoint.json");
        if !path.try_exists()? {
            return Ok(Checkpoint::default());
        }
        serde_json::from_slice(&private_file(&path)?).map_err(|_| Fault::Storage)
    }

    pub fn save(&self, checkpoint: &Checkpoint) -> Outcome<()> {
        write(&self.dir, "checkpoint.json", checkpoint)
    }

    pub fn publish(&self, status: &Status) -> Outcome<()> {
        write(&self.dir, "status.json", status)
    }

    pub fn control(&self) -> Outcome<Control> {
        control(&self.dir)
    }

    pub fn unchanged(&self, config: &Config, revision: &str) -> Outcome<()> {
        let control = self.control()?;
        if control.paused || control.revision != revision {
            return Err(Fault::Paused);
        }
        if &read_config(&self.dir)? != config {
            return Err(Fault::Changed);
        }
        Ok(())
    }
}

fn write(dir: &Path, name: &str, data: &impl Serialize) -> Outcome<()> {
    let tmp = dir.join(format!(".{}.tmp", Uuid::new_v4()));
    let mut file = create_private(&tmp)?;
    let result = (|| {
        file.write_all(&serde_json::to_vec(data).map_err(|_| Fault::Storage)?)?;
        file.sync_all()?;
        fs::rename(&tmp, dir.join(name))?;
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn read<T: DeserializeOwned>(dir: &Path, name: &str) -> Outcome<T> {
    serde_json::from_slice(&fs::read(dir.join(name))?).map_err(|_| Fault::Storage)
}

fn control(dir: &Path) -> Outcome<Control> {
    if !dir.join("control.json").try_exists()? {
        return Ok(Control::default());
    }
    read(dir, "control.json")
}

/// Create a disabled example configuration. Never overwrite an existing one.
pub fn init(dir: &Path) -> Outcome<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    let mut file = create_private(&dir.join("config.json"))?;
    file.write_all(&serde_json::to_vec_pretty(&Config::default()).map_err(|_| Fault::Storage)?)?;
    file.sync_all()?;
    Ok(())
}

pub fn read_config(dir: &Path) -> Outcome<Config> {
    serde_json::from_slice(&private_file(&dir.join("config.json"))?)
        .map_err(|_| Fault::Configuration)
}

pub(super) fn token(dir: &Path) -> Outcome<String> {
    let token = String::from_utf8(private_file(&dir.join("token"))?).map_err(|_| Fault::Token)?;
    let token = token.trim();
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Fault::Token);
    }
    Ok(token.to_owned())
}

/// A revision change discards events from the pause interval, even if pause and
/// resume happened between two polls. Does not log in or start the worker.
pub fn set_paused(dir: &Path, paused: bool) -> Outcome<()> {
    write(
        dir,
        "control.json",
        &Control {
            paused,
            revision: Uuid::new_v4().to_string(),
        },
    )
}

pub fn status(dir: &Path) -> Outcome<Status> {
    let mut status: Status = if dir.join("status.json").try_exists()? {
        read(dir, "status.json")?
    } else {
        Status::default()
    };
    status.running =
        status.running && (0..=90).contains(&(Utc::now().timestamp() - status.updated_at));
    status.paused = control(dir)?.paused;
    Ok(status)
}

/// Manual resolution of an unknown result is only possible with the worker stopped.
/// Never issue a send from this path. Skip the backlog accumulated during review.
pub fn acknowledge_review(dir: &Path) -> Outcome<()> {
    let store = Store::acquire(dir)?;
    let mut state = store.load()?;
    if state.pending.take().is_none() {
        return Err(Fault::Missing);
    }
    state.cursor = None;
    store.save(&state)?;
    store.publish(&Status::default())
}

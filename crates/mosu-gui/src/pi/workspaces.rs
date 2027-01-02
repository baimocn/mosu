//! User managed workspace grants. All decisions are checked by the native host.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    ReadOnly,
    Ask,
    Edit,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub path: PathBuf,
    pub access: Access,
    pub shell: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Registry {
    pub workspaces: Vec<Workspace>,
    pub default_id: Option<String>,
}
pub struct WorkspaceStore {
    path: PathBuf,
    data: Mutex<Registry>,
}
impl WorkspaceStore {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let data = match fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|e| format!("工作空间配置损坏：{e}"))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Registry::default(),
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self {
            path,
            data: Mutex::new(data),
        })
    }
    pub fn snapshot(&self) -> Registry {
        self.data.lock().expect("workspace lock").clone()
    }
    fn change(
        &self,
        f: impl FnOnce(&mut Registry) -> Result<(), String>,
    ) -> Result<Registry, String> {
        let mut lock = self.data.lock().map_err(|e| e.to_string())?;
        let mut next = lock.clone();
        f(&mut next)?;
        let parent = self.path.parent().ok_or("配置路径无效")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&mut tmp, &next).map_err(|e| e.to_string())?;
        tmp.flush().map_err(|e| e.to_string())?;
        tmp.as_file().sync_all().map_err(|e| e.to_string())?;
        tmp.persist(&self.path).map_err(|e| e.error.to_string())?;
        *lock = next.clone();
        Ok(next)
    }
    pub fn add(&self, path: PathBuf) -> Result<Registry, String> {
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        if !path.is_dir() {
            return Err("请选择已有目录".into());
        }
        self.change(|r| {
            if r.workspaces.iter().any(|w| w.path == path) {
                return Err("该工作空间已存在".into());
            }
            r.workspaces.push(Workspace {
                id: Uuid::new_v4().to_string(),
                path,
                access: Access::ReadOnly,
                shell: false,
            });
            Ok(())
        })
    }
    pub fn update(&self, id: &str, access: Access, shell: bool) -> Result<Registry, String> {
        self.change(|r| {
            let w = r
                .workspaces
                .iter_mut()
                .find(|w| w.id == id)
                .ok_or("工作空间已移除")?;
            if shell && access == Access::ReadOnly {
                return Err("只读工作空间不能启用命令".into());
            }
            w.access = access;
            w.shell = shell;
            Ok(())
        })
    }
    pub fn remove(&self, id: &str) -> Result<Registry, String> {
        self.change(|r| {
            if !r.workspaces.iter().any(|w| w.id == id) {
                return Err("工作空间已移除".into());
            }
            r.workspaces.retain(|w| w.id != id);
            if r.default_id.as_deref() == Some(id) {
                r.default_id = None
            }
            Ok(())
        })
    }
    pub fn set_default(&self, id: Option<String>) -> Result<Registry, String> {
        self.change(|r| {
            if id
                .as_ref()
                .is_some_and(|id| !r.workspaces.iter().any(|w| &w.id == id))
            {
                return Err("工作空间已移除".into());
            }
            r.default_id = id;
            Ok(())
        })
    }
    pub fn find(&self, path: &Path) -> Option<Workspace> {
        self.snapshot()
            .workspaces
            .into_iter()
            .filter(|w| {
                w.path.canonicalize().is_ok_and(|p| p == w.path) && path.starts_with(&w.path)
            })
            .max_by_key(|w| w.path.components().count())
    }
    pub fn default_workspace(&self) -> Option<Workspace> {
        let r = self.snapshot();
        r.workspaces.into_iter().find(|w| {
            Some(&w.id) == r.default_id.as_ref() && w.path.canonicalize().is_ok_and(|p| p == w.path)
        })
    }
    pub fn current(&self, w: &Workspace) -> bool {
        self.snapshot()
            .workspaces
            .iter()
            .any(|v| v.id == w.id && v.path == w.path && v.access == w.access && v.shell == w.shell)
            && w.path.canonicalize().is_ok_and(|p| p == w.path)
    }
}

pub struct WorkspaceState(pub Result<WorkspaceStore, String>);
impl WorkspaceState {
    pub fn store(&self) -> Result<&WorkspaceStore, String> {
        self.0.as_ref().map_err(Clone::clone)
    }
}

use crate::state::AppRuntimeState;
use tauri::{AppHandle, Manager, State};
fn unlocked(app: &AppHandle) -> Result<(), String> {
    if app.state::<AppRuntimeState>().is_media_blocked() {
        Err("请先解除隐私锁或退出演示模式".into())
    } else {
        Ok(())
    }
}
#[tauri::command]
pub fn list_pi_workspaces(state: State<'_, WorkspaceState>) -> Result<Registry, String> {
    Ok(state.store()?.snapshot())
}
#[tauri::command]
pub async fn add_pi_workspace(
    app: AppHandle,
    state: State<'_, WorkspaceState>,
    path: PathBuf,
) -> Result<Registry, String> {
    unlocked(&app)?;
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    if !path.is_dir() {
        return Err("请选择目录".into());
    }
    super::confirm(
        &app,
        format!(
            "添加工作空间？\\n{}\\n默认允许读取目录及子目录，内容可发送给已配置的模型。",
            path.display()
        ),
    )
    .await?;
    unlocked(&app)?;
    state.store()?.add(path)
}
#[tauri::command]
pub async fn update_pi_workspace(
    app: AppHandle,
    state: State<'_, WorkspaceState>,
    id: String,
    access: Access,
    shell: bool,
) -> Result<Registry, String> {
    unlocked(&app)?;
    let w = state
        .store()?
        .snapshot()
        .workspaces
        .into_iter()
        .find(|w| w.id == id)
        .ok_or("工作空间已移除")?;
    let policy = match access {
        Access::ReadOnly => "只读",
        Access::Ask => "修改前确认",
        Access::Edit => "允许直接修改和新建文件",
    };
    super::confirm(
        &app,
        format!(
            "更新工作空间权限？\\n{}\\n{policy}\\n命令执行{}。",
            w.path.display(),
            if shell {
                "启用，每次确认"
            } else {
                "禁用"
            }
        ),
    )
    .await?;
    unlocked(&app)?;
    state.store()?.update(&id, access, shell)
}
#[tauri::command]
pub fn remove_pi_workspace(
    state: State<'_, WorkspaceState>,
    id: String,
) -> Result<Registry, String> {
    state.store()?.remove(&id)
}
#[tauri::command]
pub fn default_pi_workspace(
    state: State<'_, WorkspaceState>,
    id: Option<String>,
) -> Result<Registry, String> {
    state.store()?.set_default(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grants_persist_and_revocation_invalidates_active_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dir = root.join("project");
        fs::create_dir(&dir).unwrap();
        let sub = dir.join("sub");
        fs::create_dir(&sub).unwrap();
        let config = root.join("workspaces.json");
        let store = WorkspaceStore::open(config.clone()).unwrap();
        let id = store.add(dir.clone()).unwrap().workspaces[0].id.clone();
        let original = store.find(&sub).unwrap();
        assert_eq!(original.access, Access::ReadOnly);
        assert!(store.find(&root).is_none());
        assert!(store.update(&id, Access::ReadOnly, true).is_err());
        store.update(&id, Access::Edit, true).unwrap();
        assert!(!store.current(&original));
        store.set_default(Some(id.clone())).unwrap();
        let reopened = WorkspaceStore::open(config).unwrap();
        let active = reopened.default_workspace().unwrap();
        assert_eq!(active.access, Access::Edit);
        assert!(active.shell);
        reopened.remove(&id).unwrap();
        assert!(!reopened.current(&active));
        assert!(reopened.default_workspace().is_none());
        assert!(reopened.set_default(Some(id)).is_err());
    }
    #[test]
    fn corrupt_configuration_is_not_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("workspaces.json");
        fs::write(&path, b"invalid").unwrap();
        assert!(WorkspaceStore::open(path.clone()).is_err());
        assert_eq!(fs::read(path).unwrap(), b"invalid");
    }
    #[cfg(unix)]
    #[test]
    fn replaced_root_does_not_inherit_grant() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dir = root.join("project");
        let other = root.join("other");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&other).unwrap();
        let store = WorkspaceStore::open(root.join("workspaces.json")).unwrap();
        let w = store.add(dir.clone()).unwrap().workspaces.remove(0);
        fs::remove_dir(&dir).unwrap();
        std::os::unix::fs::symlink(&other, &dir).unwrap();
        assert!(!store.current(&w));
        assert!(store.find(&other).is_none());
    }
}

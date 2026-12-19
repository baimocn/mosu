use super::*;
use std::{fs, path::PathBuf};
use uuid::Uuid;

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("mosu-aw-{}", Uuid::new_v4()));
        init(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn fail_closed_template_and_target_types() {
    let tmp = Temp::new();
    let mut cfg = read_config(&tmp.0).unwrap();
    assert!(init(&tmp.0).is_err());
    cfg.account_id = "one".into();
    cfg.own_username = "me".into();
    assert_eq!(cfg.validate(false), Err(Fault::Configuration));
    for target in ["*", "me", "room@chatroom", "filehelper", ".", "..", ""] {
        cfg.direct_ids = vec![target.into()];
        assert!(cfg.validate(false).is_err());
    }
    cfg.direct_ids = vec!["friend".into()];
    assert!(cfg.validate(false).is_ok());
    assert!(cfg.validate(true).is_err());
    cfg.allow_send = true;
    cfg.group_ids = vec!["friend".into()];
    assert!(cfg.validate(true).is_err());
    cfg.group_ids = vec!["room@chatroom".into()];
    assert!(cfg.validate(true).is_ok());
    cfg.cooldown_secs = 0;
    assert!(cfg.validate(true).is_err());
    assert!(serde_json::from_str::<Config>(r#"{"allow_sned":true}"#).is_err());
}

#[test]
fn detect_config_change_or_brief_pause_before_send() {
    let tmp = Temp::new();
    let store = store::Store::acquire(&tmp.0).unwrap();
    let cfg = read_config(&tmp.0).unwrap();
    assert!(store.unchanged(&cfg, "").is_ok());
    set_paused(&tmp.0, true).unwrap();
    set_paused(&tmp.0, false).unwrap();
    assert_eq!(store.unchanged(&cfg, ""), Err(Fault::Paused));
    let revision = store.control().unwrap().revision;
    fs::write(tmp.0.join("config.json"), r#"{"port":6250}"#).unwrap();
    assert_eq!(store.unchanged(&cfg, &revision), Err(Fault::Changed));
}

#[test]
fn corrupt_checkpoint_blocks_delivery_and_second_writer() {
    let tmp = Temp::new();
    let store = store::Store::acquire(&tmp.0).unwrap();
    assert!(matches!(store::Store::acquire(&tmp.0), Err(Fault::Busy)));
    store.save(&store::Checkpoint::default()).unwrap();
    fs::write(tmp.0.join("checkpoint.json"), b"{").unwrap();
    assert!(matches!(store.load(), Err(Fault::Storage)));
}

#[test]
fn stale_status_does_not_claim_an_active_worker() {
    let tmp = Temp::new();
    let store = store::Store::acquire(&tmp.0).unwrap();
    let heartbeat = Status {
        running: true,
        updated_at: 1,
        ..Status::default()
    };
    store.publish(&heartbeat).unwrap();
    assert!(!status(&tmp.0).unwrap().running);
    set_paused(&tmp.0, true).unwrap();
    assert!(status(&tmp.0).unwrap().paused);
}

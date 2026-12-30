use super::{ActiveTurn, recover_at_startup};
use crate::{commands, state::ai_db_path};
use mosu_agent::{TaskSpec, build_task};
use mosu_ai::{
    AiStore, ExecutionEvent, ExecutionOutcome, ExecutionUpdate, Scope, TaskStatus, TurnStatus,
};
use std::process::Command;

// Run the actual IPC commands against a private MOSU_HOME, without changing the
// parent test process's environment or touching the user's desktop data.
#[test]
fn refresh_and_draft_do_not_interrupt_active_streams() {
    const CHILD: &str = "MOSU_TEST_IPC_CHILD";
    const SECOND_LAUNCH: &str = "MOSU_TEST_IPC_SECOND_LAUNCH";
    let mut child = Command::new(std::env::current_exe().unwrap());
    child.args([
        "--exact",
        "agent_session::tests::refresh_and_draft_do_not_interrupt_active_streams",
    ]);
    if std::env::var_os(CHILD).is_none() {
        let dir = std::env::temp_dir().join(format!("mosu-ipc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let status = child
            .env(CHILD, &dir)
            .env_remove(SECOND_LAUNCH)
            .env("MOSU_HOME", &dir)
            .status()
            .unwrap();
        let ran = dir.join("ai.db").is_file();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(status.success() && ran);
        return;
    }
    let path = ai_db_path();
    assert_eq!(
        path.parent().unwrap(),
        std::path::Path::new(&std::env::var_os(CHILD).unwrap())
    );
    assert_eq!(recover_at_startup(&path).unwrap(), 0);
    if std::env::var_os(SECOND_LAUNCH).is_some() {
        let detail = commands::get_agent_conversation_detail("b".into()).unwrap();
        assert_eq!(detail.turns[0].status, TurnStatus::InProgress);
        assert_eq!(detail.tasks[0].status, TaskStatus::Running);
        return;
    }
    assert!(!path.exists());
    let guard_a = ActiveTurn::acquire(&path).unwrap();
    let guard_b = ActiveTurn::acquire(&path).unwrap();
    let store = AiStore::open(&path).unwrap();
    for id in ["a", "b"] {
        store.create_conversation(id, id).unwrap();
        store.create_turn(id, id, "统计消息量；分析高频词").unwrap();
    }
    let mut task = build_task(&TaskSpec {
        id: "b".into(),
        conversation_id: "b".into(),
        turn_id: "b".into(),
        generation: 0,
        goal: "统计消息量；分析高频词".into(),
        scope: Scope::default(),
        data_revision: "test".into(),
        now_ms: 100,
    });
    task.status = TaskStatus::Running;
    store.save_task(&task).unwrap();
    let emit = |id: &str, event| {
        let result = store
            .apply_execution_update(&ExecutionUpdate {
                event_id: id.into(),
                conversation_id: "a".into(),
                turn_id: "a".into(),
                generation: 0,
                run_id: Some("run-a".into()),
                event,
            })
            .unwrap();
        assert_eq!(result, ExecutionOutcome::Applied);
    };
    emit("start", ExecutionEvent::AssistantText("前".into()));
    assert_eq!(commands::list_agent_conversations().unwrap().len(), 2);
    commands::update_agent_draft("b".into(), "下一问".into()).unwrap();
    let detail = commands::get_agent_conversation_detail("b".into()).unwrap();
    assert_eq!(detail.conversation.draft, "下一问");
    assert_eq!(detail.turns[0].status, TurnStatus::InProgress);
    assert_eq!(detail.tasks[0], task);
    emit("next", ExecutionEvent::AssistantText("后".into()));
    emit("done", ExecutionEvent::Complete);
    let completed = store.get_turn("a").unwrap().unwrap();
    assert_eq!(completed.status, TurnStatus::Completed);
    assert_eq!(completed.assistant_text, "前后");
    drop(guard_a);
    // A second launch while B is live must not interrupt it.
    assert!(child.env(SECOND_LAUNCH, "1").status().unwrap().success());
    assert_eq!(store.get_task("b").unwrap().unwrap(), task);
    drop(guard_b);
    drop(store);
    // B exited without finishing. A fresh launch owns recovery now.
    assert_eq!(recover_at_startup(&path).unwrap(), 1);
    assert_eq!(recover_at_startup(&path).unwrap(), 0);
    let store = AiStore::open(&path).unwrap();
    assert_eq!(store.get_turn("a").unwrap().unwrap(), completed);
    assert_eq!(
        store.get_turn("b").unwrap().unwrap().status,
        TurnStatus::Interrupted
    );
    let recovered = store.get_task("b").unwrap().unwrap();
    assert_eq!(recovered.status, TaskStatus::Interrupted);
    assert_eq!(recovered.checkpoints, task.checkpoints);
    let _retry = ActiveTurn::acquire(&path).unwrap();
    store.retry_turn("b", "b", 0).unwrap();
    assert_eq!(recover_at_startup(&path).unwrap(), 0);
    let detail = commands::get_agent_conversation_detail("b".into()).unwrap();
    assert_eq!(detail.turns[0].status, TurnStatus::InProgress);
    assert_eq!(detail.turns[0].generation, 1);
}

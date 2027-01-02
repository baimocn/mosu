//! User created, read-only scheduled investigations while Mosu is running.
use crate::{model_routes, state::AppRuntimeState};
use mosu_agent::{AgentEngine, AgentToolBox, AskOptions, CancellationHandle, OpenAiAgentLlm};
use mosu_ai::Scope;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Manager, State};
use uuid::Uuid;

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Outcome {
    pub at: i64,
    pub status: String,
    pub text: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub question: String,
    pub scope: Scope,
    pub interval_secs: u64,
    pub enabled: bool,
    pub next_at: i64,
    pub running: bool,
    pub results: Vec<Outcome>,
}
struct Inner {
    jobs: Vec<Job>,
    active: HashMap<String, CancellationHandle>,
    problem: Option<String>,
}
pub struct Scheduler {
    path: PathBuf,
    inner: Mutex<Inner>,
}
impl Scheduler {
    pub fn open(path: PathBuf) -> Self {
        let data: Result<Vec<Job>, String> = match fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e.to_string()),
        };
        let (mut jobs, problem) = match data {
            Ok(j) => (j, None),
            Err(e) => (vec![], Some(e)),
        };
        for job in &mut jobs {
            if job.running {
                job.running = false;
                job.results.insert(
                    0,
                    Outcome {
                        at: now(),
                        status: "interrupted".into(),
                        text: "上次运行因应用退出而中断".into(),
                    },
                );
                job.results.truncate(20);
            }
        }
        Self {
            path,
            inner: Mutex::new(Inner {
                jobs,
                active: HashMap::new(),
                problem,
            }),
        }
    }
    fn save(&self, jobs: &[Job]) -> Result<(), String> {
        let dir = self.path.parent().ok_or("配置路径无效")?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&mut tmp, jobs).map_err(|e| e.to_string())?;
        tmp.flush().map_err(|e| e.to_string())?;
        tmp.as_file().sync_all().map_err(|e| e.to_string())?;
        tmp.persist(&self.path).map_err(|e| e.error.to_string())?;
        Ok(())
    }
    fn list(&self) -> Result<Vec<Job>, String> {
        let g = self.inner.lock().map_err(|e| e.to_string())?;
        if let Some(e) = &g.problem {
            return Err(format!("定时任务配置不可用：{e}"));
        }
        Ok(g.jobs.clone())
    }
    fn change(
        &self,
        f: impl FnOnce(&mut Vec<Job>) -> Result<(), String>,
    ) -> Result<Vec<Job>, String> {
        let mut g = self.inner.lock().map_err(|e| e.to_string())?;
        if let Some(e) = &g.problem {
            return Err(e.clone());
        }
        let mut next = g.jobs.clone();
        f(&mut next)?;
        self.save(&next)?;
        g.jobs = next.clone();
        Ok(next)
    }
    fn claim(&self) -> Result<Vec<(Job, CancellationHandle)>, String> {
        let mut g = self.inner.lock().map_err(|e| e.to_string())?;
        if g.problem.is_some() {
            return Err("配置不可用".into());
        }
        let mut jobs = g.jobs.clone();
        let mut claims = vec![];
        let slots = 2usize.saturating_sub(g.active.len());
        for job in jobs
            .iter_mut()
            .filter(|j| j.enabled && !j.running && j.next_at <= now())
            .take(slots)
        {
            job.running = true;
            job.next_at = now().saturating_add((job.interval_secs as i64).saturating_mul(1000));
            claims.push((job.clone(), CancellationHandle::new()));
        }
        if !claims.is_empty() {
            self.save(&jobs)?;
            g.jobs = jobs;
            for (j, c) in &claims {
                g.active.insert(j.id.clone(), c.clone());
            }
        }
        Ok(claims)
    }
    fn finish(&self, id: &str, out: Outcome) {
        let Ok(mut g) = self.inner.lock() else { return };
        g.active.remove(id);
        let mut jobs = g.jobs.clone();
        if let Some(j) = jobs.iter_mut().find(|j| j.id == id) {
            j.running = false;
            j.results.insert(0, out);
            j.results.truncate(20);
            if self.save(&jobs).is_ok() {
                g.jobs = jobs;
            }
        }
    }
    fn modify(&self, id: &str, action: &str) -> Result<Vec<Job>, String> {
        let mut g = self.inner.lock().map_err(|e| e.to_string())?;
        if let Some(e) = &g.problem {
            return Err(e.clone());
        }
        let mut jobs = g.jobs.clone();
        let job = jobs.iter_mut().find(|j| j.id == id).ok_or("任务不存在")?;
        match action {
            "pause" => job.enabled = false,
            "resume" => {
                job.enabled = true;
                job.next_at = now().saturating_add((job.interval_secs as i64) * 1000);
            }
            "run" => {
                if !job.enabled || job.running {
                    return Err("请先启用任务并等待当前运行结束".into());
                }
                job.next_at = now();
            }
            "delete" => {
                jobs.retain(|j| j.id != id);
            }
            _ => return Err("未知操作".into()),
        }
        self.save(&jobs)?;
        if matches!(action, "pause" | "delete")
            && let Some(c) = g.active.get(id)
        {
            c.cancel();
        }
        g.jobs = jobs.clone();
        Ok(jobs)
    }
}
#[tauri::command]
pub fn list_pi_jobs(app: AppHandle, state: State<'_, Scheduler>) -> Result<Vec<Job>, String> {
    if app.state::<AppRuntimeState>().is_media_blocked() {
        return Err("隐私模式已停止显示任务".into());
    }
    state.list()
}
#[tauri::command]
pub async fn create_pi_job(
    app: AppHandle,
    state: State<'_, Scheduler>,
    question: String,
    scope: Scope,
    interval_secs: u64,
) -> Result<Vec<Job>, String> {
    if app.state::<AppRuntimeState>().is_media_blocked() {
        return Err("请先解除隐私锁".into());
    }
    if question.trim().is_empty()
        || question.chars().count() > 4000
        || ![3600, 86400, 604800].contains(&interval_secs)
    {
        return Err("请检查任务内容和周期".into());
    }
    if scope.source.is_some() != scope.session_id.is_some()
        || matches!((scope.start_at_ms,scope.end_at_ms),(Some(a),Some(b)) if a>b)
    {
        return Err("会话范围无效".into());
    }
    super::confirm(&app,format!("启用定时任务？\n每 {} 秒执行一次。Mosu 运行期间会将范围内聊天证据发送给当前配置的模型。\n任务 {}\n范围 {}",interval_secs,question,serde_json::to_string(&scope).unwrap_or_default())).await?;
    if app.state::<AppRuntimeState>().is_media_blocked() {
        return Err("操作已停止".into());
    }
    state.change(|jobs| {
        if jobs.len() >= 50 {
            return Err("任务数量已达上限".into());
        }
        jobs.push(Job {
            id: Uuid::new_v4().to_string(),
            question,
            scope,
            interval_secs,
            enabled: true,
            next_at: now() + (interval_secs as i64) * 1000,
            running: false,
            results: vec![],
        });
        Ok(())
    })
}
#[tauri::command]
pub fn modify_pi_job(
    app: AppHandle,
    state: State<'_, Scheduler>,
    id: String,
    action: String,
) -> Result<Vec<Job>, String> {
    if action == "resume" && app.state::<AppRuntimeState>().is_media_blocked() {
        return Err("请先解除隐私锁".into());
    }
    state.modify(&id, &action)
}
async fn run(app: &AppHandle, job: &Job, cancel: CancellationHandle) -> Result<String, String> {
    let state = app.state::<AppRuntimeState>();
    if state.is_media_blocked() {
        return Err("隐私模式已停止任务".into());
    }
    let route = model_routes::for_role("model")?;
    let toolbox = Arc::new(AgentToolBox::open(state.db_path()).map_err(|e| e.to_string())?);
    let (window, output) = route.limits();
    let reserve = output.min(window / 4);
    let llm = Arc::new(
        OpenAiAgentLlm::new(&route.base_url, &route.api_key, &route.model)
            .with_protocol(route.protocol.ai_protocol())
            .with_max_tokens(Some(reserve.min(u32::MAX as usize) as u32)),
    );
    let engine = AgentEngine::new(toolbox, llm);
    let opts = AskOptions {
        scope: Some(job.scope.clone()),
        cancellation: Some(cancel.clone()),
        persist: false,
        source: "scheduled".into(),
        context_budget: mosu_agent::ContextBudget {
            model_window_tokens: Some(window),
            output_reserve_tokens: reserve,
            tool_reserve_tokens: 4096,
        },
        ..Default::default()
    };
    let stop = async {
        while !state.is_media_blocked() && !cancel.is_cancelled() {
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        cancel.cancel();
    };
    let result = tokio::select! {biased; _=stop=>return Err("任务已停止".into()), r=engine.ask(&job.question,opts)=>r};
    let record = result.map_err(|_| "模型或取证任务失败")?;
    if cancel.is_cancelled() || state.is_media_blocked() {
        return Err("任务已停止".into());
    }
    if record.status != mosu_agent::RunStatus::Completed {
        return Err("任务未完成".into());
    }
    Ok(record.answer.chars().take(12000).collect())
}
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            if !app.state::<AppRuntimeState>().is_media_blocked() {
                let scheduler = app.state::<Scheduler>();
                if let Ok(jobs) = scheduler.claim() {
                    for (job, cancel) in jobs {
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let result = run(&app, &job, cancel).await;
                            let (status, text) = match result {
                                Ok(t) => ("completed", t),
                                Err(e) => ("failed", e),
                            };
                            app.state::<Scheduler>().finish(
                                &job.id,
                                Outcome {
                                    at: now(),
                                    status: status.into(),
                                    text,
                                },
                            );
                        });
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(15)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn claims_are_durable_and_pause_cancels_active_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("jobs.json");
        let scheduler = Scheduler::open(path.clone());
        scheduler
            .change(|jobs| {
                jobs.push(Job {
                    id: "one".into(),
                    question: "test".into(),
                    scope: Scope::default(),
                    interval_secs: 3600,
                    enabled: true,
                    next_at: 0,
                    running: false,
                    results: vec![],
                });
                Ok(())
            })
            .unwrap();
        let claims = scheduler.claim().unwrap();
        assert_eq!(claims.len(), 1);
        assert!(scheduler.claim().unwrap().is_empty());
        let recovered = Scheduler::open(path);
        assert!(!recovered.list().unwrap()[0].running);
        assert_eq!(
            recovered.list().unwrap()[0].results[0].status,
            "interrupted"
        );
        scheduler.modify("one", "pause").unwrap();
        assert!(claims[0].1.is_cancelled());
        scheduler.finish(
            "one",
            Outcome {
                at: now(),
                status: "failed".into(),
                text: "stopped".into(),
            },
        );
        assert!(!scheduler.list().unwrap()[0].enabled);
    }
    #[test]
    fn corrupt_schedule_is_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("jobs.json");
        fs::write(&path, b"invalid").unwrap();
        let scheduler = Scheduler::open(path.clone());
        assert!(scheduler.claim().is_err());
        assert!(scheduler.change(|_| Ok(())).is_err());
        assert_eq!(fs::read(path).unwrap(), b"invalid");
    }
}

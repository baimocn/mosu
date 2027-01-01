use crate::model_routes;
use crate::state::AppRuntimeState;
use mosu_desktop_core::diary::memory::Memory;
use mosu_desktop_core::diary::review::{self, Period};
use mosu_desktop_core::diary::schedule::Schedule;
use mosu_desktop_core::diary::{self, Day};
use mosu_desktop_core::{
    backend,
    diary::drafts::{self, Basis, Draft, Library},
    notebook,
};
use tauri::State;
use tauri::{Emitter, Manager};

#[tauri::command]
pub async fn diary_day(
    state: State<'_, AppRuntimeState>,
    date: String,
    offset: usize,
) -> Result<Day, String> {
    if state.is_media_blocked() {
        return Err("隐私遮挡或演示模式下不可读取日记素材".into());
    }
    let archive = state.archive();
    let result = tokio::task::spawn_blocking(move || {
        diary::collect(&archive, &date).map(|d| d.page(offset))
    })
    .await
    .map_err(|e| e.to_string())?;
    if state.is_media_blocked() {
        return Err("已停止显示日记素材".into());
    }
    result
}

fn library(state: &AppRuntimeState) -> Result<Library, String> {
    if state.is_media_blocked() {
        return Err("当前模式已停止读取日记".into());
    }
    Library::open(&backend::mosu_home(), state.using_demo_fallback())
}

#[tauri::command]
pub fn diary_drafts(
    state: State<'_, AppRuntimeState>,
    date: String,
) -> Result<Vec<(i64, Draft)>, String> {
    library(&state)?.drafts(&date)
}
#[tauri::command]
pub fn discard_draft(
    state: State<'_, AppRuntimeState>,
    date: String,
    id: i64,
) -> Result<(), String> {
    library(&state)?.discard(&date, id)
}

async fn write(
    state: &AppRuntimeState,
    date: &str,
    style: &str,
    auto: bool,
    basis: Vec<Basis>,
) -> Result<Draft, String> {
    let route = model_routes::for_role("write_model")?;
    let messages = drafts::request(date, style, &basis, route.limits().0)?;
    let client =
        mosu_ai::AiClient::new(route.base_url, route.api_key, route.protocol.ai_protocol())
            .map_err(|_| "写作模型配置无效")?;
    if state.is_media_blocked() {
        return Err("隐私模式已阻止模型请求".into());
    }
    let answer = tokio::time::timeout(
        std::time::Duration::from_secs(120),
        client.complete(mosu_ai::CompletionRequest::new(route.model, messages)),
    )
    .await
    .map_err(|_| "写作超时，请稍后重试")?
    .map_err(|_| "生成未完成，请检查写作模型配置或连接")?;
    drafts::validate(date, auto, basis, &answer.content)
}

async fn daily_material(
    state: &AppRuntimeState,
    date: String,
    include_agent: bool,
) -> Result<Vec<Basis>, String> {
    if state.is_media_blocked() {
        return Err("当前模式已停止生成".into());
    }
    let archive = state.archive();
    let sample = state.using_demo_fallback();
    tokio::task::spawn_blocking(move || {
        let day = diary::collect(&archive, &date)?;
        let nb = notebook::load_notebook(&notebook::notebook_path(&backend::mosu_home(), sample));
        if let Some(e) = nb.problem {
            return Err(e);
        }
        drafts::material(
            &day,
            &nb.book,
            (include_agent && !sample).then_some(crate::state::ai_db_path().as_path()),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn generate_diary(
    state: State<'_, AppRuntimeState>,
    date: String,
    style: String,
    include_agent: bool,
) -> Result<i64, String> {
    let sample = state.using_demo_fallback();
    let basis = daily_material(&state, date.clone(), include_agent).await?;
    let draft = write(&state, &date, &style, false, basis).await?;
    if sample != state.using_demo_fallback() {
        return Err("资料源已切换，请重试".into());
    }
    library(&state)?.save(&draft)
}

#[tauri::command]
pub fn diary_timer(state: State<'_, AppRuntimeState>) -> Result<Schedule, String> {
    library(&state)?.schedule()
}

#[tauri::command]
pub fn configure_diary_timer(
    state: State<'_, AppRuntimeState>,
    enabled: bool,
    hour: u8,
    style: String,
) -> Result<Schedule, String> {
    if enabled {
        if state.using_demo_fallback() {
            return Err("请接入真实索引后再启用自动整理".into());
        }
        model_routes::for_role("write_model")?;
    }
    library(&state)?.configure(enabled, hour, &style)
}

async fn tick(state: &AppRuntimeState) -> Result<bool, String> {
    if state.is_media_blocked()
        || state.using_demo_fallback()
        || !backend::mosu_home().join("diary.db").exists()
    {
        return Ok(false);
    }
    let Some(job) = library(state)?.claim(chrono::Local::now())? else {
        return Ok(false);
    };
    let outcome = async {
        let rows = daily_material(state, job.date.clone(), false).await?;
        if rows.is_empty() {
            return Ok(None);
        }
        if state.using_demo_fallback() || !library(state)?.schedule()?.enabled {
            return Err("自动整理已关闭".to_owned());
        }
        write(state, &job.date, &job.style, true, rows)
            .await
            .map(Some)
    }
    .await;
    Library::open(&backend::mosu_home(), false)?.finish(
        &job,
        outcome.as_ref().map(Option::as_ref).map_err(Clone::clone),
    )?;
    Ok(true)
}

pub fn start_timer(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            match tick(&app.state::<AppRuntimeState>()).await {
                Ok(true) => {
                    let _ = app.emit("mosu:diary-updated", ());
                }
                Err(_) => eprintln!("日记整理暂时不可用，请检查资料库或写作模型。"),
                _ => {}
            }
        }
    });
}

#[tauri::command]
pub fn diary_memories(state: State<'_, AppRuntimeState>) -> Result<Vec<(i64, Memory)>, String> {
    library(&state)?.memories()
}

#[tauri::command]
pub async fn approve_memory(state: State<'_, AppRuntimeState>, item: Memory) -> Result<(), String> {
    if state.is_media_blocked() {
        return Err("当前模式已停止保存记忆".into());
    }
    let archive = state.archive();
    let sample = state.using_demo_fallback();
    let item = tokio::task::spawn_blocking(move || {
        let day = diary::collect(&archive, &item.date)?;
        if !day.messages.iter().any(|m| {
            m.source == item.source
                && m.session_id == item.session
                && m.id == item.message
                && m.timestamp_ms == item.at
        }) {
            return Err("原消息已变动，请刷新素材后重试".to_string());
        }
        Ok(item)
    })
    .await
    .map_err(|e| e.to_string())??;
    if sample != state.using_demo_fallback() {
        return Err("资料源已切换".into());
    }
    library(&state)?.approve(&item)
}

#[tauri::command]
pub fn forget_memory(state: State<'_, AppRuntimeState>, id: i64) -> Result<(), String> {
    library(&state)?.forget(id)
}

#[tauri::command]
pub fn diary_period(
    state: State<'_, AppRuntimeState>,
    date: String,
    unit: String,
) -> Result<Period, String> {
    if state.is_media_blocked() {
        return Err("当前模式已停止读取日记".into());
    }
    let nb = notebook::load_notebook(&notebook::notebook_path(
        &backend::mosu_home(),
        state.using_demo_fallback(),
    ));
    if let Some(e) = nb.problem {
        return Err(e);
    }
    review::period(&date, &unit, &nb.book)
}

#[tauri::command]
pub async fn generate_review(
    state: State<'_, AppRuntimeState>,
    date: String,
    unit: String,
) -> Result<i64, String> {
    let sample = state.using_demo_fallback();
    let period = diary_period(state.clone(), date, unit.clone())?;
    let title = if unit == "week" {
        "周记"
    } else {
        "月度回顾"
    };
    let prompt = format!(
        "写一篇{}至{}的{}，只概括有材料的日期，保留未完成的约定和进展。",
        period.start, period.end, title
    );
    let draft = write(&state, &period.key, &prompt, false, period.rows).await?;
    if sample != state.using_demo_fallback() {
        return Err("资料源已切换".into());
    }
    library(&state)?.save(&draft)
}

#[tauri::command]
pub fn diary_dates(state: State<'_, AppRuntimeState>) -> Result<Vec<String>, String> {
    library(&state)?.dates()
}

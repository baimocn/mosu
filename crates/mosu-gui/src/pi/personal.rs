//! Bounded personal data tools. Results obey the conversation scope.
use crate::state::AppRuntimeState;
use mosu_agent::{CancellationHandle, LlmToolCall, ToolDefinition};
use mosu_ai::Scope;
use mosu_desktop_core::{backend, diary, moments_archive};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

pub fn handles(name: &str) -> bool {
    matches!(
        name,
        "diary_material" | "diary_create_draft" | "moments_search" | "memory_recall"
    )
}
pub fn definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "diary_create_draft".into(),
            description:
                "经确认后使用写作模型生成并保存指定日期的日记草稿。仅无范围限制的会话可用。".into(),
            parameters: json!({"type":"object","properties":{"date":{"type":"string"},"style":{"type":"string"}},"required":["date","style"],"additionalProperties":false}),
        },
        ToolDefinition {
            name: "diary_material".into(),
            description: "读取指定日期的日记候选事件和原文依据。".into(),
            parameters: json!({"type":"object","properties":{"date":{"type":"string","description":"YYYY-MM-DD"}},"required":["date"],"additionalProperties":false}),
        },
        ToolDefinition {
            name: "moments_search".into(),
            description: "搜索朋友圈文字及媒体归档数量。结果最多 30 条。".into(),
            parameters: json!({"type":"object","properties":{"keyword":{"type":"string"},"offset":{"type":"integer","minimum":0,"maximum":5000}},"required":["keyword"],"additionalProperties":false}),
        },
        ToolDefinition {
            name: "memory_recall".into(),
            description: "按问题检索本人确认过的长期记忆，返回原消息引用。".into(),
            parameters: json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"],"additionalProperties":false}),
        },
    ]
}
fn in_scope(scope: &Scope, source: &str, session: &str, at: i64) -> bool {
    scope.restrictions.is_empty()
        && scope.source.as_deref().is_none_or(|s| s == source)
        && scope.session_id.as_deref().is_none_or(|s| s == session)
        && scope.start_at_ms.is_none_or(|t| at >= t)
        && scope.end_at_ms.is_none_or(|t| at <= t)
}
pub async fn execute(
    app: &AppHandle,
    conversation_id: Option<&str>,
    call: &LlmToolCall,
    cancel: &CancellationHandle,
    scope: Option<&Scope>,
) -> Result<Value, String> {
    let state = app.state::<AppRuntimeState>();
    if state.is_media_blocked() || cancel.is_cancelled() {
        return Err("操作已停止".into());
    }
    let scope = scope.cloned().ok_or("缺少会话范围")?;
    if !scope.restrictions.is_empty() {
        return Err("当前会话限制不允许读取此资料".into());
    }
    if call.name == "diary_create_draft" {
        if scope.source.is_some()
            || scope.session_id.is_some()
            || scope.start_at_ms.is_some()
            || scope.end_at_ms.is_some()
        {
            return Err("请在不限制来源和时间的会话中生成整日日记".into());
        }
        let date = call.arguments["date"]
            .as_str()
            .ok_or("缺少日期")?
            .to_owned();
        diary::parse_day(&date)?;
        let style = call.arguments["style"]
            .as_str()
            .filter(|s| s.chars().count() <= 100)
            .ok_or("风格参数无效")?
            .to_owned();
        if let Some(conv_id) = conversation_id {
            super::approval::request_in_app(
                app,
                conv_id,
                super::approval::ApprovalDraft {
                    kind: super::approval::ApprovalKind::Personal,
                    title: format!("生成并保存 {date} 日记草稿"),
                    summary: format!("风格：{style} · 当日聊天素材将发送给配置的写作模型。"),
                    path: None,
                    old_text: None,
                    new_text: None,
                    command: None,
                    risk: "medium".into(),
                },
                Some(cancel),
            )
            .await?;
        } else {
            super::confirm(
                app,
                format!("生成并保存日记草稿？\n{date} · {style}\n当日聊天素材将发送给配置的写作模型。"),
            )
            .await?;
        }
        if state.is_media_blocked() || cancel.is_cancelled() {
            return Err("操作已停止".into());
        }
        let result = tokio::select! {
            biased;
            _=async{while !state.is_media_blocked() && !cancel.is_cancelled(){tokio::time::sleep(std::time::Duration::from_millis(80)).await;}}=>return Err("操作已停止".into()),
            r=crate::diary::generate_diary(state.clone(),date.clone(),style,false)=>r?
        };
        return Ok(json!({"date":date,"draft_id":result}));
    }
    if let Some(conv_id) = conversation_id {
        super::approval::request_in_app(
            app,
            conv_id,
            super::approval::ApprovalDraft {
                kind: super::approval::ApprovalKind::Personal,
                title: format!("读取个人资料「{}」", call.name),
                summary: "允许本次读取并发送给已配置的模型。".into(),
                path: None,
                old_text: None,
                new_text: Some(serde_json::to_string_pretty(&call.arguments).unwrap_or_default()),
                command: None,
                risk: "medium".into(),
            },
            Some(cancel),
        )
        .await?;
    } else {
        super::confirm(
            app,
            format!(
                "允许本次读取个人资料并发送给模型？\n{}\n{}",
                call.name, call.arguments
            ),
        )
        .await?;
    }
    if state.is_media_blocked() || cancel.is_cancelled() {
        return Err("操作已停止".into());
    }
    let archive = state.archive();
    let index = state.db_path();
    let sample = state.using_demo_fallback();
    let call = call.clone();
    let result=tokio::task::spawn_blocking(move || -> Result<Value,String>{
        match call.name.as_str(){
            "diary_material"=>{
                let date=call.arguments["date"].as_str().ok_or("缺少日期")?;
                let day=diary::collect(&archive,date)?;
                let events:Vec<_>=day.events.into_iter().filter(|e|{
                    let m=&e.evidence; in_scope(&scope,m.source.as_str(),&m.session_id,m.timestamp_ms)
                }).take(48).collect();
                Ok(json!({"date":date,"events":events}))
            }
            "moments_search"=>{
                if scope.source.is_some() || scope.session_id.is_some(){return Err("当前会话范围不包含朋友圈".into())}
                let keyword=call.arguments["keyword"].as_str().filter(|s|!s.trim().is_empty()).ok_or("需要搜索关键词")?;
                let offset=call.arguments["offset"].as_u64().unwrap_or(0).min(5000) as usize;
                let page=backend::query_moments_filtered(&index,None,Some(keyword),None,false,30,offset)?;
                let items:Vec<_>=page.items.into_iter().filter(|m|scope.start_at_ms.is_none_or(|t|m.timestamp_ms>=t)&&scope.end_at_ms.is_none_or(|t|m.timestamp_ms<=t)).map(|m|{
                    let archived=m.media.iter().filter(|r|r.local_path.as_deref().and_then(|p|moments_archive::resolve_archived_moment_media(&backend::mosu_home(),p)).is_some()).count();
                    json!({"id":m.id,"author":m.author_name,"timestamp_ms":m.timestamp_ms,"content":m.content,"media_count":m.media.len(),"archived_count":archived})
                }).collect();
                Ok(json!({"items":items,"next_offset":page.has_more.then_some(offset+30)}))
            }
            "memory_recall"=>{
                let query=call.arguments["query"].as_str().ok_or("缺少查询")?;
                let rows=diary::recall::recall(&backend::mosu_home(),&index,query,&scope)?;
                Ok(json!({"memories":rows}))
            }
            _=>Err("未知资料工具".into())
        }
    }).await.map_err(|e|e.to_string())?;
    if state.is_media_blocked() || cancel.is_cancelled() || sample != state.using_demo_fallback() {
        return Err("操作已停止".into());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn personal_data_obeys_source_session_time_and_restrictions() {
        let mut scope = Scope {
            source: Some("wechat".into()),
            session_id: Some("a".into()),
            start_at_ms: Some(10),
            end_at_ms: Some(20),
            ..Default::default()
        };
        assert!(in_scope(&scope, "wechat", "a", 10));
        assert!(!in_scope(&scope, "qqnt", "a", 12));
        assert!(!in_scope(&scope, "wechat", "b", 12));
        assert!(!in_scope(&scope, "wechat", "a", 21));
        scope.restrictions.push("restricted".into());
        assert!(!in_scope(&scope, "wechat", "a", 12));
    }
}

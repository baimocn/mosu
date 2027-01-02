//! Explicitly connected stdio MCP servers. Each request owns its child process.
#[cfg(unix)]
use super::local::ProcessGroup;
use crate::state::AppRuntimeState;
use mosu_agent::{LlmToolCall, ToolDefinition};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{io::Write, path::PathBuf, process::Stdio, sync::Mutex, time::Duration};
use tauri::{AppHandle, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub tools: Vec<Value>,
}
#[derive(Default)]
pub struct Store {
    path: PathBuf,
    servers: Mutex<Vec<Server>>,
    problem: Option<String>,
}
impl Store {
    pub fn open(path: PathBuf) -> Self {
        let data = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e.to_string()),
        };
        let (servers, problem) = match data {
            Ok(s) => (s, None),
            Err(e) => (vec![], Some(e)),
        };
        Self {
            path,
            servers: Mutex::new(servers),
            problem,
        }
    }
    fn list(&self) -> Result<Vec<Server>, String> {
        if let Some(e) = &self.problem {
            return Err(format!("MCP 配置不可用：{e}"));
        }
        Ok(self.servers.lock().map_err(|e| e.to_string())?.clone())
    }
    fn change(
        &self,
        f: impl FnOnce(&mut Vec<Server>) -> Result<(), String>,
    ) -> Result<Vec<Server>, String> {
        if let Some(e) = &self.problem {
            return Err(e.clone());
        }
        let mut lock = self.servers.lock().map_err(|e| e.to_string())?;
        let mut next = lock.clone();
        f(&mut next)?;
        let parent = self.path.parent().ok_or("配置路径无效")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&mut temp, &next).map_err(|e| e.to_string())?;
        temp.flush().map_err(|e| e.to_string())?;
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        temp.persist(&self.path).map_err(|e| e.error.to_string())?;
        *lock = next.clone();
        Ok(next)
    }
    pub fn definitions(&self) -> Vec<ToolDefinition> {
        self.list()
            .unwrap_or_default()
            .iter()
            .flat_map(|s| {
                s.tools.iter().enumerate().filter_map(|(i, t)| {
                    let name = t["name"].as_str()?;
                    let schema = t.get("inputSchema")?.clone();
                    if schema["type"] != "object" {
                        return None;
                    }
                    Some(ToolDefinition {
                        name: format!("mcp_{}_{}", s.id, i),
                        description: format!(
                            "{} / {}：{}",
                            s.name,
                            name,
                            t["description"]
                                .as_str()
                                .unwrap_or("")
                                .chars()
                                .take(1000)
                                .collect::<String>()
                        ),
                        parameters: schema,
                    })
                })
            })
            .collect()
    }
    pub fn find(&self, name: &str) -> Result<(Server, String), String> {
        for s in self.list()? {
            for (i, t) in s.tools.iter().enumerate() {
                if name == format!("mcp_{}_{}", s.id, i) {
                    let tool = t["name"].as_str().ok_or("工具名称无效")?.to_string();
                    return Ok((s, tool));
                }
            }
        }
        Err("MCP 工具已移除".into())
    }
    pub fn contains(&self, s: &Server) -> bool {
        self.list().is_ok_and(|v| v.iter().any(|x| x.id == s.id))
    }
}
async fn request(server: &Server, method: &str, params: Value) -> Result<Value, String> {
    let mut cmd = tokio::process::Command::new(&server.executable);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd
        .args(&server.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    let _guard = ProcessGroup(child.id());
    let mut input = child.stdin.take().ok_or("MCP 输入不可用")?;
    let mut output = BufReader::new(child.stdout.take().ok_or("MCP 输出不可用")?);
    async fn send(input: &mut tokio::process::ChildStdin, v: Value) -> Result<(), String> {
        input
            .write_all(format!("{v}\n").as_bytes())
            .await
            .map_err(|e| e.to_string())
    }
    async fn receive(
        out: &mut BufReader<tokio::process::ChildStdout>,
        id: i64,
    ) -> Result<Value, String> {
        loop {
            let mut line = Vec::new();
            let n = (&mut *out)
                .take(1_048_577)
                .read_until(b'\n', &mut line)
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 || n > 1_048_576 || !line.ends_with(b"\n") {
                return Err("MCP 响应为空或过大".into());
            }
            let v: Value = serde_json::from_slice(&line).map_err(|_| "MCP 响应格式错误")?;
            if v.get("id").is_some() && v["id"] != id {
                return Err("MCP 响应编号不匹配".into());
            }
            if v.get("id").is_none() {
                continue;
            }
            if let Some(e) = v.get("error") {
                return Err(format!("MCP 错误：{e}"));
            }
            return v.get("result").cloned().ok_or("MCP 响应缺少结果".into());
        }
    }
    tokio::time::timeout(Duration::from_secs(30),async{
        send(&mut input,json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"mosu","version":"1"}}})).await?;
        let init=receive(&mut output,1).await?;
        if !matches!(init["protocolVersion"].as_str(),Some("2025-06-18"|"2025-03-26"|"2024-11-05")){return Err("MCP 协议版本不支持".into())}
        send(&mut input,json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await?;
        send(&mut input,json!({"jsonrpc":"2.0","id":2,"method":method,"params":params})).await?;
        receive(&mut output,2).await
    }).await.map_err(|_|"MCP 请求超时".to_string())?
}
pub async fn execute(
    app: &AppHandle,
    conversation_id: Option<&str>,
    call: &LlmToolCall,
    cancel: &mosu_agent::CancellationHandle,
) -> Result<Value, String> {
    let state = app.state::<Store>();
    let (server, tool) = state.find(&call.name)?;
    if let Some(conv_id) = conversation_id {
        super::approval::request_in_app(
            app,
            conv_id,
            super::approval::ApprovalDraft {
                kind: super::approval::ApprovalKind::Mcp,
                title: format!("调用外部工具「{} / {tool}」", server.name),
                summary: "参数将发送给该本机 MCP 服务。".into(),
                path: Some(server.executable.display().to_string()),
                old_text: None,
                new_text: Some(serde_json::to_string_pretty(&call.arguments).unwrap_or_default()),
                command: None,
                risk: "high".into(),
            },
            Some(cancel),
        )
        .await?;
    } else {
        super::confirm(
            app,
            format!(
                "调用 MCP 工具？\n{} / {}\n参数将发送给该本机服务。\n{}",
                server.name, tool, call.arguments
            ),
        )
        .await?;
    }
    if cancel.is_cancelled()
        || app.state::<AppRuntimeState>().is_media_blocked()
        || !state.contains(&server)
    {
        return Err("MCP 授权已变更".into());
    }
    let result = tokio::select! {
        biased;
        _=async{while !cancel.is_cancelled() && !app.state::<AppRuntimeState>().is_media_blocked() && state.contains(&server){tokio::time::sleep(Duration::from_millis(80)).await;}}=>return Err("MCP 操作已停止".into()),
        r=request(&server,"tools/call",json!({"name":tool,"arguments":call.arguments}))=>r?
    };
    if result["isError"] == true {
        return Err(format!("MCP 工具失败：{}", result["content"]));
    }
    Ok(result)
}
#[tauri::command]
pub fn list_pi_mcp(state: State<'_, Store>) -> Result<Vec<Server>, String> {
    state.list()
}
#[tauri::command]
pub async fn add_pi_mcp(
    app: AppHandle,
    state: State<'_, Store>,
    name: String,
    executable: PathBuf,
    args: Vec<String>,
) -> Result<Vec<Server>, String> {
    if app.state::<AppRuntimeState>().is_media_blocked() {
        return Err("请先解除隐私锁".into());
    }
    if name.trim().is_empty()
        || !executable.is_absolute()
        || !executable.is_file()
        || args.len() > 64
    {
        return Err("请填写名称、可执行文件绝对路径和参数".into());
    }
    super::confirm(
        &app,
        format!(
            "启动并连接 MCP 服务？\n{}\n{}\n{:?}",
            name,
            executable.display(),
            args
        ),
    )
    .await?;
    if app.state::<AppRuntimeState>().is_media_blocked() {
        return Err("操作已停止".into());
    }
    let mut server = Server {
        id: Uuid::new_v4().simple().to_string(),
        name: name.trim().into(),
        executable,
        args,
        tools: vec![],
    };
    let mut cursor = None;
    for _ in 0..10 {
        let result = request(&server, "tools/list", json!({"cursor":cursor})).await?;
        let tools = result["tools"].as_array().ok_or("MCP 工具列表无效")?;
        server.tools.extend(tools.iter().take(200).cloned());
        cursor = result["nextCursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    if cursor.is_some() {
        return Err("MCP 工具列表过大".into());
    }
    if app.state::<AppRuntimeState>().is_media_blocked() {
        return Err("操作已停止".into());
    }
    state.change(|v| {
        v.push(server);
        Ok(())
    })
}
#[tauri::command]
pub fn remove_pi_mcp(state: State<'_, Store>, id: String) -> Result<Vec<Server>, String> {
    state.change(|v| {
        v.retain(|s| s.id != id);
        Ok(())
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[tokio::test]
    async fn stdio_handshake_list_and_call() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("server.py");
        std::fs::write(
            &exe,
            r#"#!/usr/bin/env python3
import json,sys
for line in sys.stdin:
 r=json.loads(line)
 if 'id' not in r: continue
 m=r['method']
 result=({'protocolVersion':'2025-06-18'} if m=='initialize' else
         {'tools':[{'name':'echo','inputSchema':{'type':'object'}}]} if m=='tools/list' else
         {'content':[{'type':'text','text':r['params']['arguments']['text']}]})
 print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#,
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        let s = Server {
            id: "fixture".into(),
            name: "test".into(),
            executable: exe,
            args: vec![],
            tools: vec![],
        };
        let list = request(&s, "tools/list", json!({})).await.unwrap();
        assert_eq!(list["tools"][0]["name"], "echo");
        let result = request(
            &s,
            "tools/call",
            json!({"name":"echo","arguments":{"text":"ok"}}),
        )
        .await
        .unwrap();
        assert_eq!(result["content"][0]["text"], "ok");
    }
}

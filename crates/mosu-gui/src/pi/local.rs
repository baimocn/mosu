use super::{
    Reply,
    approval::{self, ApprovalDraft, ApprovalKind},
    confirm,
};
use mosu_agent::{CancellationHandle, LlmToolCall, ToolDefinition};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tauri::AppHandle;
use tokio::io::AsyncReadExt;

const MAX: u64 = 4 * 1024 * 1024;
pub fn definitions(dir: bool) -> Vec<ToolDefinition> {
    let mut tools = Vec::new();
    let mut add = |name: &str, description: &str, fields: Value, required: Vec<&str>| {
        tools.push(ToolDefinition{name:name.into(),description:description.into(),parameters:json!({"type":"object","properties":fields,"required":required,"additionalProperties":false})})
    };
    add(
        "read",
        "读取 UTF-8 文本，起始行从 1 开始，每次最多 150 行。",
        json!({"path":{"type":"string"},"start":{"type":"integer","minimum":1},"limit":{"type":"integer","minimum":1,"maximum":150}}),
        vec!["path"],
    );
    add(
        "grep",
        "在指定文本文件中搜索字面关键词，返回行号和片段。",
        json!({"path":{"type":"string"},"keyword":{"type":"string"},"start":{"type":"integer","minimum":1}}),
        vec!["path", "keyword"],
    );
    if dir {
        add(
            "ls",
            "列出一层目录。",
            json!({"path":{"type":"string"}}),
            vec!["path"],
        );
        add(
            "write",
            "经本人确认后创建一个新文件，禁止覆盖。",
            json!({"path":{"type":"string"},"content":{"type":"string"}}),
            vec!["path", "content"],
        );
        add(
            "edit",
            "经本人确认后精确替换唯一匹配的文本。",
            json!({"path":{"type":"string"},"old":{"type":"string"},"new":{"type":"string"}}),
            vec!["path", "old", "new"],
        );
        add(
            "shell",
            "经本人逐次确认后在工作目录运行命令，超时 60 秒。",
            json!({"command":{"type":"string"}}),
            vec!["command"],
        );
    }
    tools
}
fn resolve(root: &Path, raw: &str, new: bool) -> Result<PathBuf, String> {
    let path = if root.is_file() && (raw == "." || root.file_name().is_some_and(|n| n == raw)) {
        root.to_owned()
    } else {
        root.join(raw)
    };
    let target = if new {
        path.parent()
            .and_then(|p| p.canonicalize().ok())
            .zip(path.file_name())
            .map(|(d, f)| d.join(f))
    } else {
        path.canonicalize().ok()
    }
    .ok_or("路径不存在")?;
    if !target.starts_with(root) || (root.is_file() && target != root) {
        return Err("路径超出本轮授权".into());
    }
    Ok(target)
}
fn read_text(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err("请选择普通文件".into());
    }
    let mut text = String::new();
    fs::File::open(path)
        .map_err(|_| "文件不可读")?
        .take(MAX + 1)
        .read_to_string(&mut text)
        .map_err(|_| "需要 UTF-8 文本")?;
    if text.len() > MAX as usize || text.contains('\0') {
        return Err("仅支持不超过 4 MiB 的文本文件".into());
    }
    Ok(text)
}
fn excerpt(text: &str, keyword: Option<&str>, args: &Value) -> Value {
    let start = args["start"].as_u64().unwrap_or(1).max(1);
    let limit = args["limit"].as_u64().unwrap_or(80).clamp(1, 150) as usize;
    let mut lines = vec![];
    let mut remaining = 6000;
    let mut next = None;
    for (idx, line) in text.lines().enumerate() {
        let n = idx as u64 + 1;
        if n < start || keyword.is_some_and(|k| !line.contains(k)) {
            continue;
        }
        if lines.len() >= limit || remaining == 0 {
            next = Some(n);
            break;
        }
        let content: String = line.chars().take(remaining.min(2000)).collect();
        remaining -= content.chars().count();
        lines.push(json!({"line":n,"truncated":content.len()<line.len(),"text":content}));
    }
    json!({"lines":lines,"next_start":next,"total_lines":text.lines().count()})
}
#[allow(clippy::too_many_arguments)]
pub async fn execute(
    app: &AppHandle,
    conversation_id: Option<&str>,
    root: &Path,
    call: &LlmToolCall,
    cancel: &CancellationHandle,
    auto_edit: bool,
    valid: &(dyn Fn() -> bool + Sync),
    allowed: &(dyn Fn(&Path) -> bool + Sync),
) -> Reply {
    let a = &call.arguments;
    let arg = |k: &str| a[k].as_str().ok_or_else(|| format!("缺少 {k}"));
    let mode = call.name.as_str();
    if !root.is_dir() && !matches!(mode, "read" | "grep") {
        return Err("单文件模式只允许读取与搜索".into());
    }
    if mode == "shell" {
        let command = arg("command")?;
        if command.chars().count() > 1500 || command.chars().any(char::is_control) {
            return Err("命令过长或含控制字符".into());
        }
        if let Some(conv_id) = conversation_id {
            approval::request_in_app(
                app,
                conv_id,
                ApprovalDraft {
                    kind: ApprovalKind::Shell,
                    title: "执行本机命令".into(),
                    summary: "以当前系统用户运行，命令可访问工作目录外资源和网络，输出会发送给模型。".into(),
                    path: Some(root.display().to_string()),
                    old_text: None,
                    new_text: None,
                    command: Some(command.to_string()),
                    risk: "high".into(),
                },
                Some(cancel),
            )
            .await?;
        } else {
            confirm(app,format!("以当前系统用户运行，命令可访问工作目录外的资源和网络，输出会发送给模型。\n工作目录 {}\n\n{}",root.display(),command)).await?;
        }
        if cancel.is_cancelled() || !valid() {
            return Err("已取消".into());
        }
        return tokio::select! {
            biased;
            _=async {while valid() && !cancel.is_cancelled(){tokio::time::sleep(Duration::from_millis(80)).await;}} => Err("授权已变更或操作已取消".into()),
            result=shell(root,command)=>result
        };
    }
    if !valid() {
        return Err("授权已变更".into());
    }
    let path = resolve(root, arg("path")?, mode == "write")?;
    if !allowed(&path) {
        return Err("目标位于权限更严格的工作空间".into());
    }
    if mode == "ls" {
        let mut entries = fs::read_dir(path)
            .map_err(|_| "无法读取目录")?
            .flatten()
            .take(201)
            .map(|f| f.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        entries.sort();
        let more = entries.len() > 200;
        entries.truncate(200);
        return Ok(json!({"entries":entries,"truncated":more}));
    }
    if mode == "write" {
        let content = arg("content")?;
        if content.chars().count() > 3000 {
            return Err("请分步创建较短文件".into());
        }
        if !auto_edit {
            if let Some(conv_id) = conversation_id {
                let line_count = content.lines().count().max(1);
                approval::request_in_app(
                    app,
                    conv_id,
                    ApprovalDraft {
                        kind: ApprovalKind::Write,
                        title: format!(
                            "创建文件「{}」",
                            path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
                        ),
                        summary: format!("新建文件，共 {line_count} 行（{} 字节）", content.len()),
                        path: Some(path.display().to_string()),
                        old_text: None,
                        new_text: Some(content.to_string()),
                        command: None,
                        risk: "medium".into(),
                    },
                    Some(cancel),
                )
                .await?;
            } else {
                confirm(app, format!("新建文件 {}\n\n{}", path.display(), content)).await?;
            }
        }
        if cancel.is_cancelled()
            || !valid()
            || !allowed(&path)
            || resolve(root, arg("path")?, true)? != path
        {
            return Err("已取消或路径改变".into());
        }
        let mut file = fs::File::create_new(&path).map_err(|_| "无法新建或文件已存在")?;
        file.write_all(content.as_bytes()).map_err(|_| "写入失败")?;
        if let Some(conv_id) = conversation_id {
            approval::emit_artifact(
                app,
                conv_id,
                &path.display().to_string(),
                "write",
                None,
                content.to_string(),
            );
        }
        return Ok(json!({"created":true,"bytes":content.len()}));
    }
    let text = read_text(&path)?;
    match mode {
        "read" => Ok(excerpt(&text, None, a)),
        "grep" => Ok(excerpt(&text, Some(arg("keyword")?), a)),
        "edit" => {
            let (old, new) = (arg("old")?, arg("new")?);
            if old.is_empty()
                || text.matches(old).count() != 1
                || old.chars().count() + new.chars().count() > 3000
            {
                return Err("需要唯一且较短的替换片段".into());
            }
            if !auto_edit {
                if let Some(conv_id) = conversation_id {
                    let removed = old.lines().count();
                    let added = new.lines().count();
                    approval::request_in_app(
                        app,
                        conv_id,
                        ApprovalDraft {
                            kind: ApprovalKind::Edit,
                            title: format!(
                                "更新文件「{}」",
                                path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
                            ),
                            summary: format!("替换 1 处唯一片段（-{removed} / +{added} 行）"),
                            path: Some(path.display().to_string()),
                            old_text: Some(old.to_string()),
                            new_text: Some(new.to_string()),
                            command: None,
                            risk: "medium".into(),
                        },
                        Some(cancel),
                    )
                    .await?;
                } else {
                    confirm(
                        app,
                        format!("修改 {}\n\n原文\n{old}\n\n替换为\n{new}", path.display()),
                    )
                    .await?;
                }
            }
            if cancel.is_cancelled()
                || !valid()
                || !allowed(&path)
                || resolve(root, arg("path")?, false)? != path
                || read_text(&path)? != text
            {
                return Err("已取消或文件发生变化".into());
            }
            let updated_text = text.replacen(old, new, 1);
            let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("目录不可用")?)
                .map_err(|e| e.to_string())?;
            tmp.write_all(updated_text.as_bytes())
                .map_err(|e| e.to_string())?;
            tmp.as_file()
                .set_permissions(
                    fs::metadata(&path)
                        .map_err(|e| e.to_string())?
                        .permissions(),
                )
                .map_err(|e| e.to_string())?;
            tmp.persist(&path).map_err(|e| e.to_string())?;
            if let Some(conv_id) = conversation_id {
                let preview: String = updated_text.chars().take(24_000).collect();
                approval::emit_artifact(
                    app,
                    conv_id,
                    &path.display().to_string(),
                    "edit",
                    Some(old.to_string()),
                    preview,
                );
            }
            Ok(json!({"replacements":1}))
        }
        _ => Err("不支持的工具".into()),
    }
}
async fn shell(root: &Path, command: &str) -> Reply {
    #[cfg(windows)]
    let (exe, arg) = ("cmd.exe", "/C");
    #[cfg(not(windows))]
    let (exe, arg) = ("/bin/sh", "-c");
    let mut cmd = tokio::process::Command::new(exe);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd
        .arg(arg)
        .arg(command)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    let _guard = ProcessGroup(child.id());
    async fn drain(mut pipe: impl tokio::io::AsyncRead + Unpin) -> std::io::Result<Value> {
        let mut data = vec![];
        let mut buf = [0u8; 4096];
        let mut total = 0;
        loop {
            let n = pipe.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            total += n;
            data.extend_from_slice(&buf[..n.min(12000 - data.len())]);
        }
        Ok(json!({"text":String::from_utf8_lossy(&data),"truncated":total>data.len()}))
    }
    let stdout = drain(child.stdout.take().unwrap());
    let stderr = drain(child.stderr.take().unwrap());
    let (status, out, err) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::try_join!(child.wait(), stdout, stderr)
    })
    .await
    .map_err(|_| "命令超时")?
    .map_err(|e| e.to_string())?;
    Ok(json!({"exit_code":status.code(),"success":status.success(),"stdout":out,"stderr":err}))
}
#[cfg(unix)]
pub(super) struct ProcessGroup(pub(super) Option<u32>);
#[cfg(unix)]
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            let _ = std::process::Command::new("/bin/kill")
                .args(["-KILL", "--", &format!("-{pid}")])
                .stderr(Stdio::null())
                .status();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_grant_and_directory_boundaries() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let dir = base.join("docs");
        fs::create_dir(&dir).unwrap();
        let note = dir.join("时间线.md");
        fs::write(&note, "A").unwrap();
        fs::write(base.join("private.txt"), "outside").unwrap();
        assert_eq!(resolve(&note, ".", false).unwrap(), note);
        assert_eq!(resolve(&note, "时间线.md", false).unwrap(), note);
        assert!(resolve(&note, base.join("private.txt").to_str().unwrap(), false).is_err());
        assert!(resolve(&dir, "../private.txt", false).is_err());
        assert!(resolve(&dir, "../new.txt", true).is_err());
        assert_eq!(
            definitions(false)
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            vec!["read", "grep"]
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&base, dir.join("shortcut")).unwrap();
            assert!(resolve(&dir, "shortcut/private.txt", false).is_err());
            assert!(resolve(&dir, "shortcut/create.txt", true).is_err());
        }
    }
    #[test]
    fn utf8_lines_and_binary_limits() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("sample");
        fs::write(&path, "1\r\n橙子\n\n橙色").unwrap();
        let text = read_text(&path).unwrap();
        let page = excerpt(&text, Some("橙"), &json!({"limit":1}));
        assert_eq!(page["lines"][0]["line"], 2);
        assert_eq!(page["next_start"], 4);
        assert_eq!(
            excerpt(&text, None, &json!({"start":4}))["lines"][0]["text"],
            "橙色"
        );
        fs::write(&path, b"ABC\0D").unwrap();
        assert!(read_text(&path).is_err());
        fs::File::create(&path).unwrap().set_len(MAX + 1).unwrap();
        assert!(read_text(&path).is_err());
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn command_output_failure_and_cancellation() {
        let tmp = tempfile::tempdir().unwrap();
        let result = shell(tmp.path(), "printf test; exit 3").await.unwrap();
        assert_eq!(result["stdout"]["text"], "test");
        assert_eq!(result["exit_code"], 3);
        assert_eq!(result["success"], false);
        assert!(
            tokio::time::timeout(
                Duration::from_millis(200),
                shell(tmp.path(), "sleep 1; touch unexpected")
            )
            .await
            .is_err()
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!tmp.path().join("unexpected").exists());
    }
}

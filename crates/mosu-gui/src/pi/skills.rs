//! Read user authored notebook skills on demand.
use mosu_agent::{LlmToolCall, ToolDefinition};
use mosu_desktop_core::{backend, notebook};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub fn definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "list_skills".into(),
            description:
                "列出个人技能模板和已授权工作空间的 .agents/skills、.pi/skills 中的技能名称。"
                    .into(),
            parameters: json!({"type":"object","properties":{},"additionalProperties":false}),
        },
        ToolDefinition {
            name: "read_skill".into(),
            description: "按名称读取个人技能模板的说明。仅在任务相关时使用。".into(),
            parameters: json!({"type":"object","properties":{"name":{"type":"string"}},"required":["name"],"additionalProperties":false}),
        },
    ]
}
pub fn handles(name: &str) -> bool {
    matches!(name, "list_skills" | "read_skill")
}
fn lookup(
    skills: &std::collections::BTreeMap<String, String>,
    call: &LlmToolCall,
) -> Result<Value, String> {
    if call.name == "list_skills" {
        return Ok(
            json!({"skills":skills.keys().take(200).collect::<Vec<_>>(),"truncated":skills.len()>200}),
        );
    }
    let name = call.arguments["name"].as_str().ok_or("缺少技能名称")?;
    let body = skills.get(name).ok_or("技能不存在")?;
    let text: String = body.chars().take(16000).collect();
    Ok(json!({"name":name,"truncated":text.len()<body.len(),"instructions":text}))
}
fn skill_files(root: &Path) -> std::collections::BTreeMap<String, PathBuf> {
    let mut files = std::collections::BTreeMap::new();
    for (label, dir) in [("agents", ".agents/skills"), ("pi", ".pi/skills")] {
        let Ok(base) = root.join(dir).canonicalize() else {
            continue;
        };
        if !base.starts_with(root) {
            continue;
        }
        let Ok(entries) = fs::read_dir(base) else {
            continue;
        };
        for entry in entries.flatten().take(200) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(file) = entry.path().join("SKILL.md").canonicalize() else {
                continue;
            };
            if file.starts_with(root) && file.is_file() {
                files.insert(format!("workspace:{label}/{name}"), file);
            }
        }
    }
    files
}
pub fn execute(call: &LlmToolCall, root: Option<&Path>) -> Result<Value, String> {
    let book = notebook::load_notebook(&notebook::notebook_path(&backend::mosu_home(), false));
    if let Some(problem) = book.problem {
        return Err(problem);
    }
    let files = root.map(skill_files).unwrap_or_default();
    if call.name == "list_skills" {
        let mut names = book.book.skills.keys().cloned().collect::<Vec<_>>();
        names.extend(files.keys().cloned());
        let truncated = names.len() > 200;
        names.truncate(200);
        return Ok(json!({"skills":names,"truncated":truncated}));
    }
    let name = call.arguments["name"].as_str().ok_or("缺少技能名称")?;
    if let Some(path) = files.get(name) {
        let mut text = String::new();
        fs::File::open(path)
            .map_err(|e| e.to_string())?
            .take(64001)
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        if text.len() > 64000 {
            return Err("技能文件过大".into());
        }
        return Ok(json!({"name":name,"instructions":text}));
    }
    lookup(&book.book.skills, call)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workspace_skills_cannot_escape_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        let dir = root.join(".agents/skills/valid");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SKILL.md"), "instructions").unwrap();
        #[cfg(unix)]
        {
            let outside = tmp.path().join("outside");
            fs::create_dir(&outside).unwrap();
            fs::write(outside.join("SKILL.md"), "private").unwrap();
            std::os::unix::fs::symlink(outside, root.join(".agents/skills/escape")).unwrap();
        }
        let files = skill_files(&root.canonicalize().unwrap());
        assert!(files.contains_key("workspace:agents/valid"));
        assert!(!files.contains_key("workspace:agents/escape"));
    }
    #[test]
    fn templates_are_selected_by_exact_name() {
        let skills = [("整理".into(), "按日期整理".into())].into_iter().collect();
        let call = |name: &str| LlmToolCall {
            id: "1".into(),
            name: "read_skill".into(),
            arguments: json!({"name":name}),
        };
        assert_eq!(
            lookup(&skills, &call("整理")).unwrap()["instructions"],
            "按日期整理"
        );
        assert!(lookup(&skills, &call("整")).is_err());
        let list = LlmToolCall {
            id: "2".into(),
            name: "list_skills".into(),
            arguments: json!({}),
        };
        assert_eq!(lookup(&skills, &list).unwrap()["skills"], json!(["整理"]));
    }
}

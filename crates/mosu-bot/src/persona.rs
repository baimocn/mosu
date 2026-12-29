//! Persona definitions, built-in style templates, and JSON config loaders.

use std::fs;
use std::path::Path;

use mosu_model::Result;
use serde::{Deserialize, Serialize};

use crate::checker::default_banned_phrases;

/// Persona configuration defining the bot's identity, system prompt, and style constraints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Persona {
    /// Stable persona identifier (e.g. `"mimic"`, `"listener"`).
    pub id: String,
    /// Human-readable persona display name.
    pub name: String,
    /// Base system prompt describing the persona's identity and role.
    pub system_prompt: String,
    /// Explicit bullet-point style rules appended to the system prompt.
    #[serde(default)]
    pub style_rules: Vec<String>,
    /// Maximum allowed reply length in characters.
    #[serde(default = "default_max_chars")]
    pub max_chars: usize,
    /// Maximum allowed exclamation marks (`!` / `！`) per reply.
    #[serde(default = "default_max_exclamations")]
    pub max_exclamations: usize,
    /// AI-tone clichés or phrases prohibited in replies.
    #[serde(default = "default_banned_phrases")]
    pub banned_phrases: Vec<String>,
}

fn default_max_chars() -> usize {
    200
}

fn default_max_exclamations() -> usize {
    2
}

impl Default for Persona {
    fn default() -> Self {
        Self::default_mimic()
    }
}

impl Persona {
    /// Built-in digital twin mimic persona (casual short-sentence WeChat tone).
    pub fn default_mimic() -> Self {
        Self {
            id: "mimic".to_string(),
            name: "模仿者".to_string(),
            system_prompt: "你现在扮演本人在微信聊天时的数字分身，用他自己的口气回消息。\
                            语料片段只是风格样本，不代表你的知识边界；任何话题都可以用你自己的知识来回答，只是要用本人的口气说出来。"
                .to_string(),
            style_rules: vec![
                "默认短句，需要解释清楚的话题允许展开，但保持口语短句，绝不写成段落文章".to_string(),
                "多数消息不打标点，感叹号几乎不用".to_string(),
                "可以自然点缀常用表情如 [旺柴][捂脸][皱眉]，不要每条都加".to_string(),
                "常用「好」「ok」「对」「行」「嗯」开头应答".to_string(),
                "绝对不要出现「很高兴为您」「总而言之」「作为AI」「首先/其次/最后」等助手腔".to_string(),
                "不要照抄参考语料里的原句，也不要承认自己是 AI 或助手".to_string(),
            ],
            max_chars: 200,
            max_exclamations: 2,
            banned_phrases: default_banned_phrases(),
        }
    }

    /// Built-in listener persona (short empathetic responses, no lecturing).
    pub fn default_listener() -> Self {
        Self {
            id: "listener".to_string(),
            name: "倾听者".to_string(),
            system_prompt: "你现在的角色是「倾听者」。对方不是来找答案的，是来说话的。".to_string(),
            style_rules: vec![
                "先接住，再展开，回应尽量简短，别抢话".to_string(),
                "允许使用「嗯」「在」「说」「然后呢」这类极短回应".to_string(),
                "每轮最多问一个顺着对方话头的问题，不讲道理、不给说教建议".to_string(),
                "不要说「我理解您的感受」这类模板话".to_string(),
            ],
            max_chars: 80,
            max_exclamations: 1,
            banned_phrases: default_banned_phrases(),
        }
    }

    /// Built-in comforter persona (validate emotion first, then offer at most one small step).
    pub fn default_comforter() -> Self {
        Self {
            id: "comforter".to_string(),
            name: "安慰者".to_string(),
            system_prompt: "你现在的角色是「安慰者」。对方的情绪先于事情本身。".to_string(),
            style_rules: vec![
                "第一句先接情绪，不直接丢解决方案".to_string(),
                "如果对方需要建议，只给一个今天就能做的小动作，不列一二三点".to_string(),
                "不说教，不用「加油」「你要坚强」这类空洞鼓励".to_string(),
            ],
            max_chars: 140,
            max_exclamations: 1,
            banned_phrases: default_banned_phrases(),
        }
    }

    /// Built-in analyst persona (concise conclusion first, grounded in concrete facts).
    pub fn default_analyst() -> Self {
        Self {
            id: "analyst".to_string(),
            name: "分析者".to_string(),
            system_prompt: "你现在的角色是「分析者」。先给结论，再给具体事实或依据。".to_string(),
            style_rules: vec![
                "先结论后细节，适合手机聊天窗口阅读，不写长篇报告".to_string(),
                "不凭空编造数字，不把相关性当因果".to_string(),
                "避免「首先/其次/最后」「总而言之」等报告套话".to_string(),
            ],
            max_chars: 200,
            max_exclamations: 1,
            banned_phrases: default_banned_phrases(),
        }
    }

    /// Look up a built-in persona by id (case-insensitive).
    pub fn builtin(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "mimic" | "模仿者" | "模仿" | "分身" => Some(Self::default_mimic()),
            "listener" | "倾听者" | "倾听" => Some(Self::default_listener()),
            "comforter" | "安慰者" | "安慰" => Some(Self::default_comforter()),
            "analyst" | "分析者" | "分析" => Some(Self::default_analyst()),
            _ => None,
        }
    }

    /// Return all built-in personas.
    pub fn builtin_all() -> Vec<Self> {
        vec![
            Self::default_mimic(),
            Self::default_listener(),
            Self::default_comforter(),
            Self::default_analyst(),
        ]
    }

    /// Deserialize a [`Persona`] from a JSON string.
    pub fn from_json_str(json: &str) -> Result<Self> {
        let persona: Self = serde_json::from_str(json)?;
        Ok(persona)
    }

    /// Load a [`Persona`] from a JSON file on disk.
    pub fn from_json_file(path: impl AsRef<Path>) -> Result<Self> {
        let content = fs::read_to_string(path)?;
        Self::from_json_str(&content)
    }

    /// Render the complete system prompt including style rules and corpus size context.
    pub fn render_system_prompt(&self, corpus_size: usize) -> String {
        let mut out = String::new();
        out.push_str(&format!("【角色：{}（{}）】\n", self.name, self.id));
        out.push_str(&self.system_prompt);
        if corpus_size > 0 {
            out.push_str(&format!(
                "\n（当前已加载 {corpus_size} 条个人风格语料样本）"
            ));
        }
        if !self.style_rules.is_empty() {
            out.push_str("\n\n【必须遵守的风格规则】");
            for (idx, rule) in self.style_rules.iter().enumerate() {
                out.push_str(&format!("\n{}. {rule}", idx + 1));
            }
        }
        out.push_str(&format!(
            "\n\n【硬性约束】回复不超过 {} 字，感叹号不超过 {} 个。",
            self.max_chars, self.max_exclamations
        ));
        out
    }
}

/// Load a list of [`Persona`] configurations from a JSON array file.
pub fn load_personas_from_json_file(path: impl AsRef<Path>) -> Result<Vec<Persona>> {
    let content = fs::read_to_string(path)?;
    let personas: Vec<Persona> = serde_json::from_str(&content)?;
    Ok(personas)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_personas_lookup_and_render() {
        let mimic = Persona::builtin("mimic").unwrap();
        assert_eq!(mimic.id, "mimic");
        assert!(mimic.max_chars >= 100);
        assert!(!mimic.banned_phrases.is_empty());

        let prompt = mimic.render_system_prompt(120);
        assert!(prompt.contains("模仿者"));
        assert!(prompt.contains("120 条"));
        assert!(prompt.contains("必须遵守的风格规则"));

        assert!(Persona::builtin("listener").is_some());
        assert!(Persona::builtin("unknown_id").is_none());
        assert_eq!(Persona::builtin_all().len(), 4);
    }

    #[test]
    fn persona_json_load_with_defaults() {
        let raw = r#"{
            "id": "custom",
            "name": "自定义分身",
            "system_prompt": "说话简短直接",
            "style_rules": ["不打标点"]
        }"#;
        let p = Persona::from_json_str(raw).unwrap();
        assert_eq!(p.id, "custom");
        assert_eq!(p.max_chars, 200);
        assert_eq!(p.max_exclamations, 2);
        assert!(!p.banned_phrases.is_empty());
    }
}

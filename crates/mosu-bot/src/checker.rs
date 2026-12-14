//! Hard style checker: enforces AI-cliché bans, length/exclamation limits, and anti-copy checks.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::corpus::CorpusSample;
use crate::persona::Persona;

/// Default AI-tone cliché phrases that must not appear in digital twin replies.
pub const DEFAULT_BANNED_PHRASES: &[&str] = &[
    "很高兴为您",
    "为您服务",
    "作为AI",
    "作为一个人工智能",
    "希望这对你有帮助",
    "希望这能帮到",
    "综上所述",
    "总而言之",
    "值得注意",
    "首先",
    "其次",
    "最后",
    "让我们",
    "此外，",
    "需要注意的是",
    "我将",
    "我会尽力",
    "理解您",
    "收到您的",
    "祝您",
    "希望对您",
    "如果您有任何",
    "欢迎随时",
];

/// Default character-level Dice similarity threshold above which a reply is flagged as copying.
pub const DEFAULT_COPY_THRESHOLD: f64 = 0.85;

/// Minimum character length of a retrieved sample before copy detection applies.
const MIN_COPY_SAMPLE_CHARS: usize = 6;

/// Returns the default list of prohibited AI-tone phrases as owned strings.
pub fn default_banned_phrases() -> Vec<String> {
    DEFAULT_BANNED_PHRASES
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

/// Output of [`StyleChecker::check`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    /// `true` if no style violations were detected.
    pub passed: bool,
    /// Human-readable descriptions of all detected violations.
    pub violations: Vec<String>,
    /// Actionable rewrite feedback sent back to the LLM when `passed` is `false`.
    pub feedback: String,
}

/// Hard rule-based style checker that catches known LLM failure modes.
#[derive(Debug, Clone)]
pub struct StyleChecker {
    /// Maximum allowed character count (Unicode scalar values).
    pub max_chars: usize,
    /// Maximum allowed exclamation marks (`!` and `！`).
    pub max_exclamations: usize,
    /// Character bigram Dice similarity threshold for copy detection.
    pub copy_threshold: f64,
    /// Banned AI-tone phrases (checked case-insensitively on ASCII).
    pub banned_phrases: Vec<String>,
}

impl Default for StyleChecker {
    fn default() -> Self {
        Self {
            max_chars: 200,
            max_exclamations: 2,
            copy_threshold: DEFAULT_COPY_THRESHOLD,
            banned_phrases: default_banned_phrases(),
        }
    }
}

impl StyleChecker {
    /// Construct a [`StyleChecker`] with explicit thresholds and banned phrases.
    pub fn new(
        max_chars: usize,
        max_exclamations: usize,
        copy_threshold: f64,
        banned_phrases: Vec<String>,
    ) -> Self {
        Self {
            max_chars,
            max_exclamations,
            copy_threshold,
            banned_phrases,
        }
    }

    /// Derive a [`StyleChecker`] directly from a [`Persona`]'s constraints.
    pub fn from_persona(persona: &Persona) -> Self {
        Self {
            max_chars: persona.max_chars,
            max_exclamations: persona.max_exclamations,
            copy_threshold: DEFAULT_COPY_THRESHOLD,
            banned_phrases: persona.banned_phrases.clone(),
        }
    }

    /// Validate a candidate reply against hard style rules and retrieved corpus anchors.
    pub fn check(&self, reply: &str, retrieved: &[CorpusSample]) -> CheckResult {
        let trimmed = reply.trim();
        if trimmed.is_empty() {
            let violations = vec!["回复为空".to_string()];
            let feedback = Self::build_feedback(&violations);
            return CheckResult {
                passed: false,
                violations,
                feedback,
            };
        }

        let mut violations = Vec::new();
        let lowered = trimmed.to_ascii_lowercase();

        for phrase in &self.banned_phrases {
            if phrase.is_empty() {
                continue;
            }
            if lowered.contains(&phrase.to_ascii_lowercase()) {
                violations.push(format!("出现 AI 腔禁词「{phrase}」"));
            }
        }

        let char_count = trimmed.chars().count();
        if char_count > self.max_chars {
            violations.push(format!(
                "回复太长（{char_count} 字 > {} 字），请用口语短句",
                self.max_chars
            ));
        }

        let exclaim_count = trimmed
            .chars()
            .filter(|&c| c == '!' || c == '！')
            .count();
        if exclaim_count > self.max_exclamations {
            violations.push(format!(
                "感叹号过多（{exclaim_count} 个 > {} 个），少用或不用感叹号",
                self.max_exclamations
            ));
        }

        for sample in retrieved {
            let src = sample.text.trim();
            if src.chars().count() >= MIN_COPY_SAMPLE_CHARS
                && dice_similarity(trimmed, src) > self.copy_threshold
            {
                let preview: String = src.chars().take(30).collect();
                violations.push(format!(
                    "疑似照抄参考语料原句「{preview}…」，请结合当前语境重新组织"
                ));
                break;
            }
        }

        let passed = violations.is_empty();
        let feedback = if passed {
            String::new()
        } else {
            Self::build_feedback(&violations)
        };

        CheckResult {
            passed,
            violations,
            feedback,
        }
    }

    /// Build a concise rewrite instruction from detected violations.
    pub fn build_feedback(violations: &[String]) -> String {
        let summary = violations
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("；");
        format!(
            "上一条回复不合格：{summary}。请按日常微信口语风格重写：短句、自然、不要助手腔、不要照抄参考原文。"
        )
    }
}

/// Character-level bigram Dice similarity coefficient in `[0.0, 1.0]`.
pub fn dice_similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let bg_a = char_bigrams(a);
    let bg_b = char_bigrams(b);
    let intersection = bg_a.intersection(&bg_b).count();
    (2 * intersection) as f64 / (bg_a.len() + bg_b.len()) as f64
}

fn char_bigrams(s: &str) -> HashSet<String> {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() < 2 {
        let mut set = HashSet::with_capacity(1);
        set.insert(s.to_string());
        return set;
    }
    chars
        .windows(2)
        .map(|w| w.iter().collect::<String>())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_ai_cliches_including_enumerators() {
        let checker = StyleChecker::default();
        for bad in [
            "作为AI助手，我来帮你分析一下",
            "总而言之，这个方案很不错",
            "首先我们要看需求，其次看排期，最后看上线",
            "很高兴为您解答，希望这对你有帮助",
        ] {
            let res = checker.check(bad, &[]);
            assert!(!res.passed, "expected rejection for: {bad}");
            assert!(res.violations.iter().any(|v| v.contains("AI 腔")));
            assert!(res.feedback.contains("不合格"));
        }
    }

    #[test]
    fn rejects_too_long_reply() {
        let checker = StyleChecker::default();
        let long_reply = "字".repeat(250);
        let res = checker.check(&long_reply, &[]);
        assert!(!res.passed);
        assert!(res.violations.iter().any(|v| v.contains("太长")));
    }

    #[test]
    fn rejects_too_many_exclamations() {
        let checker = StyleChecker::default();
        let res = checker.check("太好了！！！真不错！！！", &[]);
        assert!(!res.passed);
        assert!(res.violations.iter().any(|v| v.contains("感叹号")));
    }

    #[test]
    fn rejects_high_similarity_copy_and_allows_reworded() {
        let checker = StyleChecker::default();
        let retrieved = vec![CorpusSample::new(
            "这个方案我觉得可以直接部署到服务器上试试",
            "技术群",
        )];

        let copied = checker.check("这个方案我觉得可以直接部署到服务器上试试", &retrieved);
        assert!(!copied.passed);
        assert!(copied.violations.iter().any(|v| v.contains("照抄")));

        let reworded = checker.check("直接部署试试呗", &retrieved);
        assert!(reworded.passed);
        assert!(reworded.violations.is_empty());
        assert!(reworded.feedback.is_empty());
    }

    #[test]
    fn rejects_empty_and_accepts_casual_short_replies() {
        let checker = StyleChecker::default();
        assert!(!checker.check("   ", &[]).passed);
        assert!(checker.check("ok", &[]).passed);
        assert!(checker.check("那明天再说[旺柴]", &[]).passed);
    }
}

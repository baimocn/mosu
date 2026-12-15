//! Pooled number anti-hallucination audit + 5-stage pipeline contract verification
//! with 6 programmatic forbidden-rule checks.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::models::StageModelRouting;
use crate::tools::{EvidenceItem, EvidenceSource};
use crate::tree::BranchTree;

static NUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d[\d,]*(?:\.\d+)?").expect("valid number regex"));
static ISO_DATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d{4}-\d{1,2}-\d{1,2}").expect("valid iso date regex"));
static SENTENCE_SPLIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[。！？\n；]").expect("valid sentence split regex"));
static QUOTE_OPEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"[“"「『]"#).expect("valid quote open regex"));
static QUOTE_VERB_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:说|提到|写过|回|原话|写道|表示|问|答)(?:过|了|的)?\s*[：:]?\s*[“"「『]"#)
        .expect("valid quote verb regex")
});
static QUESTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[？?]|^(?:你|您|咱|请问)|什么内容|哪(?:些|个|些个)|告诉我")
        .expect("valid question regex")
});
static DIGIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d").expect("valid digit regex"));

/// Trivial structural integers exempted from numeric provenance checks.
const ALLOWED_TRIVIAL_NUMS: &[&str] = &["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10"];

/// Characters immediately following a number that mark it as a date/time component rather than a metric.
const DATE_SUFFIX_CHARS: &str = "年月日号点时分秒周季";

/// Subjective inference cues used to flag model guesses vs database facts.
const INFERENCE_CUES: &[&str] = &[
    "可能",
    "也许",
    "或许",
    "大概",
    "似乎",
    "好像",
    "感觉",
    "猜",
    "推测",
    "估计",
    "多半",
    "八成",
    "未必",
    "典型的",
    "整体是",
    "整体上",
    "总体上",
    "总的来说",
    "更准确",
    "也就是说",
    "换个说法",
    "归纳起来",
    "总结起来",
    "解释了",
    "意味着",
    "反映出",
    "看得出来",
    "之所以",
    "原因在于",
    "说明的是",
    "没看到",
    "没发现",
    "谈不上",
    "算不上",
    "不存在",
    "我的判断",
    "我的结论",
    "判断是",
    "结论是",
    "结论：",
    "判断：",
    "据此",
    "所以我",
    "因此我",
    "不能因此",
    "不能就此",
    "尚不能",
    "不好说",
    "说不准",
    "不一定",
    "不见得",
    "难以判断",
];

/// Extracts all numbers from arbitrary text (stripping thousands commas and trailing dots).
#[must_use]
pub fn extract_numbers(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for m in NUM_RE.find_iter(text) {
        let mut s = m.as_str().replace(',', "");
        if s.ends_with('.') {
            s.pop();
        }
        if !s.is_empty() {
            out.insert(s);
        }
    }
    out
}

/// Checks if a number `n` matches any entry in `pool` (handling integer/decimal equivalence).
#[must_use]
pub fn has_number_source(n: &str, pool: &BTreeSet<String>) -> bool {
    if pool.contains(n) || ALLOWED_TRIVIAL_NUMS.contains(&n) {
        return true;
    }
    let Ok(val) = n.parse::<f64>() else {
        return false;
    };
    if val.fract() == 0.0 {
        let int_str = format!("{}", val as i64);
        if pool.contains(&int_str) {
            return true;
        }
    }
    // Check if any pool entry equals `val` numerically (e.g. "90.0" vs "90" or "2814.0" vs "2814").
    for item in pool {
        if let Ok(p_val) = item.parse::<f64>()
            && (p_val - val).abs() < 1e-6
        {
            return true;
        }
    }
    false
}

/// Determines whether number `n` appears solely as a date/time structural token in `text`.
#[must_use]
pub fn is_structural_number(text: &str, n: &str) -> bool {
    let escaped = regex::escape(n);
    let suffix_pattern = format!(r"{escaped}\s*[{DATE_SUFFIX_CHARS}]");
    if Regex::new(&suffix_pattern).is_ok_and(|re| re.is_match(text)) {
        return true;
    }
    // Check if `n` appears inside an ISO date (YYYY-MM-DD) in `text`.
    for m in ISO_DATE_RE.find_iter(text) {
        if m.as_str()
            .split('-')
            .any(|part| part == n || part.trim_start_matches('0') == n)
        {
            return true;
        }
    }
    false
}

/// Extracts sentences that express subjective inference without verifiable anchors (digits or direct quotes).
#[must_use]
pub fn extract_inference_sentences(answer: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in SENTENCE_SPLIT_RE.split(answer) {
        let s = raw.trim();
        if s.chars().count() < 4 {
            continue;
        }
        if !INFERENCE_CUES.iter().any(|cue| s.contains(cue)) {
            continue;
        }
        if DIGIT_RE.is_match(s) {
            continue;
        }
        if QUOTE_OPEN_RE.is_match(s) && QUOTE_VERB_RE.is_match(s) {
            continue;
        }
        if QUESTION_RE.is_match(s) {
            continue;
        }
        let clipped: String = if s.chars().count() > 120 {
            let mut prefix: String = s.chars().take(117).collect();
            prefix.push('…');
            prefix
        } else {
            s.to_string()
        };
        out.push(clipped);
    }
    out
}

/// Provenance classification of a number appearing in the final answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberAuditStatus {
    /// Verified directly in the primary agent's own tool output pool.
    VerifiedPrimary,
    /// Only found in subagent relay pool (valid source, but passed through a relay).
    Relayed,
    /// Found in neither primary nor relay pools (suspected model fabrication / mental math).
    Unverified,
}

/// Detailed audit record for a single number in the answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NumberAuditEntry {
    pub value: String,
    pub status: NumberAuditStatus,
}

/// Pooled numeric audit result separating primary tool observations from subagent relays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NumberAuditReport {
    pub primary_verified: Vec<String>,
    /// Numbers only present in subagent relay outputs (marked `Relayed`).
    pub relayed: Vec<String>,
    /// Numbers absent from both primary and subagent pools (marked `Unverified`).
    pub unverified: Vec<String>,
    pub entries: Vec<NumberAuditEntry>,
    pub inference_sentences: Vec<String>,
}

impl NumberAuditReport {
    /// Formats a non-intrusive Markdown footnote summarizing unverified numbers,
    /// relayed numbers, and subjective inferences (preserving the original answer text).
    #[must_use]
    pub fn markdown_footnote(&self) -> Option<String> {
        let mut notes = Vec::new();
        if !self.unverified.is_empty() {
            let shown = self
                .unverified
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join("、");
            let more = if self.unverified.len() > 5 {
                format!("（等 {} 处）", self.unverified.len())
            } else {
                String::new()
            };
            notes.push(format!(
                "⚠️ 核对提醒：答案里的 **{shown}**{more} 在工具返回结果里没找到出处（Unverified），可能是模型自行推算，请复核依据。"
            ));
        }
        if !self.relayed.is_empty() {
            let shown = self
                .relayed
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join("、");
            let more = if self.relayed.len() > 5 {
                format!("（等 {} 处）", self.relayed.len())
            } else {
                String::new()
            };
            notes.push(format!(
                "ℹ️ 出处说明：答案里的 **{shown}**{more} 来自子代理查到的结果（Relayed，经转述、主代理未直接核对原始数据）。"
            ));
        }
        if !self.inference_sentences.is_empty() {
            let shown = self
                .inference_sentences
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("；");
            let more = if self.inference_sentences.len() > 3 {
                format!("（等 {} 处）", self.inference_sentences.len())
            } else {
                String::new()
            };
            notes.push(format!(
                "💭 判断说明：{shown}{more} —— 以上属于模型的主观判断，并非数据库直接统计事实。"
            ));
        }

        if notes.is_empty() {
            None
        } else {
            Some(notes.join("\n\n"))
        }
    }
}

/// Performs pooled number auditing on `answer` using distinct primary and subagent relay pools.
#[must_use]
pub fn audit_numbers(
    answer: &str,
    primary_pool: &BTreeSet<String>,
    relay_pool: &BTreeSet<String>,
) -> NumberAuditReport {
    let mut report = NumberAuditReport::default();
    if answer.trim().is_empty() {
        return report;
    }

    let nums = extract_numbers(answer);
    for n in nums {
        if is_structural_number(answer, &n) {
            continue;
        }
        if has_number_source(&n, primary_pool) {
            if !ALLOWED_TRIVIAL_NUMS.contains(&n.as_str()) {
                report.primary_verified.push(n.clone());
                report.entries.push(NumberAuditEntry {
                    value: n,
                    status: NumberAuditStatus::VerifiedPrimary,
                });
            }
        } else if has_number_source(&n, relay_pool) {
            report.relayed.push(n.clone());
            report.entries.push(NumberAuditEntry {
                value: n,
                status: NumberAuditStatus::Relayed,
            });
        } else {
            report.unverified.push(n.clone());
            report.entries.push(NumberAuditEntry {
                value: n,
                status: NumberAuditStatus::Unverified,
            });
        }
    }

    report.inference_sentences = extract_inference_sentences(answer);
    report
}

// ============================================================================
// Five-Stage Pipeline Contract + Six Programmatic Forbidden Checks
// ============================================================================

/// The 5 post-hoc verification stages of the insight pipeline contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipelineStage {
    /// 1. Scope: lock down target contact/session/time range.
    Scope,
    /// 2. DataProbe: obtain database statistics / SQL aggregations.
    DataProbe,
    /// 3. VerbatimEvidence: read original message quotes before quoting anyone.
    VerbatimEvidence,
    /// 4. AnswerAudit: verify every answer number against evidence pools.
    AnswerAudit,
    /// 5. CrossCheck: compose/review with a distinct configured model.
    CrossCheck,
}

impl PipelineStage {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Scope => "范围认定",
            Self::DataProbe => "数据探测",
            Self::VerbatimEvidence => "原文取证",
            Self::AnswerAudit => "答案核验",
            Self::CrossCheck => "异构交叉核验",
        }
    }
}

/// Machine-checkable status code for a pipeline stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StageStatusCode {
    Ok,
    Skipped,
    Empty,
    Missing,
    NoQuote,
    UnsourcedNumber,
    DelegateFailed,
    ComposeFailed,
}

impl StageStatusCode {
    /// Whether this stage status permits proceeding cleanly without warning.
    #[must_use]
    pub const fn ok_to_proceed(self) -> bool {
        matches!(
            self,
            Self::Ok | Self::Skipped | Self::DelegateFailed | Self::ComposeFailed
        )
    }
}

/// Evaluation result for a single stage in the 5-stage contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageEvaluation {
    pub stage: PipelineStage,
    pub label: String,
    pub status: StageStatusCode,
    pub ok_to_proceed: bool,
    pub summary: String,
}

/// The 6 programmatic forbidden rules preserved from the legacy contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForbiddenRuleId {
    /// 1. Answer numbers must have tool-backed provenance.
    NoNumberWithoutSource,
    /// 2. Statistical metrics must never be disguised as verbatim quotes.
    NoStatAsQuote,
    /// 3. Answer must be grounded in collected evidence, never empty-handed.
    NoAnswerWithoutEvidence,
    /// 4. Direct speech quotes in the answer require prior verbatim evidence reads.
    NoQuoteWithoutRead,
    /// 5. Explicitly configured composition model must not be identical to collection model.
    NoSelfReview,
    /// 6. Database-computed numeric evidence must carry an explicit [`EvidenceScope`].
    NoStatWithoutScope,
}

impl ForbiddenRuleId {
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::NoNumberWithoutSource => "答案里的数字必须有工具返回做出处",
            Self::NoStatAsQuote => "统计口径不能当某人说过的话",
            Self::NoAnswerWithoutEvidence => "答案必须有证据支撑，不能空手作答",
            Self::NoQuoteWithoutRead => "引用具体话语前必须读过原文",
            Self::NoSelfReview => "成文模型不能与取证模型是同一个",
            Self::NoStatWithoutScope => "数字证据必须带口径（统计对象 / 时间范围 / 统计维度）",
        }
    }
}

/// A single violated forbidden rule detected programmatically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForbiddenViolation {
    pub rule: ForbiddenRuleId,
    pub description: String,
    pub detail: String,
}

/// Input bundle for post-hoc 5-stage contract evaluation.
pub struct ContractEvaluationInput<'a> {
    pub answer: &'a str,
    pub tools_called: &'a [String],
    pub evidence: &'a [EvidenceItem],
    pub number_audit: &'a NumberAuditReport,
    pub model_routing: &'a StageModelRouting,
    pub branches: &'a BranchTree,
}

/// Complete 5-stage contract & 6-forbidden-rule verification report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractReport {
    pub stages: Vec<StageEvaluation>,
    pub forbidden_violations: Vec<ForbiddenViolation>,
    pub distinct_configured_model: bool,
    pub ok_to_proceed: bool,
}

/// Classifies a tool name into its primary pipeline stage.
#[must_use]
pub fn classify_tool_stage(tool_name: &str) -> Option<PipelineStage> {
    match tool_name {
        "list_sessions" | "describe_schema" | "resolve_time" | "resolve_name" | "find_contact" => {
            Some(PipelineStage::Scope)
        }
        "execute_readonly_sql"
        | "chat_stats"
        | "user_profile"
        | "contact_profile"
        | "db_health_check" => Some(PipelineStage::DataProbe),
        "search_messages" | "read_timeline" | "search_moments" => {
            Some(PipelineStage::VerbatimEvidence)
        }
        _ => None,
    }
}

/// Evaluates the 5-stage pipeline contract and all 6 programmatic forbidden rules.
#[must_use]
pub fn evaluate_contract(input: &ContractEvaluationInput<'_>) -> ContractReport {
    let mut scope_calls = 0usize;
    let mut probe_calls = 0usize;
    let mut read_calls = 0usize;

    for tool in input.tools_called {
        match classify_tool_stage(tool) {
            Some(PipelineStage::Scope) => scope_calls += 1,
            Some(PipelineStage::DataProbe) => probe_calls += 1,
            Some(PipelineStage::VerbatimEvidence) => read_calls += 1,
            _ => {}
        }
    }

    let has_verbatim_evidence = input
        .evidence
        .iter()
        .any(|e| e.source == EvidenceSource::Verbatim && !e.verbatim_quotes.is_empty());
    let has_db_evidence = input
        .evidence
        .iter()
        .any(|e| e.source == EvidenceSource::DbComputed);
    let answer_quotes_speech =
        QUOTE_OPEN_RE.is_match(input.answer) && QUOTE_VERB_RE.is_match(input.answer);

    // Stage 1: Scope
    let scope_status = if scope_calls > 0 {
        StageStatusCode::Ok
    } else {
        StageStatusCode::Skipped
    };

    // Stage 2: DataProbe
    let probe_status = if probe_calls > 0 || has_db_evidence {
        if input.evidence.is_empty() {
            StageStatusCode::Empty
        } else {
            StageStatusCode::Ok
        }
    } else if read_calls > 0 {
        StageStatusCode::Ok
    } else {
        StageStatusCode::Missing
    };

    // Stage 3: VerbatimEvidence
    let read_status = if read_calls > 0 || has_verbatim_evidence {
        if has_verbatim_evidence {
            StageStatusCode::Ok
        } else {
            StageStatusCode::Empty
        }
    } else if answer_quotes_speech {
        StageStatusCode::NoQuote
    } else {
        StageStatusCode::Skipped
    };

    // Stage 4: AnswerAudit
    let audit_status = if !input.number_audit.unverified.is_empty() {
        StageStatusCode::UnsourcedNumber
    } else if input.answer.trim().is_empty() {
        StageStatusCode::Empty
    } else {
        StageStatusCode::Ok
    };

    // Stage 5: CrossCheck
    let distinct = input.model_routing.distinct_configured_model();
    let cross_status = if input.model_routing.compose_error.is_some() {
        StageStatusCode::ComposeFailed
    } else if distinct && input.model_routing.applied {
        StageStatusCode::Ok
    } else {
        StageStatusCode::Skipped
    };

    let stages = vec![
        StageEvaluation {
            stage: PipelineStage::Scope,
            label: PipelineStage::Scope.label().to_string(),
            status: scope_status,
            ok_to_proceed: scope_status.ok_to_proceed(),
            summary: format!("scope_calls={scope_calls}"),
        },
        StageEvaluation {
            stage: PipelineStage::DataProbe,
            label: PipelineStage::DataProbe.label().to_string(),
            status: probe_status,
            ok_to_proceed: probe_status.ok_to_proceed(),
            summary: format!(
                "probe_calls={probe_calls}, evidence_count={}",
                input.evidence.len()
            ),
        },
        StageEvaluation {
            stage: PipelineStage::VerbatimEvidence,
            label: PipelineStage::VerbatimEvidence.label().to_string(),
            status: read_status,
            ok_to_proceed: read_status.ok_to_proceed(),
            summary: format!(
                "read_calls={read_calls}, verbatim_quotes={}",
                input
                    .evidence
                    .iter()
                    .map(|e| e.verbatim_quotes.len())
                    .sum::<usize>()
            ),
        },
        StageEvaluation {
            stage: PipelineStage::AnswerAudit,
            label: PipelineStage::AnswerAudit.label().to_string(),
            status: audit_status,
            ok_to_proceed: audit_status.ok_to_proceed(),
            summary: format!(
                "primary={}, relayed={}, unverified={}",
                input.number_audit.primary_verified.len(),
                input.number_audit.relayed.len(),
                input.number_audit.unverified.len()
            ),
        },
        StageEvaluation {
            stage: PipelineStage::CrossCheck,
            label: PipelineStage::CrossCheck.label().to_string(),
            status: cross_status,
            ok_to_proceed: cross_status.ok_to_proceed(),
            summary: format!(
                "distinct={distinct}, applied={}, branches={}",
                input.model_routing.applied,
                input.branches.total_count()
            ),
        },
    ];

    // 6 Programmatic Forbidden Checks
    let mut violations = Vec::new();

    // Rule 1: no_number_without_source
    if !input.number_audit.unverified.is_empty() {
        violations.push(ForbiddenViolation {
            rule: ForbiddenRuleId::NoNumberWithoutSource,
            description: ForbiddenRuleId::NoNumberWithoutSource
                .description()
                .to_string(),
            detail: format!(
                "未找到出处的数字：{}",
                input.number_audit.unverified.join("、")
            ),
        });
    }

    // Rule 2: no_stat_as_quote
    let bad_stat_quotes: Vec<&str> = input
        .evidence
        .iter()
        .filter(|e| e.source == EvidenceSource::DbComputed && !e.verbatim_quotes.is_empty())
        .map(|e| e.id.as_str())
        .collect();
    if !bad_stat_quotes.is_empty() {
        violations.push(ForbiddenViolation {
            rule: ForbiddenRuleId::NoStatAsQuote,
            description: ForbiddenRuleId::NoStatAsQuote.description().to_string(),
            detail: format!(
                "统计类证据被混入了原话引用字段：{}",
                bad_stat_quotes.join(", ")
            ),
        });
    }

    // Rule 3: no_answer_without_evidence
    if !input.answer.trim().is_empty() && input.evidence.is_empty() {
        violations.push(ForbiddenViolation {
            rule: ForbiddenRuleId::NoAnswerWithoutEvidence,
            description: ForbiddenRuleId::NoAnswerWithoutEvidence
                .description()
                .to_string(),
            detail: "本次回答未采集到任何工具证据，属于空手作答".to_string(),
        });
    }

    // Rule 4: no_quote_without_read
    if answer_quotes_speech && !has_verbatim_evidence {
        violations.push(ForbiddenViolation {
            rule: ForbiddenRuleId::NoQuoteWithoutRead,
            description: ForbiddenRuleId::NoQuoteWithoutRead
                .description()
                .to_string(),
            detail: "答案中引用了具体话语，但未调用原文取证工具读取消息原文".to_string(),
        });
    }

    // Rule 5: no_self_review
    if input.model_routing.same_model_configured() {
        violations.push(ForbiddenViolation {
            rule: ForbiddenRuleId::NoSelfReview,
            description: ForbiddenRuleId::NoSelfReview.description().to_string(),
            detail: format!(
                "取证模型与成文模型均为 `{}`，不满足 distinct_configured_model 谓词",
                input.model_routing.collect.model
            ),
        });
    }

    // Rule 6: no_stat_without_scope
    let unscoped_stats: Vec<&str> = input
        .evidence
        .iter()
        .filter(|e| e.source == EvidenceSource::DbComputed && !e.numbers.is_empty())
        .filter(|e| match &e.scope {
            None => true,
            Some(sc) => sc.target.trim().is_empty() || sc.dimension.trim().is_empty(),
        })
        .map(|e| e.id.as_str())
        .collect();
    if !unscoped_stats.is_empty() {
        violations.push(ForbiddenViolation {
            rule: ForbiddenRuleId::NoStatWithoutScope,
            description: ForbiddenRuleId::NoStatWithoutScope
                .description()
                .to_string(),
            detail: format!("缺少完整口径的数字证据：{}", unscoped_stats.join(", ")),
        });
    }

    let ok_to_proceed = stages.iter().all(|s| s.ok_to_proceed) && violations.is_empty();

    ContractReport {
        stages,
        forbidden_violations: violations,
        distinct_configured_model: distinct,
        ok_to_proceed,
    }
}

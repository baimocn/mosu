//! 9-family model catalog, three-state availability, and stage model routing.
//!
//! Model family classification strictly prioritizes `model_id` and `label`
//! over the transport `provider` name so OpenAI-compatible gateways never
//! misclassify Claude, DeepSeek, Qwen, etc. as GPT.

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Canonical identifiers for the 9 supported model families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelFamilyId {
    Gpt,
    Claude,
    Doubao,
    DeepSeek,
    Qwen,
    Glm,
    Kimi,
    Gemini,
    Grok,
}

impl ModelFamilyId {
    /// Stable string slug for serialization and UI grouping.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gpt => "gpt",
            Self::Claude => "claude",
            Self::Doubao => "doubao",
            Self::DeepSeek => "deepseek",
            Self::Qwen => "qwen",
            Self::Glm => "glm",
            Self::Kimi => "kimi",
            Self::Gemini => "gemini",
            Self::Grok => "grok",
        }
    }

    /// Display metadata for this family.
    #[must_use]
    pub const fn info(self) -> ModelFamilyInfo {
        match self {
            Self::Gpt => ModelFamilyInfo {
                id: Self::Gpt,
                label: "GPT",
                badge: "GPT",
                color: "#10a37f",
            },
            Self::Claude => ModelFamilyInfo {
                id: Self::Claude,
                label: "Claude",
                badge: "CL",
                color: "#d97757",
            },
            Self::Doubao => ModelFamilyInfo {
                id: Self::Doubao,
                label: "豆包",
                badge: "DB",
                color: "#1664ff",
            },
            Self::DeepSeek => ModelFamilyInfo {
                id: Self::DeepSeek,
                label: "DeepSeek",
                badge: "DS",
                color: "#4d6bfe",
            },
            Self::Qwen => ModelFamilyInfo {
                id: Self::Qwen,
                label: "Qwen",
                badge: "QW",
                color: "#615ced",
            },
            Self::Glm => ModelFamilyInfo {
                id: Self::Glm,
                label: "GLM",
                badge: "GL",
                color: "#3859ff",
            },
            Self::Kimi => ModelFamilyInfo {
                id: Self::Kimi,
                label: "Kimi",
                badge: "KM",
                color: "#1f1f1f",
            },
            Self::Gemini => ModelFamilyInfo {
                id: Self::Gemini,
                label: "Gemini",
                badge: "GE",
                color: "#4285f4",
            },
            Self::Grok => ModelFamilyInfo {
                id: Self::Grok,
                label: "Grok",
                badge: "GX",
                color: "#7c7c7c",
            },
        }
    }
}

/// Static display metadata for a model family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ModelFamilyInfo {
    pub id: ModelFamilyId,
    pub label: &'static str,
    pub badge: &'static str,
    pub color: &'static str,
}

/// All 9 supported model families in display order.
pub const ALL_FAMILIES: [ModelFamilyId; 9] = [
    ModelFamilyId::Gpt,
    ModelFamilyId::Claude,
    ModelFamilyId::Doubao,
    ModelFamilyId::DeepSeek,
    ModelFamilyId::Qwen,
    ModelFamilyId::Glm,
    ModelFamilyId::Kimi,
    ModelFamilyId::Gemini,
    ModelFamilyId::Grok,
];

struct FamilyMatcher {
    id: ModelFamilyId,
    model_re: Regex,
    provider_re: Regex,
}

static FAMILY_MATCHERS: LazyLock<Vec<FamilyMatcher>> = LazyLock::new(|| {
    vec![
        FamilyMatcher {
            id: ModelFamilyId::Gpt,
            model_re: Regex::new(r"(?i)gpt|\bo[134](?:\b|[-_])").expect("valid gpt model regex"),
            provider_re: Regex::new(r"(?i)openai|gpt|\bo[134]").expect("valid gpt provider regex"),
        },
        FamilyMatcher {
            id: ModelFamilyId::Claude,
            model_re: Regex::new(r"(?i)claude|opus|sonnet|haiku")
                .expect("valid claude model regex"),
            provider_re: Regex::new(r"(?i)anthropic|claude|opus|sonnet")
                .expect("valid claude provider regex"),
        },
        FamilyMatcher {
            id: ModelFamilyId::Doubao,
            model_re: Regex::new(r"(?i)doubao").expect("valid doubao model regex"),
            provider_re: Regex::new(r"(?i)volcengine|doubao|ark")
                .expect("valid doubao provider regex"),
        },
        FamilyMatcher {
            id: ModelFamilyId::DeepSeek,
            model_re: Regex::new(r"(?i)deepseek").expect("valid deepseek model regex"),
            provider_re: Regex::new(r"(?i)deepseek").expect("valid deepseek provider regex"),
        },
        FamilyMatcher {
            id: ModelFamilyId::Qwen,
            model_re: Regex::new(r"(?i)qwen|qwq").expect("valid qwen model regex"),
            provider_re: Regex::new(r"(?i)qwen|alibaba|dashscope")
                .expect("valid qwen provider regex"),
        },
        FamilyMatcher {
            id: ModelFamilyId::Glm,
            model_re: Regex::new(r"(?i)glm").expect("valid glm model regex"),
            provider_re: Regex::new(r"(?i)zhipu|zai|z-ai|glm").expect("valid glm provider regex"),
        },
        FamilyMatcher {
            id: ModelFamilyId::Kimi,
            model_re: Regex::new(r"(?i)kimi|moonshot").expect("valid kimi model regex"),
            provider_re: Regex::new(r"(?i)moonshot|kimi").expect("valid kimi provider regex"),
        },
        FamilyMatcher {
            id: ModelFamilyId::Gemini,
            model_re: Regex::new(r"(?i)gemini").expect("valid gemini model regex"),
            provider_re: Regex::new(r"(?i)google|gemini").expect("valid gemini provider regex"),
        },
        FamilyMatcher {
            id: ModelFamilyId::Grok,
            model_re: Regex::new(r"(?i)grok").expect("valid grok model regex"),
            provider_re: Regex::new(r"(?i)xai|grok").expect("valid grok provider regex"),
        },
    ]
});

/// Classifies a model into one of the 9 families.
///
/// Order of precedence: `model_id` -> `label` -> `provider`.
/// Transport gateways (e.g. `provider = "openai"`) never override an explicit
/// model name such as `claude-sonnet-4` or `deepseek-r1`.
#[must_use]
pub fn classify_model_family(
    provider: &str,
    model_id: &str,
    label: &str,
) -> Option<ModelFamilyInfo> {
    for candidate in [model_id, label] {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }
        for matcher in FAMILY_MATCHERS.iter() {
            if matcher.model_re.is_match(trimmed) {
                return Some(matcher.id.info());
            }
        }
    }

    let prov = provider.trim();
    if !prov.is_empty() {
        for matcher in FAMILY_MATCHERS.iter() {
            if matcher.provider_re.is_match(prov) {
                return Some(matcher.id.info());
            }
        }
    }

    None
}

/// Three-state availability for endpoints and catalog models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelAvailability {
    /// Endpoint has credentials and the model passes the enabled allowlist.
    Available,
    /// Endpoint is disabled or the model is excluded by the enabled allowlist.
    Disabled,
    /// Endpoint has no API key configured.
    Unconfigured,
}

impl ModelAvailability {
    /// Human-readable Chinese label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Available => "可用",
            Self::Disabled => "未启用",
            Self::Unconfigured => "未配置",
        }
    }
}

/// Model entry inside an [`EndpointConfig`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointModelEntry {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl EndpointModelEntry {
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: None,
        }
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// Configuration for a single LLM transport endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointConfig {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub models: Vec<EndpointModelEntry>,
}

const fn default_true() -> bool {
    true
}

impl EndpointConfig {
    /// Computes the endpoint's own three-state availability.
    #[must_use]
    pub fn availability(&self) -> ModelAvailability {
        if self.api_key.trim().is_empty() {
            ModelAvailability::Unconfigured
        } else if !self.enabled {
            ModelAvailability::Disabled
        } else {
            ModelAvailability::Available
        }
    }
}

/// Single flattened model entry in the assembled [`ModelCatalog`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCatalogItem {
    pub provider_id: String,
    pub provider_name: String,
    pub model_id: String,
    pub label: String,
    pub availability: ModelAvailability,
    pub state_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<ModelFamilyId>,
    pub family_label: String,
    pub family_badge: String,
    pub family_color: String,
}

/// Group of catalog models belonging to the same family (or uncategorized).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFamilyGroup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<ModelFamilyId>,
    pub label: String,
    pub badge: String,
    pub color: String,
    pub models: Vec<ModelCatalogItem>,
}

/// Assembled multi-endpoint model catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCatalog {
    pub families: Vec<ModelFamilyGroup>,
    pub total_models: usize,
    pub available_models: usize,
}

/// Checks whether a model passes the enabled glob allowlist.
/// Empty allowlist means all models are enabled.
#[must_use]
pub fn is_model_enabled(patterns: &[String], provider_id: &str, model_id: &str) -> bool {
    let active: Vec<&str> = patterns
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if active.is_empty() {
        return true;
    }
    active
        .iter()
        .any(|pat| pattern_matches(pat, provider_id, model_id))
}

fn pattern_matches(pattern: &str, provider_id: &str, model_id: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some((p_pat, m_pat)) = pattern.split_once('/') {
        if !p_pat.is_empty() && p_pat != "*" && !glob_match_ci(p_pat, provider_id) {
            return false;
        }
        return glob_match_ci(m_pat, model_id);
    }
    glob_match_ci(pattern, model_id)
}

fn glob_match_ci(glob: &str, text: &str) -> bool {
    let mut regex_str = String::from("(?i)^");
    for ch in glob.chars() {
        match ch {
            '*' => regex_str.push_str(".*"),
            '?' => regex_str.push('.'),
            other => regex_str.push_str(&regex::escape(&other.to_string())),
        }
    }
    regex_str.push('$');
    Regex::new(&regex_str).is_ok_and(|re| re.is_match(text))
}

/// Builds a grouped [`ModelCatalog`] from configured endpoints and optional enabled patterns.
#[must_use]
pub fn build_catalog(endpoints: &[EndpointConfig], enabled_patterns: &[String]) -> ModelCatalog {
    let mut rows = Vec::new();

    for ep in endpoints {
        let ep_id = ep.id.trim();
        if ep_id.is_empty() {
            continue;
        }
        let ep_state = ep.availability();
        let ep_name = if ep.label.trim().is_empty() {
            ep_id.to_string()
        } else {
            ep.label.trim().to_string()
        };

        let mut seen = HashSet::new();
        for entry in &ep.models {
            let model_id = entry.id.trim();
            if model_id.is_empty() || !seen.insert(model_id.to_string()) {
                continue;
            }
            let label = entry
                .label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(model_id);
            let fam = classify_model_family(&ep.provider, model_id, label);
            let availability = match ep_state {
                ModelAvailability::Unconfigured => ModelAvailability::Unconfigured,
                ModelAvailability::Disabled => ModelAvailability::Disabled,
                ModelAvailability::Available => {
                    if is_model_enabled(enabled_patterns, ep_id, model_id) {
                        ModelAvailability::Available
                    } else {
                        ModelAvailability::Disabled
                    }
                }
            };

            rows.push(ModelCatalogItem {
                provider_id: ep_id.to_string(),
                provider_name: ep_name.clone(),
                model_id: model_id.to_string(),
                label: label.to_string(),
                availability,
                state_label: availability.label().to_string(),
                family: fam.map(|f| f.id),
                family_label: fam.map_or("未归类", |f| f.label).to_string(),
                family_badge: fam.map_or("?", |f| f.badge).to_string(),
                family_color: fam.map_or("#8a8a8a", |f| f.color).to_string(),
            });
        }
    }

    let total_models = rows.len();
    let available_models = rows
        .iter()
        .filter(|r| r.availability == ModelAvailability::Available)
        .count();

    let mut grouped: BTreeMap<Option<ModelFamilyId>, Vec<ModelCatalogItem>> = BTreeMap::new();
    for row in rows {
        grouped.entry(row.family).or_default().push(row);
    }

    let mut families = Vec::new();
    for fam_id in ALL_FAMILIES {
        if let Some(models) = grouped.remove(&Some(fam_id)) {
            let info = fam_id.info();
            families.push(ModelFamilyGroup {
                family: Some(fam_id),
                label: info.label.to_string(),
                badge: info.badge.to_string(),
                color: info.color.to_string(),
                models,
            });
        }
    }
    if let Some(models) = grouped.remove(&None) {
        families.push(ModelFamilyGroup {
            family: None,
            label: "未归类".to_string(),
            badge: "?".to_string(),
            color: "#8a8a8a".to_string(),
            models,
        });
    }

    ModelCatalog {
        families,
        total_models,
        available_models,
    }
}

/// Concrete model selection for an execution stage (evidence collection vs composition).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageModelSpec {
    pub model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub endpoint_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub endpoint_label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider: String,
}

impl StageModelSpec {
    #[must_use]
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            endpoint_id: String::new(),
            endpoint_label: String::new(),
            provider: String::new(),
        }
    }

    #[must_use]
    pub fn with_endpoint(
        mut self,
        endpoint_id: impl Into<String>,
        endpoint_label: impl Into<String>,
        provider: impl Into<String>,
    ) -> Self {
        self.endpoint_id = endpoint_id.into();
        self.endpoint_label = endpoint_label.into();
        self.provider = provider.into();
        self
    }

    /// Classifies the configured model into one of the 9 families.
    #[must_use]
    pub fn family(&self) -> Option<ModelFamilyInfo> {
        classify_model_family(&self.provider, &self.model, "")
    }
}

/// Stage model routing configuration separating evidence collection (`collect`)
/// from final answer composition (`write`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageModelRouting {
    /// Model responsible for ReAct tool calls and evidence collection.
    pub collect: StageModelSpec,
    /// Optional dedicated model responsible for composing the final answer
    /// solely from verified evidence. `None` means single-model mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write: Option<StageModelSpec>,
    /// Whether the distinct composition stage actually ran in this execution.
    #[serde(default)]
    pub applied: bool,
    /// Error message if composition failed and fell back to the collector's draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compose_error: Option<String>,
}

impl StageModelRouting {
    /// Creates a single-model routing (no separate composition model configured).
    #[must_use]
    pub fn single_model(collect_model: impl Into<String>) -> Self {
        Self {
            collect: StageModelSpec::new(collect_model),
            write: None,
            applied: false,
            compose_error: None,
        }
    }

    /// Creates a dual-stage routing with both collection and composition models.
    #[must_use]
    pub fn dual_stage(collect: StageModelSpec, write: StageModelSpec) -> Self {
        let write_opt = if write.model.trim().is_empty() {
            None
        } else {
            Some(write)
        };
        Self {
            collect,
            write: write_opt,
            applied: false,
            compose_error: None,
        }
    }

    /// Predicate `distinct_configured_model`:
    /// returns `true` iff a composition model is explicitly configured and its
    /// normalized model name differs from the collection model name.
    ///
    /// Note: Routing the same model through two different endpoints still returns `false`.
    #[must_use]
    pub fn distinct_configured_model(&self) -> bool {
        let collect_name = self.collect.model.trim();
        let Some(write_spec) = &self.write else {
            return false;
        };
        let write_name = write_spec.model.trim();
        if collect_name.is_empty() || write_name.is_empty() {
            return false;
        }
        !collect_name.eq_ignore_ascii_case(write_name)
    }

    /// Returns `true` when a composition model was explicitly configured with the
    /// exact same model name as the collection model (self-review misconfiguration).
    #[must_use]
    pub fn same_model_configured(&self) -> bool {
        let collect_name = self.collect.model.trim();
        let Some(write_spec) = &self.write else {
            return false;
        };
        let write_name = write_spec.model.trim();
        !collect_name.is_empty()
            && !write_name.is_empty()
            && collect_name.eq_ignore_ascii_case(write_name)
    }

    /// Honest, human-readable routing status summary.
    #[must_use]
    pub fn status_label(&self) -> String {
        if self.distinct_configured_model() {
            let write_name = self.write.as_ref().map_or("", |w| w.model.trim());
            format!(
                "异构交叉核验（取证 {} → 成文 {}）",
                self.collect.model.trim(),
                write_name
            )
        } else if self.same_model_configured() {
            format!(
                "同模型配置（取证与成文均为 {}，不构成交叉核验）",
                self.collect.model.trim()
            )
        } else {
            format!(
                "单模型模式（取证 {}，未配置独立成文模型）",
                self.collect.model.trim()
            )
        }
    }
}

/// Supported LLM API wire protocols / output formats (dsh-style configuration).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiProtocol {
    #[default]
    #[serde(alias = "openai_chat")]
    OpenAiChat,
    #[serde(alias = "openai_responses")]
    OpenAiResponses,
    AnthropicMessages,
    GeminiNative,
}

impl ApiProtocol {
    pub const ALL: [Self; 4] = [
        Self::OpenAiChat,
        Self::OpenAiResponses,
        Self::AnthropicMessages,
        Self::GeminiNative,
    ];

    /// Human-readable label for UI selection.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::OpenAiChat => "OpenAI Chat (/v1/chat/completions)",
            Self::OpenAiResponses => "OpenAI Responses (/v1/responses)",
            Self::AnthropicMessages => "Anthropic Messages (/v1/messages)",
            Self::GeminiNative => "Gemini Native (/v1beta/models)",
        }
    }

    /// Short tag for compact badges.
    #[must_use]
    pub const fn short_name(self) -> &'static str {
        match self {
            Self::OpenAiChat => "openai_chat",
            Self::OpenAiResponses => "openai_responses",
            Self::AnthropicMessages => "anthropic",
            Self::GeminiNative => "gemini",
        }
    }

    /// Maps the legacy agent-facing enum to the unified `mosu-ai` transport enum.
    #[must_use]
    pub const fn ai_protocol(self) -> mosu_ai::Protocol {
        match self {
            Self::OpenAiChat => mosu_ai::Protocol::OpenAiChat,
            Self::OpenAiResponses => mosu_ai::Protocol::OpenAiResponses,
            Self::AnthropicMessages => mosu_ai::Protocol::AnthropicMessages,
            Self::GeminiNative => mosu_ai::Protocol::GeminiNative,
        }
    }

    /// Builds the model-listing URL for this protocol given a user-supplied `base_url`.
    #[must_use]
    pub fn models_url(self, base_url: &str, api_key: &str) -> String {
        let trimmed = base_url.trim().trim_end_matches('/');
        match self {
            Self::OpenAiChat | Self::OpenAiResponses => {
                if trimmed.ends_with("/v1") {
                    format!("{trimmed}/models")
                } else {
                    format!("{trimmed}/v1/models")
                }
            }
            Self::AnthropicMessages => {
                if trimmed.ends_with("/v1") {
                    format!("{trimmed}/models")
                } else {
                    format!("{trimmed}/v1/models")
                }
            }
            Self::GeminiNative => {
                let root = if trimmed.contains("/v1beta") {
                    format!("{trimmed}/models")
                } else {
                    format!("{trimmed}/v1beta/models")
                };
                if api_key.trim().is_empty() {
                    root
                } else {
                    format!("{root}?key={}", api_key.trim())
                }
            }
        }
    }
}

/// A model entry discovered from an endpoint's model-listing API (3008 gateway,
/// OpenAI-compatible, OpenRouter, Anthropic, Gemini) with real capability and
/// context-window metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedModel {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<ModelFamilyId>,
    #[serde(default)]
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_vision: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_tool_calls: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_reasoning: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_reasoning_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<String>,
}

/// Infers realistic `(context_window_tokens, max_output_tokens)` defaults from
/// a 2026 `models.dev`-style catalog when a provider does not advertise limits.
#[must_use]
pub fn infer_model_limits(model_id: &str) -> (usize, usize) {
    let lower = model_id.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return (128_000, 16_384);
    }
    if lower.contains("gemini-2.5")
        || lower.contains("gemini-3")
        || lower.contains("gemini-2.0")
        || lower.contains("gemini-1.5")
        || lower.contains("deepseek-v4")
        || lower.contains("glm-5.2")
        || lower.contains("glm-5.3")
        || lower.contains("kimi-k3")
        || lower.contains("gpt-4.1")
    {
        return (1_000_000, 32_768);
    }
    if lower.contains("gpt-5") {
        return (400_000, 32_768);
    }
    if lower.contains("kimi-k2") || lower.contains("kimi-") {
        return (256_000, 32_768);
    }
    if lower.contains("claude")
        || lower.contains("opus")
        || lower.contains("sonnet")
        || lower.contains("haiku")
        || lower.contains("glm-5")
        || lower.contains("minimax")
    {
        return (200_000, 32_768);
    }
    if lower.contains("deepseek")
        || lower.contains("qwen")
        || lower.contains("gpt-4o")
        || lower.contains("o1")
        || lower.contains("o3")
        || lower.contains("o4")
        || lower.contains("doubao")
        || lower.contains("grok")
        || lower.contains("glm-4")
    {
        return (128_000, 16_384);
    }
    (128_000, 16_384)
}

fn json_usize(item: &serde_json::Value, keys: &[&str]) -> Option<usize> {
    for key in keys {
        if let Some(v) = item.get(*key).and_then(|v| v.as_u64())
            && v > 0
        {
            return usize::try_from(v).ok();
        }
    }
    if let Some(limit) = item.get("limit") {
        for key in keys {
            if let Some(v) = limit.get(*key).and_then(|v| v.as_u64())
                && v > 0
            {
                return usize::try_from(v).ok();
            }
        }
    }
    None
}

fn json_bool(item: &serde_json::Value, direct: &[&str], nested: &[(&str, &str)]) -> Option<bool> {
    for key in direct {
        if let Some(b) = item.get(*key).and_then(|v| v.as_bool()) {
            return Some(b);
        }
    }
    for (parent, key) in nested {
        if let Some(b) = item
            .get(*parent)
            .and_then(|p| p.get(*key))
            .and_then(|v| v.as_bool())
        {
            return Some(b);
        }
    }
    None
}

fn detected_from_value(item: &serde_json::Value, id: String) -> DetectedModel {
    let owned_by = item
        .get("owned_by")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let display_name = item
        .get("name")
        .or_else(|| item.get("displayName"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&id)
        .to_string();
    let description = item
        .get("description_zh")
        .or_else(|| item.get("description"))
        .or_else(|| item.get("description_en"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let (fallback_ctx, fallback_out) = infer_model_limits(&id);
    let context_window = json_usize(
        item,
        &[
            "context_length",
            "max_input_tokens",
            "context_window",
            "inputTokenLimit",
            "context",
            "input",
        ],
    )
    .or(Some(fallback_ctx));
    let max_output_tokens = json_usize(
        item,
        &[
            "max_output_tokens",
            "max_completion_tokens",
            "outputTokenLimit",
            "output",
        ],
    )
    .or(Some(fallback_out));

    let supports_vision = json_bool(
        item,
        &["supports_vision", "supports_images", "vision", "multimodal"],
        &[("capabilities", "vision"), ("abilities", "vision")],
    )
    .or_else(|| {
        item.get("input_modalities")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().any(|m| m.as_str() == Some("image")))
    });
    let supports_tool_calls = json_bool(
        item,
        &["supports_tool_calls", "tool_calls"],
        &[
            ("capabilities", "tool_calls"),
            ("abilities", "functionCall"),
            ("abilities", "function_call"),
        ],
    );
    let supports_reasoning = json_bool(
        item,
        &["supports_reasoning", "always_reasoning", "reasoning"],
        &[("capabilities", "reasoning"), ("abilities", "reasoning")],
    );

    let reasoning_efforts = item
        .get("reasoning_efforts")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let default_reasoning_effort = item
        .get("reasoning_default_effort")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let credits = item
        .get("credits")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let family = classify_model_family(owned_by.as_deref().unwrap_or(""), &id, &display_name)
        .map(|info| info.id);

    DetectedModel {
        id,
        family,
        display_name,
        owned_by,
        description,
        context_window,
        max_output_tokens,
        supports_vision,
        supports_tool_calls,
        supports_reasoning,
        reasoning_efforts,
        default_reasoning_effort,
        credits,
    }
}

/// Parses models from OpenAI (`/v1/models`, including 3008 gateway & OpenRouter rich
/// metadata), Anthropic (`/v1/models`), or Gemini (`/v1beta/models`) JSON payloads.
#[must_use]
pub fn parse_detected_models_json(body: &str) -> Vec<DetectedModel> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let mut seen: BTreeMap<String, DetectedModel> = BTreeMap::new();

    if let Some(arr) = val.get("data").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|v| v.as_str()).map(str::trim)
                && !id.is_empty()
            {
                seen.entry(id.to_string())
                    .or_insert_with(|| detected_from_value(item, id.to_string()));
            }
        }
    } else if let Some(arr) = val.get("models").and_then(|v| v.as_array()) {
        for item in arr {
            let raw = item
                .get("id")
                .and_then(|v| v.as_str())
                .or_else(|| item.get("name").and_then(|v| v.as_str()));
            if let Some(name) = raw.map(str::trim).filter(|s| !s.is_empty()) {
                let clean = name.strip_prefix("models/").unwrap_or(name).to_string();
                seen.entry(clean.clone())
                    .or_insert_with(|| detected_from_value(item, clean));
            }
        }
    }

    seen.into_values().collect()
}

/// Queries a remote endpoint for available models using the selected [`ApiProtocol`].
pub async fn detect_models_from_endpoint(
    base_url: &str,
    api_key: &str,
    protocol: ApiProtocol,
) -> std::result::Result<Vec<DetectedModel>, String> {
    let base = base_url.trim();
    if base.is_empty() {
        return Err("Base URL 不能为空".to_string());
    }
    let url = protocol.models_url(base, api_key);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))?;

    let mut req = client.get(&url);
    match protocol {
        ApiProtocol::OpenAiChat | ApiProtocol::OpenAiResponses => {
            if !api_key.trim().is_empty() {
                req = req.bearer_auth(api_key.trim());
            }
        }
        ApiProtocol::AnthropicMessages => {
            if !api_key.trim().is_empty() {
                req = req
                    .header("x-api-key", api_key.trim())
                    .header("anthropic-version", "2023-06-01");
            }
        }
        ApiProtocol::GeminiNative => {}
    }

    let safe_url = if api_key.trim().is_empty() {
        url.clone()
    } else {
        url.replace(api_key.trim(), "[REDACTED]")
    };
    let resp = req.send().await.map_err(|e| {
        let msg = if api_key.trim().is_empty() {
            e.to_string()
        } else {
            e.to_string().replace(api_key.trim(), "[REDACTED]")
        };
        format!("请求模型列表失败 ({safe_url}): {msg}")
    })?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("读取响应失败: {e}"))?;
    if !status.is_success() {
        let preview: String = text.chars().take(180).collect();
        let preview = if api_key.trim().is_empty() {
            preview
        } else {
            preview.replace(api_key.trim(), "[REDACTED]")
        };
        return Err(format!("HTTP {status}: {preview}"));
    }
    let models = parse_detected_models_json(&text);
    if models.is_empty() {
        return Err("接口返回成功，但未解析到可用模型列表".to_string());
    }
    Ok(models)
}

#[cfg(test)]
mod detected_model_tests {
    use super::*;

    #[test]
    fn parse_detected_models_extracts_3008_and_gemini_metadata() {
        let gateway_3008 = r#"{
            "object": "list",
            "data": [{
                "id": "deepseek-v4.1-flash",
                "owned_by": "workbuddy",
                "name": "DeepSeek-V4.1-Flash",
                "description_zh": "支持1M上下文窗口",
                "capabilities": {"vision": true, "tool_calls": true, "reasoning": true},
                "context_length": 1000000,
                "max_output_tokens": 128000,
                "reasoning_efforts": ["low", "high", "max"],
                "reasoning_default_effort": "high",
                "credits": "x0.11"
            }]
        }"#;
        let parsed = parse_detected_models_json(gateway_3008);
        assert_eq!(parsed.len(), 1);
        let m = &parsed[0];
        assert_eq!(m.id, "deepseek-v4.1-flash");
        assert_eq!(m.family, Some(ModelFamilyId::DeepSeek));
        assert_eq!(m.owned_by.as_deref(), Some("workbuddy"));
        assert_eq!(m.context_window, Some(1_000_000));
        assert_eq!(m.max_output_tokens, Some(128_000));
        assert_eq!(m.supports_vision, Some(true));
        assert_eq!(m.supports_tool_calls, Some(true));
        assert_eq!(m.supports_reasoning, Some(true));
        assert_eq!(m.reasoning_efforts, vec!["low", "high", "max"]);
        assert_eq!(m.default_reasoning_effort.as_deref(), Some("high"));
        assert_eq!(m.credits.as_deref(), Some("x0.11"));

        let gemini = r#"{"models":[{"name":"models/gemini-2.5-pro","displayName":"Gemini 2.5 Pro","inputTokenLimit":1048576,"outputTokenLimit":65536}]}"#;
        let g = parse_detected_models_json(gemini);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].id, "gemini-2.5-pro");
        assert_eq!(g[0].context_window, Some(1_048_576));
        assert_eq!(g[0].max_output_tokens, Some(65_536));
    }

    #[test]
    fn infer_model_limits_reflects_modern_windows() {
        assert_eq!(infer_model_limits("deepseek-v4.1-flash").0, 1_000_000);
        assert_eq!(infer_model_limits("claude-sonnet-4-5").0, 200_000);
        assert_eq!(infer_model_limits("deepseek-chat").0, 128_000);
        assert_eq!(infer_model_limits("gpt-5.4").0, 400_000);
    }
}

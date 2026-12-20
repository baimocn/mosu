//! Persistent run records (`~/.mosu/runs/<run_id>.json`) and real-time
//! `tokio::sync::broadcast` event streaming for agent execution.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use mosu_model::{MosuError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::audit::{ContractReport, NumberAuditReport};
use crate::models::StageModelRouting;
use crate::tools::EvidenceItem;
use crate::tree::{BranchState, BranchTree, SettlementReport};

/// Maximum number of persisted run files retained by [`RunStore`].
pub const MAX_RUNS: usize = 50;

static RUN_SEQ: AtomicU64 = AtomicU64::new(0);

/// Real-time incremental event broadcast during an [`crate::engine::AgentEngine::ask`] run.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    RunStarted {
        run_id: String,
        question: String,
    },
    StepStarted {
        run_id: String,
        step_index: usize,
        model: String,
    },
    TextDelta {
        run_id: String,
        stage: String,
        delta: String,
    },
    ReasoningDelta {
        run_id: String,
        delta: String,
    },
    ToolExecuted {
        run_id: String,
        step_index: usize,
        tool: String,
        ok: bool,
        summary: String,
    },
    /// Emitted when oversized tool results (or composition evidence) are compacted to
    /// keep the request inside its input budget. `items` counts compacted units.
    ContextCompacted {
        run_id: String,
        stage: String,
        items: usize,
        note: String,
    },
    BranchSpawned {
        run_id: String,
        branch_id: String,
        parent_id: Option<String>,
        lane: usize,
        lane_color: String,
        goal: String,
    },
    BranchUpdated {
        run_id: String,
        branch_id: String,
        state: BranchState,
    },
    BranchDelivered {
        run_id: String,
        branch_id: String,
        delivered_to: String,
    },
    AuditCompleted {
        run_id: String,
        ok_to_proceed: bool,
        unverified_numbers: usize,
        relayed_numbers: usize,
    },
    RunCompleted {
        run_id: String,
        elapsed_ms: u64,
    },
    RunCancelled {
        run_id: String,
        reason: String,
    },
    RunFailed {
        run_id: String,
        error: String,
    },
}

/// Single step recorded in [`RunRecord::steps`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentStep {
    pub index: usize,
    pub tool: String,
    pub arguments: Value,
    pub ok: bool,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_id: Option<String>,
    pub elapsed_ms: u64,
}

/// Terminal status of an agent run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Completed,
    Cancelled,
    Failed,
}

/// Full persisted record for a single agent Q&A run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub question: String,
    /// Raw model answer before appending audit footnotes.
    pub raw_answer: String,
    /// Final display answer (raw answer + optional non-intrusive audit footnote).
    pub answer: String,
    pub status: RunStatus,
    pub source: String,
    pub created_at_ms: i64,
    pub saved_at_ms: i64,
    pub elapsed_ms: u64,
    pub model_routing: StageModelRouting,
    pub steps: Vec<AgentStep>,
    pub evidence: Vec<EvidenceItem>,
    pub primary_numbers: BTreeSet<String>,
    pub relay_numbers: BTreeSet<String>,
    pub branches: BranchTree,
    pub settlement: SettlementReport,
    pub number_audit: NumberAuditReport,
    pub contract: ContractReport,
    /// User-facing notices produced during the run (e.g. context compaction).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_notices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Lightweight run summary returned by [`RunStore::list`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSummary {
    pub id: String,
    pub question: String,
    pub answer_head: String,
    pub status: RunStatus,
    pub source: String,
    pub created_at_ms: i64,
    pub elapsed_ms: u64,
    pub collect_model: String,
    pub steps_count: usize,
    pub evidence_count: usize,
    pub branches_count: usize,
    pub ok_to_proceed: bool,
}

/// Generates a collision-resistant, time-ordered run ID (`YYYYMMDD-HHMMSS-mmm-<short>-<seq>`).
#[must_use]
pub fn make_run_id() -> String {
    let now = Utc::now();
    let ts = now.format("%Y%m%d-%H%M%S-%3f");
    let short = &Uuid::new_v4().simple().to_string()[..8];
    let seq = RUN_SEQ.fetch_add(1, Ordering::Relaxed) % 100_000;
    format!("{ts}-{short}-{seq:05}")
}

/// Resolves the default runs directory (`$MOSU_HOME/runs` or `~/.mosu/runs`).
#[must_use]
pub fn default_runs_dir() -> PathBuf {
    runs_dir_from(
        std::env::var("MOSU_HOME").ok().as_deref(),
        std::env::var("HOME").ok().as_deref(),
        std::env::var("USERPROFILE").ok().as_deref(),
    )
}

fn runs_dir_from(override_dir: Option<&str>, home: Option<&str>, profile: Option<&str>) -> PathBuf {
    if let Some(root) = override_dir.filter(|s| !s.trim().is_empty()) {
        return PathBuf::from(root.trim()).join("runs");
    }
    for candidate in [home, profile].into_iter().flatten() {
        if !candidate.trim().is_empty() {
            return PathBuf::from(candidate.trim()).join(".mosu").join("runs");
        }
    }
    std::env::temp_dir().join(".mosu").join("runs")
}

/// Filesystem-backed persistence store for [`RunRecord`] JSON files.
#[derive(Debug, Clone)]
pub struct RunStore {
    dir: PathBuf,
    max_runs: usize,
}

impl RunStore {
    /// Creates a store writing into a specific directory.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            max_runs: MAX_RUNS,
        }
    }

    /// Creates a store targeting the default `~/.mosu/runs` (or `$MOSU_HOME/runs`) directory.
    #[must_use]
    pub fn default_home() -> Self {
        Self::new(default_runs_dir())
    }

    /// Overrides the retention cap (minimum 1).
    #[must_use]
    pub fn with_max_runs(mut self, max_runs: usize) -> Self {
        self.max_runs = max_runs.max(1);
        self
    }

    /// Returns the backing directory path.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_for(&self, run_id: &str) -> Result<PathBuf> {
        let rid = run_id.trim();
        let valid = !rid.is_empty()
            && !rid.contains("..")
            && rid
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
        if !valid {
            return Err(MosuError::InvalidArgument(format!(
                "invalid run_id: `{run_id}`"
            )));
        }
        Ok(self.dir.join(format!("{rid}.json")))
    }

    /// Atomically saves `record` as `<dir>/<run_id>.json` and returns the final ID used.
    /// Avoids silent overwrites on ID collision and trims oldest runs above `max_runs`.
    pub fn save(&self, record: &mut RunRecord) -> Result<String> {
        std::fs::create_dir_all(&self.dir)?;

        let mut rid = if record.id.trim().is_empty() {
            make_run_id()
        } else {
            record.id.trim().to_string()
        };
        let mut path = self.path_for(&rid)?;

        if path.exists() {
            let base = rid.clone();
            for suffix in 2..1000 {
                let candidate = format!("{base}-{suffix}");
                let cand_path = self.path_for(&candidate)?;
                if !cand_path.exists() {
                    rid = candidate;
                    path = cand_path;
                    break;
                }
            }
        }

        record.id = rid.clone();
        record.saved_at_ms = Utc::now().timestamp_millis();

        let payload = serde_json::to_vec_pretty(record)?;
        let tmp_path = self.dir.join(format!(".{rid}.{}.tmp", std::process::id()));
        std::fs::write(&tmp_path, payload)?;
        if let Err(err) = std::fs::rename(&tmp_path, &path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err.into());
        }

        self.trim()?;
        Ok(rid)
    }

    /// Loads a full [`RunRecord`] by ID, returning `Ok(None)` if it does not exist.
    pub fn load(&self, run_id: &str) -> Result<Option<RunRecord>> {
        let path = self.path_for(run_id)?;
        if !path.is_file() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        let record: RunRecord = serde_json::from_slice(&bytes)?;
        Ok(Some(record))
    }

    /// Lists recent runs sorted by `created_at_ms` descending (newest first).
    pub fn list(&self, limit: usize) -> Result<Vec<RunSummary>> {
        if !self.dir.exists() {
            return Ok(Vec::new());
        }
        let mut entries: Vec<(i64, String, RunRecord)> = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok(rec) = serde_json::from_slice::<RunRecord>(&bytes) else {
                continue;
            };
            let fname = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            entries.push((rec.created_at_ms, fname, rec));
        }

        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

        let cap = limit.max(1);
        let out = entries
            .into_iter()
            .take(cap)
            .map(|(_, _, rec)| RunSummary {
                id: rec.id,
                question: clip_chars(&rec.question, 120),
                answer_head: clip_chars(&rec.answer, 160),
                status: rec.status,
                source: rec.source,
                created_at_ms: rec.created_at_ms,
                elapsed_ms: rec.elapsed_ms,
                collect_model: rec.model_routing.collect.model,
                steps_count: rec.steps.len(),
                evidence_count: rec.evidence.len(),
                branches_count: rec.branches.total_count(),
                ok_to_proceed: rec.contract.ok_to_proceed,
            })
            .collect();
        Ok(out)
    }

    /// Deletes a persisted run record. Returns `true` if a file was removed.
    pub fn delete(&self, run_id: &str) -> Result<bool> {
        let path = self.path_for(run_id)?;
        if !path.is_file() {
            return Ok(false);
        }
        std::fs::remove_file(path)?;
        Ok(true)
    }

    fn trim(&self) -> Result<()> {
        if !self.dir.exists() {
            return Ok(());
        }
        let mut files: Vec<(i64, String, PathBuf)> = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let ts = std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<RunRecord>(&b).ok())
                .map_or(0, |r| r.created_at_ms);
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            files.push((ts, name, path));
        }
        if files.len() <= self.max_runs {
            return Ok(());
        }
        files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let to_remove = files.len() - self.max_runs;
        for (_, _, path) in files.into_iter().take(to_remove) {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }
}

fn clip_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

#[test]
fn runs_persist_under_windows_profile_when_home_is_absent() {
    assert_eq!(
        runs_dir_from(None, None, Some("C:/Users/测试")),
        PathBuf::from("C:/Users/测试").join(".mosu/runs")
    );
    assert_eq!(
        runs_dir_from(Some("custom"), Some("home"), Some("profile")),
        PathBuf::from("custom/runs")
    );
    assert_eq!(
        runs_dir_from(Some(" "), Some(""), Some("profile")),
        PathBuf::from("profile/.mosu/runs")
    );
}

//! Multi-agent branch tree, fixed lane color inheritance, delivery vs adoption
//! separation, and three-layer recursive subtree settlement.

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::tools::EvidenceItem;

/// Fixed lane palette for top-level subagent branches.
/// Child and grandchild branches inherit their parent's lane and color.
pub const LANE_COLORS: [&str; 8] = [
    "#3b82f6", // 蓝
    "#a855f7", // 紫
    "#06b6d4", // 青
    "#f59e0b", // 琥珀
    "#ec4899", // 玫红
    "#10b981", // 青绿
    "#8b5cf6", // 靛
    "#ef4444", // 红
];

/// Prefix for parent explicit adoption lines (`mosu-accepted: <branch_id> [reason]`).
pub const ADOPT_MARKER: &str = "mosu-accepted:";

static ADOPT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*mosu-accepted:\s*(.+)$").expect("valid adopt regex"));

/// Maps a lane index to its fixed hex color (wrapping around [`LANE_COLORS`]).
#[must_use]
pub fn lane_color(lane: usize) -> &'static str {
    LANE_COLORS[lane % LANE_COLORS.len()]
}

/// Execution lifecycle state of a subagent branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BranchState {
    Queued,
    Running,
    Complete,
    Failed,
    Cancelled,
}

impl BranchState {
    /// Returns `true` if this state is terminal (no longer executing).
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Complete | Self::Failed | Self::Cancelled)
    }
}

/// Programmatic delivery receipt status for a branch return.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReceiptStatus {
    /// Branch finished or is running, but its result has not yet been delivered to its direct parent.
    Pending,
    /// Branch result has been programmatically delivered to its direct parent.
    Delivered,
}

/// A single node in the multi-agent branch execution tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchNode {
    pub id: String,
    pub goal: String,
    pub depth: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// Lane index assigned at top-level and inherited down the entire subtree.
    pub lane: usize,
    /// Fixed hex color derived from `lane`, inherited by all descendants.
    pub lane_color: String,
    pub state: BranchState,
    pub receipt: ReceiptStatus,

    /// Programmatic delivery flag: `true` once the direct parent has received this branch's return.
    pub delivered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_at_ms: Option<i64>,

    /// Semantic parent adoption flag: `true` only when the parent explicitly endorses this branch
    /// (e.g. via `mosu-accepted: <branch_id>`). Strictly separate from `delivered`.
    pub adopted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adopted_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adopted_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adopt_reason: Option<String>,

    #[serde(default)]
    pub report: String,
    #[serde(default)]
    pub evidence: Vec<EvidenceItem>,
    /// Numbers observed in this branch's own tool outputs (subagent relay pool).
    #[serde(default)]
    pub numbers: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub created_at_ms: i64,
    #[serde(default)]
    pub children: Vec<BranchNode>,
}

impl BranchNode {
    /// Creates a new top-level branch on the given `lane`.
    #[must_use]
    pub fn new_root(goal: impl Into<String>, lane: usize) -> Self {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        Self {
            id: format!("b{short_id}"),
            goal: goal.into(),
            depth: 1,
            parent_id: None,
            lane,
            lane_color: lane_color(lane).to_string(),
            state: BranchState::Queued,
            receipt: ReceiptStatus::Pending,
            delivered: false,
            delivered_to: None,
            delivered_at_ms: None,
            adopted: false,
            adopted_by: None,
            adopted_at_ms: None,
            adopt_reason: None,
            report: String::new(),
            evidence: Vec::new(),
            numbers: BTreeSet::new(),
            error: None,
            created_at_ms: Utc::now().timestamp_millis(),
            children: Vec::new(),
        }
    }

    /// Creates a child (or grandchild) branch inheriting the parent's `lane` and `lane_color`.
    #[must_use]
    pub fn new_child(parent: &BranchNode, goal: impl Into<String>) -> Self {
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        Self {
            id: format!("b{short_id}"),
            goal: goal.into(),
            depth: parent.depth + 1,
            parent_id: Some(parent.id.clone()),
            lane: parent.lane,
            lane_color: parent.lane_color.clone(),
            state: BranchState::Queued,
            receipt: ReceiptStatus::Pending,
            delivered: false,
            delivered_to: None,
            delivered_at_ms: None,
            adopted: false,
            adopted_by: None,
            adopted_at_ms: None,
            adopt_reason: None,
            report: String::new(),
            evidence: Vec::new(),
            numbers: BTreeSet::new(),
            error: None,
            created_at_ms: Utc::now().timestamp_millis(),
            children: Vec::new(),
        }
    }

    /// Marks this branch's return as programmatically delivered to `consumer` (idempotent).
    pub fn mark_delivered(&mut self, consumer: impl Into<String>) {
        if self.delivered && self.receipt == ReceiptStatus::Delivered {
            return;
        }
        self.delivered = true;
        self.receipt = ReceiptStatus::Delivered;
        self.delivered_to = Some(consumer.into());
        self.delivered_at_ms = Some(Utc::now().timestamp_millis());
    }

    /// Marks this branch as explicitly adopted by `parent_actor` (idempotent).
    pub fn mark_adopted(&mut self, parent_actor: impl Into<String>, reason: Option<String>) {
        if self.adopted {
            return;
        }
        self.adopted = true;
        self.adopted_by = Some(parent_actor.into());
        self.adopted_at_ms = Some(Utc::now().timestamp_millis());
        self.adopt_reason = reason.filter(|r| !r.trim().is_empty());
    }

    /// Three-layer recursive subtree settlement criterion:
    /// 1. Self has reached a terminal state (`Complete` / `Failed` / `Cancelled`).
    /// 2. Every direct child subtree is recursively settled.
    /// 3. Every direct child has no pending delivery receipt (`delivered == true` and `receipt == Delivered`).
    ///
    /// Note: `adopted` is a separate semantic endorsement layer and is NOT required for settlement.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        if !self.state.is_terminal() {
            return false;
        }
        if !self.children.iter().all(BranchNode::is_settled) {
            return false;
        }
        self.children
            .iter()
            .all(|c| c.delivered && c.receipt == ReceiptStatus::Delivered)
    }

    /// Explains why this node is not yet settled, or `None` if it is settled.
    #[must_use]
    pub fn unsettled_reason(&self) -> Option<String> {
        if !self.state.is_terminal() {
            return Some(format!("分支尚未到达终态（当前状态：{:?}）", self.state));
        }
        let unsettled_children: Vec<&str> = self
            .children
            .iter()
            .filter(|c| !c.is_settled())
            .map(|c| c.id.as_str())
            .collect();
        if !unsettled_children.is_empty() {
            return Some(format!(
                "子分支尚未递归结算：{}",
                unsettled_children.join(", ")
            ));
        }
        let undelivered_children: Vec<&str> = self
            .children
            .iter()
            .filter(|c| !c.delivered || c.receipt != ReceiptStatus::Delivered)
            .map(|c| c.id.as_str())
            .collect();
        if !undelivered_children.is_empty() {
            return Some(format!(
                "子分支存在未送达回执：{}",
                undelivered_children.join(", ")
            ));
        }
        None
    }

    /// Recursively collects all numbers observed across this branch and its descendants.
    pub fn collect_all_numbers(&self, out: &mut BTreeSet<String>) {
        out.extend(self.numbers.iter().cloned());
        for child in &self.children {
            child.collect_all_numbers(out);
        }
    }
}

/// Diagnostic entry explaining an unsettled branch in [`SettlementReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsettledBranchInfo {
    pub branch_id: String,
    pub reason: String,
}

/// Full settlement summary for a [`BranchTree`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettlementReport {
    /// `true` iff every branch in the tree is settled AND every top-level branch
    /// has been delivered to the main agent.
    pub settled: bool,
    pub total_branches: usize,
    pub settled_ids: Vec<String>,
    pub unsettled_ids: Vec<String>,
    pub unsettled_details: Vec<UnsettledBranchInfo>,
    pub adopted_ids: Vec<String>,
}

/// Container managing all subagent branches spawned during an agent run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BranchTree {
    pub roots: Vec<BranchNode>,
    next_lane: usize,
}

impl BranchTree {
    /// Creates an empty [`BranchTree`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Spawns a new top-level branch with the next fixed lane color and returns its ID.
    pub fn spawn_root(&mut self, goal: impl Into<String>) -> String {
        let lane = self.next_lane;
        self.next_lane += 1;
        let node = BranchNode::new_root(goal, lane);
        let id = node.id.clone();
        self.roots.push(node);
        id
    }

    /// Spawns a child branch under `parent_id`, inheriting the parent's lane and color.
    /// Returns `Some(child_id)` if `parent_id` was found.
    pub fn spawn_child(&mut self, parent_id: &str, goal: impl Into<String>) -> Option<String> {
        let parent = self.find_mut(parent_id)?;
        let child = BranchNode::new_child(parent, goal);
        let id = child.id.clone();
        parent.children.push(child);
        Some(id)
    }

    /// Finds an immutable reference to any branch by ID.
    #[must_use]
    pub fn find(&self, branch_id: &str) -> Option<&BranchNode> {
        fn walk<'a>(nodes: &'a [BranchNode], id: &str) -> Option<&'a BranchNode> {
            for node in nodes {
                if node.id == id {
                    return Some(node);
                }
                if let Some(found) = walk(&node.children, id) {
                    return Some(found);
                }
            }
            None
        }
        walk(&self.roots, branch_id)
    }

    /// Finds a mutable reference to any branch by ID.
    pub fn find_mut(&mut self, branch_id: &str) -> Option<&mut BranchNode> {
        fn walk<'a>(nodes: &'a mut [BranchNode], id: &str) -> Option<&'a mut BranchNode> {
            for node in nodes {
                if node.id == id {
                    return Some(node);
                }
                if let Some(found) = walk(&mut node.children, id) {
                    return Some(found);
                }
            }
            None
        }
        walk(&mut self.roots, branch_id)
    }

    /// Marks a specific branch as delivered to `consumer`.
    pub fn mark_delivered(&mut self, branch_id: &str, consumer: impl Into<String>) -> bool {
        if let Some(node) = self.find_mut(branch_id) {
            node.mark_delivered(consumer);
            true
        } else {
            false
        }
    }

    /// Marks all top-level branches as delivered to `"main"` and each child as delivered
    /// to its immediate parent ID.
    pub fn deliver_all(&mut self, main_actor: &str) {
        fn walk_deliver(nodes: &mut [BranchNode], parent_actor: &str) {
            for node in nodes {
                node.mark_delivered(parent_actor);
                let my_id = node.id.clone();
                walk_deliver(&mut node.children, &my_id);
            }
        }
        walk_deliver(&mut self.roots, main_actor);
    }

    /// Parses `mosu-accepted: <branch_id> [reason]` lines from parent text and applies
    /// explicit adoption to matching branches. Returns the IDs newly adopted.
    pub fn apply_adopt_marks(&mut self, parent_text: &str, actor: &str) -> Vec<String> {
        let marks = parse_adopt_marks(parent_text);
        if marks.is_empty() {
            return Vec::new();
        }
        let mut newly_adopted = Vec::new();
        let actor_label = if actor.trim().is_empty() {
            "main"
        } else {
            actor.trim()
        };
        for (bid, reason) in marks {
            if let Some(node) = self.find_mut(&bid)
                && !node.adopted
            {
                let reason_opt = if reason.is_empty() {
                    None
                } else {
                    Some(reason)
                };
                node.mark_adopted(actor_label, reason_opt);
                newly_adopted.push(bid);
            }
        }
        newly_adopted
    }

    /// Collects all numbers observed by any branch in this tree (the subagent relay pool).
    #[must_use]
    pub fn all_branch_numbers(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for root in &self.roots {
            root.collect_all_numbers(&mut out);
        }
        out
    }

    /// Evaluates three-layer subtree settlement across the entire tree and lists all
    /// unsettled branch IDs explicitly.
    #[must_use]
    pub fn settlement_report(&self) -> SettlementReport {
        let mut report = SettlementReport::default();

        fn walk(nodes: &[BranchNode], is_root_level: bool, report: &mut SettlementReport) {
            for node in nodes {
                report.total_branches += 1;
                if node.adopted {
                    report.adopted_ids.push(node.id.clone());
                }

                let mut reason = node.unsettled_reason();
                if reason.is_none()
                    && is_root_level
                    && (!node.delivered || node.receipt != ReceiptStatus::Delivered)
                {
                    reason = Some("顶层分支尚未送达主代理回执".to_string());
                }

                if let Some(r) = reason {
                    report.unsettled_ids.push(node.id.clone());
                    report.unsettled_details.push(UnsettledBranchInfo {
                        branch_id: node.id.clone(),
                        reason: r,
                    });
                } else {
                    report.settled_ids.push(node.id.clone());
                }

                walk(&node.children, false, report);
            }
        }

        walk(&self.roots, true, &mut report);
        report.settled = report.unsettled_ids.is_empty();
        report
    }

    /// Returns total number of branches across all depths.
    #[must_use]
    pub fn total_count(&self) -> usize {
        fn count(nodes: &[BranchNode]) -> usize {
            nodes.iter().map(|n| 1 + count(&n.children)).sum()
        }
        count(&self.roots)
    }

    /// Returns a map of `branch_id -> lane_color` for quick inspection.
    #[must_use]
    pub fn color_map(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        fn walk(nodes: &[BranchNode], map: &mut HashMap<String, String>) {
            for node in nodes {
                map.insert(node.id.clone(), node.lane_color.clone());
                walk(&node.children, map);
            }
        }
        walk(&self.roots, &mut map);
        map
    }
}

/// Extracts `(branch_id, reason)` pairs from lines starting with `mosu-accepted:`.
#[must_use]
pub fn parse_adopt_marks(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(caps) = ADOPT_RE.captures(line) else {
            continue;
        };
        let rest = caps.get(1).map_or("", |m| m.as_str()).trim();
        if rest.is_empty() {
            continue;
        }
        let mut parts = rest.splitn(2, char::is_whitespace);
        let bid = parts.next().unwrap_or("").trim();
        let reason = parts.next().unwrap_or("").trim();
        if !bid.is_empty() {
            out.push((bid.to_string(), reason.to_string()));
        }
    }
    out
}

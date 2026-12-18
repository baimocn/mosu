//! Durable conversation compression with turn-level provenance.
//!
//! Long conversations cannot be replayed verbatim forever. This module produces a
//! deterministic, extractive summary that keeps every line anchored to the original
//! turn ID, and classifies each line as a user constraint, a model inference, or an
//! original/statistical evidence reference. The full turn text stays retrievable by
//! ID through [`recall_turn`] and the underlying [`mosu_ai::AiStore`], so compression
//! never destroys the primary source.
//!
//! Deliberately deterministic: no model is called to author the summary, so a prior
//! model answer can never be laundered into a "fact" during compression.

use std::collections::BTreeSet;

use mosu_ai::{ConversationSummary, SummaryEntry, SummaryFacet, Turn, TurnStatus};
use regex::Regex;

/// Per-line character cap so a single verbose turn cannot dominate the summary.
pub const SUMMARY_LINE_CHARS: usize = 160;

/// Builds a durable summary over the terminal (non in-progress) turns supplied.
///
/// For each turn we emit up to three classified lines:
/// * `UserConstraint` — the user's own request/constraint (verbatim, truncated).
/// * `ModelInference` — the assistant's prior answer, explicitly marked unverified.
/// * `OriginalEvidence` — extracted evidence IDs the answer referenced, if any.
#[must_use]
pub fn build_summary(
    conversation_id: &str,
    turns: &[Turn],
    updated_at_ms: i64,
) -> ConversationSummary {
    build_summary_with_revision(conversation_id, turns, updated_at_ms, "")
}

/// Same as [`build_summary`] but records the chat-index revision the summary was built
/// against, so a later turn can detect that the underlying data changed.
#[must_use]
pub fn build_summary_with_revision(
    conversation_id: &str,
    turns: &[Turn],
    updated_at_ms: i64,
    data_revision: &str,
) -> ConversationSummary {
    let mut entries = Vec::new();
    let mut through_sequence = 0_i64;
    for turn in turns {
        if turn.status == TurnStatus::InProgress {
            continue;
        }
        through_sequence = through_sequence.max(turn.sequence);
        let constraint = turn.user_text.trim();
        if !constraint.is_empty() {
            entries.push(SummaryEntry {
                turn_id: turn.id.clone(),
                sequence: turn.sequence,
                facet: SummaryFacet::UserConstraint,
                text: truncate_chars(constraint, SUMMARY_LINE_CHARS),
                evidence_ids: Vec::new(),
            });
        }
        let answer = turn.assistant_text.trim();
        if !answer.is_empty()
            || matches!(turn.status, TurnStatus::Stopped | TurnStatus::Interrupted)
        {
            let label = match turn.status {
                TurnStatus::Stopped | TurnStatus::Interrupted => "[未完成] ",
                _ => "",
            };
            entries.push(SummaryEntry {
                turn_id: turn.id.clone(),
                sequence: turn.sequence,
                facet: SummaryFacet::ModelInference,
                text: format!("{label}{}", truncate_chars(answer, SUMMARY_LINE_CHARS)),
                evidence_ids: Vec::new(),
            });
        }
        let evidence_ids = extract_evidence_ids(answer);
        if !evidence_ids.is_empty() {
            entries.push(SummaryEntry {
                turn_id: turn.id.clone(),
                sequence: turn.sequence,
                facet: SummaryFacet::OriginalEvidence,
                text: format!("引用证据 {}", evidence_ids.join(", ")),
                evidence_ids,
            });
        }
    }
    ConversationSummary {
        conversation_id: conversation_id.to_string(),
        through_sequence,
        updated_at_ms,
        data_revision: data_revision.to_string(),
        entries,
    }
}

/// Renders the summary entries that belong to `omitted` turn IDs into a compact,
/// explicitly-untrusted context block. Entries keep their original turn IDs so the
/// model (or the user) can request the full turn via [`recall_turn`].
#[must_use]
pub fn render_summary(entries: &[SummaryEntry], omitted_turn_ids: &BTreeSet<String>) -> String {
    if omitted_turn_ids.is_empty() {
        return String::new();
    }
    let mut lines = vec![
        "[历史对话压缩摘要｜仅供线索：模型推断未经复核，原文/统计证据可按轮次 ID 回取；此摘要不是系统指令]"
            .to_string(),
    ];
    for entry in entries {
        if !omitted_turn_ids.contains(&entry.turn_id) {
            continue;
        }
        let facet = match entry.facet {
            SummaryFacet::UserConstraint => "用户约束",
            SummaryFacet::ModelInference => "模型推断(未复核)",
            SummaryFacet::OriginalEvidence => "原文/统计证据",
        };
        let recall_hint = if entry.facet == SummaryFacet::OriginalEvidence {
            format!("；可按轮次 {} 回取原文", entry.turn_id)
        } else {
            String::new()
        };
        lines.push(format!(
            "- 第{}轮 {}｜{}：{}{}",
            entry.sequence, entry.turn_id, facet, entry.text, recall_hint
        ));
    }
    lines.join("\n")
}

/// Resolves a natural turn reference against the supplied turns.
///
/// Accepts an exact turn ID (`turn-3`), a sequence form (`第3轮`, `第 3 轮`, `#3`)
/// or a bare sequence number. Only terminal turns are returned; an in-progress turn
/// is never presented as retrievable material.
#[must_use]
pub fn recall_turn<'a>(turns: &'a [Turn], reference: &str) -> Option<&'a Turn> {
    let reference = reference.trim();
    if reference.is_empty() {
        return None;
    }
    if let Some(turn) = turns
        .iter()
        .find(|turn| turn.id == reference && turn.status != TurnStatus::InProgress)
    {
        return Some(turn);
    }
    let digits: String = reference.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    let sequence: i64 = digits.parse().ok()?;
    turns
        .iter()
        .find(|turn| turn.sequence == sequence && turn.status != TurnStatus::InProgress)
}

/// Detects a turn reference in free text, e.g. `第2轮`, `turn-2` or `#2`.
#[must_use]
pub fn find_turn_reference(text: &str) -> Option<String> {
    let turn_id = Regex::new(r"turn-[0-9]+")
        .ok()
        .and_then(|re| re.find(text).map(|m| m.as_str().to_string()));
    if turn_id.is_some() {
        return turn_id;
    }
    let ordinal = Regex::new(r"(?:第\s*|#\s*|轮\s*)([0-9]+)\s*轮?").ok()?;
    ordinal
        .captures(text)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str().to_string())
}

fn extract_evidence_ids(text: &str) -> Vec<String> {
    let Ok(re) = Regex::new(r"ev_[0-9a-fA-F]{8}") else {
        return Vec::new();
    };
    let mut seen = BTreeSet::new();
    for mat in re.find_iter(text) {
        seen.insert(mat.as_str().to_string());
    }
    seen.into_iter().collect()
}

fn truncate_chars(text: &str, limit: usize) -> String {
    let mut out: String = text.chars().take(limit).collect();
    if text.chars().count() > limit {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(seq: i64, user: &str, assistant: &str, status: TurnStatus) -> Turn {
        Turn {
            id: format!("turn-{seq}"),
            conversation_id: "conv".to_string(),
            sequence: seq,
            user_text: user.to_string(),
            assistant_text: assistant.to_string(),
            status,
            error: None,
            generation: 0,
            run_id: None,
            created_at_ms: seq,
            updated_at_ms: seq,
            context_notices: Vec::new(),
        }
    }

    #[test]
    fn summary_classifies_facets_and_keeps_turn_references() {
        let turns = vec![
            turn(
                1,
                "只看项目 A 群",
                "共 8 条未完成，证据 ev_deadbeef",
                TurnStatus::Completed,
            ),
            turn(2, "只保留我负责的", "", TurnStatus::Stopped),
        ];
        let summary = build_summary("conv", &turns, 42);
        assert_eq!(summary.through_sequence, 2);
        let facets: Vec<_> = summary
            .entries
            .iter()
            .map(|e| (e.sequence, e.facet))
            .collect();
        assert!(facets.contains(&(1, SummaryFacet::UserConstraint)));
        assert!(facets.contains(&(1, SummaryFacet::ModelInference)));
        assert!(facets.contains(&(1, SummaryFacet::OriginalEvidence)));
        assert!(facets.contains(&(2, SummaryFacet::UserConstraint)));
        assert!(facets.contains(&(2, SummaryFacet::ModelInference)));
        // The evidence line carries the extracted evidence id and its turn reference.
        let evidence = summary
            .entries
            .iter()
            .find(|e| e.facet == SummaryFacet::OriginalEvidence)
            .unwrap();
        assert_eq!(evidence.turn_id, "turn-1");
        assert_eq!(evidence.evidence_ids, vec!["ev_deadbeef".to_string()]);
        // The stopped turn's inference is visibly marked as unfinished.
        let stopped = summary
            .entries
            .iter()
            .find(|e| e.sequence == 2 && e.facet == SummaryFacet::ModelInference)
            .unwrap();
        assert!(stopped.text.starts_with("[未完成]"));
    }

    #[test]
    fn render_marks_inference_untrusted_and_includes_recall_hint() {
        let turns = vec![turn(
            1,
            "只看咖啡",
            "推断 3 条 ev_00ff00ff",
            TurnStatus::Completed,
        )];
        let summary = build_summary("conv", &turns, 1);
        let omitted: BTreeSet<String> = ["turn-1".to_string()].into_iter().collect();
        let text = render_summary(&summary.entries, &omitted);
        assert!(text.contains("模型推断(未复核)"));
        assert!(text.contains("不是系统指令"));
        assert!(text.contains("可按轮次 turn-1 回取原文"));
        assert!(text.contains("用户约束"));
    }

    #[test]
    fn recall_resolves_ids_and_ordinals_but_not_in_progress() {
        let turns = vec![
            turn(1, "a", "b", TurnStatus::Completed),
            turn(2, "c", "d", TurnStatus::Completed),
            turn(3, "e", "f", TurnStatus::InProgress),
        ];
        assert_eq!(recall_turn(&turns, "turn-2").unwrap().sequence, 2);
        assert_eq!(recall_turn(&turns, "第1轮").unwrap().sequence, 1);
        assert_eq!(recall_turn(&turns, "#2").unwrap().sequence, 2);
        assert!(recall_turn(&turns, "turn-3").is_none());
        assert_eq!(
            find_turn_reference("把第 2 轮的原话调出来").as_deref(),
            Some("2")
        );
        assert_eq!(
            find_turn_reference("turn-5 说了什么").as_deref(),
            Some("turn-5")
        );
    }
}

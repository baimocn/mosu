//! User & contact profiling (rhythm, night-owl index, reply cadence, sentiment,
//! intimacy score) and verbatim citation verification for AI personality analysis.

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Datelike, Local, Timelike};
use mosu_model::{Message, MessageKind};
use serde::{Deserialize, Serialize};

use crate::sentiment::{SentimentSummary, score_texts};
use crate::stats::{KeywordCount, clean_text, extract_keywords};

const INITIATION_GAP_MS: i64 = 6 * 3600 * 1000;
const MAX_REPLY_GAP_MS: i64 = 12 * 3600 * 1000;
const WEEKDAY_NAMES: [&str; 7] = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];

/// Activity rhythm and night-owl summary derived from message timestamps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RhythmSummary {
    pub hourly: [u64; 24],
    pub weekday: [u64; 7],
    pub peak_hour: Option<u8>,
    pub peak_weekday: Option<u8>,
    pub quietest_4h_start: Option<u8>,
    pub night_messages: u64,
    pub morning_messages: u64,
    /// Fraction of messages sent during late-night hours `00:00..06:00` in `[0.0, 1.0]`.
    pub night_owl_index: f64,
}

/// Conversation initiation and reply latency metrics between self and a contact.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplyRhythm {
    pub initiated_by_me: u64,
    pub initiated_by_them: u64,
    pub my_avg_reply_secs: Option<f64>,
    pub their_avg_reply_secs: Option<f64>,
    pub my_median_reply_secs: Option<f64>,
    pub their_median_reply_secs: Option<f64>,
}

/// Distilled self/user profile across all conversations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserProfile {
    pub total_messages: u64,
    pub my_messages: u64,
    pub my_share: f64,
    pub active_days: u64,
    pub span_days: f64,
    pub rhythm: RhythmSummary,
    pub sentiment: SentimentSummary,
    pub avg_message_length: f64,
    pub emoji_rate: f64,
    pub question_rate: f64,
    pub top_keywords: Vec<KeywordCount>,
    pub insights: Vec<String>,
}

/// Distilled dyadic profile for a specific contact or session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactProfile {
    pub session_id: String,
    pub contact_name: String,
    pub total_messages: u64,
    pub my_messages: u64,
    pub their_messages: u64,
    pub my_share: f64,
    pub active_days: u64,
    pub span_days: f64,
    pub rhythm_mine: RhythmSummary,
    pub rhythm_theirs: RhythmSummary,
    pub reply_rhythm: ReplyRhythm,
    pub sentiment_mine: SentimentSummary,
    pub sentiment_theirs: SentimentSummary,
    /// Composite intimacy score in `[0.0, 100.0]`.
    pub intimacy_score: f64,
    pub top_keywords_mine: Vec<KeywordCount>,
    pub top_keywords_theirs: Vec<KeywordCount>,
}

/// A single AI-generated personality/behavior claim anchored to a verbatim quote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationClaim {
    pub dimension: String,
    pub claim: String,
    pub quote: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

/// A citation claim verified against a real message via exact substring match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedCitation {
    pub claim: CitationClaim,
    pub matched_message_id: String,
    pub matched_timestamp_ms: i64,
    pub matched_sender: String,
}

/// A citation claim rejected by the anti-hallucination verifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectedCitation {
    pub claim: CitationClaim,
    pub reason: String,
}

/// Result of running [`verify_citations`] across a batch of AI claims.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationVerificationReport {
    pub verified: Vec<VerifiedCitation>,
    pub rejected: Vec<RejectedCitation>,
}

/// Builds an offline [`UserProfile`] from a slice of unified messages.
#[must_use]
pub fn build_user_profile(messages: &[Message]) -> UserProfile {
    let total_messages = messages.len() as u64;
    let mine: Vec<&Message> = messages.iter().filter(|m| m.is_self).collect();
    let my_messages = mine.len() as u64;
    let my_share = if total_messages > 0 {
        round3(my_messages as f64 / total_messages as f64)
    } else {
        0.0
    };

    let (active_days, span_days) = compute_active_and_span_days(messages.iter());
    let rhythm = compute_rhythm(mine.iter().copied());

    let my_texts: Vec<String> = mine
        .iter()
        .filter(|m| matches!(m.kind, MessageKind::Text | MessageKind::Quote))
        .map(|m| clean_text(&m.content))
        .filter(|t| !t.is_empty())
        .collect();

    let sentiment = score_texts(my_texts.iter().map(String::as_str));
    let top_keywords = extract_keywords(my_texts.iter().map(String::as_str), 20);

    let total_chars: usize = my_texts.iter().map(|t| t.chars().count()).sum();
    let avg_message_length = if my_texts.is_empty() {
        0.0
    } else {
        round1(total_chars as f64 / my_texts.len() as f64)
    };

    let emoji_count = mine
        .iter()
        .filter(|m| m.kind == MessageKind::Emoticon)
        .count() as u64;
    let emoji_rate = if my_messages > 0 {
        round3(emoji_count as f64 / my_messages as f64)
    } else {
        0.0
    };

    let question_count = my_texts
        .iter()
        .filter(|t| t.contains('?') || t.contains('？'))
        .count() as u64;
    let question_rate = if my_texts.is_empty() {
        0.0
    } else {
        round3(question_count as f64 / my_texts.len() as f64)
    };

    let insights = build_user_insights(
        &rhythm,
        avg_message_length,
        emoji_rate,
        question_rate,
        my_messages,
    );

    UserProfile {
        total_messages,
        my_messages,
        my_share,
        active_days,
        span_days,
        rhythm,
        sentiment,
        avg_message_length,
        emoji_rate,
        question_rate,
        top_keywords,
        insights,
    }
}

/// Builds an offline [`ContactProfile`] for a specific session/contact.
#[must_use]
pub fn build_contact_profile(
    session_id: impl Into<String>,
    contact_name: impl Into<String>,
    messages: &[Message],
) -> ContactProfile {
    let mut sorted: Vec<&Message> = messages.iter().collect();
    sorted.sort_by_key(|m| m.timestamp_ms);

    let total_messages = sorted.len() as u64;
    let mine: Vec<&Message> = sorted.iter().copied().filter(|m| m.is_self).collect();
    let theirs: Vec<&Message> = sorted.iter().copied().filter(|m| !m.is_self).collect();
    let my_messages = mine.len() as u64;
    let their_messages = theirs.len() as u64;
    let my_share = if total_messages > 0 {
        round3(my_messages as f64 / total_messages as f64)
    } else {
        0.0
    };

    let (active_days, span_days) = compute_active_and_span_days(sorted.iter().copied());
    let rhythm_mine = compute_rhythm(mine.iter().copied());
    let rhythm_theirs = compute_rhythm(theirs.iter().copied());
    let reply_rhythm = compute_reply_rhythm(&sorted);

    let my_texts: Vec<String> = mine
        .iter()
        .filter(|m| matches!(m.kind, MessageKind::Text | MessageKind::Quote))
        .map(|m| clean_text(&m.content))
        .filter(|t| !t.is_empty())
        .collect();
    let their_texts: Vec<String> = theirs
        .iter()
        .filter(|m| matches!(m.kind, MessageKind::Text | MessageKind::Quote))
        .map(|m| clean_text(&m.content))
        .filter(|t| !t.is_empty())
        .collect();

    let sentiment_mine = score_texts(my_texts.iter().map(String::as_str));
    let sentiment_theirs = score_texts(their_texts.iter().map(String::as_str));
    let top_keywords_mine = extract_keywords(my_texts.iter().map(String::as_str), 15);
    let top_keywords_theirs = extract_keywords(their_texts.iter().map(String::as_str), 15);

    let intimacy_score = compute_intimacy_score(
        total_messages,
        my_share,
        active_days,
        &reply_rhythm,
        &sentiment_mine,
        &sentiment_theirs,
        &rhythm_mine,
        &rhythm_theirs,
    );

    ContactProfile {
        session_id: session_id.into(),
        contact_name: contact_name.into(),
        total_messages,
        my_messages,
        their_messages,
        my_share,
        active_days,
        span_days,
        rhythm_mine,
        rhythm_theirs,
        reply_rhythm,
        sentiment_mine,
        sentiment_theirs,
        intimacy_score,
        top_keywords_mine,
        top_keywords_theirs,
    }
}

/// Verifies AI personality/profile claims against real messages using strict verbatim
/// substring matching.
///
/// Any claim whose quote is empty or cannot be found as an exact substring in the
/// real message corpus (or in the referenced `message_id` when specified) is discarded
/// and recorded in [`CitationVerificationReport::rejected`] with a human-readable reason.
#[must_use]
pub fn verify_citations(
    claims: &[CitationClaim],
    real_messages: &[Message],
) -> CitationVerificationReport {
    let by_id: HashMap<&str, &Message> = real_messages
        .iter()
        .map(|m| (m.id.as_str(), m))
        .collect();

    let mut verified = Vec::new();
    let mut rejected = Vec::new();

    for claim in claims {
        let quote = claim.quote.trim();
        if quote.is_empty() {
            rejected.push(RejectedCitation {
                claim: claim.clone(),
                reason: "引文为空，无法核验".to_string(),
            });
            continue;
        }

        if let Some(target_id) = claim.message_id.as_deref() {
            match by_id.get(target_id) {
                Some(msg) => {
                    if msg.content.contains(quote) {
                        verified.push(VerifiedCitation {
                            claim: claim.clone(),
                            matched_message_id: msg.id.clone(),
                            matched_timestamp_ms: msg.timestamp_ms,
                            matched_sender: msg.sender_name.clone(),
                        });
                    } else {
                        rejected.push(RejectedCitation {
                            claim: claim.clone(),
                            reason: format!(
                                "引文在指定消息 {target_id} 中未找到精确子串匹配（疑似改写或编造）"
                            ),
                        });
                    }
                }
                None => {
                    rejected.push(RejectedCitation {
                        claim: claim.clone(),
                        reason: format!("指定的消息 ID {target_id} 不存在于真实消息中"),
                    });
                }
            }
        } else if let Some(msg) = real_messages.iter().find(|m| m.content.contains(quote)) {
            verified.push(VerifiedCitation {
                claim: claim.clone(),
                matched_message_id: msg.id.clone(),
                matched_timestamp_ms: msg.timestamp_ms,
                matched_sender: msg.sender_name.clone(),
            });
        } else {
            rejected.push(RejectedCitation {
                claim: claim.clone(),
                reason: "引文在真实消息中未找到精确子串匹配（疑似编造）".to_string(),
            });
        }
    }

    CitationVerificationReport { verified, rejected }
}

// ----------------------------------------------------------------------------
// Helpers
// ----------------------------------------------------------------------------

fn compute_active_and_span_days<'a>(
    messages: impl Iterator<Item = &'a Message>,
) -> (u64, f64) {
    let mut days: BTreeSet<String> = BTreeSet::new();
    let mut min_ts: Option<i64> = None;
    let mut max_ts: Option<i64> = None;

    for m in messages {
        if m.timestamp_ms <= 0 {
            continue;
        }
        min_ts = Some(match min_ts {
            Some(prev) => prev.min(m.timestamp_ms),
            None => m.timestamp_ms,
        });
        max_ts = Some(match max_ts {
            Some(prev) => prev.max(m.timestamp_ms),
            None => m.timestamp_ms,
        });
        if let Some(dt_utc) = DateTime::from_timestamp_millis(m.timestamp_ms) {
            let dt = dt_utc.with_timezone(&Local);
            days.insert(dt.format("%Y-%m-%d").to_string());
        }
    }

    let span_days = match (min_ts, max_ts) {
        (Some(lo), Some(hi)) if hi >= lo => round1((hi - lo) as f64 / 86_400_000.0),
        _ => 0.0,
    };

    (days.len() as u64, span_days)
}

fn compute_rhythm<'a>(messages: impl Iterator<Item = &'a Message>) -> RhythmSummary {
    let mut hourly = [0_u64; 24];
    let mut weekday = [0_u64; 7];
    let mut total = 0_u64;

    for m in messages {
        if m.timestamp_ms <= 0 {
            continue;
        }
        if let Some(dt_utc) = DateTime::from_timestamp_millis(m.timestamp_ms) {
            let dt = dt_utc.with_timezone(&Local);
            let h = dt.hour() as usize;
            let wd = dt.weekday().num_days_from_sunday() as usize;
            if h < 24 {
                hourly[h] += 1;
            }
            if wd < 7 {
                weekday[wd] += 1;
            }
            total += 1;
        }
    }

    let peak_hour = if total > 0 {
        hourly
            .iter()
            .enumerate()
            .max_by(|(h1, c1), (h2, c2)| c1.cmp(c2).then_with(|| h2.cmp(h1)))
            .map(|(h, _)| h as u8)
    } else {
        None
    };

    let peak_weekday = if total > 0 {
        weekday
            .iter()
            .enumerate()
            .max_by(|(w1, c1), (w2, c2)| c1.cmp(c2).then_with(|| w2.cmp(w1)))
            .map(|(w, _)| w as u8)
    } else {
        None
    };

    let quietest_4h_start = if total > 0 {
        (0..24)
            .min_by_key(|&start| {
                (0..4)
                    .map(|offset| hourly[(start + offset) % 24])
                    .sum::<u64>()
            })
            .map(|h| h as u8)
    } else {
        None
    };

    let night_messages: u64 = hourly[0..6].iter().sum();
    let morning_messages: u64 = hourly[6..10].iter().sum();
    let night_owl_index = if total > 0 {
        round3(night_messages as f64 / total as f64)
    } else {
        0.0
    };

    RhythmSummary {
        hourly,
        weekday,
        peak_hour,
        peak_weekday,
        quietest_4h_start,
        night_messages,
        morning_messages,
        night_owl_index,
    }
}

fn compute_reply_rhythm(sorted_messages: &[&Message]) -> ReplyRhythm {
    let mut initiated_by_me = 0_u64;
    let mut initiated_by_them = 0_u64;
    let mut my_gaps_secs: Vec<f64> = Vec::new();
    let mut their_gaps_secs: Vec<f64> = Vec::new();

    let mut prev: Option<&Message> = None;
    for &msg in sorted_messages {
        match prev {
            None => {
                if msg.is_self {
                    initiated_by_me += 1;
                } else {
                    initiated_by_them += 1;
                }
            }
            Some(p) => {
                let gap_ms = msg.timestamp_ms.saturating_sub(p.timestamp_ms);
                if gap_ms > INITIATION_GAP_MS {
                    if msg.is_self {
                        initiated_by_me += 1;
                    } else {
                        initiated_by_them += 1;
                    }
                } else if msg.is_self != p.is_self && (0..MAX_REPLY_GAP_MS).contains(&gap_ms) {
                    let secs = gap_ms as f64 / 1000.0;
                    if msg.is_self {
                        my_gaps_secs.push(secs);
                    } else {
                        their_gaps_secs.push(secs);
                    }
                }
            }
        }
        prev = Some(msg);
    }

    ReplyRhythm {
        initiated_by_me,
        initiated_by_them,
        my_avg_reply_secs: mean(&my_gaps_secs),
        their_avg_reply_secs: mean(&their_gaps_secs),
        my_median_reply_secs: median(&mut my_gaps_secs),
        their_median_reply_secs: median(&mut their_gaps_secs),
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_intimacy_score(
    total_messages: u64,
    my_share: f64,
    active_days: u64,
    reply_rhythm: &ReplyRhythm,
    sentiment_mine: &SentimentSummary,
    sentiment_theirs: &SentimentSummary,
    rhythm_mine: &RhythmSummary,
    rhythm_theirs: &RhythmSummary,
) -> f64 {
    if total_messages == 0 {
        return 0.0;
    }

    // 1. Volume component (0..30): logarithmic saturation up to ~1000 messages.
    let volume_score = ((total_messages as f64 + 1.0).ln() / (1001.0_f64).ln()).min(1.0) * 30.0;

    // 2. Reciprocity / balance component (0..20): highest when my_share is close to 0.5.
    let balance = (1.0 - (my_share - 0.5).abs() * 2.0).clamp(0.0, 1.0);
    let balance_score = balance * 20.0;

    // 3. Active days consistency (0..20): saturates around 30 active days.
    let days_score = (active_days as f64 / 30.0).min(1.0) * 20.0;

    // 4. Reply responsiveness (0..15): faster average reply yields higher score.
    let avg_reply = match (
        reply_rhythm.my_avg_reply_secs,
        reply_rhythm.their_avg_reply_secs,
    ) {
        (Some(a), Some(b)) => Some((a + b) / 2.0),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let reply_score = match avg_reply {
        Some(secs) => {
            // <= 60s -> full 15, decays smoothly toward 0 around 3600s+
            let factor = (1.0 / (1.0 + (secs / 600.0))).clamp(0.0, 1.0);
            factor * 15.0
        }
        None => 5.0,
    };

    // 5. Emotional warmth & late-night closeness (0..15).
    let avg_sent = (sentiment_mine.avg_score + sentiment_theirs.avg_score) / 2.0;
    let sent_norm = ((avg_sent + 1.0) / 2.0).clamp(0.0, 1.0);
    let night_bonus = ((rhythm_mine.night_owl_index + rhythm_theirs.night_owl_index) / 2.0)
        .min(0.25)
        * 12.0; // up to 3 points
    let warmth_score = (sent_norm * 12.0 + night_bonus).min(15.0);

    round1((volume_score + balance_score + days_score + reply_score + warmth_score).clamp(0.0, 100.0))
}

fn build_user_insights(
    rhythm: &RhythmSummary,
    avg_len: f64,
    emoji_rate: f64,
    question_rate: f64,
    my_messages: u64,
) -> Vec<String> {
    let mut out = Vec::new();
    if my_messages == 0 {
        return out;
    }
    if rhythm.night_owl_index > 0.08 {
        out.push(format!(
            "夜猫子作息：凌晨 0-5 点的本人消息占 {:.0}%",
            rhythm.night_owl_index * 100.0
        ));
    }
    if avg_len > 0.0 && avg_len < 15.0 {
        out.push(format!("短句派：本人平均消息 {avg_len:.1} 字，沟通直接"));
    } else if avg_len > 40.0 {
        out.push(format!("长文型：本人平均消息 {avg_len:.1} 字，习惯成段表达"));
    }
    if question_rate > 0.12 {
        out.push(format!(
            "提问型沟通：{:.0}% 的消息带问号，偏信息收集/推进型",
            question_rate * 100.0
        ));
    }
    if emoji_rate > 0.08 {
        out.push(format!(
            "表情包高频：{:.0}% 的消息是表情，聊天氛围偏轻松",
            emoji_rate * 100.0
        ));
    }
    if let Some(wd) = rhythm.peak_weekday
        && usize::from(wd) < WEEKDAY_NAMES.len()
    {
        out.push(format!("{}是最活跃的一天", WEEKDAY_NAMES[usize::from(wd)]));
    }
    out
}

fn mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let sum: f64 = values.iter().sum();
    Some(round1(sum / values.len() as f64))
}

fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    let med = if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2.0
    };
    Some(round1(med))
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

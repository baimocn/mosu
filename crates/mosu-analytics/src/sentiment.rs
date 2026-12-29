//! Pure-offline Chinese sentiment scoring with lexicon matching, negation flipping,
//! and degree-adverb weighting (zero external API calls).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Coarse sentiment polarity label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SentimentLabel {
    Positive,
    Negative,
    Neutral,
}

/// Sentiment score and matched evidence for a single text snippet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SentimentScore {
    /// Normalized sentiment score in `[-1.0, 1.0]`.
    pub score: f64,
    /// Categorical label derived from [`Self::score`].
    pub label: SentimentLabel,
    /// Lexicon terms contributing positively (including negated negative terms).
    pub matched_pos: Vec<String>,
    /// Lexicon terms contributing negatively (including negated positive terms).
    pub matched_neg: Vec<String>,
}

/// Word frequency entry in a batch sentiment summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentimentWordCount {
    pub word: String,
    pub count: u64,
}

/// Aggregated sentiment distribution across multiple messages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SentimentSummary {
    pub avg_score: f64,
    pub positive: u64,
    pub negative: u64,
    pub neutral: u64,
    pub positive_rate: f64,
    pub negative_rate: f64,
    pub top_positive_words: Vec<SentimentWordCount>,
    pub top_negative_words: Vec<SentimentWordCount>,
}

const POS_THRESHOLD: f64 = 0.15;
const NEG_THRESHOLD: f64 = -0.15;
const NEGATION_FACTOR: f64 = -0.6;
const SMOOTHING: f64 = 0.5;

const POS_WORDS: &[&str] = &[
    "哈哈",
    "嘻嘻",
    "嘿嘿",
    "开心",
    "高兴",
    "快乐",
    "欢喜",
    "喜欢",
    "喜爱",
    "爱",
    "感谢",
    "谢谢",
    "多谢",
    "辛苦",
    "好的",
    "好吧",
    "可以",
    "不错",
    "很棒",
    "棒",
    "厉害",
    "优秀",
    "优异",
    "美好",
    "幸福",
    "温暖",
    "感动",
    "心动",
    "放心",
    "靠谱",
    "加油",
    "支持",
    "点赞",
    "赞成",
    "漂亮",
    "帅",
    "可爱",
    "么么哒",
    "么么",
    "亲亲",
    "抱抱",
    "想你",
    "思念",
    "珍惜",
    "幸运",
    "庆幸",
    "期待",
    "期望",
    "满意",
    "舒服",
    "轻松",
    "愉快",
    "热闹",
    "有意思",
    "有趣",
    "搞笑",
    "幽默",
    "惊喜",
    "圆满",
    "顺利",
    "成功",
    "成了",
    "成长",
    "进步",
    "收获",
    "努力",
    "认真",
    "用心",
    "体贴",
    "温柔",
    "善良",
    "友好",
    "和睦",
    "甜蜜",
    "甜",
    "安心",
    "安稳",
    "踏实",
    "给力",
    "强大",
    "牛逼",
    "牛",
    "精彩",
    "享受",
    "治愈",
    "放松",
    "清爽",
    "好吃",
    "好喝",
    "好看",
    "好玩",
    "同意",
    "答应",
    "愿意",
    "乐意",
    "省心",
    "贴心",
    "懂事",
    "领先",
    "高效",
    "稳定",
    "流畅",
    "清晰",
    "方便",
    "便捷",
    "实惠",
    "划算",
    "值得",
    "希望",
    "梦想",
    "目标",
    "赞",
    "完美",
    "绝了",
];

const NEG_WORDS: &[&str] = &[
    "不开心",
    "不高兴",
    "不想活",
    "对不起",
    "无所谓",
    "难过",
    "伤心",
    "悲伤",
    "烦躁",
    "烦死",
    "烦人",
    "烦闷",
    "烦",
    "生气",
    "气死",
    "气人",
    "愤怒",
    "讨厌",
    "嫌弃",
    "恨",
    "委屈",
    "难受",
    "痛苦",
    "失望",
    "绝望",
    "无奈",
    "焦虑",
    "担心",
    "害怕",
    "恐惧",
    "疲惫",
    "疲倦",
    "好累",
    "好困",
    "心累",
    "心塞",
    "累",
    "无聊",
    "孤独",
    "寂寞",
    "尴尬",
    "郁闷",
    "糟糕",
    "糟",
    "麻烦",
    "恶心",
    "垃圾",
    "有病",
    "傻",
    "蠢",
    "笨",
    "不想",
    "算了",
    "随便",
    "敷衍",
    "冷漠",
    "冷淡",
    "疏远",
    "矛盾",
    "吵架",
    "争吵",
    "冲突",
    "误会",
    "误解",
    "抱歉",
    "道歉",
    "遗憾",
    "后悔",
    "愧疚",
    "内疚",
    "压力",
    "崩溃",
    "想哭",
    "眼泪",
    "泪目",
    "哭",
    "伤感",
    "痛",
    "疼",
    "感冒",
    "发烧",
    "病",
    "挂科",
    "失败",
    "输",
    "缺钱",
    "穷",
    "加班",
    "熬夜",
    "倒霉",
    "惨",
    "凄凉",
    "沉重",
    "压抑",
    "窒息",
    "裂开",
    "毁灭",
    "过分",
    "坑人",
    "坑",
    "骗子",
    "骗",
    "虚伪",
    "狡猾",
    "自私",
    "崩",
    "差劲",
    "恶心",
];

const NEGATION_WORDS: &[&str] = &[
    "不怎么",
    "不太",
    "没有",
    "毫无",
    "未必",
    "并非",
    "不",
    "没",
    "别",
    "无",
    "非",
    "甭",
];

const DEGREE_WORDS: &[(&str, f64)] = &[
    ("非常", 2.0),
    ("特别", 1.6),
    ("真心", 1.5),
    ("真的", 1.3),
    ("有点", 0.7),
    ("稍微", 0.6),
    ("太", 1.8),
    ("超", 1.6),
    ("贼", 1.6),
    ("很", 1.5),
    ("好", 1.3),
    ("略", 0.7),
];

/// Scores a single text snippet using the built-in offline Chinese sentiment lexicon.
///
/// Rules:
/// - Matches longest lexicon terms first without overlapping character spans.
/// - If a negation word appears within the 4 characters immediately preceding a term,
///   its polarity is flipped and attenuated (`* -0.6`).
/// - If a degree adverb appears within the 3 characters immediately preceding a term,
///   its magnitude is scaled by the adverb's weight.
#[must_use]
pub fn score_text(text: &str) -> SentimentScore {
    if text.trim().is_empty() {
        return SentimentScore {
            score: 0.0,
            label: SentimentLabel::Neutral,
            matched_pos: Vec::new(),
            matched_neg: Vec::new(),
        };
    }

    let chars: Vec<char> = text.chars().collect();
    let mut consumed = vec![false; chars.len()];

    // Build combined lexicon sorted by character length descending (longest match wins).
    let mut lexicon: Vec<(Vec<char>, &str, bool)> =
        Vec::with_capacity(POS_WORDS.len() + NEG_WORDS.len());
    for &w in NEG_WORDS {
        lexicon.push((w.chars().collect(), w, false));
    }
    for &w in POS_WORDS {
        lexicon.push((w.chars().collect(), w, true));
    }
    lexicon.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.1.cmp(b.1)));

    let mut net_score = 0.0_f64;
    let mut abs_total = 0.0_f64;
    let mut matched_pos = Vec::new();
    let mut matched_neg = Vec::new();

    for (w_chars, word, is_pos) in &lexicon {
        let w_len = w_chars.len();
        if w_len == 0 || w_len > chars.len() {
            continue;
        }
        let mut pos = 0;
        while pos + w_len <= chars.len() {
            if !consumed[pos..pos + w_len].iter().any(|&c| c)
                && chars[pos..pos + w_len] == w_chars[..]
            {
                for flag in &mut consumed[pos..pos + w_len] {
                    *flag = true;
                }

                let neg_window: String = chars[pos.saturating_sub(4)..pos].iter().collect();
                let deg_window: String = chars[pos.saturating_sub(3)..pos].iter().collect();

                // Strip "非常" so its leading character "非" does not trigger negation.
                let neg_check_window = neg_window.replace("非常", "");
                let mut weight = 1.0_f64;
                let has_negation = NEGATION_WORDS
                    .iter()
                    .any(|&neg| neg_check_window.contains(neg));
                if has_negation {
                    weight = NEGATION_FACTOR;
                }

                let is_downtoner_neg = neg_window.contains("不太") || neg_window.contains("不怎么");
                for &(deg, factor) in DEGREE_WORDS {
                    if deg == "太" && is_downtoner_neg {
                        continue;
                    }
                    if deg_window.contains(deg) {
                        weight *= factor;
                        break;
                    }
                }

                let signed_contrib = if *is_pos { weight } else { -weight };
                net_score += signed_contrib;
                abs_total += signed_contrib.abs();

                if signed_contrib > 0.0 {
                    matched_pos.push((*word).to_string());
                } else if signed_contrib < 0.0 {
                    matched_neg.push((*word).to_string());
                }

                pos += w_len;
            } else {
                pos += 1;
            }
        }
    }

    if abs_total < 1e-9 {
        return SentimentScore {
            score: 0.0,
            label: SentimentLabel::Neutral,
            matched_pos,
            matched_neg,
        };
    }

    let raw_score = (net_score / (abs_total + SMOOTHING)).clamp(-1.0, 1.0);
    let score = (raw_score * 10_000.0).round() / 10_000.0;
    let label = if score > POS_THRESHOLD {
        SentimentLabel::Positive
    } else if score < NEG_THRESHOLD {
        SentimentLabel::Negative
    } else {
        SentimentLabel::Neutral
    };

    SentimentScore {
        score,
        label,
        matched_pos,
        matched_neg,
    }
}

/// Aggregates sentiment scores across an iterator of text messages.
#[must_use]
pub fn score_texts<'a>(texts: impl IntoIterator<Item = &'a str>) -> SentimentSummary {
    let mut positive = 0_u64;
    let mut negative = 0_u64;
    let mut neutral = 0_u64;
    let mut score_sum = 0.0_f64;
    let mut pos_counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut neg_counts: BTreeMap<String, u64> = BTreeMap::new();

    for text in texts {
        if text.trim().is_empty() {
            continue;
        }
        let res = score_text(text);
        score_sum += res.score;
        match res.label {
            SentimentLabel::Positive => positive += 1,
            SentimentLabel::Negative => negative += 1,
            SentimentLabel::Neutral => neutral += 1,
        }
        for w in res.matched_pos {
            *pos_counts.entry(w).or_insert(0) += 1;
        }
        for w in res.matched_neg {
            *neg_counts.entry(w).or_insert(0) += 1;
        }
    }

    let total = positive + negative + neutral;
    let avg_score = if total > 0 {
        round3(score_sum / total as f64)
    } else {
        0.0
    };
    let positive_rate = if total > 0 {
        round3(positive as f64 / total as f64)
    } else {
        0.0
    };
    let negative_rate = if total > 0 {
        round3(negative as f64 / total as f64)
    } else {
        0.0
    };

    SentimentSummary {
        avg_score,
        positive,
        negative,
        neutral,
        positive_rate,
        negative_rate,
        top_positive_words: top_n_words(pos_counts, 10),
        top_negative_words: top_n_words(neg_counts, 10),
    }
}

fn top_n_words(counts: BTreeMap<String, u64>, limit: usize) -> Vec<SentimentWordCount> {
    let mut items: Vec<SentimentWordCount> = counts
        .into_iter()
        .map(|(word, count)| SentimentWordCount { word, count })
        .collect();
    items.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.word.cmp(&b.word)));
    items.truncate(limit);
    items
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

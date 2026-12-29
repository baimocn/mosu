//! Personal corpus loading (JSONL) and offline character n-gram + BM25 style retriever.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use mosu_model::Result;
use serde::{Deserialize, Serialize};

/// Default upper bound (in Unicode scalar characters) for corpus samples.
pub const DEFAULT_CORPUS_MAX_CHARS: usize = 200;

/// Minimum character length for a corpus sample to be indexed as a style anchor.
pub const DEFAULT_CORPUS_MIN_CHARS: usize = 2;

const DEFAULT_BM25_K1: f64 = 1.5;
const DEFAULT_BM25_B: f64 = 0.75;

fn default_kind() -> String {
    "text".to_string()
}

/// A single personal utterance sample loaded from a JSONL corpus file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorpusSample {
    /// Utterance text content.
    pub text: String,
    /// Originating chat session name or identifier.
    #[serde(default)]
    pub session: String,
    /// Message kind (e.g. `"text"`). Non-text samples are filtered during loading.
    #[serde(default = "default_kind")]
    pub kind: String,
    /// Optional Unix timestamp (seconds or milliseconds).
    #[serde(default)]
    pub ts: Option<i64>,
    /// Optional human-readable time string.
    #[serde(default)]
    pub time: Option<String>,
    /// Optional inline emojis extracted from the utterance.
    #[serde(default)]
    pub emojis: Vec<String>,
    /// Optional precomputed text length.
    #[serde(default)]
    pub len: Option<usize>,
}

impl CorpusSample {
    /// Create a minimal text [`CorpusSample`] with the given text and session.
    pub fn new(text: impl Into<String>, session: impl Into<String>) -> Self {
        let text = text.into();
        let char_len = text.chars().count();
        Self {
            text,
            session: session.into(),
            kind: default_kind(),
            ts: None,
            time: None,
            emojis: Vec::new(),
            len: Some(char_len),
        }
    }

    /// Character count of the sample text.
    pub fn char_len(&self) -> usize {
        self.text.chars().count()
    }
}

/// Load personal corpus samples from a JSONL file using default length bounds (2..=200 chars).
///
/// Malformed JSON lines, blank lines, non-text records, and records outside the length
/// bounds are skipped gracefully.
pub fn load_corpus(path: impl AsRef<Path>) -> Result<Vec<CorpusSample>> {
    load_corpus_with_max_len(path, DEFAULT_CORPUS_MAX_CHARS)
}

/// Load personal corpus samples from a JSONL file with a custom maximum character length.
pub fn load_corpus_with_max_len(
    path: impl AsRef<Path>,
    max_chars: usize,
) -> Result<Vec<CorpusSample>> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut samples = Vec::new();
    for line in reader.lines() {
        let line = line?;
        if let Some(sample) = parse_corpus_line(&line, max_chars) {
            samples.push(sample);
        }
    }
    Ok(samples)
}

/// Parse personal corpus samples directly from JSONL text in memory.
pub fn load_corpus_from_str(content: &str) -> Vec<CorpusSample> {
    load_corpus_from_str_with_max_len(content, DEFAULT_CORPUS_MAX_CHARS)
}

/// Parse personal corpus samples from JSONL text with a custom maximum character length.
pub fn load_corpus_from_str_with_max_len(content: &str, max_chars: usize) -> Vec<CorpusSample> {
    content
        .lines()
        .filter_map(|line| parse_corpus_line(line, max_chars))
        .collect()
}

fn parse_corpus_line(line: &str, max_chars: usize) -> Option<CorpusSample> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut sample: CorpusSample = serde_json::from_str(trimmed).ok()?;
    if !sample.kind.is_empty() && sample.kind != "text" {
        return None;
    }
    sample.text = sample.text.trim().to_string();
    let char_len = sample.text.chars().count();
    if !(DEFAULT_CORPUS_MIN_CHARS..=max_chars).contains(&char_len) {
        return None;
    }
    sample.len = Some(char_len);
    Some(sample)
}

/// Offline style retriever combining character n-grams (for CJK) and ASCII word tokens
/// with Okapi BM25 ranking.
#[derive(Debug, Clone)]
pub struct StyleRetriever {
    samples: Vec<CorpusSample>,
    inverted_index: HashMap<String, Vec<(usize, usize)>>,
    doc_lens: Vec<usize>,
    avg_doc_len: f64,
    k1: f64,
    b: f64,
}

impl StyleRetriever {
    /// Build a new BM25 retriever from in-memory corpus samples.
    pub fn new(samples: Vec<CorpusSample>) -> Self {
        let mut inverted_index: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        let mut doc_lens = Vec::with_capacity(samples.len());
        let mut total_len: usize = 0;

        for (doc_id, sample) in samples.iter().enumerate() {
            let tokens = tokenize_for_bm25(&sample.text);
            doc_lens.push(tokens.len());
            total_len += tokens.len();

            let mut tf_map: HashMap<String, usize> = HashMap::new();
            for token in tokens {
                *tf_map.entry(token).or_insert(0) += 1;
            }
            for (term, tf) in tf_map {
                inverted_index.entry(term).or_default().push((doc_id, tf));
            }
        }

        let avg_doc_len = if samples.is_empty() {
            0.0
        } else {
            total_len as f64 / samples.len() as f64
        };

        Self {
            samples,
            inverted_index,
            doc_lens,
            avg_doc_len,
            k1: DEFAULT_BM25_K1,
            b: DEFAULT_BM25_B,
        }
    }

    /// Load a JSONL corpus file and build a [`StyleRetriever`].
    pub fn from_jsonl_file(path: impl AsRef<Path>) -> Result<Self> {
        let samples = load_corpus(path)?;
        Ok(Self::new(samples))
    }

    /// Build a [`StyleRetriever`] directly from JSONL text.
    pub fn from_jsonl_str(content: &str) -> Self {
        Self::new(load_corpus_from_str(content))
    }

    /// Number of indexed corpus samples.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Returns `true` if no corpus samples are indexed.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Access all indexed corpus samples.
    pub fn samples(&self) -> &[CorpusSample] {
        &self.samples
    }

    /// Retrieve top-`top_k` style anchor samples ranked by BM25 relevance.
    pub fn retrieve(&self, query: &str, top_k: usize) -> Vec<CorpusSample> {
        self.retrieve_scored(query, top_k)
            .into_iter()
            .map(|(_, sample)| sample)
            .collect()
    }

    /// Retrieve top-`top_k` style anchor samples together with their BM25 scores.
    pub fn retrieve_scored(&self, query: &str, top_k: usize) -> Vec<(f64, CorpusSample)> {
        if top_k == 0 || self.samples.is_empty() {
            return Vec::new();
        }
        let query_tokens = tokenize_for_bm25(query);
        if query_tokens.is_empty() {
            return Vec::new();
        }

        // Deduplicate query terms while tracking query-side frequency.
        let mut query_tf: HashMap<String, usize> = HashMap::new();
        for tok in query_tokens {
            *query_tf.entry(tok).or_insert(0) += 1;
        }

        let n = self.samples.len() as f64;
        let avg_dl = self.avg_doc_len.max(1.0);
        let mut scores: HashMap<usize, f64> = HashMap::new();

        for (term, qf) in query_tf {
            let Some(postings) = self.inverted_index.get(&term) else {
                continue;
            };
            let df = postings.len() as f64;
            // BM25+ style non-negative IDF so common terms in small corpora still score > 0.
            let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
            let q_weight = 1.0 + (qf as f64).ln();

            for &(doc_id, tf) in postings {
                let tf_f = tf as f64;
                let dl = self.doc_lens[doc_id] as f64;
                let denom = tf_f + self.k1 * (1.0 - self.b + self.b * (dl / avg_dl));
                let score = idf * ((tf_f * (self.k1 + 1.0)) / denom) * q_weight;
                *scores.entry(doc_id).or_insert(0.0) += score;
            }
        }

        let mut ranked: Vec<(usize, f64)> = scores.into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        ranked
            .into_iter()
            .take(top_k)
            .map(|(doc_id, score)| (score, self.samples[doc_id].clone()))
            .collect()
    }
}

/// Tokenize mixed Chinese/ASCII text into character bigrams (and unigrams for CJK)
/// plus lowercased ASCII alphanumeric words for offline BM25 retrieval.
pub(crate) fn tokenize_for_bm25(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cjk_run: Vec<char> = Vec::new();
    let mut ascii_run = String::new();

    let flush_cjk = |run: &mut Vec<char>, out: &mut Vec<String>| {
        if run.is_empty() {
            return;
        }
        if run.len() == 1 {
            if !is_cjk_stop_char(run[0]) {
                out.push(run[0].to_string());
            }
        } else {
            for win in run.windows(2) {
                let bg: String = win.iter().collect();
                out.push(bg);
            }
            // Add trigrams when available to reward longer phrase matches.
            for win in run.windows(3) {
                let tg: String = win.iter().collect();
                out.push(tg);
            }
        }
        run.clear();
    };

    let flush_ascii = |run: &mut String, out: &mut Vec<String>| {
        if !run.is_empty() {
            if run.len() >= 2 {
                out.push(run.to_ascii_lowercase());
            }
            run.clear();
        }
    };

    for ch in text.chars() {
        if is_cjk(ch) {
            flush_ascii(&mut ascii_run, &mut tokens);
            cjk_run.push(ch);
        } else if ch.is_ascii_alphanumeric() {
            flush_cjk(&mut cjk_run, &mut tokens);
            ascii_run.push(ch);
        } else {
            flush_cjk(&mut cjk_run, &mut tokens);
            flush_ascii(&mut ascii_run, &mut tokens);
        }
    }
    flush_cjk(&mut cjk_run, &mut tokens);
    flush_ascii(&mut ascii_run, &mut tokens);

    tokens
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
    )
}

fn is_cjk_stop_char(ch: char) -> bool {
    matches!(
        ch,
        '的' | '了'
            | '是'
            | '在'
            | '我'
            | '你'
            | '他'
            | '她'
            | '这'
            | '那'
            | '就'
            | '都'
            | '也'
            | '和'
            | '有'
            | '不'
            | '吧'
            | '啊'
            | '哦'
            | '呢'
            | '吗'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_jsonl() -> String {
        let rows = [
            r#"{"ts":1770000001,"time":"2026-02-01 10:00","session":"客户A","kind":"text","text":"这个报价多少钱","emojis":[],"len":7}"#,
            r#"{"ts":1770000002,"time":"2026-02-01 10:01","session":"客户A","kind":"text","text":"价格好说，看具体需求","emojis":[],"len":10}"#,
            r#"{"ts":1770000003,"time":"2026-02-01 10:02","session":"技术群","kind":"text","text":"部署到服务器上就行了","emojis":[],"len":10}"#,
            r#"{"ts":1770000004,"time":"2026-02-01 10:03","session":"技术群","kind":"text","text":"AI 模型接口要这么调","emojis":[],"len":11}"#,
            r#"{"ts":1770000005,"time":"2026-02-01 10:04","session":"吃饭群","kind":"text","text":"晚上吃啥","emojis":[],"len":4}"#,
            r#"{"ts":1770000006,"time":"2026-02-01 10:05","session":"图片","kind":"image","text":"[图片]","emojis":[],"len":4}"#,
            r#"{"ts":1770000007,"time":"2026-02-01 10:06","session":"短","kind":"text","text":"嗯","emojis":[],"len":1}"#,
            "not-valid-json",
        ];
        rows.join("\n")
    }

    #[test]
    fn load_corpus_filters_non_text_short_and_invalid_lines() {
        let dir = std::env::temp_dir().join(format!("mosu_bot_corpus_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("corpus.jsonl");
        std::fs::write(&path, sample_jsonl()).unwrap();

        let samples = load_corpus(&path).unwrap();
        assert_eq!(samples.len(), 5);
        assert_eq!(samples[0].text, "这个报价多少钱");
        assert_eq!(samples[0].session, "客户A");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retriever_ranks_relevant_samples_first() {
        let retriever = StyleRetriever::from_jsonl_str(&sample_jsonl());
        assert_eq!(retriever.len(), 5);

        let hits = retriever.retrieve("服务器怎么部署代码", 3);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].text, "部署到服务器上就行了");

        let ai_hits = retriever.retrieve("怎么调 AI 接口", 3);
        assert!(!ai_hits.is_empty());
        assert_eq!(ai_hits[0].text, "AI 模型接口要这么调");

        let empty_hits = retriever.retrieve("完全无关的火星旅行", 3);
        assert!(empty_hits.is_empty());
    }

    #[test]
    fn retriever_bm25_scores_are_descending() {
        let retriever = StyleRetriever::new(vec![
            CorpusSample::new("明天要去图书馆看书", "同学"),
            CorpusSample::new("明天去图书馆自习吗，早点去图书馆占座", "同学"),
            CorpusSample::new("晚上去食堂吃饭", "同学"),
        ]);
        let scored = retriever.retrieve_scored("明天去图书馆", 3);
        assert_eq!(scored.len(), 2);
        assert!(scored[0].0 >= scored[1].0);
        assert!(scored[0].1.text.contains("图书馆"));
    }
}

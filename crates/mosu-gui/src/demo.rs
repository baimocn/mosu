//! Structure-preserving equal-length demo redaction layer (`MOSU_DEMO=1`).
//!
//! When demo mode is active (via `MOSU_DEMO=1` or the in-app toggle), names,
//! group titles, filesystem paths, and message contents are deterministically
//! masked while preserving character count, script class, punctuation, and
//! `[表情]` tags so screenshots retain the structure of a conversation.

const CJK_SURNAMES: &[char] = &[
    '陈', '林', '周', '吴', '郑', '王', '冯', '沈', '韩', '杨', '朱', '秦', '许', '何', '吕', '施',
];
const CJK_GIVEN: &[char] = &[
    '明', '远', '安', '宁', '清', '风', '星', '辰', '云', '川', '知', '行', '思', '源', '景', '然',
    '初', '白', '青', '禾', '岚', '舟', '沐', '言',
];
const CJK_CONTENT_POOL: &[char] = &[
    '今', '天', '项', '目', '进', '度', '方', '案', '讨', '论', '已', '经', '确', '认', '稍', '后',
    '同', '步', '文', '档', '测', '试', '结', '果', '稳', '定', '可', '以', '继', '续', '推', '进',
];

/// Returns `true` when `MOSU_DEMO` is set to a truthy value (`1`, `true`, `yes`).
#[must_use]
pub fn is_demo_env_enabled() -> bool {
    std::env::var("MOSU_DEMO")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

/// Masks a contact or group display name while preserving exact character length.
#[must_use]
pub fn mask_name(raw: &str, enabled: bool) -> String {
    if !enabled || raw.is_empty() {
        return raw.to_string();
    }
    let seed = fnv1a_hash(raw.as_bytes());
    let mut out = String::with_capacity(raw.len());
    for (idx, ch) in raw.chars().enumerate() {
        let masked = mask_char_for_name(ch, seed, idx);
        out.push(masked);
    }
    out
}

/// Masks a filesystem path while preserving separators, drive prefixes, and file extensions.
#[must_use]
pub fn mask_path(raw: &str, enabled: bool) -> String {
    if !enabled || raw.is_empty() {
        return raw.to_string();
    }
    let seed = fnv1a_hash(raw.as_bytes());
    let sep = if raw.contains('\\') && !raw.contains('/') {
        '\\'
    } else {
        '/'
    };
    let segments: Vec<&str> = raw.split(sep).collect();
    let total = segments.len();
    let masked_segments: Vec<String> = segments
        .into_iter()
        .enumerate()
        .map(|(seg_idx, seg)| {
            if seg.is_empty() || seg == "." || seg == ".." || seg == "~" {
                return seg.to_string();
            }
            // Preserve Windows drive prefix such as "C:"
            if seg_idx == 0 && seg.len() == 2 && seg.ends_with(':') {
                return seg.to_string();
            }
            let is_last = seg_idx + 1 == total;
            if is_last
                && let Some((stem, ext)) = seg.rsplit_once('.')
                && !stem.is_empty()
                && matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "db" | "json"
                        | "jpg"
                        | "png"
                        | "mp4"
                        | "csv"
                        | "md"
                        | "html"
                        | "txt"
                        | "sqlite"
                )
            {
                let masked_stem = mask_segment_equal_len(stem, seed ^ (seg_idx as u64));
                return format!("{masked_stem}.{ext}");
            }
            mask_segment_equal_len(seg, seed ^ (seg_idx as u64))
        })
        .collect();
    masked_segments.join(&sep.to_string())
}

/// Masks chat message content while preserving exact character count, punctuation,
/// whitespace, and `[表情]` tags.
#[must_use]
pub fn mask_content(raw: &str, enabled: bool) -> String {
    if !enabled || raw.is_empty() {
        return raw.to_string();
    }
    let seed = fnv1a_hash(raw.as_bytes());
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        // Preserve bracketed WeChat/QQ tags like [图片], [旺柴]
        if ch == '['
            && let Some(rel_end) = chars[i + 1..].iter().take(9).position(|&c| c == ']')
            && rel_end > 0
            && rel_end <= 8
            && matches!(
                chars[i + 1..=i + rel_end]
                    .iter()
                    .collect::<String>()
                    .as_str(),
                "旺柴"
                    | "礼物"
                    | "图片"
                    | "语音"
                    | "表情"
                    | "视频"
                    | "文件"
                    | "微笑"
                    | "笑脸"
                    | "捂脸"
                    | "爱心"
                    | "赞"
                    | "偷笑"
            )
        {
            for &tag_ch in &chars[i..=i + 1 + rel_end] {
                out.push(tag_ch);
            }
            i += rel_end + 2;
            continue;
        }

        let masked = if is_cjk(ch) {
            let pick = ((seed.wrapping_add((i as u64).wrapping_mul(31))) as usize)
                % CJK_CONTENT_POOL.len();
            CJK_CONTENT_POOL[pick]
        } else if ch.is_ascii_uppercase() {
            let offset = ((seed.wrapping_add(i as u64)) % 26) as u8;
            (b'A' + offset) as char
        } else if ch.is_ascii_lowercase() {
            let offset = ((seed.wrapping_add(i as u64)) % 26) as u8;
            (b'a' + offset) as char
        } else if ch.is_ascii_digit() {
            let offset = ((seed.wrapping_add((i as u64).wrapping_mul(7))) % 10) as u8;
            (b'0' + offset) as char
        } else if ch.is_alphanumeric() {
            '•'
        } else {
            ch
        };
        out.push(masked);
        i += 1;
    }

    out
}

fn mask_char_for_name(ch: char, seed: u64, idx: usize) -> char {
    if is_cjk(ch) {
        if idx == 0 {
            CJK_SURNAMES[(seed as usize) % CJK_SURNAMES.len()]
        } else {
            let pick =
                ((seed.wrapping_add((idx as u64).wrapping_mul(17))) as usize) % CJK_GIVEN.len();
            CJK_GIVEN[pick]
        }
    } else if ch.is_ascii_uppercase() {
        let offset = ((seed.wrapping_add(idx as u64)) % 26) as u8;
        (b'A' + offset) as char
    } else if ch.is_ascii_lowercase() {
        let offset = ((seed.wrapping_add(idx as u64)) % 26) as u8;
        (b'a' + offset) as char
    } else if ch.is_ascii_digit() {
        let offset = ((seed.wrapping_add((idx as u64).wrapping_mul(3))) % 10) as u8;
        (b'0' + offset) as char
    } else if ch.is_alphanumeric() {
        '•'
    } else {
        ch
    }
}

fn mask_segment_equal_len(seg: &str, seed: u64) -> String {
    seg.chars()
        .enumerate()
        .map(|(i, ch)| {
            if is_cjk(ch) {
                CJK_GIVEN[((seed.wrapping_add(i as u64)) as usize) % CJK_GIVEN.len()]
            } else if ch.is_ascii_uppercase() {
                (b'A' + ((seed.wrapping_add(i as u64)) % 26) as u8) as char
            } else if ch.is_ascii_lowercase() {
                (b'a' + ((seed.wrapping_add(i as u64)) % 26) as u8) as char
            } else if ch.is_ascii_digit() {
                (b'0' + ((seed.wrapping_add(i as u64)) % 10) as u8) as char
            } else if ch.is_alphanumeric() {
                '•'
            } else {
                ch
            }
        })
        .collect()
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
    )
}

fn fnv1a_hash(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// A configuration must remain parseable JSON. Only its user-specific path
/// is replaced. Free-form output always goes through the text redactor.
pub(crate) enum Clipboard<'a> {
    Text(&'a str),
    McpConfig,
}

pub(crate) fn mcp_config(enabled: bool) -> String {
    if enabled {
        crate::backend::mcp_config_snippet("<本地归档目录>")
    } else {
        crate::backend::mcp_config_snippet(&crate::backend::mosu_home().display().to_string())
    }
}

pub(crate) fn copy(payload: Clipboard<'_>, enabled: bool) -> iced::Task<crate::Message> {
    let text = match payload {
        Clipboard::Text(value) => mask_content(value, enabled),
        Clipboard::McpConfig => mcp_config(enabled),
    };
    iced::clipboard::write(text)
}

/// Stable local label, used only to keep exported file and session names distinct.
pub(crate) fn pseudonym(value: &str) -> u64 {
    fnv1a_hash(value.as_bytes())
}

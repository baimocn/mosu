//! WeChat 4.x message payload parser: zstd decompression, lightweight protobuf wire
//! decoding, XML extraction, and normalization into `mosu_model` types.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::OnceLock;

use mosu_model::{MediaKind, MediaRef, MessageKind};
use regex::Regex;

/// Standard zstd frame magic bytes (`28 B5 2F FD`).
pub const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

/// Maximum decompressed payload size (8 MiB) to guard against malformed frames.
const MAX_DECOMPRESS_BYTES: u64 = 8 * 1024 * 1024;

/// WeChat real message types (`local_type & 0xFFFF_FFFF`).
pub const T_TEXT: u32 = 1;
pub const T_IMAGE: u32 = 3;
pub const T_VOICE: u32 = 34;
pub const T_VIDEO: u32 = 43;
pub const T_EMOJI: u32 = 47;
pub const T_APPMSG: u32 = 49;
pub const T_SYS: u32 = 10000;

/// Single decoded protobuf wire value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PbValue {
    Varint(u64),
    Bytes(Vec<u8>),
    Fixed32([u8; 4]),
    Fixed64([u8; 8]),
}

impl PbValue {
    /// Returns the underlying byte slice if this value is length-delimited.
    #[must_use]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(b) => Some(b.as_slice()),
            _ => None,
        }
    }

    /// Returns the underlying integer if this value is a varint.
    #[must_use]
    pub const fn as_varint(&self) -> Option<u64> {
        match self {
            Self::Varint(v) => Some(*v),
            _ => None,
        }
    }
}

/// Extracted media locator fields from WeChat 4.x `packed_info_data`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackedInfo {
    pub img_md5: Option<String>,
    pub video_id: Option<String>,
    pub voice_text: Option<String>,
    pub file_md5: Option<String>,
}

/// Detailed result of parsing a WeChat message row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMessage {
    pub kind: MessageKind,
    pub text: String,
    pub media: Option<MediaRef>,
    /// Extracted group-chat sender prefix (e.g., `wxid_abc`) when the raw payload
    /// started with `wxid_abc:\n`.
    pub sender_prefix: Option<String>,
}

/// Decompresses `blob` if it begins with [`ZSTD_MAGIC`]; otherwise returns a copy of `blob`.
///
/// Returns `None` if `blob` starts with [`ZSTD_MAGIC`] but zstd decoding fails.
#[must_use]
pub fn decompress(blob: &[u8]) -> Option<Vec<u8>> {
    if blob.len() < 4 || blob[..4] != ZSTD_MAGIC {
        return Some(blob.to_vec());
    }
    let decoder = zstd::stream::Decoder::new(blob).ok()?;
    let mut out = Vec::new();
    decoder
        .take(MAX_DECOMPRESS_BYTES)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

fn read_varint(data: &[u8], pos: &mut usize) -> Option<u64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    loop {
        let &byte = data.get(*pos)?;
        *pos += 1;
        result |= u64::from(byte & 0x7F) << shift;
        if (byte & 0x80) == 0 {
            return Some(result);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

/// Lightweight protobuf wire-format decoder returning `{field_number: [PbValue]}`.
///
/// Stops gracefully on truncated input or unknown wire types.
#[must_use]
pub fn parse_pb(data: &[u8]) -> BTreeMap<u32, Vec<PbValue>> {
    let mut out: BTreeMap<u32, Vec<PbValue>> = BTreeMap::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let Some(key) = read_varint(data, &mut pos) else {
            break;
        };
        let field_no = (key >> 3) as u32;
        let wire_type = (key & 7) as u8;
        match wire_type {
            0 => {
                let Some(v) = read_varint(data, &mut pos) else {
                    break;
                };
                out.entry(field_no).or_default().push(PbValue::Varint(v));
            }
            1 => {
                if pos.saturating_add(8) > data.len() {
                    break;
                }
                let mut arr = [0u8; 8];
                arr.copy_from_slice(&data[pos..pos + 8]);
                pos += 8;
                out.entry(field_no).or_default().push(PbValue::Fixed64(arr));
            }
            2 => {
                let Some(len) = read_varint(data, &mut pos) else {
                    break;
                };
                let Ok(len_usize) = usize::try_from(len) else {
                    break;
                };
                if pos.saturating_add(len_usize) > data.len() {
                    break;
                }
                let slice = data[pos..pos + len_usize].to_vec();
                pos += len_usize;
                out.entry(field_no).or_default().push(PbValue::Bytes(slice));
            }
            5 => {
                if pos.saturating_add(4) > data.len() {
                    break;
                }
                let mut arr = [0u8; 4];
                arr.copy_from_slice(&data[pos..pos + 4]);
                pos += 4;
                out.entry(field_no).or_default().push(PbValue::Fixed32(arr));
            }
            _ => break,
        }
    }
    out
}

fn is_hex32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn pb_sub_bytes(top: &BTreeMap<u32, Vec<PbValue>>, field: u32, sub_field: u32) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let Some(items) = top.get(&field) else {
        return out;
    };
    for item in items {
        let Some(raw) = item.as_bytes() else {
            continue;
        };
        let sub = parse_pb(raw);
        if let Some(sub_items) = sub.get(&sub_field) {
            for s in sub_items {
                if let Some(bytes) = s.as_bytes()
                    && !bytes.is_empty()
                {
                    out.push(bytes.to_vec());
                }
            }
        }
    }
    out
}

/// Extracts media locators and voice transcripts from WeChat 4.x `packed_info_data`.
#[must_use]
pub fn parse_packed(blob: &[u8]) -> PackedInfo {
    if blob.is_empty() {
        return PackedInfo::default();
    }
    let top = parse_pb(blob);
    let mut info = PackedInfo::default();

    // Image: field 3 -> field 4 (32-char hex MD5)
    for bytes in pb_sub_bytes(&top, 3, 4) {
        if let Ok(s) = std::str::from_utf8(&bytes)
            && is_hex32(s)
        {
            info.img_md5 = Some(s.to_ascii_lowercase());
            break;
        }
    }

    // Video: field 4 -> field 8 (32-char ASCII video id)
    for bytes in pb_sub_bytes(&top, 4, 8) {
        if bytes.len() == 32
            && bytes.is_ascii()
            && let Ok(s) = std::str::from_utf8(&bytes)
        {
            info.video_id = Some(s.to_string());
            break;
        }
    }

    // Voice-to-text transcript: field 5 -> field 2 (UTF-8)
    for bytes in pb_sub_bytes(&top, 5, 2) {
        let txt = String::from_utf8_lossy(&bytes).trim().to_string();
        if !txt.is_empty() {
            info.voice_text = Some(txt);
            break;
        }
    }

    // File MD5 fallback: field 3 -> field 1
    if info.img_md5.is_none() {
        for bytes in pb_sub_bytes(&top, 3, 1) {
            if let Ok(s) = std::str::from_utf8(&bytes)
                && is_hex32(s)
            {
                info.file_md5 = Some(s.to_ascii_lowercase());
                break;
            }
        }
    }

    info
}

fn sender_prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([^\r\n:]{1,64}):\r?\n").expect("valid sender prefix regex"))
}

/// Splits a group-chat sender prefix (`wxid_xxx:\n<body>`) into `(Some(sender), body)`.
///
/// Ignores URL schemes like `http://` or `https://`.
#[must_use]
pub fn split_sender_prefix(text: &str) -> (Option<String>, &str) {
    if !text.contains('\n') {
        return (None, text);
    }
    if let Some(caps) = sender_prefix_re().captures(text)
        && let (Some(full), Some(sender)) = (caps.get(0), caps.get(1))
    {
        let prefix = sender.as_str();
        let lower = prefix.trim_start().to_ascii_lowercase();
        if !lower.starts_with("http") && !prefix.trim().is_empty() {
            return (Some(prefix.to_string()), &text[full.end()..]);
        }
    }
    (None, text)
}

/// Strips the group-chat sender prefix if present.
#[must_use]
pub fn strip_sender_prefix(text: &str) -> &str {
    split_sender_prefix(text).1
}

/// Decodes common XML character entities and strips surrounding CDATA markers.
#[must_use]
pub fn unescape_xml(s: &str) -> String {
    let trimmed = s.trim();
    let inner = trimmed
        .strip_prefix("<![CDATA[")
        .and_then(|v| v.strip_suffix("]]>"))
        .unwrap_or(trimmed);
    let decoded = inner
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    decode_numeric_entities(&decoded)
}

fn decode_numeric_entities(s: &str) -> String {
    static HEX_RE: OnceLock<Regex> = OnceLock::new();
    static DEC_RE: OnceLock<Regex> = OnceLock::new();
    let hex_re = HEX_RE.get_or_init(|| Regex::new(r"&#x([0-9A-Fa-f]{1,8});").expect("hex entity"));
    let dec_re = DEC_RE.get_or_init(|| Regex::new(r"&#([0-9]{1,10});").expect("dec entity"));
    let with_hex = hex_re.replace_all(s, |caps: &regex::Captures<'_>| {
        u32::from_str_radix(&caps[1], 16)
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string())
            .unwrap_or_default()
    });
    dec_re
        .replace_all(&with_hex, |caps: &regex::Captures<'_>| {
            caps[1]
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_default()
        })
        .into_owned()
}

/// Extracts the inner text of the first `<tag ...>...</tag>` element.
#[must_use]
pub fn xml_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open_prefix = format!("<{tag}");
    let close_tag = format!("</{tag}>");
    let mut search_start = 0usize;
    while let Some(rel_start) = xml[search_start..].find(&open_prefix) {
        let abs_start = search_start + rel_start;
        let after_name = abs_start + open_prefix.len();
        let next_byte = xml.as_bytes().get(after_name).copied();
        if !matches!(next_byte, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/')) {
            search_start = after_name;
            continue;
        }
        let open_end = xml[after_name..].find('>')? + after_name;
        if xml.as_bytes().get(open_end.saturating_sub(1)) == Some(&b'/') {
            // Self-closing tag `<tag/>` has empty text.
            return None;
        }
        let content_start = open_end + 1;
        let content_end = xml[content_start..].find(&close_tag)? + content_start;
        return Some(unescape_xml(&xml[content_start..content_end]));
    }
    None
}

/// Extracts an attribute value from the first `<tag ... attr="...">` occurrence.
#[must_use]
pub fn xml_attr(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let open_prefix = format!("<{tag}");
    let mut search_start = 0usize;
    while let Some(rel_start) = xml[search_start..].find(&open_prefix) {
        let abs_start = search_start + rel_start;
        let after_name = abs_start + open_prefix.len();
        let next_byte = xml.as_bytes().get(after_name).copied();
        if !matches!(next_byte, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/')) {
            search_start = after_name;
            continue;
        }
        let open_end = xml[after_name..].find('>')? + after_name;
        let tag_header = &xml[after_name..open_end];
        for quote in ['"', '\''] {
            let needle = format!("{attr}={quote}");
            if let Some(attr_pos) = tag_header.find(&needle) {
                // Ensure attribute name boundary (preceded by whitespace or start).
                let valid_boundary =
                    attr_pos == 0 || tag_header.as_bytes()[attr_pos - 1].is_ascii_whitespace();
                if !valid_boundary {
                    continue;
                }
                let val_start = attr_pos + needle.len();
                if let Some(val_end) = tag_header[val_start..].find(quote) {
                    return Some(unescape_xml(&tag_header[val_start..val_start + val_end]));
                }
            }
        }
        search_start = open_end + 1;
    }
    None
}

fn tag_strip_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<[^>]+>").expect("valid tag strip regex"))
}

fn whitespace_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").expect("valid whitespace regex"))
}

/// Compacts non-text XML payloads into a human-readable summary without leaking raw tags.
#[must_use]
pub fn readable_from_xml(xml: &str) -> String {
    let s = xml.trim();
    if s.is_empty() {
        return "[不支持的消息]".to_string();
    }
    if s.starts_with("<voipmsg") {
        if let Some(inner) = xml_tag_text(s, "msg") {
            let trimmed = inner.trim();
            if !trimmed.is_empty() {
                return format!("[通话] {trimmed}");
            }
        }
        return "[通话]".to_string();
    }
    if s.starts_with("<?xml") || s.starts_with("<msg") {
        if let Some(poi) = xml_attr(s, "location", "poiname").filter(|v| !v.trim().is_empty()) {
            return format!("[位置] {}", poi.trim());
        }
        if let Some(label) = xml_attr(s, "location", "label").filter(|v| !v.trim().is_empty()) {
            return format!("[位置] {}", label.trim());
        }
        if s.contains("<location") {
            return "[位置]".to_string();
        }
    }
    // Structured non-text payloads must never leak their raw tags into the UI.
    if s.contains("<img") {
        let stripped = tag_strip_re().replace_all(s, "");
        let collapsed = whitespace_re().replace_all(&stripped, " ");
        let trimmed = collapsed.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
        return "[图片]".to_string();
    }
    if s.contains("<emoji") {
        return "[表情]".to_string();
    }
    if s.contains("<voicemsg") {
        return "[语音]".to_string();
    }
    if s.contains("<videomsg") {
        return "[视频]".to_string();
    }
    if s.contains("<appmsg") {
        return summarize_appmsg(s, 0);
    }
    let stripped = tag_strip_re().replace_all(s, " ");
    let collapsed = whitespace_re().replace_all(&stripped, " ");
    let trimmed = collapsed.trim();
    if !trimmed.is_empty() && !trimmed.starts_with("?xml") {
        return trimmed.chars().take(200).collect();
    }
    "[不支持的消息]".to_string()
}

/// Collapses whitespace and truncates to at most `max_chars` characters.
fn collapse_text(text: &str, max_chars: usize) -> String {
    let collapsed = whitespace_re().replace_all(text.trim(), " ");
    collapsed.trim().chars().take(max_chars).collect()
}

/// Converts the `<content>` payload of a quoted message into a human-readable preview.
///
/// WeChat nests the original message as another XML document inside `<refermsg>`, and the
/// payload may itself be a quote. Recursion is bounded to avoid pathological payloads.
#[must_use]
pub fn summarize_refer_content(content: &str, depth: usize) -> String {
    if depth > 4 {
        return "[嵌套引用]".to_string();
    }
    let (_, body) = split_sender_prefix(content);
    let s = body.trim();
    if s.is_empty() {
        return String::new();
    }
    if !s.contains('<') {
        return collapse_text(s, 500);
    }
    if s.contains("<appmsg") {
        return summarize_appmsg(s, depth + 1);
    }
    if s.contains("<img") {
        return "[图片]".to_string();
    }
    if s.contains("<emoji") {
        return "[表情]".to_string();
    }
    if s.contains("<voicemsg") {
        return "[语音]".to_string();
    }
    if s.contains("<videomsg") {
        return "[视频]".to_string();
    }
    if s.contains("<location") {
        return readable_from_xml(s);
    }
    if let Some(text) = xml_tag_text(s, "msg") {
        let plain = collapse_text(&text, 500);
        if !plain.is_empty() && !plain.contains('<') {
            return plain;
        }
    }
    collapse_text(&readable_from_xml(s), 500)
}

/// Returns a placeholder for a quoted message whose `<content>` is empty but whose
/// `<type>` identifies a known media kind.
fn refer_type_placeholder(refer_type: Option<u32>) -> &'static str {
    match refer_type {
        Some(3) => "[图片]",
        Some(34) => "[语音]",
        Some(42) => "[名片]",
        Some(43) => "[视频]",
        Some(47) => "[表情]",
        Some(48) => "[位置]",
        Some(49) => "[链接]",
        Some(50) => "[通话]",
        _ => "",
    }
}

/// Reads a `<refermsg>` block and produces `(sender, preview)` without leaking XML.
fn quote_refer_preview(refer_section: &str, depth: usize) -> (String, String) {
    let sender = xml_tag_text(refer_section, "displayname")
        .filter(|s| !s.trim().is_empty())
        .or_else(|| xml_tag_text(refer_section, "chatusr").filter(|s| !s.trim().is_empty()))
        .unwrap_or_default();
    let refer_type = xml_tag_text(refer_section, "type").and_then(|s| s.trim().parse::<u32>().ok());
    let raw = xml_tag_text(refer_section, "content").unwrap_or_default();
    let mut preview = summarize_refer_content(&raw, depth + 1);
    if preview.is_empty() {
        preview = refer_type_placeholder(refer_type).to_string();
    }
    (sender, collapse_text(&preview, 500))
}

/// Produces a short human summary of an `<appmsg>` payload, recursively handling quotes.
#[must_use]
pub fn summarize_appmsg(xml: &str, depth: usize) -> String {
    if depth > 4 {
        return "[嵌套引用]".to_string();
    }
    let app_section = xml
        .find("<appmsg")
        .and_then(|start| {
            xml[start..]
                .rfind("</appmsg>")
                .map(|end| &xml[start..start + end + 9])
        })
        .unwrap_or(xml);
    let title = xml_tag_text(app_section, "title")
        .filter(|s| !s.trim().is_empty())
        .or_else(|| xml_attr(app_section, "appmsg", "title"));
    let app_type = xml_tag_text(app_section, "type")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);

    if app_type == 57 || app_section.contains("<refermsg>") {
        let reply = collapse_text(title.as_deref().unwrap_or("[引用消息]"), 300);
        let refer_section = app_section
            .find("<refermsg>")
            .and_then(|s| {
                app_section[s..]
                    .find("</refermsg>")
                    .map(|e| &app_section[s..s + e + 11])
            })
            .unwrap_or("");
        let (sender, preview) = quote_refer_preview(refer_section, depth);
        if preview.is_empty() {
            return reply;
        }
        if sender.is_empty() {
            return format!("{reply} > {preview}");
        }
        return format!("{reply} > {sender}: {preview}");
    }
    if app_type == 6 {
        let filename = xml_tag_text(app_section, "filename")
            .filter(|s| !s.is_empty())
            .or(title)
            .unwrap_or_else(|| "未知文件".to_string());
        return format!("[文件] {filename}");
    }
    if app_type == 19 {
        return format!(
            "[聊天记录] {}",
            title.unwrap_or_else(|| "聊天记录".to_string())
        );
    }
    let label = match app_type {
        5 => "[链接]",
        33 | 36 => "[小程序]",
        51 | 4 => "[视频号]",
        2000 => "[转账]",
        2001 => "[红包]",
        63 => "[直播]",
        _ => "",
    };
    if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
        if label.is_empty() {
            return collapse_text(&t, 300);
        }
        return format!("{} {}", label, collapse_text(&t, 300));
    }
    // Never recurse back into readable_from_xml here: it would call
    // summarize_appmsg again for a title-less <appmsg> and blow the stack.
    let stripped = tag_strip_re().replace_all(app_section, " ");
    let text = collapse_text(&stripped, 200);
    if text.is_empty() || text.starts_with("?xml") {
        "[不支持的消息]".to_string()
    } else {
        text
    }
}

/// Parses a WeChat message row `(local_type, content_bytes, packed_info)` into
/// `(MessageKind, readable_text, Option<MediaRef>)`.
#[must_use]
pub fn parse_message(
    local_type: i64,
    content_bytes: &[u8],
    packed_info: Option<&[u8]>,
) -> (MessageKind, String, Option<MediaRef>) {
    let parsed = parse_message_detail(local_type, content_bytes, packed_info);
    (parsed.kind, parsed.text, parsed.media)
}

/// Parses a WeChat message row into [`ParsedMessage`], preserving any group-chat sender prefix.
#[must_use]
pub fn parse_message_detail(
    local_type: i64,
    content_bytes: &[u8],
    packed_info: Option<&[u8]>,
) -> ParsedMessage {
    let real_type = (local_type as u64 & 0xFFFF_FFFF) as u32;
    let pinfo = packed_info.map(parse_packed).unwrap_or_default();

    let decompressed = decompress(content_bytes);
    let raw_str = match decompressed {
        Some(ref bytes) => String::from_utf8_lossy(bytes).into_owned(),
        None => String::from_utf8_lossy(content_bytes).into_owned(),
    };
    let (sender_prefix, body_str) = split_sender_prefix(&raw_str);

    match real_type {
        T_TEXT => ParsedMessage {
            kind: MessageKind::Text,
            text: body_str.to_string(),
            media: None,
            sender_prefix,
        },
        T_IMAGE => {
            let md5 = pinfo
                .img_md5
                .or_else(|| xml_attr(body_str, "img", "md5").map(|s| s.to_ascii_lowercase()));
            let size_bytes =
                xml_attr(body_str, "img", "length").and_then(|s| s.parse::<u64>().ok());
            let mut media = MediaRef::new(MediaKind::Image);
            if let Some(m) = md5 {
                media = media.with_md5(m);
            }
            if let Some(sz) = size_bytes {
                media = media.with_size_bytes(sz);
            }
            ParsedMessage {
                kind: MessageKind::Image,
                text: "[图片]".to_string(),
                media: Some(media),
                sender_prefix,
            }
        }
        T_VOICE => {
            let voice_ms = xml_attr(body_str, "voicemsg", "voicelength")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let text = if let Some(vt) = pinfo.voice_text {
                vt
            } else if voice_ms > 0 {
                let secs = (voice_ms + 500) / 1000;
                format!("[语音 {secs}s]")
            } else {
                "[语音]".to_string()
            };
            let media = MediaRef::new(MediaKind::Voice);
            ParsedMessage {
                kind: MessageKind::Voice,
                text,
                media: Some(media),
                sender_prefix,
            }
        }
        T_VIDEO => {
            let video_id = pinfo
                .video_id
                .or_else(|| xml_attr(body_str, "videomsg", "md5"));
            let size_bytes =
                xml_attr(body_str, "videomsg", "length").and_then(|s| s.parse::<u64>().ok());
            let mut media = MediaRef::new(MediaKind::Video);
            if let Some(id) = video_id {
                media = media.with_md5(id);
            }
            if let Some(sz) = size_bytes {
                media = media.with_size_bytes(sz);
            }
            let play_sec = xml_attr(body_str, "videomsg", "playlength")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let text = if play_sec > 0 {
                format!("[视频 {play_sec}s]")
            } else {
                "[视频]".to_string()
            };
            ParsedMessage {
                kind: MessageKind::Video,
                text,
                media: Some(media),
                sender_prefix,
            }
        }
        T_EMOJI => {
            let md5 = xml_attr(body_str, "emoji", "md5").map(|s| s.to_ascii_lowercase());
            let size_bytes = xml_attr(body_str, "emoji", "len").and_then(|s| s.parse::<u64>().ok());
            let mut media = MediaRef::new(MediaKind::Emoticon);
            if let Some(m) = md5 {
                media = media.with_md5(m);
            }
            if let Some(sz) = size_bytes {
                media = media.with_size_bytes(sz);
            }
            ParsedMessage {
                kind: MessageKind::Emoticon,
                text: "[表情]".to_string(),
                media: Some(media),
                sender_prefix,
            }
        }
        T_APPMSG => parse_appmsg(body_str, &pinfo, sender_prefix),
        // Audio/video call record. The useful text lives in <voipmsg><msg>.
        50 => {
            let text = readable_from_xml(body_str);
            ParsedMessage {
                kind: MessageKind::System,
                text: if text == "[不支持的消息]" {
                    "[通话]".to_string()
                } else {
                    text
                },
                media: None,
                sender_prefix,
            }
        }
        // Location share.
        48 => ParsedMessage {
            kind: MessageKind::Text,
            text: readable_from_xml(body_str),
            media: None,
            sender_prefix,
        },
        // Personal contact card.
        42 => {
            let nickname = xml_attr(body_str, "msg", "nickname")
                .or_else(|| xml_attr(body_str, "card", "nickname"))
                .filter(|s| !s.trim().is_empty());
            let text = nickname.map_or_else(|| "[名片]".to_string(), |n| format!("[名片] {n}"));
            ParsedMessage {
                kind: MessageKind::Text,
                text,
                media: None,
                sender_prefix,
            }
        }
        // WeChat emits type 11000 as an empty system/placeholder row.
        11000 => ParsedMessage {
            kind: MessageKind::System,
            text: if body_str.trim().is_empty() {
                "[系统消息]".to_string()
            } else {
                readable_from_xml(body_str)
            },
            media: None,
            sender_prefix,
        },
        T_SYS => {
            let text = if body_str.contains("<sysmsg") {
                let stype = xml_attr(body_str, "sysmsg", "type").unwrap_or_default();
                if stype == "revokemsg" {
                    xml_tag_text(body_str, "replacemsg")
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "撤回了一条消息".to_string())
                } else if !stype.is_empty() {
                    xml_tag_text(body_str, "replacemsg")
                        .filter(|s| !s.is_empty())
                        .unwrap_or(stype)
                } else {
                    "系统消息".to_string()
                }
            } else if body_str.contains('<') {
                readable_from_xml(body_str)
            } else {
                body_str.to_string()
            };
            ParsedMessage {
                kind: MessageKind::System,
                text,
                media: None,
                sender_prefix,
            }
        }
        _ => {
            let text = if body_str.contains('<') {
                readable_from_xml(body_str)
            } else {
                body_str.to_string()
            };
            ParsedMessage {
                kind: MessageKind::Unknown,
                text,
                media: None,
                sender_prefix,
            }
        }
    }
}

fn parse_appmsg(xml: &str, pinfo: &PackedInfo, sender_prefix: Option<String>) -> ParsedMessage {
    let app_section = xml
        .find("<appmsg")
        .and_then(|start| {
            xml[start..]
                .rfind("</appmsg>")
                .map(|end| &xml[start..start + end + 9])
        })
        .unwrap_or(xml);

    let title = xml_tag_text(app_section, "title")
        .filter(|s| !s.trim().is_empty())
        .or_else(|| xml_attr(app_section, "appmsg", "title"));
    let app_type = xml_tag_text(app_section, "type")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);

    // Type 57: Quote / reply message (`<refermsg>`)
    if app_type == 57 || app_section.contains("<refermsg>") {
        let reply_text = title.unwrap_or_default();
        let refer_section = app_section
            .find("<refermsg>")
            .and_then(|s| {
                app_section[s..]
                    .find("</refermsg>")
                    .map(|e| &app_section[s..s + e + 11])
            })
            .unwrap_or("");
        let (refer_sender, refer_preview) = quote_refer_preview(refer_section, 1);
        let text = if !refer_preview.is_empty() {
            let reply = if reply_text.trim().is_empty() {
                "[引用消息]".to_string()
            } else {
                collapse_text(&reply_text, 1000)
            };
            if refer_sender.is_empty() {
                format!("{reply}\n> {refer_preview}")
            } else {
                format!("{reply}\n> {refer_sender}: {refer_preview}")
            }
        } else if !reply_text.trim().is_empty() {
            collapse_text(&reply_text, 1000)
        } else {
            "[引用消息]".to_string()
        };
        return ParsedMessage {
            kind: MessageKind::Quote,
            text,
            media: None,
            sender_prefix,
        };
    }

    // Type 6 / 74 (in-flight file) or appattach-backed document/courseware attachment.
    let fileext = xml_tag_text(app_section, "fileext")
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let has_appattach_file = app_section.contains("<appattach>")
        && !matches!(app_type, 4 | 5 | 19 | 33 | 36 | 51 | 57 | 63 | 2000 | 2001)
        && (fileext.is_some()
            || xml_tag_text(app_section, "totallen")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .is_some_and(|n| n > 0)
            || title.as_deref().is_some_and(looks_like_attachment_filename));

    if app_type == 6 || app_type == 74 || has_appattach_file {
        let mut filename = xml_tag_text(app_section, "filename")
            .filter(|s| !s.trim().is_empty())
            .or_else(|| title.clone())
            .unwrap_or_else(|| "未知文件".to_string());
        if let Some(ext) = fileext.as_deref()
            && filename != "未知文件"
            && !filename.to_ascii_lowercase().ends_with(&format!(".{ext}"))
            && !looks_like_attachment_filename(&filename)
        {
            filename.push('.');
            filename.push_str(ext);
        }
        let size_bytes =
            xml_tag_text(app_section, "totallen").and_then(|s| s.trim().parse::<u64>().ok());
        let md5 = pinfo
            .file_md5
            .clone()
            .or_else(|| pinfo.img_md5.clone())
            .or_else(|| xml_tag_text(app_section, "md5").map(|s| s.to_ascii_lowercase()));

        let mut media = MediaRef::new(MediaKind::File).with_local_path(filename.clone());
        if let Some(m) = md5 {
            media = media.with_md5(m);
        }
        if let Some(sz) = size_bytes {
            media = media.with_size_bytes(sz);
        }
        return ParsedMessage {
            kind: MessageKind::File,
            text: format!("[文件] {filename}"),
            media: Some(media),
            sender_prefix,
        };
    }

    // Type 19: Merged forward chat history
    if app_type == 19 {
        let text = title.unwrap_or_else(|| "[聊天记录]".to_string());
        return ParsedMessage {
            kind: MessageKind::Forward,
            text,
            media: None,
            sender_prefix,
        };
    }

    // Type 5: Web link / shared article / online doc link
    if app_type == 5 {
        let url = xml_tag_text(app_section, "url")
            .map(|s| s.trim().to_string())
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"));
        let summary = summarize_appmsg(app_section, 0);
        let text = match url {
            Some(u) if !summary.contains(&u) => format!("{summary}\n{u}"),
            _ => summary,
        };
        return ParsedMessage {
            kind: MessageKind::Text,
            text,
            media: None,
            sender_prefix,
        };
    }

    // Mini-programs, red packets, transfers, channels, etc.
    let text = summarize_appmsg(app_section, 0);
    ParsedMessage {
        kind: MessageKind::Text,
        text,
        media: None,
        sender_prefix,
    }
}

fn looks_like_attachment_filename(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    const EXTS: &[&str] = &[
        ".pdf", ".ppt", ".pptx", ".doc", ".docx", ".xls", ".xlsx", ".csv", ".zip", ".rar", ".7z",
        ".tar", ".gz", ".epub", ".md", ".txt", ".key", ".pages", ".numbers", ".apk", ".dmg",
    ];
    EXTS.iter().any(|ext| lower.ends_with(ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn encode_pb_bytes(field_no: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        encode_varint((u64::from(field_no) << 3) | 2, &mut out);
        encode_varint(payload.len() as u64, &mut out);
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn zstd_compressed_text_and_group_sender_prefix() {
        let raw_text = "wxid_bob:\n你好，这是一条群聊压缩消息！";
        let compressed = zstd::bulk::compress(raw_text.as_bytes(), 3).expect("zstd compress");
        assert_eq!(&compressed[..4], &ZSTD_MAGIC);

        let parsed = parse_message_detail(i64::from(T_TEXT), &compressed, None);
        assert_eq!(parsed.kind, MessageKind::Text);
        assert_eq!(parsed.sender_prefix.as_deref(), Some("wxid_bob"));
        assert_eq!(parsed.text, "你好，这是一条群聊压缩消息！");

        // URLs must not be mistaken for sender prefixes
        let url_msg = "https://example.com/path\nsecond line";
        let (prefix, rest) = split_sender_prefix(url_msg);
        assert_eq!(prefix, None);
        assert_eq!(rest, url_msg);
    }

    #[test]
    fn xml_quote_message_with_high_flag_bits() {
        // local_type with high flag bits: real type is 49
        let local_type: i64 = (6i64 << 32) | i64::from(T_APPMSG);
        let xml = r#"wxid_alice:
<msg>
  <appmsg appid="" sdkver="0">
    <title>同意这个方案</title>
    <type>57</type>
    <refermsg>
      <type>1</type>
      <displayname>Bob</displayname>
      <content>明天上午十点评审？</content>
    </refermsg>
  </appmsg>
</msg>"#;
        let compressed = zstd::bulk::compress(xml.as_bytes(), 1).unwrap();

        let parsed = parse_message_detail(local_type, &compressed, None);
        assert_eq!(parsed.kind, MessageKind::Quote);
        assert_eq!(parsed.sender_prefix.as_deref(), Some("wxid_alice"));
        assert_eq!(parsed.text, "同意这个方案\n> Bob: 明天上午十点评审？");
        assert!(parsed.media.is_none());
    }

    #[test]
    fn xml_image_message_with_protobuf_packed_info() {
        let packed_md5 = "a1b2c3d4e5f60718293a4b5c6d7e8f90";
        let inner = encode_pb_bytes(4, packed_md5.as_bytes());
        let packed = encode_pb_bytes(3, &inner);

        let xml = r#"<msg><img md5="ffffffffffffffffffffffffffffffff" length="12345" /></msg>"#;
        let (kind, text, media) = parse_message(i64::from(T_IMAGE), xml.as_bytes(), Some(&packed));
        assert_eq!(kind, MessageKind::Image);
        assert_eq!(text, "[图片]");
        let m = media.expect("image media ref");
        assert_eq!(m.kind, MediaKind::Image);
        // packed_info_data md5 takes precedence over XML md5
        assert_eq!(m.md5.as_deref(), Some(packed_md5));
        assert_eq!(m.size_bytes, Some(12345));
    }

    #[test]
    fn nested_quote_payloads_never_leak_raw_xml() {
        // Quoted image: nested XML is entity-escaped in the outer payload.
        let quote_image = r#"<msg><appmsg><title>看这张图</title><type>57</type><refermsg><type>3</type><displayname>Bob</displayname><content>&lt;?xml version="1.0"?&gt;&lt;msg&gt;&lt;img md5="0123456789abcdef0123456789abcdef" /&gt;&lt;/msg&gt;</content></refermsg></appmsg></msg>"#;
        let parsed = parse_message_detail(i64::from(T_APPMSG), quote_image.as_bytes(), None);
        assert_eq!(parsed.kind, MessageKind::Quote);
        assert_eq!(parsed.text, "看这张图\n> Bob: [图片]");
        assert!(!parsed.text.contains('<'));

        // Quoted link inside a quote: the nested <appmsg><title> must be extracted.
        let quote_link = r#"<msg><appmsg><title>同感</title><type>57</type><refermsg><type>49</type><displayname>Alice</displayname><content>&lt;msg&gt;&lt;appmsg&gt;&lt;title&gt;一篇好文章&lt;/title&gt;&lt;type&gt;5&lt;/type&gt;&lt;/appmsg&gt;&lt;/msg&gt;</content></refermsg></appmsg></msg>"#;
        let parsed = parse_message_detail(i64::from(T_APPMSG), quote_link.as_bytes(), None);
        assert_eq!(parsed.text, "同感\n> Alice: [链接] 一篇好文章");
        assert!(!parsed.text.contains('<'));

        // A nested quote (quote of a quote) is summarized instead of dumping its XML.
        let nested_quote = r#"<msg><appmsg><title>哈哈哈</title><type>57</type><refermsg><type>49</type><displayname>Carol</displayname><content>&lt;msg&gt;&lt;appmsg&gt;&lt;title&gt;原话&lt;/title&gt;&lt;type&gt;57&lt;/type&gt;&lt;refermsg&gt;&lt;type&gt;1&lt;/type&gt;&lt;displayname&gt;Dave&lt;/displayname&gt;&lt;content&gt;底层文本&lt;/content&gt;&lt;/refermsg&gt;&lt;/appmsg&gt;&lt;/msg&gt;</content></refermsg></appmsg></msg>"#;
        let parsed = parse_message_detail(i64::from(T_APPMSG), nested_quote.as_bytes(), None);
        assert!(!parsed.text.contains("<?xml"));
        assert!(!parsed.text.contains("<msg>"));
        assert!(parsed.text.contains("底层文本"));
    }

    #[test]
    fn contact_card_call_location_and_placeholder_types() {
        let card =
            r#"<msg bigheadimgurl="" username="v3_abc@stranger" nickname="萤火序" alias="" />"#;
        let parsed = parse_message_detail(42, card.as_bytes(), None);
        assert_eq!(parsed.kind, MessageKind::Text);
        assert_eq!(parsed.text, "[名片] 萤火序");

        let call = r#"<voipmsg type="VoIPBubbleMsg"><VoIPBubbleMsg><msg><![CDATA[通话时长 03:07]]></msg><roomkey>0</roomkey></VoIPBubbleMsg></voipmsg>"#;
        let parsed = parse_message_detail(50, call.as_bytes(), None);
        assert_eq!(parsed.kind, MessageKind::System);
        assert_eq!(parsed.text, "[通话] 通话时长 03:07");

        let location = r#"<msg><location x="22.7" y="113.3" label="广东省佛山市..." poiname="碧桂园凤凰湾·右里苑" /></msg>"#;
        let parsed = parse_message_detail(48, location.as_bytes(), None);
        assert_eq!(parsed.kind, MessageKind::Text);
        assert_eq!(parsed.text, "[位置] 碧桂园凤凰湾·右里苑");

        let empty = parse_message_detail(11000, b"", None);
        assert_eq!(empty.kind, MessageKind::System);
        assert_eq!(empty.text, "[系统消息]");
    }

    #[test]
    fn voice_file_emoji_and_system_messages() {
        // Voice with packed transcript
        let voice_inner = encode_pb_bytes(2, "晚上一起吃饭".as_bytes());
        let voice_packed = encode_pb_bytes(5, &voice_inner);
        let voice_xml = r#"<msg><voicemsg voicelength="3200" voiceformat="4" /></msg>"#;
        let (kind, text, media) = parse_message(
            i64::from(T_VOICE),
            voice_xml.as_bytes(),
            Some(&voice_packed),
        );
        assert_eq!(kind, MessageKind::Voice);
        assert_eq!(text, "晚上一起吃饭");
        assert_eq!(media.unwrap().kind, MediaKind::Voice);

        // File message (appmsg type 6)
        let file_xml = r#"<msg><appmsg><title>设计稿.pdf</title><type>6</type><appattach><totallen>204800</totallen><fileext>pdf</fileext></appattach></appmsg></msg>"#;
        let (kind, text, media) = parse_message(i64::from(T_APPMSG), file_xml.as_bytes(), None);
        assert_eq!(kind, MessageKind::File);
        assert_eq!(text, "[文件] 设计稿.pdf");
        let fm = media.unwrap();
        assert_eq!(fm.kind, MediaKind::File);
        assert_eq!(fm.size_bytes, Some(204800));

        // Emoji
        let emoji_xml = r#"<msg><emoji md5="0123456789abcdef0123456789abcdef" len="4096" /></msg>"#;
        let (kind, text, media) = parse_message(i64::from(T_EMOJI), emoji_xml.as_bytes(), None);
        assert_eq!(kind, MessageKind::Emoticon);
        assert_eq!(text, "[表情]");
        assert_eq!(
            media.unwrap().md5.as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );

        // System revoke message
        let sys_xml = r#"<sysmsg type="revokemsg"><revokemsg><replacemsg><![CDATA["Alice" 撤回了一条消息]]></replacemsg></revokemsg></sysmsg>"#;
        let (kind, text, media) = parse_message(i64::from(T_SYS), sys_xml.as_bytes(), None);
        assert_eq!(kind, MessageKind::System);
        assert_eq!(text, "\"Alice\" 撤回了一条消息");
        assert!(media.is_none());
    }

    #[test]
    fn courseware_subtypes_and_links_are_classified_cleanly() {
        // Subtype 74 (in-flight / sending file) with fileext but no extension in title
        let inflight_xml = r#"<msg><appmsg><title>第三章课件</title><type>74</type><appattach><totallen>512000</totallen><fileext>pptx</fileext></appattach></appmsg></msg>"#;
        let (kind, text, media) = parse_message(i64::from(T_APPMSG), inflight_xml.as_bytes(), None);
        assert_eq!(kind, MessageKind::File);
        assert_eq!(text, "[文件] 第三章课件.pptx");
        let m = media.expect("file media");
        assert_eq!(m.local_path.as_deref(), Some("第三章课件.pptx"));
        assert_eq!(m.size_bytes, Some(512_000));

        // Non-6 subtype carrying <appattach> courseware pdf
        let courseware_xml = r#"<msg><appmsg><title>操作系统复习.pdf</title><type>0</type><appattach><totallen>10240</totallen><fileext>pdf</fileext></appattach></appmsg></msg>"#;
        let (kind, text, media) =
            parse_message(i64::from(T_APPMSG), courseware_xml.as_bytes(), None);
        assert_eq!(kind, MessageKind::File);
        assert_eq!(text, "[文件] 操作系统复习.pdf");
        assert!(media.is_some());

        // Type 5 link preserves URL
        let link_xml = r#"<msg><appmsg><title>课程资料共享</title><type>5</type><url>https://example.edu/slides</url></appmsg></msg>"#;
        let (kind, text, media) = parse_message(i64::from(T_APPMSG), link_xml.as_bytes(), None);
        assert_eq!(kind, MessageKind::Text);
        assert!(text.contains("[链接] 课程资料共享"));
        assert!(text.contains("https://example.edu/slides"));
        assert!(media.is_none());
    }
}

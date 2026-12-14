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
    decoder.take(MAX_DECOMPRESS_BYTES).read_to_end(&mut out).ok()?;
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

fn pb_sub_bytes(
    top: &BTreeMap<u32, Vec<PbValue>>,
    field: u32,
    sub_field: u32,
) -> Vec<Vec<u8>> {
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
    inner
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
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
                let valid_boundary = attr_pos == 0
                    || tag_header.as_bytes()[attr_pos - 1].is_ascii_whitespace();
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
    if s.contains("<img") {
        let stripped = tag_strip_re().replace_all(s, "");
        let collapsed = whitespace_re().replace_all(&stripped, " ");
        let trimmed = collapsed.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let stripped = tag_strip_re().replace_all(s, " ");
    let collapsed = whitespace_re().replace_all(&stripped, " ");
    let trimmed = collapsed.trim();
    if !trimmed.is_empty() && !trimmed.starts_with("?xml") {
        return trimmed.chars().take(200).collect();
    }
    "[不支持的消息]".to_string()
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
            let size_bytes = xml_attr(body_str, "img", "length")
                .and_then(|s| s.parse::<u64>().ok());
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
            let size_bytes = xml_attr(body_str, "videomsg", "length")
                .and_then(|s| s.parse::<u64>().ok());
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
            let size_bytes = xml_attr(body_str, "emoji", "len")
                .and_then(|s| s.parse::<u64>().ok());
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

fn parse_appmsg(
    xml: &str,
    pinfo: &PackedInfo,
    sender_prefix: Option<String>,
) -> ParsedMessage {
    let app_section = xml
        .find("<appmsg")
        .and_then(|start| xml[start..].rfind("</appmsg>").map(|end| &xml[start..start + end + 9]))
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
        let refer_sender = xml_tag_text(refer_section, "displayname").unwrap_or_default();
        let refer_content = xml_tag_text(refer_section, "content").unwrap_or_default();
        let text = if !refer_content.is_empty() {
            if !refer_sender.is_empty() {
                format!("{reply_text}\n> {refer_sender}: {refer_content}")
            } else {
                format!("{reply_text}\n> {refer_content}")
            }
        } else if !reply_text.is_empty() {
            reply_text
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

    // Type 6: File attachment
    if app_type == 6 {
        let filename = xml_tag_text(app_section, "filename")
            .filter(|s| !s.is_empty())
            .or_else(|| title.clone())
            .unwrap_or_else(|| "未知文件".to_string());
        let size_bytes = xml_tag_text(app_section, "totallen")
            .and_then(|s| s.trim().parse::<u64>().ok());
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

    // Other appmsg (links, mini-programs, red packets, transfers)
    let text = title.unwrap_or_else(|| readable_from_xml(xml));
    ParsedMessage {
        kind: MessageKind::Text,
        text,
        media: None,
        sender_prefix,
    }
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
    fn voice_file_emoji_and_system_messages() {
        // Voice with packed transcript
        let voice_inner = encode_pb_bytes(2, "晚上一起吃饭".as_bytes());
        let voice_packed = encode_pb_bytes(5, &voice_inner);
        let voice_xml = r#"<msg><voicemsg voicelength="3200" voiceformat="4" /></msg>"#;
        let (kind, text, media) =
            parse_message(i64::from(T_VOICE), voice_xml.as_bytes(), Some(&voice_packed));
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
}

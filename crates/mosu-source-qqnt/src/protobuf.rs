//! Lightweight, panic-free Protobuf decoder for QQ NT message payloads.
//!
//! QQ NT stores message bodies (e.g. column `40800` / `msg_content`) as nested Protobuf
//! element lists. This module decodes wire-level varint and length-delimited fields,
//! extracts UTF-8 text segments alongside image/voice/video/emoticon/file hints,
//! and safely degrades on malformed or truncated bytes without ever panicking.

use mosu_model::{MediaKind, MediaRef, MessageKind};
use serde::{Deserialize, Serialize};

/// Maximum nesting depth when recursively inspecting length-delimited Protobuf sub-messages.
const MAX_RECURSION_DEPTH: usize = 16;

/// Decoded Protobuf wire value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

/// Single decoded Protobuf wire field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawField<'a> {
    pub field_number: u32,
    pub value: FieldValue<'a>,
}

/// Extracted text and media metadata from a QQ NT message blob.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ParsedMessageBody {
    /// Joined human-readable text (or synthesized placeholder when media-only).
    pub text: String,
    /// Individual UTF-8 text segments extracted from the payload.
    pub segments: Vec<String>,
    /// Best-effort inferred message kind from detected elements/media.
    pub kind_hint: Option<MessageKind>,
    /// Extracted media reference if image/voice/video/file/emoticon metadata was found.
    pub media: Option<MediaRef>,
    /// Media/element hints (filenames, MD5s, face names, etc.).
    pub media_hints: Vec<String>,
    pub has_image: bool,
    pub has_voice: bool,
    pub has_video: bool,
    pub has_file: bool,
    pub has_emoticon: bool,
    pub has_system: bool,
    pub has_forward: bool,
}

fn read_varint(data: &[u8], pos: &mut usize) -> Option<u64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    for _ in 0..10 {
        let &byte = data.get(*pos)?;
        *pos += 1;
        let low = u64::from(byte & 0x7F);
        if shift == 63 && low > 1 {
            return None;
        }
        result |= low << shift;
        if (byte & 0x80) == 0 {
            return Some(result);
        }
        shift += 7;
    }
    None
}

/// Decodes a byte slice as a sequence of Protobuf wire fields.
///
/// Returns `None` on malformed wire types, truncated varints, or out-of-bounds lengths.
#[must_use]
pub fn decode_fields(data: &[u8]) -> Option<Vec<RawField<'_>>> {
    if data.is_empty() {
        return Some(Vec::new());
    }

    let mut pos = 0usize;
    let mut fields = Vec::new();

    while pos < data.len() {
        let tag = read_varint(data, &mut pos)?;
        let wire_type = (tag & 0x07) as u8;
        let field_number_u64 = tag >> 3;
        if field_number_u64 == 0 || field_number_u64 > u64::from(u32::MAX) {
            return None;
        }
        let field_number = field_number_u64 as u32;

        let value = match wire_type {
            0 => FieldValue::Varint(read_varint(data, &mut pos)?),
            1 => {
                let end = pos.checked_add(8)?;
                let slice = data.get(pos..end)?;
                pos = end;
                FieldValue::Fixed64(u64::from_le_bytes(slice.try_into().ok()?))
            }
            2 => {
                let len_u64 = read_varint(data, &mut pos)?;
                let len = usize::try_from(len_u64).ok()?;
                let end = pos.checked_add(len)?;
                let slice = data.get(pos..end)?;
                pos = end;
                FieldValue::Bytes(slice)
            }
            5 => {
                let end = pos.checked_add(4)?;
                let slice = data.get(pos..end)?;
                pos = end;
                FieldValue::Fixed32(u32::from_le_bytes(slice.try_into().ok()?))
            }
            _ => return None,
        };

        fields.push(RawField {
            field_number,
            value,
        });
    }

    Some(fields)
}

fn is_md5_hex(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn classify_media_extension(s: &str) -> Option<MediaKind> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.contains('\n') || trimmed.len() > 512 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let ext = lower.rsplit('.').next()?;
    if ext.len() == lower.len() {
        return None;
    }
    match ext {
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "heic" => Some(MediaKind::Image),
        "gif" => Some(MediaKind::Emoticon),
        "amr" | "silk" | "slk" | "wav" | "mp3" | "m4a" | "ogg" | "opus" => Some(MediaKind::Voice),
        "mp4" | "mov" | "avi" | "mkv" | "webm" => Some(MediaKind::Video),
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "zip" | "rar" | "7z" | "tar"
        | "gz" | "txt" | "csv" | "json" | "apk" | "dmg" | "exe" => Some(MediaKind::File),
        _ => None,
    }
}

/// Checks whether a byte slice looks like a valid Protobuf sub-message rather than plain text.
fn looks_like_nested_message(bytes: &[u8]) -> bool {
    if bytes.len() < 2 {
        return false;
    }
    let Some(fields) = decode_fields(bytes) else {
        return false;
    };
    if fields.is_empty() {
        return false;
    }
    // If the bytes are NOT clean printable UTF-8, a valid decode strongly indicates a sub-message.
    if !is_clean_utf8(bytes) {
        return true;
    }
    // Disambiguate rare cases where a valid protobuf starts with 0x0a ('\n') + length byte,
    // which is technically valid UTF-8 if the length is a printable ASCII char.
    if bytes[0] == 0x0a && fields.iter().all(|f| f.field_number <= 64) {
        return true;
    }
    false
}

fn is_clean_utf8(bytes: &[u8]) -> bool {
    let Ok(s) = std::str::from_utf8(bytes) else {
        return false;
    };
    if s.is_empty() {
        return false;
    }
    let mut has_non_control = false;
    for ch in s.chars() {
        if ch.is_control() {
            if !matches!(ch, '\n' | '\r' | '\t') {
                return false;
            }
        } else {
            has_non_control = true;
        }
    }
    has_non_control
}

#[derive(Default)]
struct WalkState {
    segments: Vec<String>,
    media_hints: Vec<String>,
    md5: Option<String>,
    local_path: Option<String>,
    size_bytes: Option<u64>,
    has_image: bool,
    has_voice: bool,
    has_video: bool,
    has_file: bool,
    has_emoticon: bool,
    has_quote: bool,
    has_system: bool,
    has_forward: bool,
    quote_segments: Vec<String>,
}

impl WalkState {
    fn record_media_kind(&mut self, kind: MediaKind) {
        match kind {
            MediaKind::Image | MediaKind::Thumbnail => self.has_image = true,
            MediaKind::Voice => self.has_voice = true,
            MediaKind::Video => self.has_video = true,
            MediaKind::File | MediaKind::Other => self.has_file = true,
            MediaKind::Emoticon => self.has_emoticon = true,
        }
    }

    fn inspect_string(&mut self, s: &str, in_quote: bool) {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return;
        }

        if is_md5_hex(trimmed) {
            let lower = trimmed.to_ascii_lowercase();
            if self.md5.is_none() {
                self.md5 = Some(lower.clone());
            }
            if !self.media_hints.contains(&lower) {
                self.media_hints.push(lower);
            }
            return;
        }

        if let Some(kind) = classify_media_extension(trimmed) {
            self.record_media_kind(kind);
            if self.local_path.is_none() {
                self.local_path = Some(trimmed.to_owned());
            }
            if !self.media_hints.contains(&trimmed.to_owned()) {
                self.media_hints.push(trimmed.to_owned());
            }
            return;
        }

        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("marketface")
            || lower.contains("emoticon")
            || trimmed == "[表情]"
            || trimmed == "[动画表情]"
        {
            self.has_emoticon = true;
            if !self.media_hints.contains(&trimmed.to_owned()) {
                self.media_hints.push(trimmed.to_owned());
            }
            return;
        }

        if lower.starts_with("ptt_") || trimmed == "[语音]" {
            self.has_voice = true;
            if !self.media_hints.contains(&trimmed.to_owned()) {
                self.media_hints.push(trimmed.to_owned());
            }
            return;
        }

        if lower.starts_with("pic_") || trimmed == "[图片]" {
            self.has_image = true;
            if !self.media_hints.contains(&trimmed.to_owned()) {
                self.media_hints.push(trimmed.to_owned());
            }
            return;
        }

        let target = if in_quote {
            &mut self.quote_segments
        } else {
            &mut self.segments
        };
        if !target.iter().any(|existing| existing == s) {
            target.push(s.to_owned());
        }
    }
}

fn is_non_content_string_field(field_number: u32) -> bool {
    matches!(
        field_number,
        40001
            | 40002
            | 40003
            | 40020
            | 40021
            | 40027
            | 40030
            | 40033
            | 40050
            | 40058
            | 45503
            | 45504
            | 47402
            | 47403
            | 47404
            | 48601
    )
}

fn walk_fields(fields: &[RawField<'_>], depth: usize, state: &mut WalkState, in_quote: bool) {
    if depth >= MAX_RECURSION_DEPTH {
        return;
    }

    let mut local_quote = in_quote;
    let mut local_size_candidate: Option<u64> = None;
    let prev_hints_len = state.media_hints.len();

    for field in fields {
        match field.value {
            FieldValue::Bytes(bytes) => {
                if bytes.is_empty() {
                    continue;
                }
                let field_is_quote_body = field.field_number == 47423;
                let nested_quote = local_quote || field_is_quote_body;
                if looks_like_nested_message(bytes) {
                    if let Some(nested) = decode_fields(bytes) {
                        walk_fields(&nested, depth + 1, state, nested_quote);
                    }
                } else if is_clean_utf8(bytes)
                    && let Ok(s) = std::str::from_utf8(bytes)
                {
                    if !is_non_content_string_field(field.field_number) {
                        state.inspect_string(s, local_quote);
                    }
                } else if let Some(nested) = decode_fields(bytes)
                    && !nested.is_empty()
                {
                    walk_fields(&nested, depth + 1, state, nested_quote);
                }
            }
            FieldValue::Varint(v) => {
                if field.field_number == 45002 {
                    match v {
                        2 => state.has_image = true,
                        3 => state.has_file = true,
                        4 => state.has_voice = true,
                        5 => state.has_video = true,
                        6 | 11 => state.has_emoticon = true,
                        7 => {
                            state.has_quote = true;
                            local_quote = true;
                        }
                        8 => state.has_system = true,
                        16 => state.has_forward = true,
                        _ => {}
                    }
                } else if (16..=10_000_000_000).contains(&v) && local_size_candidate.is_none() {
                    local_size_candidate = Some(v);
                }
            }
            FieldValue::Fixed64(_) | FieldValue::Fixed32(_) => {}
        }
    }

    if state.media_hints.len() > prev_hints_len && state.size_bytes.is_none() {
        state.size_bytes = local_size_candidate;
    }
}

fn looks_like_media_token(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.len() < 24 || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'_' | b'-' | b'='))
}

fn looks_like_media_payload(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    lower.starts_with("/download?")
        || lower.starts_with("/storage/emulated/")
        || lower.starts_with("file://")
        || lower.contains("fileid=")
        || lower.contains("appid=1407")
        || lower.starts_with("&spec=")
        || lower.contains("rkey=")
        || lower.contains("multimedia.nt.qq.com.cn")
        || lower.contains("&fileid=")
        || lower.contains("&appid=")
        || ((lower.starts_with("http://") || lower.starts_with("https://"))
            && (lower.contains("qpic.cn")
                || lower.contains("qlogo.cn")
                || lower.contains("photo.store.qq.com")
                || lower.contains("/download?")))
}

fn looks_like_raw_xml(s: &str) -> bool {
    let trimmed = s.trim_start();
    trimmed.starts_with("<?xml")
        || trimmed.contains("<msg ")
        || trimmed.contains("<appmsg")
        || trimmed.contains("<refermsg")
        || trimmed.contains("<forwardmsg")
}

/// Parses a QQ NT Protobuf message body into structured text and media hints.
///
/// Safe on arbitrary, truncated, or corrupted byte slices (never panics).
#[must_use]
pub fn parse_message_blob(data: &[u8]) -> ParsedMessageBody {
    if data.is_empty() {
        return ParsedMessageBody::default();
    }

    let mut state = WalkState::default();

    if let Some(fields) = decode_fields(data)
        && !fields.is_empty()
    {
        // Guard against a plain UTF-8 string that happened to be valid protobuf wire bytes.
        if is_clean_utf8(data) && !looks_like_nested_message(data) {
            if let Ok(s) = std::str::from_utf8(data) {
                state.inspect_string(s, false);
            }
        } else {
            walk_fields(&fields, 0, &mut state, false);
        }
    } else if is_clean_utf8(data)
        && let Ok(s) = std::str::from_utf8(data)
    {
        state.inspect_string(s, false);
    }

    let primary_media_kind = if state.has_image {
        Some(MediaKind::Image)
    } else if state.has_voice {
        Some(MediaKind::Voice)
    } else if state.has_video {
        Some(MediaKind::Video)
    } else if state.has_file {
        Some(MediaKind::File)
    } else if state.has_emoticon {
        Some(MediaKind::Emoticon)
    } else {
        None
    };

    let media = primary_media_kind.map(|kind| {
        let mut m = MediaRef::new(kind);
        if let Some(md5) = state.md5.clone() {
            m = m.with_md5(md5);
        }
        if let Some(path) = state.local_path.clone() {
            m = m.with_local_path(path);
        }
        if let Some(size) = state.size_bytes {
            m = m.with_size_bytes(size);
        }
        m
    });

    let media_label = primary_media_kind.map(|kind| match kind {
        MediaKind::Image | MediaKind::Thumbnail => "[图片]",
        MediaKind::Voice => "[语音]",
        MediaKind::Video => "[视频]",
        MediaKind::File | MediaKind::Other => "[文件]",
        MediaKind::Emoticon => "[表情]",
    });

    let mut segments = state.segments;
    if state.has_forward {
        // Legacy forward XML contains a raw transport token and the full XML
        // payload. Never surface either in the chat stream.
        segments = vec!["[聊天记录]".to_owned()];
    } else if primary_media_kind.is_some() {
        segments.retain(|segment| {
            !looks_like_media_token(segment)
                && !looks_like_media_payload(segment)
                && !looks_like_raw_xml(segment)
        });
    }

    let mut text = segments.join("\n");
    if state.has_forward {
        text = "[聊天记录]".to_owned();
    } else if state.has_quote {
        let mut quote_text = state.quote_segments.join("\n");
        if quote_text.trim().is_empty() {
            quote_text = "[引用消息]".to_owned();
        }
        let quote_text = quote_text
            .lines()
            .map(|line| format!("> {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        text = if text.trim().is_empty() {
            quote_text
        } else {
            format!("{text}\n{quote_text}")
        };
        segments = vec![text.clone()];
    } else if let Some(label) = media_label {
        if text.is_empty() {
            text = match primary_media_kind {
                Some(MediaKind::Voice | MediaKind::Video | MediaKind::File | MediaKind::Other) => {
                    state
                        .local_path
                        .as_deref()
                        .map_or_else(|| label.to_owned(), |path| format!("{label} {path}"))
                }
                _ => label.to_owned(),
            };
        } else if !text.trim_start().starts_with(label) {
            text = format!("{label} {text}");
        }
    } else if text.is_empty() && state.has_system {
        text = "[系统消息]".to_owned();
    }

    let kind_hint = if state.has_system {
        Some(MessageKind::System)
    } else if state.has_forward {
        Some(MessageKind::Forward)
    } else if state.has_quote {
        Some(MessageKind::Quote)
    } else if state.has_image {
        Some(MessageKind::Image)
    } else if state.has_voice {
        Some(MessageKind::Voice)
    } else if state.has_video {
        Some(MessageKind::Video)
    } else if state.has_file {
        Some(MessageKind::File)
    } else if state.has_emoticon {
        Some(MessageKind::Emoticon)
    } else if !text.is_empty() {
        Some(MessageKind::Text)
    } else {
        None
    };

    ParsedMessageBody {
        text,
        segments,
        kind_hint,
        media,
        media_hints: state.media_hints,
        has_image: state.has_image,
        has_voice: state.has_voice,
        has_video: state.has_video,
        has_file: state.has_file,
        has_emoticon: state.has_emoticon,
        has_system: state.has_system,
        has_forward: state.has_forward,
    }
}

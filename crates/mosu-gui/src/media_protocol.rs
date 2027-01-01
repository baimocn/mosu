//! Custom `mosu-media://` asynchronous protocol serving decrypted local images,
//! WeChat built-in emojis, files, SILK->WAV decoded voice audio, permanently archived
//! Moments images/videos (with HTTP Range seeking), and locally cached avatars.
//!
//! Hard privacy guard: returns `403 Forbidden` whenever `demo_mode` or `privacy_locked`
//! is active so sensitive media bytes never leak into WebView memory or screenshots.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use mosu_desktop_core::{
    backend,
    moments_archive::{resolve_archived_moment_media, resolve_avatar_bytes_async, sniff_media_ext},
};
use mosu_model::{MediaKind, MediaRef, SourceKind};
use mosu_source_wechat::{mime_from_ext, sniff_ext};
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{AppHandle, Manager, UriSchemeContext, UriSchemeResponder};

use crate::state::AppRuntimeState;

pub fn handle_request<R: tauri::Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app: AppHandle<R> = ctx.app_handle().clone();
    let uri = request.uri().to_string();
    let range_header = request
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);

    tauri::async_runtime::spawn(async move {
        let response = serve_media(&app, &uri, range_header.as_deref()).await;
        responder.respond(response);
    });
}

async fn serve_media<R: tauri::Runtime>(
    app: &AppHandle<R>,
    uri_str: &str,
    range_header: Option<&str>,
) -> Response<Vec<u8>> {
    let state = app.state::<AppRuntimeState>();
    if state.is_media_blocked() {
        return error_response(
            StatusCode::FORBIDDEN,
            "media blocked in demo or privacy lock mode",
        );
    }

    let Ok(parsed) = url::Url::parse(uri_str) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid mosu-media URI");
    };
    let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
    let path = parsed.path();

    if path.ends_with("/builtin-emoji") {
        let Some(name) = params.get("name").filter(|s| !s.trim().is_empty()) else {
            return error_response(StatusCode::BAD_REQUEST, "missing emoji name");
        };
        let results = backend::resolve_builtin_emoticons_async(vec![name.clone()]).await;
        if let Some((_, Ok(bytes))) = results.into_iter().next() {
            let ext = sniff_ext(&bytes);
            return binary_response(bytes, mime_from_ext(ext));
        }
        error_response(StatusCode::NOT_FOUND, "builtin emoji not found")
    } else if path.ends_with("/moment-media") {
        let Some(rel) = params.get("path").filter(|s| !s.trim().is_empty()) else {
            return error_response(StatusCode::BAD_REQUEST, "missing moment media path");
        };
        let Some(abs) = resolve_archived_moment_media(&backend::mosu_home(), rel) else {
            return error_response(StatusCode::NOT_FOUND, "archived moment media not found");
        };
        if abs.extension().is_some_and(|ext| ext == "source") {
            return error_response(StatusCode::NOT_FOUND, "not a viewable media file");
        }
        serve_local_file_with_range(&abs, range_header)
    } else if path.ends_with("/avatar") {
        let source = match params.get("source").map(String::as_str) {
            Some("qqnt") => SourceKind::QqNt,
            _ => SourceKind::WeChat,
        };
        let Some(id) = params.get("id").filter(|s| !s.trim().is_empty()) else {
            return error_response(StatusCode::BAD_REQUEST, "missing contact id");
        };
        if state.using_demo_fallback() {
            return error_response(StatusCode::NOT_FOUND, "no avatar in demo fallback");
        }
        match resolve_avatar_bytes_async(state.db_path(), backend::mosu_home(), source, id.clone())
            .await
        {
            Ok((bytes, ext)) => binary_response(bytes, mime_from_ext(ext)),
            Err(_) => error_response(StatusCode::NOT_FOUND, "avatar not found"),
        }
    } else if path.ends_with("/media") {
        let source = match params.get("source").map(String::as_str) {
            Some("qqnt") => SourceKind::QqNt,
            _ => SourceKind::WeChat,
        };
        let kind = match params.get("kind").map(String::as_str) {
            Some("image") => MediaKind::Image,
            Some("voice") => MediaKind::Voice,
            Some("video") => MediaKind::Video,
            Some("file") => MediaKind::File,
            Some("emoticon") => MediaKind::Emoticon,
            Some("thumbnail") => MediaKind::Thumbnail,
            _ => MediaKind::Other,
        };
        let mut media = MediaRef::new(kind);
        if let Some(md5) = params.get("md5").filter(|s| !s.trim().is_empty()) {
            media = media.with_md5(md5.clone());
        }
        if let Some(local_path) = params.get("path").filter(|s| !s.trim().is_empty()) {
            media = media.with_local_path(local_path.clone());
        }
        if let Some(sz) = params.get("size").and_then(|s| s.parse::<u64>().ok()) {
            media = media.with_size_bytes(sz);
        }

        if kind == MediaKind::Voice {
            return match backend::decode_voice_to_wav_async(source, media).await {
                Ok((wav_bytes, _duration_ms)) => binary_response(wav_bytes, "audio/wav"),
                Err(e) => error_response(StatusCode::NOT_FOUND, &e),
            };
        }

        match backend::resolve_media_bytes_async(source, media).await {
            Ok(bytes) => {
                let ext = sniff_media_ext(&bytes);
                let mime = if ext != "bin" {
                    mime_from_ext(ext)
                } else if kind == MediaKind::Video {
                    "video/mp4"
                } else {
                    "application/octet-stream"
                };
                binary_response(bytes, mime)
            }
            Err(e) => error_response(StatusCode::NOT_FOUND, &e),
        }
    } else {
        error_response(StatusCode::NOT_FOUND, "unknown mosu-media endpoint")
    }
}

fn serve_local_file_with_range(
    path: &std::path::Path,
    range_header: Option<&str>,
) -> Response<Vec<u8>> {
    let Ok(mut file) = File::open(path) else {
        return error_response(StatusCode::NOT_FOUND, "failed to open file");
    };
    let Ok(meta) = file.metadata() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "stat failed");
    };
    let total_len = meta.len();
    let mut head = [0u8; 32];
    let n = file.read(&mut head).unwrap_or(0);
    let ext_from_magic = sniff_media_ext(&head[..n]);
    let ext_from_name = path.extension().and_then(|e| e.to_str()).unwrap_or("bin");
    let mime = if ext_from_magic != "bin" {
        mime_from_ext(ext_from_magic)
    } else {
        mime_from_ext(ext_from_name)
    };

    if let Some(range_str) = range_header
        && let Some((start, end)) = parse_byte_range(range_str, total_len)
    {
        let chunk_len = (end - start + 1) as usize;
        if file.seek(SeekFrom::Start(start)).is_ok() {
            let mut buf = vec![0u8; chunk_len];
            if file.read_exact(&mut buf).is_ok() {
                return Response::builder()
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(header::CONTENT_TYPE, mime)
                    .header(header::ACCEPT_RANGES, "bytes")
                    .header(
                        header::CONTENT_RANGE,
                        format!("bytes {start}-{end}/{total_len}"),
                    )
                    .header(header::CONTENT_LENGTH, buf.len().to_string())
                    .header(header::CACHE_CONTROL, "private, max-age=86400")
                    .body(buf)
                    .unwrap_or_else(|_| Response::new(Vec::new()));
            }
        }
    }

    if file.seek(SeekFrom::Start(0)).is_err() {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "seek failed");
    }
    let mut all = Vec::with_capacity(total_len as usize);
    if file.read_to_end(&mut all).is_err() {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "read failed");
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, all.len().to_string())
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .body(all)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn parse_byte_range(header_val: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header_val.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_s.is_empty() {
        (start + 2 * 1024 * 1024 - 1).min(total - 1)
    } else {
        end_s.parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn binary_response(bytes: Vec<u8>, mime: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, bytes.len().to_string())
        .header(header::CACHE_CONTROL, "private, max-age=3600")
        .body(bytes)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn error_response(status: StatusCode, message: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(message.as_bytes().to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

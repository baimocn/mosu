//! Loopback-only thin proxy bridging `mosu-gui` to an optional local MindLoop Sidecar.
//!
//! Security invariants:
//! - Only connects to explicit HTTP loopback endpoints (`127.0.0.1`, `localhost`, `[::1]`).
//! - Never relaxes Tauri CSP (`default-src 'self' ipc: http://ipc.localhost`).
//! - Rejects path traversal, CRLF injection, non-loopback redirects/hosts, and oversized bodies.
//! - Zero personal paths or hard-coded private defaults (100% safe for open-source builds).

use serde::Serialize;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use url::{Host, Url};

const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:8787";
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_millis(800);
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(8);
const SLOW_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Debug, Clone, PartialEq, Eq)]
struct LoopbackTarget {
    origin: String,
    host_header: String,
    addr: SocketAddr,
}

#[derive(Debug, Clone, Serialize)]
pub struct MindLoopProbeResult {
    pub online: bool,
    pub endpoint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mosu_dbs: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_bots: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn read_optional_config_string(key: &str) -> Option<String> {
    let path = mosu_desktop_core::backend::default_config_path();
    let bytes = std::fs::read(path).ok()?;
    let val: Value = serde_json::from_slice(&bytes).ok()?;
    val.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn configured_endpoint() -> Option<String> {
    match read_optional_config_string("mindloop_url") {
        Some(raw) if matches!(raw.to_ascii_lowercase().as_str(), "off" | "disabled" | "none") => {
            None
        }
        Some(raw) => Some(raw),
        None => Some(DEFAULT_ENDPOINT.to_string()),
    }
}

fn parse_loopback_target(raw: &str) -> Result<LoopbackTarget, String> {
    let parsed = Url::parse(raw.trim()).map_err(|_| "MindLoop 端点 URL 无效".to_string())?;
    if parsed.scheme() != "http" {
        return Err("仅允许本机 HTTP 回环端点".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("不允许在 MindLoop URL 中包含凭据".to_string());
    }
    let port = parsed
        .port()
        .ok_or_else(|| "MindLoop 端点必须显式指定端口".to_string())?;
    let (ip, host_header, origin_host) = match parsed.host() {
        Some(Host::Ipv4(v4)) if v4.is_loopback() => (
            IpAddr::V4(v4),
            format!("{v4}:{port}"),
            v4.to_string(),
        ),
        Some(Host::Ipv6(v6)) if v6.is_loopback() => (
            IpAddr::V6(v6),
            format!("[{v6}]:{port}"),
            format!("[{v6}]"),
        ),
        Some(Host::Domain(dom)) if dom.eq_ignore_ascii_case("localhost") => (
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            format!("localhost:{port}"),
            "localhost".to_string(),
        ),
        _ => return Err("仅允许连接 127.0.0.1 / localhost / [::1] 回环地址".to_string()),
    };
    let addr = match ip {
        IpAddr::V4(v4) => SocketAddr::new(IpAddr::V4(v4), port),
        IpAddr::V6(v6) => {
            // Keep canonical loopback IPv6
            let v6 = if v6.is_loopback() {
                Ipv6Addr::LOCALHOST
            } else {
                return Err("非回环 IPv6 地址".to_string());
            };
            SocketAddr::new(IpAddr::V6(v6), port)
        }
    };
    Ok(LoopbackTarget {
        origin: format!("http://{origin_host}:{port}"),
        host_header,
        addr,
    })
}

fn validate_api_path(method: &str, path: &str) -> Result<(&'static str, String), String> {
    let verb = match method.trim().to_ascii_uppercase().as_str() {
        "GET" => "GET",
        "POST" => "POST",
        _ => return Err("仅允许 GET / POST 方法".to_string()),
    };
    let trimmed = path.trim();
    if !trimmed.starts_with("/api/cockpit/") {
        return Err("仅允许访问 /api/cockpit/* 接口".to_string());
    }
    if trimmed.contains("..")
        || trimmed.contains('\\')
        || trimmed.contains("://")
        || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err("MindLoop 请求路径包含非法字符".to_string());
    }
    Ok((verb, trimmed.to_string()))
}

fn validate_deliverable_path(rel_path: &str, required_ext: &str) -> Result<String, String> {
    let trimmed = rel_path.trim();
    if !trimmed.starts_with("/deliverables/") {
        return Err("交付物路径必须位于 /deliverables/ 下".to_string());
    }
    if trimmed.contains("..")
        || trimmed.contains('\\')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err("交付物路径包含非法字符".to_string());
    }
    if !trimmed.to_ascii_lowercase().ends_with(required_ext) {
        return Err(format!("仅允许访问 {required_ext} 交付物"));
    }
    let suffix = &trimmed["/deliverables/".len()..];
    if suffix.is_empty() {
        return Err("交付物文件名不能为空".to_string());
    }
    for comp in Path::new(suffix).components() {
        match comp {
            Component::Normal(_) => {}
            _ => return Err("交付物路径禁止相对跳转".to_string()),
        }
    }
    Ok(trimmed.to_string())
}

fn timeout_for_path(path: &str) -> Duration {
    let base = path.split('?').next().unwrap_or(path);
    if base.starts_with("/api/cockpit/mail")
        || base.starts_with("/api/cockpit/ppt/")
        || base == "/api/cockpit/ops/digest"
        || base == "/api/cockpit/mind/sleep"
    {
        SLOW_TIMEOUT
    } else {
        DEFAULT_TIMEOUT
    }
}

fn decode_chunked(mut raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(pos) = raw.windows(2).position(|w| w == b"\r\n") else {
            return Err("分块响应格式无效".to_string());
        };
        let size_line = std::str::from_utf8(&raw[..pos])
            .map_err(|_| "分块长度编码无效".to_string())?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let size = usize::from_str_radix(size_line, 16)
            .map_err(|_| "分块长度解析失败".to_string())?;
        raw = &raw[pos + 2..];
        if size == 0 {
            return Ok(out);
        }
        if raw.len() < size + 2 {
            return Err("分块响应被截断".to_string());
        }
        if out.len().saturating_add(size) > MAX_RESPONSE_BYTES {
            return Err("MindLoop 响应超过 16 MiB 上限".to_string());
        }
        out.extend_from_slice(&raw[..size]);
        raw = &raw[size + 2..];
    }
}

fn http_exchange(
    target: &LoopbackTarget,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    timeout: Duration,
) -> Result<(u16, String, Vec<u8>), String> {
    let mut stream = TcpStream::connect_timeout(&target.addr, timeout)
        .map_err(|e| format!("无法连接本地 MindLoop 服务：{e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let payload = body.unwrap_or(&[]);
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept: */*\r\n",
        target.host_header
    );
    if !payload.is_empty() || method == "POST" {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            payload.len()
        ));
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .and_then(|_| {
            if !payload.is_empty() {
                stream.write_all(payload)
            } else {
                Ok(())
            }
        })
        .map_err(|e| format!("写入本地 MindLoop 请求失败：{e}"))?;

    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if raw.len().saturating_add(n) > MAX_RESPONSE_BYTES + 65_536 {
                    return Err("MindLoop 响应超过 16 MiB 上限".to_string());
                }
                raw.extend_from_slice(&buf[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("读取本地 MindLoop 响应失败：{e}")),
        }
    }

    let Some(header_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err("MindLoop 返回了无效的 HTTP 响应".to_string());
    };
    let head = std::str::from_utf8(&raw[..header_end])
        .map_err(|_| "MindLoop 响应头不是有效 UTF-8".to_string())?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "MindLoop 响应状态行无效".to_string())?;

    let mut content_type = String::new();
    let mut is_chunked = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "content-type" {
                content_type = val.to_string();
            } else if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            }
        }
    }
    let body_slice = &raw[header_end + 4..];
    let body_bytes = if is_chunked {
        decode_chunked(body_slice)?
    } else if body_slice.len() > MAX_RESPONSE_BYTES {
        return Err("MindLoop 响应超过 16 MiB 上限".to_string());
    } else {
        body_slice.to_vec()
    };

    Ok((status, content_type, body_bytes))
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn probe_target(target: &LoopbackTarget) -> MindLoopProbeResult {
    match http_exchange(target, "GET", "/api/cockpit/health", None, PROBE_TIMEOUT) {
        Ok((200, _, bytes)) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => {
                MindLoopProbeResult {
                    online: true,
                    endpoint: target.origin.clone(),
                    version: v.get("version").and_then(Value::as_str).map(ToOwned::to_owned),
                    privacy_ok: v.get("privacy_ok").and_then(Value::as_bool),
                    mosu_dbs: v.get("mosu_dbs").cloned(),
                    active_bots: v.get("active_bots").cloned(),
                    error: None,
                }
            }
            _ => MindLoopProbeResult {
                online: false,
                endpoint: target.origin.clone(),
                version: None,
                privacy_ok: None,
                mosu_dbs: None,
                active_bots: None,
                error: Some("健康检查返回格式不匹配".to_string()),
            },
        },
        Ok((status, _, _)) => MindLoopProbeResult {
            online: false,
            endpoint: target.origin.clone(),
            version: None,
            privacy_ok: None,
            mosu_dbs: None,
            active_bots: None,
            error: Some(format!("MindLoop 健康检查返回 HTTP {status}")),
        },
        Err(err) => MindLoopProbeResult {
            online: false,
            endpoint: target.origin.clone(),
            version: None,
            privacy_ok: None,
            mosu_dbs: None,
            active_bots: None,
            error: Some(err),
        },
    }
}

fn resolve_target() -> Result<LoopbackTarget, String> {
    let raw = configured_endpoint().ok_or_else(|| "MindLoop 外脑入口已在配置中关闭".to_string())?;
    parse_loopback_target(&raw)
}

#[tauri::command]
pub async fn mindloop_probe() -> Result<MindLoopProbeResult, String> {
    let Some(raw) = configured_endpoint() else {
        return Ok(MindLoopProbeResult {
            online: false,
            endpoint: String::new(),
            version: None,
            privacy_ok: None,
            mosu_dbs: None,
            active_bots: None,
            error: Some("disabled".to_string()),
        });
    };
    let target = parse_loopback_target(&raw)?;
    tokio::task::spawn_blocking(move || probe_target(&target))
        .await
        .map_err(|e| format!("探活任务异常：{e}"))
}

#[tauri::command]
pub async fn mindloop_request(
    method: String,
    path: String,
    body: Option<Value>,
) -> Result<Value, String> {
    let target = resolve_target()?;
    let (verb, safe_path) = validate_api_path(&method, &path)?;
    let timeout = timeout_for_path(&safe_path);
    let payload = match body {
        Some(v) => Some(serde_json::to_vec(&v).map_err(|e| format!("序列化请求体失败：{e}"))?),
        None if verb == "POST" => Some(b"{}".to_vec()),
        None => None,
    };
    tokio::task::spawn_blocking(move || {
        let (status, _, bytes) =
            http_exchange(&target, verb, &safe_path, payload.as_deref(), timeout)?;
        let parsed: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            serde_json::json!({
                "ok": (200..300).contains(&status),
                "raw": String::from_utf8_lossy(&bytes),
            })
        });
        if (200..300).contains(&status) {
            Ok(parsed)
        } else {
            let msg = parsed
                .get("error")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("MindLoop 接口返回 HTTP {status}"));
            Err(msg)
        }
    })
    .await
    .map_err(|e| format!("请求任务异常：{e}"))?
}

#[tauri::command]
pub async fn mindloop_deliverable_data_url(rel_path: String) -> Result<String, String> {
    let target = resolve_target()?;
    let safe_path = validate_deliverable_path(&rel_path, ".png")?;
    tokio::task::spawn_blocking(move || {
        let (status, content_type, bytes) =
            http_exchange(&target, "GET", &safe_path, None, DEFAULT_TIMEOUT)?;
        if status != 200 {
            return Err(format!("无法读取预览图（HTTP {status}）"));
        }
        if !content_type.is_empty() && !content_type.to_ascii_lowercase().starts_with("image/png") {
            return Err("预览文件 MIME 不是 image/png".to_string());
        }
        Ok(format!("data:image/png;base64,{}", base64_encode(&bytes)))
    })
    .await
    .map_err(|e| format!("读取预览图失败：{e}"))?
}

#[tauri::command]
pub async fn mindloop_open_deliverable(
    state: tauri::State<'_, crate::state::AppRuntimeState>,
    rel_path: String,
) -> Result<(), String> {
    let safe_path = validate_deliverable_path(&rel_path, ".pptx")?;
    let name = safe_path.trim_start_matches("/deliverables/");
    if let Some(base_dir) = read_optional_config_string("mindloop_deliverables_dir") {
        let root = std::fs::canonicalize(PathBuf::from(base_dir))
            .map_err(|_| "配置的 mindloop_deliverables_dir 不存在".to_string())?;
        let candidate = std::fs::canonicalize(root.join(name))
            .map_err(|_| "找不到对应的 PPT 交付物文件".to_string())?;
        if !candidate.starts_with(&root) {
            return Err("交付物路径越界，已拒绝打开".to_string());
        }
        open_path_with_os(&candidate)
    } else {
        let target = resolve_target()?;
        let url = format!("{}{safe_path}", target.origin);
        crate::commands::open_external_url(state, url).await
    }
}

fn open_path_with_os(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let status = std::process::Command::new("xdg-open").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("explorer").arg(path).spawn();
    status
        .map(|_| ())
        .map_err(|e| format!("系统打开文件失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn rejects_non_loopback_and_invalid_urls() {
        for bad in [
            "http://evil.example:8787",
            "https://127.0.0.1:8787",
            "http://127.0.0.1@evil.example:8787",
            "http://169.254.169.254:80",
            "http://127.0.0.1",
            "file:///etc/passwd",
        ] {
            assert!(
                parse_loopback_target(bad).is_err(),
                "expected rejection for {bad}"
            );
        }
        for ok in [
            "http://127.0.0.1:8787",
            "http://localhost:8787",
            "http://[::1]:8787",
        ] {
            assert!(parse_loopback_target(ok).is_ok(), "expected accept for {ok}");
        }
    }

    #[test]
    fn validates_paths_strictly() {
        assert!(validate_api_path("GET", "/api/cockpit/health").is_ok());
        assert!(validate_api_path("POST", "/api/cockpit/mosu/absorb").is_ok());
        for (m, p) in [
            ("DELETE", "/api/cockpit/health"),
            ("GET", "/api/other"),
            ("GET", "/api/cockpit/../secret"),
            ("GET", "/api/cockpit/a\\b"),
            ("GET", "/api/cockpit/a\r\nX-Inject: 1"),
        ] {
            assert!(validate_api_path(m, p).is_err(), "expected block for {m} {p}");
        }

        assert!(validate_deliverable_path("/deliverables/deck_preview/slide_01.png", ".png").is_ok());
        assert!(validate_deliverable_path("/deliverables/deck.pptx", ".pptx").is_ok());
        assert!(validate_deliverable_path("/deliverables/../etc/passwd.png", ".png").is_err());
        assert!(validate_deliverable_path("/deliverables/deck.exe", ".pptx").is_err());
        assert!(validate_deliverable_path("/static/a.png", ".png").is_err());
    }

    #[test]
    fn loopback_probe_chunked_and_png_data_url() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            for i in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                if i == 1 && !req_buf[..n].ends_with(b"{}") {
                    let _ = stream.read(&mut req_buf);
                }
                let resp = match i {
                    0 => {
                        let body = r#"{"ok":true,"version":"2.0","privacy_ok":true}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                        .into_bytes()
                    }
                    1 => {
                        let chunk = r#"{"ok":true,"echo":"chunked"}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                            chunk.len(),
                            chunk
                        )
                        .into_bytes()
                    }
                    _ => {
                        let png = b"\x89PNG\r\n\x1a\n";
                        let mut out = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            png.len()
                        )
                        .into_bytes();
                        out.extend_from_slice(png);
                        out
                    }
                };
                stream.write_all(&resp).unwrap();
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        });

        let target = parse_loopback_target(&format!("http://127.0.0.1:{port}")).unwrap();
        let probed = probe_target(&target);
        assert!(probed.online);
        assert_eq!(probed.version.as_deref(), Some("2.0"));
        assert_eq!(probed.privacy_ok, Some(true));

        let (st, _, bytes) =
            http_exchange(&target, "POST", "/api/cockpit/mosu/absorb", Some(b"{}"), DEFAULT_TIMEOUT)
                .unwrap();
        assert_eq!(st, 200);
        let parsed: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(parsed["echo"], "chunked");

        let (st2, ct2, png) =
            http_exchange(&target, "GET", "/deliverables/x.png", None, DEFAULT_TIMEOUT).unwrap();
        assert_eq!(st2, 200);
        assert!(ct2.starts_with("image/png"));
        assert_eq!(
            format!("data:image/png;base64,{}", base64_encode(&png)),
            "data:image/png;base64,iVBORw0KGgo="
        );

        handle.join().unwrap();
    }
}

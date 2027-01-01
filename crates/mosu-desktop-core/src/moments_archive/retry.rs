//! Store only classifications and timestamps. Never persist provider diagnostics,
//! signed links or response bodies in an error or emit them to the UI.
use mosu_model::{
    MediaRef,
    types::{ArchiveFailure, ArchiveProblem as P},
};
use reqwest::header::{HeaderMap, RETRY_AFTER};

#[derive(Debug, Clone, Copy)]
pub(super) struct Failure {
    pub reason: P,
    status: Option<u16>,
    retry_after: Option<i64>,
}

impl From<P> for Failure {
    fn from(reason: P) -> Self {
        Self {
            reason,
            status: None,
            retry_after: None,
        }
    }
}

impl Failure {
    pub fn http(status: u16, headers: &HeaderMap) -> Self {
        let code = headers
            .get("x-videoerrno")
            .or_else(|| headers.get("x-errno"))
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        let reason = match (status, code) {
            (400 | 401 | 403, "-5103144") => P::MissingToken,
            (400 | 401 | 403, "-5103142") => P::Expired,
            (401 | 403, _) => P::AccessDenied,
            (404 | 410, _) => P::Unavailable,
            (429, _) => P::RateLimited,
            (408 | 500..=599, _) => P::Service,
            _ => P::Rejected,
        };
        let retry_after = headers
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<i64>().ok())
            .map(|s| s.clamp(0, 86400));
        Self {
            reason,
            status: Some(status),
            retry_after,
        }
    }
    pub fn record(self, media: &mut MediaRef, now: i64) {
        let attempts = media
            .archive_failure
            .as_ref()
            .filter(|v| v.reason == self.reason)
            .map_or(1, |v| v.attempts.saturating_add(1));
        let delay = match self.reason {
            P::MissingToken
            | P::Expired
            | P::AccessDenied
            | P::NoUrl
            | P::BlockedUrl
            | P::Oversize => None,
            P::Unavailable | P::Rejected => Some(if attempts == 1 { 21600 } else { 86400 }),
            P::Storage => Some(300),
            P::Decode => Some(3600),
            P::RateLimited => Some(
                (300_i64 << attempts.saturating_sub(1).min(5)).max(self.retry_after.unwrap_or(0)),
            ),
            P::Network | P::Service | P::Incomplete => Some(
                [60, 300, 900, 3600][attempts.saturating_sub(1).min(3) as usize]
                    .max(self.retry_after.unwrap_or(0)),
            ),
        };
        media.archive_failure = Some(ArchiveFailure {
            reason: self.reason,
            http_status: self.status,
            attempts,
            last_attempt_ms: now,
            retry_at_ms: delay.map(|s| now + s * 1000),
        });
    }
}

pub(super) fn due(media: &MediaRef, now: i64) -> bool {
    media
        .archive_failure
        .as_ref()
        .is_none_or(|f| f.retry_at_ms.is_some_and(|until| until <= now))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classifications_are_bounded_and_safe() {
        let mut item = MediaRef::default();
        let mut h = HeaderMap::new();
        h.insert("x-retmsg", "private provider data".parse().unwrap());
        for (status, reason, seconds) in [
            (404, P::Unavailable, 21600),
            (503, P::Service, 60),
            (403, P::AccessDenied, 0),
            (429, P::RateLimited, 300),
        ] {
            Failure::http(status, &h).record(&mut item, 1000);
            let f = item.archive_failure.as_ref().unwrap();
            assert_eq!(f.reason, reason);
            assert_eq!(
                f.retry_at_ms,
                (seconds > 0).then_some(1000 + seconds * 1000)
            );
            assert!(!serde_json::to_string(f).unwrap().contains("private"));
        }
        h.insert("retry-after", "720".parse().unwrap());
        Failure::http(429, &h).record(&mut item, 0);
        assert_eq!(
            item.archive_failure.as_ref().unwrap().retry_at_ms,
            Some(720000)
        );
        for (code, reason) in [("-5103144", P::MissingToken), ("-5103142", P::Expired)] {
            h.insert("x-videoerrno", code.parse().unwrap());
            Failure::http(400, &h).record(&mut item, 0);
            assert_eq!(item.archive_failure.as_ref().unwrap().reason, reason);
            assert!(!due(&item, i64::MAX));
        }
        for seconds in [60, 300, 900, 3600, 3600] {
            Failure::from(P::Network).record(&mut item, 0);
            assert!(!due(&item, seconds * 1000 - 1));
            assert!(due(&item, seconds * 1000));
        }
    }
}

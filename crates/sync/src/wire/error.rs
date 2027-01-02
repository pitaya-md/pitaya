use language::tr;
use serde_json::Value;
use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubscriptionBlock {
    Required,
    Expired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerErrorKind {
    /// Worth retrying.
    Transient,
    Permanent,
    Unauthorized,
    Forbidden,
    Subscription(SubscriptionBlock),
}

/// A response whose status was not a success.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{}",
    tr!(
        "the server answered {status}{detail}",
        detail = .detail.as_deref().map(|detail| format!(": {detail}")).unwrap_or_default()
    )
)]
pub struct ServerError {
    pub status: u16,
    pub kind: ServerErrorKind,
    pub code: Option<String>,
    pub detail: Option<String>,
}

impl ServerError {
    pub fn parse(status: u16, body: &[u8]) -> Self {
        let payload: Value = serde_json::from_slice(body).unwrap_or_default();
        let code = payload["code"].as_str().map(str::to_owned);
        let detail = [&payload["error"], &payload["message"]]
            .into_iter()
            .find(|value| !value.is_null())
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|detail| !detail.is_empty())
            .map(str::to_owned);
        let kind = match subscription_block(status, code.as_deref(), body) {
            Some(block) => ServerErrorKind::Subscription(block),
            None => match status {
                401 => ServerErrorKind::Unauthorized,
                403 => ServerErrorKind::Forbidden,
                429 | 500.. | ..=399 => ServerErrorKind::Transient,
                _ => ServerErrorKind::Permanent,
            },
        };
        Self {
            status,
            kind,
            code,
            detail,
        }
    }

    /// The file changed on the server since the version the request was based on.
    pub fn is_version_conflict(&self) -> bool {
        self.status == 409 && self.code.as_deref() == Some("conflict")
    }

    /// The change feed no longer reaches back to the client's cursor.
    pub fn is_cursor_expired(&self) -> bool {
        self.status == 410 && self.code.as_deref() == Some("cursor_expired")
    }
}

fn subscription_block(status: u16, code: Option<&str>, body: &[u8]) -> Option<SubscriptionBlock> {
    if !(400..500).contains(&status) {
        return None;
    }
    match code {
        Some("subscription_expired") => return Some(SubscriptionBlock::Expired),
        Some("subscription_required") => return Some(SubscriptionBlock::Required),
        _ => {}
    }
    let text = String::from_utf8_lossy(body).to_lowercase();
    if text.contains("subscription_expired") || text.contains("plan has expired") {
        return Some(SubscriptionBlock::Expired);
    }
    (status == 402 || text.contains("subscription_required") || text.contains("plan is required"))
        .then_some(SubscriptionBlock::Required)
}

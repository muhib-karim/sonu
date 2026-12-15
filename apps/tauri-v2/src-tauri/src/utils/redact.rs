use regex::Regex;
use std::sync::OnceLock;

static PREFIXED_KEY_RE: OnceLock<Option<Regex>> = OnceLock::new();
static BEARER_RE: OnceLock<Option<Regex>> = OnceLock::new();
static TOKEN_RE: OnceLock<Option<Regex>> = OnceLock::new();
static X_API_KEY_RE: OnceLock<Option<Regex>> = OnceLock::new();
static GENERIC_KEY_RE: OnceLock<Option<Regex>> = OnceLock::new();

/// Redacts potential API keys, bearer/token credentials, and high-entropy
/// secrets from error messages before logging or surfacing them to the UI.
///
/// All regular expressions are compiled once on first use without panicking.
pub fn sanitize_error_message(msg: &str) -> String {
    let mut current = msg.to_string();

    if let Some(re) = PREFIXED_KEY_RE
        .get_or_init(|| Regex::new(r"\b(?:sk|gsk|ghp|gho|github_pat|AIza)[a-zA-Z0-9_\-]{12,}").ok())
    {
        current = re.replace_all(&current, "***REDACTED***").into_owned();
    }

    if let Some(re) = BEARER_RE.get_or_init(|| Regex::new(r"(?i)(Bearer\s+)[a-zA-Z0-9_\-\.]+").ok())
    {
        current = re.replace_all(&current, "${1}***REDACTED***").into_owned();
    }

    if let Some(re) = TOKEN_RE.get_or_init(|| Regex::new(r"(?i)(Token\s+)[a-zA-Z0-9_\-\.]+").ok()) {
        current = re.replace_all(&current, "${1}***REDACTED***").into_owned();
    }

    if let Some(re) = X_API_KEY_RE.get_or_init(|| Regex::new(r"(?i)(x-api-key\s*[:=]\s*)\S+").ok())
    {
        current = re.replace_all(&current, "${1}***REDACTED***").into_owned();
    }

    if let Some(re) = GENERIC_KEY_RE.get_or_init(|| Regex::new(r"[a-zA-Z0-9]{32,}").ok()) {
        current = re.replace_all(&current, "***REDACTED***").into_owned();
    }

    current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_prefixed_keys_and_auth_headers() {
        let fake_sk = ["sk", "-proj-AbCdEfGhIjKlMnOpQrStUvWxYz123456"].concat();
        let fake_gsk = ["gsk", "_AbCdEfGhIjKlMnOpQrStUvWxYz123456"].concat();
        let raw_msg = format!(
            "HTTP 401: Authorization: Bearer {fake_sk} | Token my-secret.tok_99 | x-api-key: {fake_gsk}"
        );
        let sanitized = sanitize_error_message(&raw_msg);
        assert!(!sanitized.contains("AbCdEfGhIjKlMnOp"));
        assert!(!sanitized.contains("my-secret.tok_99"));
        assert!(sanitized.contains("Bearer ***REDACTED***"));
        assert!(sanitized.contains("Token ***REDACTED***"));
        assert!(sanitized.contains("x-api-key: ***REDACTED***"));
    }

    #[test]
    fn redacts_long_alphanumeric_secrets_without_mangling_normal_text() {
        let msg =
            "Provider returned 503 Service Unavailable for key AbCdEf0123456789GhIjKl9876543210";
        let sanitized = sanitize_error_message(msg);
        assert_eq!(
            sanitized,
            "Provider returned 503 Service Unavailable for key ***REDACTED***"
        );
    }
}

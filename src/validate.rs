use crate::error::Error;
use crate::target_url::normalize_target_url;

pub const MAX_SLUG_LEN: usize = 32;
pub const MAX_TARGET_BYTES: usize = 2048;

/// Copied from the server's `reservedSlugs` map. A new reserved name there is a
/// CLI list update. Checked before length and character rules.
const RESERVED: &[&str] = &[
    "admin",
    "login",
    "logout",
    "static",
    "health",
    "favicon.ico",
    "robots.txt",
    "api",
    "qr",
    "sitemap.xml",
    "favicon.svg",
    "apple-touch-icon.png",
    "site.webmanifest",
    "og.png",
    "winks",
    "assets",
    "index.html",
    "og-image.png",
    "icon-32.png",
    "icon-192.png",
    "icon-512.png",
];

pub fn validate_slug(slug: &str) -> Result<(), Error> {
    if RESERVED
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(slug))
    {
        return Err(Error::validation("Invalid slug: reserved"));
    }
    if slug.is_empty() || slug.len() > MAX_SLUG_LEN {
        return Err(Error::validation("Invalid slug: invalidLength"));
    }
    if !slug.bytes().all(is_base62) {
        return Err(Error::validation("Invalid slug: invalidCharacters"));
    }
    Ok(())
}

pub fn parse_id(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    if bytes.len() != 36 {
        return None;
    }
    for (index, byte) in bytes.iter().copied().enumerate() {
        let hyphen = matches!(index, 8 | 13 | 18 | 23);
        if hyphen {
            if byte != b'-' {
                return None;
            }
        } else if !byte.is_ascii_hexdigit() {
            return None;
        }
    }
    Some(raw.to_ascii_uppercase())
}

pub fn classify_link_ref(raw: &str) -> Result<LinkRef, Error> {
    if let Some(id) = parse_id(raw) {
        return Ok(LinkRef::Id(id));
    }
    validate_slug(raw)?;
    Ok(LinkRef::Slug(raw.to_string()))
}

pub enum LinkRef {
    Id(String),
    Slug(String),
}

/// Reject destination URLs the server would always refuse before a request.
///
/// Delegates to `normalize_target_url`, the port of the server's
/// `NormalizeTargetURL`, so the local reason strings are the server's.
/// `--idempotent` compares the same normalized form. Self-loop checks stay
/// on the server: the normalizer takes no host list.
pub fn validate_target_url(raw: &str) -> Result<(), Error> {
    normalize_target_url(raw)?;
    Ok(())
}

/// Accept the timestamp `PATCH` stores in `expiresAt`.
///
/// Go's `time.RFC3339` is `2006-01-02T15:04:05Z07:00`: a `T`, whole seconds,
/// and either `Z` or a numeric offset. Fractional seconds are `Invalid expiresAt.`
pub fn validate_expires_at(raw: &str) -> Result<String, Error> {
    if !is_go_rfc3339(raw) || chrono::DateTime::parse_from_rfc3339(raw).is_err() {
        return Err(Error::validation("Invalid expiresAt."));
    }
    Ok(raw.to_string())
}

fn is_go_rfc3339(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let (head, offset_ok) = match bytes.len() {
        20 => (&bytes[..19], bytes[19] == b'Z'),
        25 => (
            &bytes[..19],
            (bytes[19] == b'+' || bytes[19] == b'-')
                && bytes[22] == b':'
                && is_digits(&bytes[20..22])
                && is_digits(&bytes[23..25])
                && two_digit(&bytes[20..22]) <= 23
                && two_digit(&bytes[23..25]) <= 59,
        ),
        _ => return false,
    };
    offset_ok
        && head[4] == b'-'
        && head[7] == b'-'
        && head[10] == b'T'
        && head[13] == b':'
        && head[16] == b':'
        && is_digits(&head[0..4])
        && is_digits(&head[5..7])
        && is_digits(&head[8..10])
        && is_digits(&head[11..13])
        && is_digits(&head[14..16])
        && is_digits(&head[17..19])
}

fn is_digits(bytes: &[u8]) -> bool {
    bytes.iter().all(u8::is_ascii_digit)
}

fn two_digit(bytes: &[u8]) -> u8 {
    (bytes[0] - b'0') * 10 + (bytes[1] - b'0')
}

pub fn normalize_token(raw: &str) -> Result<String, Error> {
    let token = raw.trim();
    if token.is_empty() {
        return Err(Error::validation("The admin token is empty."));
    }
    if token
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(Error::validation(
            "The admin token must be a single secret value without whitespace. Do not include the Bearer prefix.",
        ));
    }
    Ok(token.to_string())
}

fn is_base62(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_slugs_are_rejected_before_charset_rules() {
        for slug in [
            "admin",
            "ADMIN",
            "login",
            "logout",
            "static",
            "Health",
            "favicon.ico",
            "robots.txt",
            "api",
            "qr",
            "sitemap.xml",
            "favicon.svg",
            "apple-touch-icon.png",
            "site.webmanifest",
            "og.png",
            "winks",
            "Winks",
            "assets",
            "ASSETS",
            "index.html",
            "og-image.png",
            "icon-32.png",
            "icon-192.png",
            "icon-512.png",
        ] {
            let err = validate_slug(slug).unwrap_err();
            assert_eq!(err.message, "Invalid slug: reserved", "{slug}");
            assert_eq!(err.exit_code, 3, "{slug}");
        }
        assert_eq!(
            validate_slug("not.reserved").unwrap_err().message,
            "Invalid slug: invalidCharacters"
        );
    }

    #[test]
    fn slug_length_and_charset() {
        assert!(validate_slug("A").is_ok());
        assert!(validate_slug(&"a".repeat(32)).is_ok());
        assert_eq!(
            validate_slug("").unwrap_err().message,
            "Invalid slug: invalidLength"
        );
        assert_eq!(
            validate_slug(&"a".repeat(33)).unwrap_err().message,
            "Invalid slug: invalidLength"
        );
        assert_eq!(
            validate_slug("bad-slug").unwrap_err().message,
            "Invalid slug: invalidCharacters"
        );
        assert_eq!(
            validate_slug("snow man").unwrap_err().message,
            "Invalid slug: invalidCharacters"
        );
    }

    #[test]
    fn uuid_classification_is_case_insensitive() {
        let id = "550e8400-e29b-41d4-a716-446655440000";
        match classify_link_ref(id).unwrap() {
            LinkRef::Id(parsed) => assert_eq!(parsed, id.to_ascii_uppercase()),
            LinkRef::Slug(_) => panic!("uuid was treated as a slug"),
        }
        assert!(parse_id("not-a-uuid").is_none());
        assert!(matches!(
            classify_link_ref("docs").unwrap(),
            LinkRef::Slug(_)
        ));
        assert!(classify_link_ref("bad-slug").is_err());
    }

    #[test]
    fn target_url_rules() {
        assert!(validate_target_url("https://example.com/a b").is_ok());
        assert!(validate_target_url("HTTP://Example.com").is_ok());
        assert_eq!(
            validate_target_url("ftp://example.com")
                .unwrap_err()
                .message,
            "Invalid targetURL: invalidScheme"
        );
        assert_eq!(
            validate_target_url("example.com").unwrap_err().message,
            "Invalid targetURL: unparseable"
        );
        assert_eq!(
            validate_target_url("https://").unwrap_err().message,
            "Invalid targetURL: unparseable"
        );
        let huge = format!("https://example.com/{}", "a".repeat(MAX_TARGET_BYTES));
        assert_eq!(
            validate_target_url(&huge).unwrap_err().message,
            "Invalid targetURL: tooLong"
        );
        assert_eq!(
            validate_target_url("https://example.com/\u{0000}")
                .unwrap_err()
                .message,
            "Invalid targetURL: controlCharacters"
        );
        // The server's rejection vectors (`target_url` tests): the old prefix
        // check accepted all of these, so `create` spent a wasted request.
        for input in [
            "https://exa mple.com/x",
            "https://[127.0.0.1]/x",
            "https://[not-an-ip]/x",
            "https://%zz.example.com/x",
            "https://exa%20mple.com/x",
            "https://example%40willc.pro/x",
            "https://example.com:abc/x",
            "https:///page",
            "https:example.com",
            // A scheme that is not even syntactically a scheme is
            // `unparseable` on the server, not `invalidScheme`.
            "1http://example.com/x",
        ] {
            let err = validate_target_url(input).unwrap_err();
            assert_eq!(err.message, "Invalid targetURL: unparseable", "{input}");
            assert_eq!(err.exit_code, 3, "{input}");
            assert_eq!(err.status, None, "{input}");
        }
        // Raw length fits, but percent-encoding the spaces pushes the
        // normalized form past the limit, as on the server.
        let expanded = format!("https://example.com/{}", " ".repeat(1000));
        assert_eq!(
            validate_target_url(&expanded).unwrap_err().message,
            "Invalid targetURL: tooLong"
        );
        // Like the server, a destination port is any run of digits, with no
        // 1..=65535 range check (see `destination_ports_match_the_server`).
        assert!(validate_target_url("https://example.com:99999/x").is_ok());
        assert!(validate_target_url("https://example.com:65536/x").is_ok());
        // A real IPv6 literal passes; self-loop hosts pass locally too,
        // because that check stays on the server.
        assert!(validate_target_url("https://[::1]/x").is_ok());
        assert!(validate_target_url("https://willc.pro/already").is_ok());
    }

    #[test]
    fn expires_at_matches_the_server_rfc3339_rule() {
        for value in [
            "2026-12-31T23:59:59Z",
            "2026-12-31T23:59:59+00:00",
            "2026-06-01T12:00:00-07:00",
            "2024-02-29T00:00:00Z",
            "2020-01-01T00:00:00Z",
            "2026-12-31T23:59:59+23:59",
        ] {
            assert_eq!(validate_expires_at(value).unwrap(), value, "{value}");
        }
        for value in [
            "",
            "tomorrow",
            "2026-12-31T23:59:59.5Z",
            "2026-12-31T23:59:59.000Z",
            "2026-12-31t23:59:59Z",
            "2026-12-31T23:59:59z",
            "2026-12-31 23:59:59Z",
            "2026-12-31T23:59:59+0000",
            "2026-02-29T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-12-31T24:00:00Z",
            "2026-12-31T23:59:59+24:00",
        ] {
            let err = validate_expires_at(value).unwrap_err();
            assert_eq!(err.message, "Invalid expiresAt.", "{value}");
            assert_eq!(err.exit_code, 3, "{value}");
            assert_eq!(err.status, None, "{value}");
        }
    }

    #[test]
    fn token_normalization_rejects_bearer_prefix() {
        assert_eq!(normalize_token("  abc123  ").unwrap(), "abc123");
        assert!(normalize_token("Bearer abc123").is_err());
        assert!(normalize_token("   ").is_err());
    }
}

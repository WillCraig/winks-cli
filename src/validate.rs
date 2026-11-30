use crate::error::Error;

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
/// `--idempotent` compares the server's normalized form (`target_url`).
/// Self-loop checks stay on the server.
pub fn validate_target_url(raw: &str) -> Result<(), Error> {
    if raw.is_empty() {
        return Err(Error::validation("Invalid targetURL: unparseable"));
    }
    if raw.len() > MAX_TARGET_BYTES {
        return Err(Error::validation("Invalid targetURL: tooLong"));
    }
    if raw.chars().any(char::is_control) {
        return Err(Error::validation("Invalid targetURL: controlCharacters"));
    }
    let Some((scheme, rest)) = raw.split_once(':') else {
        return Err(Error::validation("Invalid targetURL: unparseable"));
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(Error::validation("Invalid targetURL: invalidScheme"));
    }
    if scheme.bytes().any(|byte| !is_scheme_byte(byte)) {
        return Err(Error::validation("Invalid targetURL: unparseable"));
    }
    let Some(after_slashes) = rest.strip_prefix("//") else {
        return Err(Error::validation("Invalid targetURL: unparseable"));
    };
    let authority = after_slashes.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if host.is_empty() || host == ":" {
        return Err(Error::validation("Invalid targetURL: unparseable"));
    }
    Ok(())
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

fn is_scheme_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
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
    }

    #[test]
    fn token_normalization_rejects_bearer_prefix() {
        assert_eq!(normalize_token("  abc123  ").unwrap(), "abc123");
        assert!(normalize_token("Bearer abc123").is_err());
        assert!(normalize_token("   ").is_err());
    }
}

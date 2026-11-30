//! Destination normalization copied from winks-LTS `NormalizeTargetURL`.
//!
//! `--idempotent` compares these forms. Percent-encoding and IDNA follow the
//! server. Self-loop rejection stays on the server, so this port takes no host
//! list.

use crate::error::Error;
use crate::validate::MAX_TARGET_BYTES;

const USERINFO_EXTRA: &[u8] = b"!$&'()*+,;=:";
const QUERY_EXTRA: &[u8] = b"!$&'()*+,;=:@/?";
const PATH_EXTRA: &[u8] = b"!$&'()*+,;=:@/";

pub fn normalize_target_url(raw: &str) -> Result<String, Error> {
    if raw.len() > MAX_TARGET_BYTES {
        return Err(too_long());
    }
    if raw.chars().any(char::is_control) {
        return Err(controls());
    }
    let Some(colon) = raw.find(':') else {
        return Err(unparseable());
    };
    if colon == 0 || !valid_scheme(&raw[..colon]) {
        return Err(unparseable());
    }
    let scheme = &raw[..colon];
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(invalid_scheme());
    }
    let Some(remainder) = raw[colon + 1..].strip_prefix("//") else {
        return Err(unparseable());
    };
    let authority_end = remainder.find(['/', '?', '#']).unwrap_or(remainder.len());
    let (userinfo, host, port) = normalize_authority(&remainder[..authority_end])?;
    let (path, query, fragment) = normalize_suffix(&remainder[authority_end..]);
    let normalized = format!("{scheme}://{userinfo}{host}{port}{path}{query}{fragment}");
    if normalized.len() > MAX_TARGET_BYTES {
        return Err(too_long());
    }
    Ok(normalized)
}

/// True when both destinations are the same link after server normalization.
///
/// If either side cannot be normalized, compare the raw strings so a broken URL
/// is not treated as a match for a different stored destination.
pub fn equivalent_target_urls(stored: &str, requested: &str) -> bool {
    match (
        normalize_target_url(stored),
        normalize_target_url(requested),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => stored == requested,
    }
}

fn normalize_authority(authority: &str) -> Result<(String, String, String), Error> {
    let (userinfo, hostport) = if let Some(at) = authority.rfind('@') {
        let userinfo = format!(
            "{}@",
            normalize_url_component(&authority[..at], USERINFO_EXTRA)
        );
        (userinfo, &authority[at + 1..])
    } else {
        (String::new(), authority)
    };
    let (host, port) = split_host_port(hostport).ok_or_else(unparseable)?;
    if host.is_empty() {
        return Err(unparseable());
    }
    let host = rewrite_ipv6_zone(host);
    let decoded = path_unescape(&host).map_err(|_| unparseable())?;
    if decoded.is_empty() || host_has_forbidden(&decoded) {
        return Err(unparseable());
    }
    if decoded.starts_with('[') {
        validate_ipv6_literal(&decoded)?;
    }
    let normalized_host = if host.is_ascii() {
        host
    } else {
        idna::domain_to_ascii_strict(&decoded).map_err(|_| unparseable())?
    };
    Ok((userinfo, normalized_host, port.to_string()))
}

fn normalize_suffix(suffix: &str) -> (String, String, String) {
    let (suffix, fragment) = match suffix.split_once('#') {
        Some((before, fragment)) => (
            before,
            format!("#{}", normalize_url_component(fragment, QUERY_EXTRA)),
        ),
        None => (suffix, String::new()),
    };
    let (path, query) = match suffix.split_once('?') {
        Some((path, query)) => (
            path,
            format!("?{}", normalize_url_component(query, QUERY_EXTRA)),
        ),
        None => (suffix, String::new()),
    };
    (normalize_url_component(path, PATH_EXTRA), query, fragment)
}

fn split_host_port(authority: &str) -> Option<(&str, &str)> {
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let end = rest.find(']')?;
        let bracket = end + 1;
        (&authority[..=bracket], &authority[bracket + 1..])
    } else if let Some(colon) = authority.rfind(':') {
        let host = &authority[..colon];
        if host.contains(':') {
            return None;
        }
        (host, &authority[colon..])
    } else {
        (authority, "")
    };
    if !port.is_empty() {
        let bytes = port.as_bytes();
        if bytes.first() != Some(&b':') || bytes[1..].iter().any(|byte| !byte.is_ascii_digit()) {
            return None;
        }
    }
    Some((host, port))
}

fn rewrite_ipv6_zone(host: &str) -> String {
    if !host.starts_with('[') {
        return host.to_string();
    }
    let Some(zone) = host.find('%') else {
        return host.to_string();
    };
    if host[zone..].starts_with("%25") {
        return host.to_string();
    }
    format!("{}%25{}", &host[..zone], &host[zone + 1..])
}

fn path_unescape(raw: &str) -> Result<String, ()> {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() || !is_hex(bytes[index + 1]) || !is_hex(bytes[index + 2]) {
                return Err(());
            }
            let value = (hex_value(bytes[index + 1]) << 4) | hex_value(bytes[index + 2]);
            decoded.push(value);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| ())
}

fn host_has_forbidden(host: &str) -> bool {
    host.chars().any(|ch| {
        matches!(ch, '/' | '\\' | '?' | '#' | '@' | ' ' | '\t' | '\n' | '\r') || ch.is_control()
    })
}

fn validate_ipv6_literal(decoded_host: &str) -> Result<(), Error> {
    let Some(inner) = decoded_host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return Err(unparseable());
    };
    let literal = match inner.find('%') {
        Some(zone) if zone + 1 >= inner.len() => return Err(unparseable()),
        Some(zone) => &inner[..zone],
        None => inner,
    };
    if !literal.contains(':') || literal.parse::<std::net::Ipv6Addr>().is_err() {
        return Err(unparseable());
    }
    Ok(())
}

fn normalize_url_component(raw: &str, allowed: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let bytes = raw.as_bytes();
    let mut normalized = String::with_capacity(raw.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%'
            && index + 2 < bytes.len()
            && is_hex(bytes[index + 1])
            && is_hex(bytes[index + 2])
        {
            normalized.push('%');
            normalized.push(bytes[index + 1] as char);
            normalized.push(bytes[index + 2] as char);
            index += 3;
            continue;
        }
        if byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'.' | b'_' | b'~')
            || allowed.contains(&byte)
        {
            normalized.push(byte as char);
        } else {
            normalized.push('%');
            normalized.push(HEX[(byte >> 4) as usize] as char);
            normalized.push(HEX[(byte & 0x0f) as usize] as char);
        }
        index += 1;
    }
    normalized
}

fn valid_scheme(scheme: &str) -> bool {
    let bytes = scheme.as_bytes();
    match bytes.first() {
        Some(first) if first.is_ascii_alphabetic() => bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')),
        _ => false,
    }
}

fn is_hex(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

fn hex_value(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => 0,
    }
}

fn unparseable() -> Error {
    Error::validation("Invalid targetURL: unparseable")
}

fn invalid_scheme() -> Error {
    Error::validation("Invalid targetURL: invalidScheme")
}

fn too_long() -> Error {
    Error::validation("Invalid targetURL: tooLong")
}

fn controls() -> Error {
    Error::validation("Invalid targetURL: controlCharacters")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foundation_normalization_fixtures() {
        let cases = [
            (
                "https://example.com/page?q=1",
                "https://example.com/page?q=1",
            ),
            ("http://example.com", "http://example.com"),
            ("https://example.com/a b", "https://example.com/a%20b"),
            (
                "HTTPS://Example.COM/a b?q=x y#frag ment",
                "HTTPS://Example.COM/a%20b?q=x%20y#frag%20ment",
            ),
            (
                "https://example.com/é?q=café",
                "https://example.com/%C3%A9?q=caf%C3%A9",
            ),
            ("https://example.com/%zz", "https://example.com/%25zz"),
            ("https://example.com/a%2fb", "https://example.com/a%2fb"),
            ("https://example.com/a|b", "https://example.com/a%7Cb"),
            ("https://example.com/a?b%zz", "https://example.com/a?b%25zz"),
            (
                "https://user name:pa ss@example.com/x",
                "https://user%20name:pa%20ss@example.com/x",
            ),
            ("https://example.com/a\\b", "https://example.com/a%5Cb"),
            ("https://例え.テスト/x", "https://xn--r8jz45g.xn--zckzah/x"),
            ("https://%65xample.com/x", "https://%65xample.com/x"),
            (
                "https://example.com/a[ ]b?x=[ ]{}|\\^`<>\"",
                "https://example.com/a%5B%20%5Db?x=%5B%20%5D%7B%7D%7C%5C%5E%60%3C%3E%22",
            ),
            ("https://example.com/a#b#c", "https://example.com/a#b%23c"),
            ("https://foo@@example.com/x", "https://foo%40@example.com/x"),
            ("https://[::1]/x", "https://[::1]/x"),
            ("https://[::1]:8080/x", "https://[::1]:8080/x"),
            ("https://[::1%en0]/x", "https://[::1%25en0]/x"),
            ("https://[::1%25en0]/x", "https://[::1%25en0]/x"),
        ];
        for (input, want) in cases {
            let got = normalize_target_url(input).unwrap_or_else(|err| panic!("{input}: {err}"));
            assert_eq!(got, want, "{input}");
            let again = normalize_target_url(&got).unwrap_or_else(|err| panic!("{want}: {err}"));
            assert_eq!(again, want, "not idempotent: {input}");
        }
    }

    #[test]
    fn destination_ports_match_the_server() {
        for port in [
            "",
            ":",
            ":01",
            ":65535",
            ":65536",
            ":1234567890123456789012345",
        ] {
            let input = format!("https://example.com{port}/x");
            assert_eq!(normalize_target_url(&input).unwrap(), input, "{port}");
        }
        for port in [":abc", ":-1", ":+80", ":80.0", ":8 0"] {
            let err = normalize_target_url(&format!("https://example.com{port}/x")).unwrap_err();
            assert_eq!(err.message, "Invalid targetURL: unparseable", "{port}");
        }
    }

    #[test]
    fn rejections_match_the_server_except_self_loop() {
        let unparseable = [
            "",
            "not-a-url",
            "https:///page",
            "https:example.com",
            "https://exa mple.com/x",
            "https://%zz.example.com/x",
            "https://exa%20mple.com/x",
            "https://example%40willc.pro/x",
            "https://[not-an-ip]/x",
            "https://[127.0.0.1]/x",
        ];
        for input in unparseable {
            assert_eq!(
                normalize_target_url(input).unwrap_err().message,
                "Invalid targetURL: unparseable",
                "{input}"
            );
        }
        assert_eq!(
            normalize_target_url("javascript:alert(1)")
                .unwrap_err()
                .message,
            "Invalid targetURL: invalidScheme"
        );
        assert_eq!(
            normalize_target_url("ftp://example.com/x")
                .unwrap_err()
                .message,
            "Invalid targetURL: invalidScheme"
        );
        for control in (0u8..0x20).chain(std::iter::once(0x7f)) {
            let input = format!("https://example.com/a{}b", char::from(control));
            assert_eq!(
                normalize_target_url(&input).unwrap_err().message,
                "Invalid targetURL: controlCharacters",
                "{control:#x}"
            );
        }
        assert_eq!(
            normalize_target_url("https://example.com/a\u{0085}b")
                .unwrap_err()
                .message,
            "Invalid targetURL: controlCharacters"
        );
        let prefix = "https://example.com/";
        let exact = format!("{prefix}{}", "a".repeat(MAX_TARGET_BYTES - prefix.len()));
        assert_eq!(normalize_target_url(&exact).unwrap(), exact);
        assert_eq!(
            normalize_target_url(&format!("{exact}a"))
                .unwrap_err()
                .message,
            "Invalid targetURL: tooLong"
        );
        assert_eq!(
            normalize_target_url(&format!("{prefix}{}", " ".repeat(1000)))
                .unwrap_err()
                .message,
            "Invalid targetURL: tooLong"
        );
        assert_eq!(
            normalize_target_url(&format!("{prefix}{}", "é".repeat(500)))
                .unwrap_err()
                .message,
            "Invalid targetURL: tooLong"
        );
    }

    #[test]
    fn self_loop_hosts_are_normalized_and_not_rejected() {
        for input in [
            "https://WILLC.PRO/x",
            "https://willc.pro:8080/x",
            "https://www.willc.pro/alias",
            "https://WWW.Willc.Pro/alias",
            "https://%77illc.pro/x",
            "https://xn--r8jz45g.xn--zckzah/x",
            "https://willc.pro./x",
        ] {
            assert_eq!(normalize_target_url(input).unwrap(), input, "{input}");
        }
        assert_eq!(
            normalize_target_url("https://例え.テスト/x").unwrap(),
            "https://xn--r8jz45g.xn--zckzah/x"
        );
    }

    #[test]
    fn equivalent_urls_follow_normalization() {
        assert!(equivalent_target_urls(
            "https://example.com/a%20b",
            "https://example.com/a b"
        ));
        assert!(equivalent_target_urls(
            "https://xn--r8jz45g.xn--zckzah/x",
            "https://例え.テスト/x"
        ));
        assert!(!equivalent_target_urls(
            "https://example.com/docs",
            "https://example.com/other"
        ));
        assert!(!equivalent_target_urls(
            "https://example.com/docs",
            "HTTPS://Example.COM/docs"
        ));
        assert!(!equivalent_target_urls(
            "https://example.com/a%2fb",
            "https://example.com/a%2Fb"
        ));
    }
}

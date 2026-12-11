use std::io::Read;
use std::time::Duration;

use reqwest::blocking::{Client as HttpClient, Response};
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::Error;
use crate::model::Link;

const MAX_BODY_BYTES: usize = 2_000_000;

pub struct Client {
    http: HttpClient,
    base: String,
    token: Option<String>,
    retries: u32,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Client")
            .field("base", &self.base)
            .field("token", &self.token.as_ref().map(|_| "[redacted]"))
            .field("retries", &self.retries)
            .finish()
    }
}

impl Client {
    pub fn new(
        base: &str,
        token: Option<String>,
        timeout: Duration,
        retries: u32,
    ) -> Result<Self, Error> {
        let connect_timeout = Duration::from_secs(10).min(timeout);
        let http = HttpClient::builder()
            .timeout(timeout)
            .connect_timeout(connect_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(format!("winks/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|err| Error::network(format!("Could not build the HTTP client: {err}")))?;
        Ok(Self {
            http,
            base: base.trim_end_matches('/').to_string(),
            token,
            retries,
        })
    }

    /// Prove the bearer token. Prefer HEAD so a healthy check does not download
    /// the link list. Fall back to GET when this server has no HEAD route.
    pub fn probe_auth(&self) -> Result<(), Error> {
        let response = self.send(reqwest::Method::HEAD, "/api/links", None, true, true)?;
        if head_not_implemented(response.status()) {
            drop(response);
            let response = self.send(reqwest::Method::GET, "/api/links", None, true, true)?;
            return accept_auth(response, true);
        }
        // A HEAD response's Content-Length is the size the GET body would
        // have, not bytes received, so it must not trip the body ceiling.
        accept_auth(response, false)
    }

    pub fn health(&self) -> Result<u16, Error> {
        let response = self.send(reqwest::Method::GET, "/health", None, false, true)?;
        let status = response.status();
        if status.is_success() {
            Ok(status.as_u16())
        } else {
            let body = read_limited(response)?;
            Err(map_status(status, &body))
        }
    }

    pub fn list(&self) -> Result<Vec<Link>, Error> {
        let response = self.send(reqwest::Method::GET, "/api/links", None, true, true)?;
        let (status, body) = read_text(response)?;
        if !status.is_success() {
            return Err(map_status(status, &body));
        }
        let value: Value = parse_json(&body, status)?;
        let links = match value.get("links") {
            None | Some(Value::Null) => Value::Array(Vec::new()),
            Some(other) => other.clone(),
        };
        serde_json::from_value(links).map_err(|_| {
            Error::server("The link list was not valid JSON.").with_status(status.as_u16())
        })
    }

    pub fn get(&self, id: &str) -> Result<Link, Error> {
        let path = format!("/api/links/{id}");
        self.json(reqwest::Method::GET, &path, None, true, true)
    }

    pub fn create(&self, target: &str, slug: Option<&str>) -> Result<Link, Error> {
        self.json(
            reqwest::Method::POST,
            "/api/links",
            Some(create_body(target, slug)),
            true,
            false,
        )
    }

    pub fn update(&self, id: &str, body: Value) -> Result<Link, Error> {
        let path = format!("/api/links/{id}");
        self.json(reqwest::Method::PATCH, &path, Some(body), true, true)
    }

    pub fn delete(&self, id: &str) -> Result<(), Error> {
        let path = format!("/api/links/{id}");
        let response = self.send(reqwest::Method::DELETE, &path, None, true, false)?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            let body = read_limited(response)?;
            Err(map_status(status, &body))
        }
    }

    /// HEAD an absolute public URL. Never sends the bearer token.
    ///
    /// Redirects stay disabled, so a 302 is the result instead of a followed click.
    pub fn head_public(&self, url: &str) -> Result<(u16, Option<String>), Error> {
        let parsed = url::Url::parse(url).map_err(|_| {
            Error::server(format!(
                "Cannot resolve '{url}': the short URL is not absolute."
            ))
        })?;
        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err(Error::server(format!(
                "Cannot resolve '{url}': expected an http or https short URL."
            )));
        }
        let response = self.send_url(reqwest::Method::HEAD, url, None, false, true)?;
        let status = response.status().as_u16();
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string);
        Ok((status, location))
    }

    pub fn qr(&self, slug: &str) -> Result<Vec<u8>, Error> {
        let path = format!("/qr/{slug}");
        let response = self.send(reqwest::Method::GET, &path, None, false, true)?;
        let status = response.status();
        let bytes = read_bytes_limited(response, "The QR response is too large.", true)?;
        if status.is_success() {
            if bytes.is_empty() {
                return Err(
                    Error::server("The QR response was empty.").with_status(status.as_u16())
                );
            }
            return Ok(bytes);
        }
        let body = String::from_utf8_lossy(&bytes);
        Err(map_status(status, &body))
    }

    fn json(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
        auth: bool,
        retry: bool,
    ) -> Result<Link, Error> {
        let response = self.send(method, path, body.as_ref(), auth, retry)?;
        let (status, text) = read_text(response)?;
        if !status.is_success() {
            return Err(map_status(status, &text));
        }
        parse_json(&text, status)
    }

    fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        auth: bool,
        retry: bool,
    ) -> Result<Response, Error> {
        let url = format!("{}{path}", self.base);
        self.send_url(method, &url, body, auth, retry)
    }

    fn send_url(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<&Value>,
        auth: bool,
        retry: bool,
    ) -> Result<Response, Error> {
        if auth && self.token.is_none() {
            return Err(crate::error::no_token());
        }
        let mut attempt = 0u32;
        loop {
            let mut request = self.http.request(method.clone(), url);
            if auth {
                if let Some(token) = &self.token {
                    request = request.bearer_auth(token);
                }
            }
            if let Some(body) = body {
                request = request.json(body);
            }
            match request.send() {
                Ok(response)
                    if retry && retryable_status(response.status()) && attempt < self.retries =>
                {
                    backoff(attempt);
                    attempt += 1;
                }
                Ok(response) => return Ok(response),
                Err(err) if retry && retryable_error(&err) && attempt < self.retries => {
                    backoff(attempt);
                    attempt += 1;
                }
                Err(err) => return Err(self.transport(err)),
            }
        }
    }

    fn transport(&self, err: reqwest::Error) -> Error {
        let message = redact(&err.to_string(), self.token.as_deref());
        Error::network(message)
    }
}

fn create_body(target: &str, slug: Option<&str>) -> Value {
    let mut body = serde_json::Map::new();
    body.insert("targetURL".into(), Value::String(target.to_string()));
    if let Some(slug) = slug {
        body.insert("slug".into(), Value::String(slug.to_string()));
    }
    Value::Object(body)
}

fn read_text(response: Response) -> Result<(StatusCode, String), Error> {
    let status = response.status();
    let text = read_limited(response)?;
    Ok((status, text))
}

fn read_limited(response: Response) -> Result<String, Error> {
    let bytes = read_bytes_limited(response, "The response is too large.", true)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_bytes_limited(
    response: Response,
    too_large: &'static str,
    check_content_length: bool,
) -> Result<Vec<u8>, Error> {
    let status = response.status();
    let content_length = response.content_length();
    read_capped(response, content_length, check_content_length).map_err(|err| match err {
        CappedError::TooLarge => Error::server(too_large).with_status(status.as_u16()),
        CappedError::Io(err) => Error::network(format!("Could not read the response body: {err}"))
            .with_status(status.as_u16()),
    })
}

#[derive(Debug)]
enum CappedError {
    TooLarge,
    Io(std::io::Error),
}

/// Read at most `MAX_BODY_BYTES + 1` bytes, so an oversized body is refused
/// after buffering one byte past the ceiling rather than in full. A declared
/// `Content-Length` over the ceiling is refused before anything is read;
/// callers pass `check_content_length = false` for HEAD responses, whose
/// `Content-Length` describes a body that was not sent.
fn read_capped<R: Read>(
    reader: R,
    content_length: Option<u64>,
    check_content_length: bool,
) -> Result<Vec<u8>, CappedError> {
    if check_content_length && content_length.is_some_and(|length| length > MAX_BODY_BYTES as u64) {
        return Err(CappedError::TooLarge);
    }
    let mut bytes = Vec::new();
    reader
        .take(MAX_BODY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(CappedError::Io)?;
    if bytes.len() > MAX_BODY_BYTES {
        return Err(CappedError::TooLarge);
    }
    Ok(bytes)
}

fn parse_json<T: DeserializeOwned>(text: &str, status: StatusCode) -> Result<T, Error> {
    serde_json::from_str(text)
        .map_err(|_| Error::server("The response was not valid JSON.").with_status(status.as_u16()))
}

pub fn map_status(status: StatusCode, body: &str) -> Error {
    let reason = parse_reason(body);
    let fallback = if (300..400).contains(&status.as_u16()) {
        format!(
            "HTTP {}. winks does not follow redirects; set the server URL to the final https origin.",
            status.as_u16()
        )
    } else {
        format!("HTTP {}", status.as_u16())
    };
    let message = reason.clone().unwrap_or(fallback);
    let code = status.as_u16();
    let mut error = match code {
        400 => Error::validation(message),
        401 => Error::unauthorized(message),
        404 => Error::not_found(message),
        409 => Error::conflict(message),
        _ => Error::server(message),
    }
    .with_status(code);
    if let Some(reason) = reason {
        error = error.with_reason(reason);
    }
    error
}

fn parse_reason(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    value
        .get("reason")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(ToString::to_string)
}

fn retryable_status(status: StatusCode) -> bool {
    matches!(status.as_u16(), 502..=504)
}

/// Go's mux serves HEAD for a GET pattern. A server that does not is 404, 405, or 501.
fn head_not_implemented(status: StatusCode) -> bool {
    matches!(status.as_u16(), 404 | 405 | 501)
}

fn accept_auth(response: Response, expect_body: bool) -> Result<(), Error> {
    let status = response.status();
    let bytes = read_bytes_limited(response, "The response is too large.", expect_body)?;
    let body = String::from_utf8_lossy(&bytes);
    if status.is_success() {
        Ok(())
    } else {
        Err(map_status(status, &body))
    }
}

fn retryable_error(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect() || err.is_request()
}

fn backoff(attempt: u32) {
    let shift = attempt.min(5);
    let millis = 100u64.saturating_mul(1u64 << shift).min(2_000);
    std::thread::sleep(Duration::from_millis(millis));
}

pub fn redact(message: &str, token: Option<&str>) -> String {
    let Some(token) = token.filter(|token| !token.is_empty()) else {
        return message.to_string();
    };
    message.replace(token, "[redacted]")
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn maps_api_errors_and_redacts_tokens() {
        let err = map_status(
            StatusCode::CONFLICT,
            "{\"error\":true,\"reason\":\"Slug 'docs' is already in use.\"}\n",
        );
        assert_eq!(err.code, "conflict");
        assert_eq!(err.exit_code, 5);
        assert_eq!(err.status, Some(409));
        assert_eq!(
            err.reason.as_deref(),
            Some("Slug 'docs' is already in use.")
        );

        let err = map_status(StatusCode::UNAUTHORIZED, "not json");
        assert_eq!(err.code, "unauthorized");
        assert_eq!(err.reason, None);

        let secret = "super-secret-token";
        let redacted = redact(&format!("failed with {secret}"), Some(secret));
        assert!(!redacted.contains(secret));
        assert!(redacted.contains("[redacted]"));
    }

    #[test]
    fn capped_reader_accepts_a_body_at_the_ceiling() {
        let bytes = read_capped(Cursor::new(vec![b'x'; MAX_BODY_BYTES]), None, true).unwrap();
        assert_eq!(bytes.len(), MAX_BODY_BYTES);
    }

    #[test]
    fn capped_reader_rejects_a_body_over_the_ceiling_without_a_content_length() {
        let err = read_capped(Cursor::new(vec![b'x'; MAX_BODY_BYTES + 1]), None, true).unwrap_err();
        assert!(matches!(err, CappedError::TooLarge));
    }

    #[test]
    fn capped_reader_rejects_on_content_length_before_reading() {
        let mut cursor = Cursor::new(vec![b'x'; MAX_BODY_BYTES + 1]);
        let err = read_capped(&mut cursor, Some((MAX_BODY_BYTES + 1) as u64), true).unwrap_err();
        assert!(matches!(err, CappedError::TooLarge));
        assert_eq!(cursor.position(), 0);
    }

    #[test]
    fn capped_reader_ignores_content_length_when_no_body_is_expected() {
        // HEAD: Content-Length is the would-be GET size, not received bytes.
        let bytes = read_capped(
            Cursor::new(b"ok".to_vec()),
            Some((MAX_BODY_BYTES + 1) as u64),
            false,
        )
        .unwrap();
        assert_eq!(bytes, b"ok");
    }
}

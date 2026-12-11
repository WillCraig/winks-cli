use serde_json::Value;

pub const EXIT_OK: i32 = 0;
pub const EXIT_UNEXPECTED: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_VALIDATION: i32 = 3;
pub const EXIT_NOT_FOUND: i32 = 4;
pub const EXIT_CONFLICT: i32 = 5;
pub const EXIT_UNAUTHORIZED: i32 = 6;
pub const EXIT_NETWORK: i32 = 7;
pub const EXIT_SERVER: i32 = 8;
pub const EXIT_UNAVAILABLE: i32 = 9;

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct Error {
    pub code: &'static str,
    pub exit_code: i32,
    pub message: String,
    pub status: Option<u16>,
    pub reason: Option<String>,
    pub details: Option<Value>,
    /// The platform keychain itself was unreachable (no Secret Service
    /// daemon, locked store, ...), as opposed to a usable keychain that
    /// returned an error. Reads treat this as "no token here"; writes and
    /// deletes still surface it as exit 9.
    pub keychain_unavailable: bool,
}

impl Error {
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new("usage", EXIT_USAGE, message)
    }

    pub fn confirmation(message: impl Into<String>) -> Self {
        Self::new("confirmation_required", EXIT_USAGE, message)
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::new("validation", EXIT_VALIDATION, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new("not_found", EXIT_NOT_FOUND, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new("conflict", EXIT_CONFLICT, message)
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new("unauthorized", EXIT_UNAUTHORIZED, message)
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new("network", EXIT_NETWORK, message)
    }

    pub fn server(message: impl Into<String>) -> Self {
        Self::new("server", EXIT_SERVER, message)
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new("unavailable", EXIT_UNAVAILABLE, message)
    }

    pub fn keychain_unavailable(message: impl Into<String>) -> Self {
        let mut err = Self::new("unavailable", EXIT_UNAVAILABLE, message);
        err.keychain_unavailable = true;
        err
    }

    pub fn is_keychain_unavailable(&self) -> bool {
        self.keychain_unavailable
    }

    pub fn io(err: std::io::Error) -> Self {
        if err.kind() == std::io::ErrorKind::BrokenPipe {
            Self::new("io", EXIT_OK, "broken pipe")
        } else {
            Self::new("io", EXIT_UNEXPECTED, err.to_string())
        }
    }

    pub fn with_status(mut self, status: u16) -> Self {
        self.status = Some(status);
        self
    }

    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }

    fn new(code: &'static str, exit_code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            exit_code,
            message: message.into(),
            status: None,
            reason: None,
            details: None,
            keychain_unavailable: false,
        }
    }
}

pub fn no_token() -> Error {
    Error::unauthorized(
        "No admin token is configured. Run `winks auth login`, set WINKS_TOKEN, or pass --token-stdin.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_are_distinct_for_the_main_kinds() {
        let codes = [
            Error::validation("v").exit_code,
            Error::not_found("n").exit_code,
            Error::conflict("c").exit_code,
            Error::unauthorized("a").exit_code,
            Error::network("net").exit_code,
            Error::server("s").exit_code,
            Error::unavailable("u").exit_code,
            Error::io(std::io::Error::other("io")).exit_code,
        ];
        let mut unique = codes.to_vec();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), codes.len());
        assert_eq!(
            Error::usage("u").exit_code,
            Error::confirmation("c").exit_code
        );
        assert_eq!(Error::confirmation("c").code, "confirmation_required");
    }
}

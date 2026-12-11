use crate::error::Error;
use crate::validate::normalize_token;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenSource {
    Stdin,
    Env,
    Keychain,
    None,
}

impl TokenSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stdin => "stdin",
            Self::Env => "env",
            Self::Keychain => "keychain",
            Self::None => "none",
        }
    }
}

pub struct ResolvedToken {
    value: Option<String>,
    pub source: TokenSource,
    /// The keychain was consulted but unreachable, so `source` is `None`
    /// because there is no readable token here, not because none is stored.
    pub keychain_unavailable: bool,
}

impl ResolvedToken {
    pub fn value(&self) -> Option<&str> {
        self.value.as_deref()
    }
}

impl std::fmt::Debug for ResolvedToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ResolvedToken")
            .field("value", &self.value.as_ref().map(|_| "[redacted]"))
            .field("source", &self.source)
            .field("keychain_unavailable", &self.keychain_unavailable)
            .finish()
    }
}

pub trait SecretStore {
    fn get(&self) -> Result<Option<String>, Error>;
}

pub fn resolve_token(
    stdin_token: Option<&str>,
    env_token: Result<&str, std::env::VarError>,
    allow_keychain: bool,
    store: &dyn SecretStore,
) -> Result<ResolvedToken, Error> {
    if let Some(raw) = stdin_token {
        return Ok(ResolvedToken {
            value: Some(normalize_token(raw)?),
            source: TokenSource::Stdin,
            keychain_unavailable: false,
        });
    }
    match env_token {
        Ok("") => {
            return Err(Error::validation("WINKS_TOKEN is set but empty."));
        }
        Ok(raw) => {
            return Ok(ResolvedToken {
                value: Some(normalize_token(raw)?),
                source: TokenSource::Env,
                keychain_unavailable: false,
            });
        }
        Err(std::env::VarError::NotPresent) => {}
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err(Error::validation("WINKS_TOKEN is not valid Unicode."));
        }
    }
    if !allow_keychain {
        return Ok(ResolvedToken {
            value: None,
            source: TokenSource::None,
            keychain_unavailable: false,
        });
    }
    match store.get() {
        Ok(Some(raw)) => Ok(ResolvedToken {
            value: Some(normalize_token(&raw)?),
            source: TokenSource::Keychain,
            keychain_unavailable: false,
        }),
        Ok(None) => Ok(ResolvedToken {
            value: None,
            source: TokenSource::None,
            keychain_unavailable: false,
        }),
        // Reads degrade: an unreachable keychain (no Secret Service daemon,
        // locked store) means "no token here", not a failed command.
        // `auth login`/`auth logout` never reach this path and keep exit 9.
        Err(err) if err.is_keychain_unavailable() => Ok(ResolvedToken {
            value: None,
            source: TokenSource::None,
            keychain_unavailable: true,
        }),
        Err(err) => Err(err),
    }
}

pub fn keychain_disabled_value(value: Option<&str>) -> bool {
    matches!(
        value.map(str::trim).map(|value| value.to_ascii_lowercase()),
        Some(value) if matches!(value.as_str(), "1" | "true" | "yes")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct PanicStore;
    impl SecretStore for PanicStore {
        fn get(&self) -> Result<Option<String>, Error> {
            panic!("keychain should not be read");
        }
    }

    struct MemoryStore(Option<String>);
    impl SecretStore for MemoryStore {
        fn get(&self) -> Result<Option<String>, Error> {
            Ok(self.0.clone())
        }
    }

    struct PlatformFailureStore;
    impl SecretStore for PlatformFailureStore {
        fn get(&self) -> Result<Option<String>, Error> {
            Err(Error::keychain_unavailable(
                "Keychain error: Platform secure storage failure: DBus error: no session bus",
            ))
        }
    }

    #[test]
    fn stdin_and_env_skip_the_keychain() {
        let resolved =
            resolve_token(Some(" stdin-token "), Ok("env-token"), true, &PanicStore).unwrap();
        assert_eq!(resolved.value(), Some("stdin-token"));
        assert_eq!(resolved.source, TokenSource::Stdin);

        let resolved = resolve_token(None, Ok("env-token"), true, &PanicStore).unwrap();
        assert_eq!(resolved.source, TokenSource::Env);
        assert!(!format!("{resolved:?}").contains("env-token"));
    }

    #[test]
    fn empty_env_does_not_fall_through_to_the_keychain() {
        let err = resolve_token(None, Ok(""), true, &PanicStore).unwrap_err();
        assert_eq!(err.code, "validation");
    }

    #[test]
    fn keychain_is_optional() {
        let resolved = resolve_token(
            None,
            Err(std::env::VarError::NotPresent),
            false,
            &PanicStore,
        )
        .unwrap();
        assert_eq!(resolved.source, TokenSource::None);
        assert!(resolved.value().is_none());
        assert!(!resolved.keychain_unavailable);

        let resolved = resolve_token(
            None,
            Err(std::env::VarError::NotPresent),
            true,
            &MemoryStore(Some("stored".into())),
        )
        .unwrap();
        assert_eq!(resolved.source, TokenSource::Keychain);
        assert_eq!(resolved.value(), Some("stored"));
        assert!(!resolved.keychain_unavailable);
    }

    #[test]
    fn platform_failure_on_read_means_no_token_and_marks_keychain_unavailable() {
        let resolved = resolve_token(
            None,
            Err(std::env::VarError::NotPresent),
            true,
            &PlatformFailureStore,
        )
        .unwrap();
        assert_eq!(resolved.source, TokenSource::None);
        assert!(resolved.value().is_none());
        assert!(resolved.keychain_unavailable);

        // Other keychain errors still propagate instead of degrading.
        struct AmbiguousStore;
        impl SecretStore for AmbiguousStore {
            fn get(&self) -> Result<Option<String>, Error> {
                Err(Error::unavailable(
                    "More than one keychain item matches service 'winks-admin-token' and account 'winks'.",
                ))
            }
        }
        let err = resolve_token(
            None,
            Err(std::env::VarError::NotPresent),
            true,
            &AmbiguousStore,
        )
        .unwrap_err();
        assert_eq!(err.code, "unavailable");
        assert_eq!(err.exit_code, 9);
        assert!(!err.is_keychain_unavailable());
    }

    #[test]
    fn disable_flag_parsing() {
        assert!(keychain_disabled_value(Some(" TRUE ")));
        assert!(!keychain_disabled_value(Some("0")));
        assert!(!keychain_disabled_value(None));
    }
}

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
        });
    }
    match store.get()? {
        Some(raw) => Ok(ResolvedToken {
            value: Some(normalize_token(&raw)?),
            source: TokenSource::Keychain,
        }),
        None => Ok(ResolvedToken {
            value: None,
            source: TokenSource::None,
        }),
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

        let resolved = resolve_token(
            None,
            Err(std::env::VarError::NotPresent),
            true,
            &MemoryStore(Some("stored".into())),
        )
        .unwrap();
        assert_eq!(resolved.source, TokenSource::Keychain);
        assert_eq!(resolved.value(), Some("stored"));
    }

    #[test]
    fn disable_flag_parsing() {
        assert!(keychain_disabled_value(Some(" TRUE ")));
        assert!(!keychain_disabled_value(Some("0")));
        assert!(!keychain_disabled_value(None));
    }
}

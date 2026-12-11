use crate::error::Error;
use crate::token::keychain_disabled_value;

/// Generic-password service. Matches `security find-generic-password -s winks-admin-token`.
pub const SERVICE: &str = "winks-admin-token";
/// Generic-password account. Matches `security find-generic-password -a winks`.
pub const ACCOUNT: &str = "winks";

pub fn disabled_from_env() -> bool {
    keychain_disabled_value(std::env::var("WINKS_DISABLE_KEYCHAIN").ok().as_deref())
}

pub fn get() -> Result<Option<String>, Error> {
    if disabled_from_env() {
        return Ok(None);
    }
    platform_get()
}

pub fn set(token: &str) -> Result<(), Error> {
    if disabled_from_env() {
        return Err(disabled_error());
    }
    platform_set(token)
}

pub fn delete() -> Result<bool, Error> {
    if disabled_from_env() {
        return Err(disabled_error());
    }
    platform_delete()
}

fn disabled_error() -> Error {
    Error::unavailable(
        "The OS keychain is disabled by WINKS_DISABLE_KEYCHAIN. Unset it to store the admin token, or pass WINKS_TOKEN for this command.",
    )
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn entry() -> Result<keyring::Entry, Error> {
    keyring::Entry::new(SERVICE, ACCOUNT).map_err(map_keyring)
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn platform_get() -> Result<Option<String>, Error> {
    match entry()?.get_password() {
        Ok(token) => Ok(Some(token)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(map_keyring(err)),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn platform_set(token: &str) -> Result<(), Error> {
    entry()?.set_password(token).map_err(map_keyring)
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn platform_delete() -> Result<bool, Error> {
    match entry()?.delete_credential() {
        Ok(()) => Ok(true),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(err) => Err(map_keyring(err)),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn map_keyring(err: keyring::Error) -> Error {
    match &err {
        // The platform store itself is unreachable (headless Linux with no
        // Secret Service daemon, locked store, ...). Tag it so token reads
        // can degrade to "no token here"; writes/deletes still exit 9.
        keyring::Error::PlatformFailure(_) | keyring::Error::NoStorageAccess(_) => {
            Error::keychain_unavailable(format!("Keychain error: {err}"))
        }
        keyring::Error::Ambiguous(_) => Error::unavailable(
            "More than one keychain item matches service 'winks-admin-token' and account 'winks'. Delete the extra item and retry.",
        ),
        _ => Error::unavailable(format!("Keychain error: {err}")),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn platform_get() -> Result<Option<String>, Error> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn platform_set(_token: &str) -> Result<(), Error> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn platform_delete() -> Result<bool, Error> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn unsupported() -> Error {
    Error::unavailable(
        "This operating system has no supported keychain backend. Set WINKS_TOKEN or pass --token-stdin.",
    )
}

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "linux", target_os = "windows")
))]
mod tests {
    use super::*;

    #[test]
    fn platform_failures_are_tagged_keychain_unavailable_but_still_exit_9() {
        let err = map_keyring(keyring::Error::PlatformFailure(Box::new(
            std::io::Error::other("DBus error"),
        )));
        assert!(err.is_keychain_unavailable(), "{err:?}");
        assert_eq!(err.code, "unavailable");
        assert_eq!(err.exit_code, 9);

        let err = map_keyring(keyring::Error::NoStorageAccess(Box::new(
            std::io::Error::other("locked"),
        )));
        assert!(err.is_keychain_unavailable(), "{err:?}");
        assert_eq!(err.exit_code, 9);

        let err = map_keyring(keyring::Error::Ambiguous(vec![]));
        assert!(!err.is_keychain_unavailable(), "{err:?}");
        assert_eq!(err.exit_code, 9);
    }
}

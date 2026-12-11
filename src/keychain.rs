use crate::config::DEFAULT_PROFILE;
use crate::error::Error;
use crate::token::keychain_disabled_value;

/// Generic-password service. Matches `security find-generic-password -s winks-admin-token`.
/// Every profile uses this service; profiles differ only by account.
pub const SERVICE: &str = "winks-admin-token";
/// Generic-password account for the default profile. Matches
/// `security find-generic-password -a winks`. Existing installs keep
/// working because the default profile still uses this account.
pub const ACCOUNT: &str = "winks";

/// The keychain account holding a profile's token: `winks` for the default
/// profile, `winks-<profile>` for a named one (for example `winks-local`).
pub fn account_for_profile(profile: &str) -> String {
    if profile == DEFAULT_PROFILE {
        ACCOUNT.to_string()
    } else {
        format!("{ACCOUNT}-{profile}")
    }
}

pub fn disabled_from_env() -> bool {
    keychain_disabled_value(std::env::var("WINKS_DISABLE_KEYCHAIN").ok().as_deref())
}

pub fn get_for_profile(profile: &str) -> Result<Option<String>, Error> {
    if disabled_from_env() {
        return Ok(None);
    }
    platform_get(&account_for_profile(profile))
}

pub fn set_for_profile(profile: &str, token: &str) -> Result<(), Error> {
    if disabled_from_env() {
        return Err(disabled_error());
    }
    platform_set(&account_for_profile(profile), token)
}

pub fn delete_for_profile(profile: &str) -> Result<bool, Error> {
    if disabled_from_env() {
        return Err(disabled_error());
    }
    platform_delete(&account_for_profile(profile))
}

fn disabled_error() -> Error {
    Error::unavailable(
        "The OS keychain is disabled by WINKS_DISABLE_KEYCHAIN. Unset it to store the admin token, or pass WINKS_TOKEN for this command.",
    )
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn entry(account: &str) -> Result<keyring::Entry, Error> {
    keyring::Entry::new(SERVICE, account).map_err(|err| map_keyring(err, account))
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn platform_get(account: &str) -> Result<Option<String>, Error> {
    match entry(account)?.get_password() {
        Ok(token) => Ok(Some(token)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(map_keyring(err, account)),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn platform_set(account: &str, token: &str) -> Result<(), Error> {
    entry(account)?
        .set_password(token)
        .map_err(|err| map_keyring(err, account))
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn platform_delete(account: &str) -> Result<bool, Error> {
    match entry(account)?.delete_credential() {
        Ok(()) => Ok(true),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(err) => Err(map_keyring(err, account)),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn map_keyring(err: keyring::Error, account: &str) -> Error {
    match &err {
        // The platform store itself is unreachable (headless Linux with no
        // Secret Service daemon, locked store, ...). Tag it so token reads
        // can degrade to "no token here"; writes/deletes still exit 9.
        keyring::Error::PlatformFailure(_) | keyring::Error::NoStorageAccess(_) => {
            Error::keychain_unavailable(format!("Keychain error: {err}"))
        }
        keyring::Error::Ambiguous(_) => Error::unavailable(format!(
            "More than one keychain item matches service '{SERVICE}' and account '{account}'. Delete the extra item and retry."
        )),
        _ => Error::unavailable(format!("Keychain error: {err}")),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn platform_get(_account: &str) -> Result<Option<String>, Error> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn platform_set(_account: &str, _token: &str) -> Result<(), Error> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn platform_delete(_account: &str) -> Result<bool, Error> {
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
        let err = map_keyring(
            keyring::Error::PlatformFailure(Box::new(std::io::Error::other("DBus error"))),
            ACCOUNT,
        );
        assert!(err.is_keychain_unavailable(), "{err:?}");
        assert_eq!(err.code, "unavailable");
        assert_eq!(err.exit_code, 9);

        let err = map_keyring(
            keyring::Error::NoStorageAccess(Box::new(std::io::Error::other("locked"))),
            ACCOUNT,
        );
        assert!(err.is_keychain_unavailable(), "{err:?}");
        assert_eq!(err.exit_code, 9);

        let err = map_keyring(keyring::Error::Ambiguous(vec![]), ACCOUNT);
        assert!(!err.is_keychain_unavailable(), "{err:?}");
        assert_eq!(err.exit_code, 9);
        assert!(
            err.message.contains("account 'winks'"),
            "ambiguous error must name the account: {err}"
        );
    }

    #[test]
    fn account_for_profile_keeps_the_default_and_derives_named_accounts() {
        assert_eq!(account_for_profile(DEFAULT_PROFILE), "winks");
        assert_eq!(account_for_profile("default"), ACCOUNT);
        assert_eq!(account_for_profile("local"), "winks-local");
        assert_eq!(account_for_profile("Prod_1"), "winks-Prod_1");
    }
}

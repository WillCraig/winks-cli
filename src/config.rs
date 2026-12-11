use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::Error;

pub const DEFAULT_URL: &str = "https://willc.pro";

/// Profile used when neither `--profile` nor `WINKS_PROFILE` selects one.
/// Its origin is the top-level `url` key, exactly as before profiles
/// existed, so existing config files keep working unchanged.
pub const DEFAULT_PROFILE: &str = "default";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedUrl {
    pub url: String,
    pub source: &'static str,
}

pub fn config_path_from(env_path: Option<&str>) -> Result<PathBuf, Error> {
    if let Some(path) = env_path.map(str::trim).filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let base = dirs::config_dir().ok_or_else(|| {
        Error::unavailable("Could not locate a config directory. Set WINKS_CONFIG.")
    })?;
    Ok(base.join("winks").join("config.toml"))
}

pub fn resolve_profile(flag: Option<&str>, env: Option<&str>) -> Result<String, Error> {
    if let Some(name) = nonempty(flag).or_else(|| nonempty(env)) {
        return validate_profile_name(name);
    }
    Ok(DEFAULT_PROFILE.to_string())
}

/// A profile name becomes a `[profiles.<name>]` table and a suffix of the
/// keychain account, so it is kept to one safe segment: 1-64 ASCII letters,
/// digits, `-`, or `_`.
pub fn validate_profile_name(raw: &str) -> Result<String, Error> {
    let name = raw.trim();
    let valid = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !valid {
        return Err(Error::validation(format!(
            "Invalid profile name '{name}'. Use 1-64 letters, digits, '-' or '_', for example `local`."
        )));
    }
    Ok(name.to_string())
}

/// Reads one profile's `url`. The default profile reads the top-level `url`
/// key; a named profile reads `[profiles.<name>] url`. A named profile with
/// no stored url reads as `None` (the caller then falls back to the built-in
/// default origin, never to the default profile's url).
pub fn read_profile_url(path: &Path, profile: &str) -> Result<Option<String>, Error> {
    if !path.exists() {
        return Ok(None);
    }
    let value = load_config_value(path)?;
    let Some(table) = value.as_table() else {
        return Err(Error::validation(format!(
            "Invalid config file {}: expected a TOML table",
            path.display()
        )));
    };
    if profile == DEFAULT_PROFILE {
        return url_from_table(table, path, "url");
    }
    let profiles = match profiles_table(table, path)? {
        Some(profiles) => profiles,
        None => return Ok(None),
    };
    let Some(entry) = profiles.get(profile) else {
        return Ok(None);
    };
    let Some(profile_table) = entry.as_table() else {
        return Err(Error::validation(format!(
            "Invalid config file {}: profile '{profile}' must be a table",
            path.display()
        )));
    };
    url_from_table(profile_table, path, "url")
}

fn url_from_table(
    table: &toml::map::Map<String, toml::Value>,
    path: &Path,
    key: &str,
) -> Result<Option<String>, Error> {
    match table.get(key) {
        None => Ok(None),
        Some(toml::Value::String(url)) => Ok(Some(url.clone())),
        Some(_) => Err(Error::validation(format!(
            "Invalid config file {}: {key} must be a string",
            path.display()
        ))),
    }
}

fn profiles_table<'a>(
    table: &'a toml::map::Map<String, toml::Value>,
    path: &Path,
) -> Result<Option<&'a toml::map::Map<String, toml::Value>>, Error> {
    match table.get("profiles") {
        None => Ok(None),
        Some(toml::Value::Table(profiles)) => Ok(Some(profiles)),
        Some(_) => Err(Error::validation(format!(
            "Invalid config file {}: profiles must be a table",
            path.display()
        ))),
    }
}

fn profiles_table_mut<'a>(
    table: &'a mut toml::map::Map<String, toml::Value>,
    path: &Path,
) -> Result<&'a mut toml::map::Map<String, toml::Value>, Error> {
    if !matches!(table.get("profiles"), None | Some(toml::Value::Table(_))) {
        return Err(Error::validation(format!(
            "Invalid config file {}: profiles must be a table",
            path.display()
        )));
    }
    match table
        .entry("profiles".to_string())
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()))
        .as_table_mut()
    {
        Some(profiles) => Ok(profiles),
        None => Err(Error::validation(format!(
            "Invalid config file {}: profiles must be a table",
            path.display()
        ))),
    }
}

fn load_config_value(path: &Path) -> Result<toml::Value, Error> {
    let text = fs::read_to_string(path).map_err(Error::io)?;
    toml::from_str(&text)
        .map_err(|err| Error::validation(format!("Invalid config file {}: {err}", path.display())))
}

/// Writes or removes one profile's `url` key, returning whether that key
/// changed: `true` when a new/different value was set or an existing key was
/// removed, `false` when the requested value was already in effect
/// (including removing an absent key). Callers such as `config unset` report
/// this as `removed`, so it must reflect the key itself, not unrelated file
/// contents. Unknown keys — at the top level, in `profiles`, and inside a
/// profile table — are preserved.
pub fn write_profile_url(path: &Path, profile: &str, url: Option<String>) -> Result<bool, Error> {
    let profile = validate_profile_name(profile)?;
    let mut value = if path.exists() {
        load_config_value(path)?
    } else {
        toml::Value::Table(toml::map::Map::new())
    };
    let Some(table) = value.as_table_mut() else {
        return Err(Error::validation(format!(
            "Invalid config file {}: expected a TOML table",
            path.display()
        )));
    };
    if profile == DEFAULT_PROFILE {
        let previous = table.get("url").cloned();
        match url {
            Some(url) => {
                let new_value = toml::Value::String(url);
                if previous.as_ref() == Some(&new_value) {
                    return Ok(false);
                }
                table.insert("url".into(), new_value);
            }
            None => {
                if previous.is_none() {
                    return Ok(false);
                }
                table.remove("url");
            }
        }
    } else {
        // Validate the existing shape and read the current value before
        // mutating, so a malformed file is reported, not rewritten.
        let previous = match profiles_table(table, path)? {
            None => None,
            Some(profiles) => match profiles.get(&profile) {
                None => None,
                Some(toml::Value::Table(profile_table)) => {
                    url_from_table(profile_table, path, "url")?
                }
                Some(_) => {
                    return Err(Error::validation(format!(
                        "Invalid config file {}: profile '{profile}' must be a table",
                        path.display()
                    )));
                }
            },
        };
        match url {
            Some(url) => {
                if previous.as_deref() == Some(url.as_str()) {
                    return Ok(false);
                }
                let profiles = profiles_table_mut(table, path)?;
                let entry = profiles
                    .entry(profile.clone())
                    .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
                let Some(profile_table) = entry.as_table_mut() else {
                    return Err(Error::validation(format!(
                        "Invalid config file {}: profile '{profile}' must be a table",
                        path.display()
                    )));
                };
                profile_table.insert("url".into(), toml::Value::String(url));
            }
            None => {
                if previous.is_none() {
                    return Ok(false);
                }
                let profiles = profiles_table_mut(table, path)?;
                let remove_profile = {
                    let Some(entry) = profiles.get_mut(&profile) else {
                        return Ok(false);
                    };
                    let Some(profile_table) = entry.as_table_mut() else {
                        return Err(Error::validation(format!(
                            "Invalid config file {}: profile '{profile}' must be a table",
                            path.display()
                        )));
                    };
                    profile_table.remove("url");
                    profile_table.is_empty()
                };
                if remove_profile {
                    profiles.remove(&profile);
                }
                if profiles.is_empty() {
                    table.remove("profiles");
                }
            }
        }
    }
    if table.is_empty() {
        if path.exists() {
            fs::remove_file(path).map_err(Error::io)?;
            return Ok(true);
        }
        return Ok(false);
    }
    let rendered = toml::to_string_pretty(&value)
        .map_err(|err| Error::io(std::io::Error::other(err.to_string())))?;
    write_private(path, rendered.as_bytes())?;
    Ok(true)
}

pub fn resolve_url(
    flag: Option<&str>,
    env: Option<&str>,
    file_url: Option<&str>,
) -> Result<ResolvedUrl, Error> {
    let (raw, source) = if let Some(url) = nonempty(flag) {
        (url, "flag")
    } else if let Some(url) = nonempty(env) {
        (url, "env")
    } else if let Some(url) = nonempty(file_url) {
        (url, "config")
    } else {
        (DEFAULT_URL, "default")
    };
    Ok(ResolvedUrl {
        url: normalize_base_url(raw)?,
        source,
    })
}

pub fn normalize_base_url(raw: &str) -> Result<String, Error> {
    let raw = raw.trim();
    let mut url = reqwest::Url::parse(raw)
        .map_err(|_| Error::validation(format!("Invalid server URL '{raw}'.")))?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(Error::validation(
            "Server URL scheme must be http or https.",
        ));
    }
    if url.host_str().is_none() {
        return Err(Error::validation("Server URL is missing a host."));
    }
    if url.scheme() == "http" && !is_loopback_host(&url) {
        return Err(Error::validation(
            "Server URL must use https; plain http is only allowed for localhost.",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::validation(
            "Server URL must not include credentials. Pass the admin token separately.",
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(Error::validation(
            "Server URL must not include a query or fragment.",
        ));
    }
    if url.path() != "/" && !url.path().is_empty() {
        return Err(Error::validation("Server URL must not include a path."));
    }
    url.set_path("");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.as_str().trim_end_matches('/').to_string())
}

fn is_loopback_host(url: &reqwest::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn nonempty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            create_private_dir(parent)?;
        }
    }
    let tmp = temp_path(path);
    let write_result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok::<(), std::io::Error>(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io(err));
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io(err));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(Error::io)?;
    }
    Ok(())
}

fn create_private_dir(path: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
            .map_err(Error::io)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path).map_err(Error::io)
    }
}

fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.toml");
    path.with_file_name(format!(".{name}.tmp-{}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_precedence_and_normalization() {
        let resolved = resolve_url(
            Some("https://flag.example/"),
            Some("https://env.example"),
            Some("https://file.example"),
        )
        .unwrap();
        assert_eq!(resolved.url, "https://flag.example");
        assert_eq!(resolved.source, "flag");

        let resolved = resolve_url(None, Some(" http://127.0.0.1:8080/ "), None).unwrap();
        assert_eq!(resolved.url, "http://127.0.0.1:8080");
        assert_eq!(resolved.source, "env");

        let resolved = resolve_url(None, Some("  "), Some("https://file.example")).unwrap();
        assert_eq!(resolved.source, "config");

        let resolved = resolve_url(None, None, None).unwrap();
        assert_eq!(resolved.url, DEFAULT_URL);
        assert_eq!(resolved.source, "default");
    }

    #[test]
    fn rejects_urls_that_would_hide_the_api() {
        assert!(normalize_base_url("https://user:secret@willc.pro").is_err());
        assert!(normalize_base_url("https://willc.pro/winks").is_err());
        assert!(normalize_base_url("ftp://willc.pro").is_err());
        assert!(normalize_base_url("https://willc.pro?q=1").is_err());
    }

    #[test]
    fn plain_http_is_only_allowed_for_loopback() {
        assert!(normalize_base_url("http://willc.pro").is_err());
        assert!(normalize_base_url("http://10.0.0.5:8080").is_err());
        assert!(normalize_base_url("http://localhost:8080").is_ok());
        assert!(normalize_base_url("http://127.0.0.1:8080").is_ok());
        assert!(normalize_base_url("http://[::1]:8080").is_ok());
    }

    #[test]
    fn config_file_roundtrip_preserves_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "note = \"keep\"\n").unwrap();
        assert!(
            write_profile_url(&path, DEFAULT_PROFILE, Some("https://links.example".into()))
                .unwrap()
        );
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("note = \"keep\""));
        assert_eq!(
            read_profile_url(&path, DEFAULT_PROFILE).unwrap().as_deref(),
            Some("https://links.example")
        );
        assert!(write_profile_url(&path, DEFAULT_PROFILE, None).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("url"));
        assert!(text.contains("note"));
        fs::write(&path, "url = \"https://links.example\"\n").unwrap();
        assert!(write_profile_url(&path, DEFAULT_PROFILE, None).unwrap());
        assert!(!path.exists());
    }

    #[test]
    fn removing_absent_url_reports_false_and_preserves_unrelated_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        // Only unrelated keys: `config unset url` must report removed: false.
        fs::write(&path, "note = \"keep\"\n").unwrap();
        assert!(!write_profile_url(&path, DEFAULT_PROFILE, None).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "note = \"keep\"\n");

        // A present key reports true, and removing it again reports false.
        assert!(
            write_profile_url(&path, DEFAULT_PROFILE, Some("https://links.example".into()))
                .unwrap()
        );
        assert!(write_profile_url(&path, DEFAULT_PROFILE, None).unwrap());
        assert!(!write_profile_url(&path, DEFAULT_PROFILE, None).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "note = \"keep\"\n");
    }

    #[test]
    fn profile_resolution_flag_beats_env_and_defaults() {
        assert_eq!(resolve_profile(None, None).unwrap(), "default");
        assert_eq!(resolve_profile(None, Some(" local ")).unwrap(), "local");
        assert_eq!(
            resolve_profile(Some("prod"), Some("local")).unwrap(),
            "prod"
        );
        // An explicit `default` is the default profile, not a named one.
        assert_eq!(resolve_profile(Some("default"), None).unwrap(), "default");
        // Empty values fall through, like WINKS_URL.
        assert_eq!(resolve_profile(Some("  "), Some("local")).unwrap(), "local");
        assert_eq!(resolve_profile(None, Some("")).unwrap(), "default");

        for bad in ["", " ", "bad name", "bad/name", "bad.name", "bad:name"] {
            assert!(
                validate_profile_name(bad).is_err(),
                "profile {bad:?} must be rejected"
            );
        }
        assert!(validate_profile_name(&"a".repeat(65)).is_err());
        assert_eq!(
            validate_profile_name(&"a".repeat(64)).unwrap(),
            "a".repeat(64)
        );
        assert_eq!(validate_profile_name("Local_1-x").unwrap(), "Local_1-x");
    }

    #[test]
    fn named_profile_roundtrip_preserves_unknown_keys_and_the_default_url() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "url = \"https://links.example\"\nnote = \"keep\"\n\n[profiles.prod]\nurl = \"https://prod.example\"\n",
        )
        .unwrap();
        assert!(write_profile_url(&path, "local", Some("http://127.0.0.1:8080".into())).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("note = \"keep\""), "{text}");
        assert!(text.contains("https://prod.example"), "{text}");
        assert_eq!(
            read_profile_url(&path, "local").unwrap().as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(
            read_profile_url(&path, DEFAULT_PROFILE).unwrap().as_deref(),
            Some("https://links.example")
        );
        // Setting the same value again reports no change.
        assert!(!write_profile_url(&path, "local", Some("http://127.0.0.1:8080".into())).unwrap());
    }

    #[test]
    fn named_profile_without_a_url_does_not_inherit_the_default_url() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "url = \"https://links.example\"\n").unwrap();
        assert_eq!(read_profile_url(&path, "local").unwrap(), None);

        // Removing an absent named url reports false and leaves the
        // file byte-identical.
        let before = fs::read_to_string(&path).unwrap();
        assert!(!write_profile_url(&path, "local", None).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn removing_a_named_url_removes_only_that_profile_and_keeps_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "url = \"https://links.example\"\n\n[profiles.local]\nurl = \"http://127.0.0.1:8080\"\nextra = \"keep-local\"\n",
        )
        .unwrap();
        assert!(write_profile_url(&path, "local", None).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("127.0.0.1"), "{text}");
        assert!(text.contains("extra = \"keep-local\""), "{text}");
        assert_eq!(
            read_profile_url(&path, DEFAULT_PROFILE).unwrap().as_deref(),
            Some("https://links.example")
        );
        assert!(!write_profile_url(&path, "local", None).unwrap());

        // With no other keys left in the profile table, the profile goes;
        // with nothing else in the file, the file goes too.
        fs::write(&path, "[profiles.local]\nurl = \"http://127.0.0.1:8080\"\n").unwrap();
        assert!(write_profile_url(&path, "local", None).unwrap());
        assert!(!path.exists());
    }

    #[test]
    fn malformed_profiles_shapes_are_validation_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "profiles = \"nope\"\n").unwrap();
        assert_eq!(
            read_profile_url(&path, "local").unwrap_err().code,
            "validation"
        );
        assert_eq!(
            write_profile_url(&path, "local", Some("http://127.0.0.1:8080".into()))
                .unwrap_err()
                .code,
            "validation"
        );

        fs::write(&path, "[profiles]\nlocal = \"nope\"\n").unwrap();
        assert_eq!(
            read_profile_url(&path, "local").unwrap_err().code,
            "validation"
        );

        fs::write(&path, "[profiles.local]\nurl = 42\n").unwrap();
        assert_eq!(
            read_profile_url(&path, "local").unwrap_err().code,
            "validation"
        );
    }
}

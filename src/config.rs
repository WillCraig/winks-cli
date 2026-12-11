use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::Error;

pub const DEFAULT_URL: &str = "https://willc.pro";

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

pub fn read_file_url(path: &Path) -> Result<Option<String>, Error> {
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(path).map_err(Error::io)?;
    let value: toml::Value = toml::from_str(&text).map_err(|err| {
        Error::validation(format!("Invalid config file {}: {err}", path.display()))
    })?;
    let Some(table) = value.as_table() else {
        return Err(Error::validation(format!(
            "Invalid config file {}: expected a TOML table",
            path.display()
        )));
    };
    match table.get("url") {
        None => Ok(None),
        Some(toml::Value::String(url)) => Ok(Some(url.clone())),
        Some(_) => Err(Error::validation(format!(
            "Invalid config file {}: url must be a string",
            path.display()
        ))),
    }
}

/// Writes or removes the `url` key, returning whether that key changed:
/// `true` when a new/different value was set or an existing key was removed,
/// `false` when the requested value was already in effect (including removing
/// an absent key). Callers such as `config unset` report this as `removed`,
/// so it must reflect the key itself, not unrelated file contents.
pub fn write_file_url(path: &Path, url: Option<String>) -> Result<bool, Error> {
    let mut value = if path.exists() {
        let text = fs::read_to_string(path).map_err(Error::io)?;
        toml::from_str::<toml::Value>(&text).map_err(|err| {
            Error::validation(format!("Invalid config file {}: {err}", path.display()))
        })?
    } else {
        toml::Value::Table(toml::map::Map::new())
    };
    let Some(table) = value.as_table_mut() else {
        return Err(Error::validation(format!(
            "Invalid config file {}: expected a TOML table",
            path.display()
        )));
    };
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
        assert!(write_file_url(&path, Some("https://links.example".into())).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("note = \"keep\""));
        assert_eq!(
            read_file_url(&path).unwrap().as_deref(),
            Some("https://links.example")
        );
        assert!(write_file_url(&path, None).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("url"));
        assert!(text.contains("note"));
        fs::write(&path, "url = \"https://links.example\"\n").unwrap();
        assert!(write_file_url(&path, None).unwrap());
        assert!(!path.exists());
    }

    #[test]
    fn removing_absent_url_reports_false_and_preserves_unrelated_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        // Only unrelated keys: `config unset url` must report removed: false.
        fs::write(&path, "note = \"keep\"\n").unwrap();
        assert!(!write_file_url(&path, None).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "note = \"keep\"\n");

        // A present key reports true, and removing it again reports false.
        assert!(write_file_url(&path, Some("https://links.example".into())).unwrap());
        assert!(write_file_url(&path, None).unwrap());
        assert!(!write_file_url(&path, None).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "note = \"keep\"\n");
    }
}

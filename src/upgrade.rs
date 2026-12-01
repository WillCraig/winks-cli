use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::Error;
use crate::output::{UpgradeView, View};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

const RELEASE_ROOT: &str = "https://github.com/WillCraig/winks-cli";
const MAX_DOWNLOAD_BYTES: usize = 128 * 1024 * 1024;

pub fn upgrade(timeout: Duration) -> Result<Box<dyn View>, Error> {
    let install_dir = install_dir_from_env()?;
    let current = std::env::current_exe().map_err(Error::io)?;
    if !binary_is_in_install_dir(&current, &install_dir) {
        return Err(not_an_install_script_binary(&install_dir));
    }
    let target = release_target()?;
    let archive_name = format!("winks-{target}.tar.gz");
    let base = asset_base(&release_root_from_env(), requested_version().as_deref());
    let sums_url = format!("{base}/SHA256SUMS");
    let archive_url = format!("{base}/{archive_name}");
    let sums = download(&sums_url, timeout)?;
    let archive = download(&archive_url, timeout)?;
    let sums = String::from_utf8(sums)
        .map_err(|_| Error::server(format!("SHA256SUMS from {sums_url} was not UTF-8.")))?;
    let expected = checksum_for(&sums, &archive_name)
        .ok_or_else(|| Error::server(format!("{archive_name} is not listed in SHA256SUMS.")))?;
    verify_checksum(expected, &archive, &archive_name)?;
    let binary = extract_winks(&archive)?;
    let dest = install_dir.join("winks");
    install_bytes(&dest, &binary)?;
    let version = probed_version(&dest).unwrap_or_else(|| "unknown".to_string());
    Ok(Box::new(UpgradeView {
        version,
        path: dest.display().to_string(),
        target,
    }))
}

fn not_an_install_script_binary(install_dir: &Path) -> Error {
    Error::usage(format!(
        "This winks binary is not in {}. Use `brew upgrade winks` or `cargo install --locked --git https://github.com/WillCraig/winks-cli`.",
        install_dir.display()
    ))
}

fn install_dir_from_env() -> Result<PathBuf, Error> {
    if let Ok(dir) = std::env::var("WINKS_INSTALL_DIR") {
        let dir = dir.trim();
        if !dir.is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) else {
        return Err(Error::usage(
            "HOME is unset. Set WINKS_INSTALL_DIR to the directory that contains this winks binary.",
        ));
    };
    Ok(PathBuf::from(home).join(".local/bin"))
}

fn release_root_from_env() -> String {
    std::env::var("WINKS_RELEASE_BASE")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| RELEASE_ROOT.to_string())
}

fn requested_version() -> Option<String> {
    std::env::var("WINKS_VERSION")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(|value| normalize_release_tag(&value))
}

fn normalize_release_tag(raw: &str) -> String {
    let raw = raw.trim();
    if raw.starts_with('v') {
        raw.to_string()
    } else {
        format!("v{raw}")
    }
}

fn asset_base(root: &str, version: Option<&str>) -> String {
    let root = root.trim_end_matches('/');
    match version {
        Some(version) => format!("{root}/releases/download/{version}"),
        None => format!("{root}/releases/latest/download"),
    }
}

fn release_target() -> Result<String, Error> {
    let os = match std::env::consts::OS {
        "linux" => "unknown-linux-gnu",
        "macos" => "apple-darwin",
        other => {
            return Err(Error::usage(format!(
                "unsupported OS: {other} (build from source with cargo)"
            )));
        }
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" if os == "apple-darwin" && rosetta_translated() => "aarch64",
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        other => {
            return Err(Error::usage(format!(
                "unsupported CPU: {other} (build from source with cargo)"
            )));
        }
    };
    Ok(format!("{arch}-{os}"))
}

fn rosetta_translated() -> bool {
    #[cfg(target_os = "macos")]
    {
        Command::new("sysctl")
            .args(["-n", "sysctl.proc_translated"])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .is_some_and(|value| value.trim() == "1")
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn binary_is_in_install_dir(current: &Path, install_dir: &Path) -> bool {
    let Ok(current) = current.canonicalize() else {
        return false;
    };
    let Ok(install_dir) = install_dir.canonicalize() else {
        return false;
    };
    current.file_name().is_some_and(|name| name == "winks")
        && current.parent().is_some_and(|parent| parent == install_dir)
}

fn checksum_for<'a>(sums: &'a str, archive: &str) -> Option<&'a str> {
    for line in sums.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        let name = name.strip_prefix('*').unwrap_or(name);
        if name == archive {
            return Some(hash);
        }
    }
    None
}

fn verify_checksum(expected: &str, bytes: &[u8], archive: &str) -> Result<(), Error> {
    let actual = sha256_hex(bytes);
    if expected.eq_ignore_ascii_case(&actual) {
        Ok(())
    } else {
        Err(Error::server(format!("checksum mismatch for {archive}")))
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

fn download_url_allowed(url: &url::Url) -> bool {
    match url.scheme() {
        "https" => true,
        "http" => match url.host() {
            Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(address)) => address.is_loopback(),
            Some(url::Host::Ipv6(address)) => address.is_loopback(),
            None => false,
        },
        _ => false,
    }
}

fn download(url: &str, timeout: Duration) -> Result<Vec<u8>, Error> {
    let parsed = url::Url::parse(url)
        .map_err(|_| Error::usage(format!("The release URL is not absolute: {url}")))?;
    if !download_url_allowed(&parsed) {
        return Err(Error::server(format!(
            "Refusing to download a release from {url}."
        )));
    }
    let connect_timeout = Duration::from_secs(10).min(timeout);
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .connect_timeout(connect_timeout)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if download_url_allowed(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error(RedirectRejected)
            }
        }))
        .user_agent(format!("winks/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|err| Error::network(format!("Could not build the release client: {err}")))?;
    let response = client.get(url).send().map_err(download_error)?;
    if !response.status().is_success() {
        return Err(Error::server(format!(
            "download failed: {url} (HTTP {})",
            response.status()
        ))
        .with_status(response.status().as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_DOWNLOAD_BYTES as u64)
    {
        return Err(Error::server("The release download is too large."));
    }
    let bytes = response.bytes().map_err(download_error)?;
    if bytes.len() > MAX_DOWNLOAD_BYTES {
        return Err(Error::server("The release download is too large."));
    }
    Ok(bytes.to_vec())
}

fn download_error(err: reqwest::Error) -> Error {
    let message = err.to_string();
    if err.is_redirect() || message.contains("refusing to follow a release redirect") {
        Error::server("Refusing to follow a release redirect off https.")
    } else {
        Error::network(format!("Could not download the release: {message}"))
    }
}

#[derive(Debug)]
struct RedirectRejected;

impl std::fmt::Display for RedirectRejected {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("refusing to follow a release redirect off https")
    }
}

impl std::error::Error for RedirectRejected {}

fn extract_winks(archive: &[u8]) -> Result<Vec<u8>, Error> {
    let scratch = TempDir::new()?;
    let archive_path = scratch.0.join("archive.tar.gz");
    fs::write(&archive_path, archive).map_err(Error::io)?;
    let status = Command::new("tar")
        .arg("-xzf")
        .arg(&archive_path)
        .arg("-C")
        .arg(&scratch.0)
        .arg("winks")
        .status()
        .map_err(|err| {
            Error::io(std::io::Error::other(format!(
                "tar is required to unpack the release: {err}"
            )))
        })?;
    if !status.success() {
        return Err(Error::server(
            "The release archive did not contain a winks binary.",
        ));
    }
    let binary = scratch.0.join("winks");
    let metadata = fs::symlink_metadata(&binary)
        .map_err(|_| Error::server("The release archive did not contain a winks binary."))?;
    if !metadata.is_file() {
        return Err(Error::server(
            "The release archive did not contain a winks binary.",
        ));
    }
    if metadata.len() > MAX_DOWNLOAD_BYTES as u64 {
        return Err(Error::server("The release binary is too large."));
    }
    fs::read(&binary).map_err(Error::io)
}

fn install_bytes(dest: &Path, bytes: &[u8]) -> Result<(), Error> {
    let tmp = dest.with_file_name(format!(".winks.tmp-{}", std::process::id()));
    if let Err(err) = fs::write(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io(err));
    }
    if let Err(err) = make_executable(&tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io(err));
    }
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), Error> {
    let mut permissions = fs::metadata(path).map_err(Error::io)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).map_err(Error::io)
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), Error> {
    Ok(())
}

fn probed_version(path: &Path) -> Option<String> {
    let output = Command::new(path).arg("--version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    text.split_whitespace().nth(1).map(str::to_string)
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self, Error> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path =
            std::env::temp_dir().join(format!("winks-upgrade-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).map_err(Error::io)?;
        Ok(Self(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_tags_gain_a_v_prefix() {
        assert_eq!(normalize_release_tag("0.1.0"), "v0.1.0");
        assert_eq!(normalize_release_tag("v0.1.0"), "v0.1.0");
        assert_eq!(normalize_release_tag("  v0.1.1 "), "v0.1.1");
    }

    #[test]
    fn asset_base_uses_latest_or_a_tag() {
        assert_eq!(
            asset_base("https://github.com/WillCraig/winks-cli/", None),
            "https://github.com/WillCraig/winks-cli/releases/latest/download"
        );
        assert_eq!(
            asset_base("https://github.com/WillCraig/winks-cli", Some("v0.1.0")),
            "https://github.com/WillCraig/winks-cli/releases/download/v0.1.0"
        );
    }

    #[test]
    fn checksum_lines_match_the_archive_name() {
        let sums = "\
abc  other.tar.gz
def  winks-x.tar.gz
";
        assert_eq!(checksum_for(sums, "winks-x.tar.gz"), Some("def"));
        assert_eq!(
            checksum_for("abc *winks-x.tar.gz\n", "winks-x.tar.gz"),
            Some("abc")
        );
        assert_eq!(checksum_for(sums, "missing.tar.gz"), None);
        assert_eq!(checksum_for("abc\n", "winks-x.tar.gz"), None);
    }

    #[test]
    fn sha256_matches_a_known_digest() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(verify_checksum(
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD",
            b"abc",
            "winks.tar.gz"
        )
        .is_ok());
        let mismatch = verify_checksum("00", b"abc", "winks.tar.gz").unwrap_err();
        assert_eq!(mismatch.code, "server");
        assert!(mismatch
            .message
            .contains("checksum mismatch for winks.tar.gz"));
    }

    #[test]
    fn only_https_and_loopback_http_can_be_downloaded() {
        let allowed = [
            "https://github.com/WillCraig/winks-cli/releases/latest/download/winks.tar.gz",
            "https://objects.githubusercontent.com/releases/winks.tar.gz",
            "http://127.0.0.1:9/archive",
            "http://localhost/archive",
            "http://[::1]/archive",
        ];
        for url in allowed {
            assert!(
                download_url_allowed(&url::Url::parse(url).unwrap()),
                "{url}"
            );
        }
        let refused = [
            "http://example.com/winks.tar.gz",
            "http://169.254.169.254/latest",
            "file:///tmp/winks.tar.gz",
        ];
        for url in refused {
            assert!(
                !download_url_allowed(&url::Url::parse(url).unwrap()),
                "{url}"
            );
        }
    }

    #[test]
    fn the_running_binary_must_be_named_winks_inside_the_install_dir() {
        let root = std::env::temp_dir().join(format!("winks-upgrade-path-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let install_dir = root.join("bin");
        fs::create_dir_all(&install_dir).unwrap();
        let binary = install_dir.join("winks");
        fs::write(&binary, b"winks").unwrap();
        let other = install_dir.join("other");
        fs::write(&other, b"other").unwrap();
        let outside = root.join("winks");
        fs::write(&outside, b"winks").unwrap();
        assert!(binary_is_in_install_dir(&binary, &install_dir));
        assert!(!binary_is_in_install_dir(&other, &install_dir));
        assert!(!binary_is_in_install_dir(&outside, &install_dir));
        assert!(!binary_is_in_install_dir(&binary, &root.join("missing")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn release_target_matches_this_host() {
        let target = release_target().unwrap();
        match std::env::consts::OS {
            "linux" => assert!(target.ends_with("-unknown-linux-gnu"), "{target}"),
            "macos" => assert!(target.ends_with("-apple-darwin"), "{target}"),
            other => panic!("unsupported test os {other}"),
        }
        assert!(
            target.starts_with("x86_64-") || target.starts_with("aarch64-"),
            "{target}"
        );
    }
}

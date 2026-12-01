use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "test-token-canary";

fn archive_name() -> String {
    let os = match std::env::consts::OS {
        "linux" => "unknown-linux-gnu",
        "macos" => "apple-darwin",
        other => panic!("unsupported test os {other}"),
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        other => panic!("unsupported test arch {other}"),
    };
    format!("winks-{arch}-{os}.tar.gz")
}

fn archive_bytes(dir: &Path, name: &str, script: &str) -> Vec<u8> {
    let stage = dir.join(format!("stage-{name}"));
    fs::create_dir_all(&stage).unwrap();
    let bin = stage.join("winks");
    fs::write(&bin, script).unwrap();
    let mut permissions = fs::metadata(&bin).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&bin, permissions).unwrap();
    let archive = dir.join(name);
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&stage)
        .arg("winks")
        .status()
        .unwrap();
    assert!(status.success(), "tar failed");
    fs::read(archive).unwrap()
}

fn sha256_file(bytes: &[u8], dir: &Path) -> String {
    let path = dir.join("hashed.bin");
    fs::write(&path, bytes).unwrap();
    let output = if Command::new("sha256sum")
        .arg(&path)
        .output()
        .is_ok_and(|output| output.status.success())
    {
        Command::new("sha256sum").arg(&path).output().unwrap()
    } else {
        Command::new("shasum")
            .args(["-a", "256"])
            .arg(&path)
            .output()
            .unwrap()
    };
    assert!(output.status.success(), "sha256 tool failed");
    String::from_utf8(output.stdout)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

fn install_copy(dir: &Path) -> std::path::PathBuf {
    let source = assert_cmd::cargo::cargo_bin("winks");
    let bin_dir = dir.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let dest = bin_dir.join("winks");
    fs::copy(source, &dest).unwrap();
    let mut permissions = fs::metadata(&dest).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&dest, permissions).unwrap();
    dest
}

fn run(bin: &Path, args: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
    let mut command = Command::new(bin);
    command
        .args(args)
        .env("WINKS_DISABLE_KEYCHAIN", "1")
        .env("WINKS_TOKEN", TOKEN)
        .env("WINKS_CONFIG", "/no/such/winks-config.toml")
        .env_remove("WINKS_URL")
        .env_remove("WINKS_VERSION")
        .env_remove("WINKS_RELEASE_BASE")
        .env_remove("WINKS_INSTALL_DIR")
        .env("NO_PROXY", "*")
        .env("no_proxy", "*")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("ALL_PROXY")
        .env_remove("all_proxy");
    for (key, value) in envs {
        command.env(key, value);
    }
    let output = command.output().expect("run winks");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!stdout.contains(TOKEN), "stdout contained the test token");
    assert!(!stderr.contains(TOKEN), "stderr contained the test token");
    (output.status.code().unwrap_or(1), stdout, stderr)
}

fn json(text: &str) -> Value {
    serde_json::from_str(text.trim()).unwrap_or_else(|err| panic!("invalid JSON ({err}): {text}"))
}

#[tokio::test]
async fn upgrade_refuses_a_binary_outside_the_install_dir_without_a_request() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let install_dir = dir.path().join("empty");
    fs::create_dir(&install_dir).unwrap();
    let bin = assert_cmd::cargo::cargo_bin("winks");
    let (code, stdout, stderr) = run(
        &bin,
        &["--json", "upgrade"],
        &[
            ("WINKS_RELEASE_BASE", server.uri().as_str()),
            ("WINKS_INSTALL_DIR", install_dir.to_str().unwrap()),
        ],
    );
    assert_eq!(code, 2, "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    let error = json(&stderr);
    assert_eq!(error["code"], "usage");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("brew upgrade winks"), "{message}");
    assert!(
        message.contains("cargo install --locked --git https://github.com/WillCraig/winks-cli"),
        "{message}"
    );
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn dry_run_upgrade_is_usage_and_does_not_download() {
    let bin = assert_cmd::cargo::cargo_bin("winks");
    let (code, stdout, stderr) = run(&bin, &["--json", "--dry-run", "upgrade"], &[]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    assert_eq!(json(&stderr)["code"], "usage");
}

#[tokio::test]
async fn upgrade_replaces_an_install_script_binary_after_checking_the_sum() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let bin = install_copy(dir.path());
    let name = archive_name();
    let bytes = archive_bytes(
        dir.path(),
        &name,
        "#!/bin/sh\nprintf '%s\\n' 'winks 9.9.9'\n",
    );
    let hash = sha256_file(&bytes, dir.path());
    Mock::given(method("GET"))
        .and(path(format!("/releases/latest/download/{name}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/releases/latest/download/SHA256SUMS"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!("{hash}  {name}\n")))
        .expect(1)
        .mount(&server)
        .await;

    let (code, stdout, stderr) = run(
        &bin,
        &["--json", "upgrade"],
        &[
            ("WINKS_RELEASE_BASE", server.uri().as_str()),
            ("WINKS_INSTALL_DIR", bin.parent().unwrap().to_str().unwrap()),
            ("WINKS_TOKEN", ""),
        ],
    );
    assert_eq!(code, 0, "{stderr}");
    let body = json(&stdout);
    assert_eq!(body["command"], "upgrade");
    assert_eq!(body["schema_version"], 1);
    assert_eq!(body["version"], "9.9.9");
    assert_eq!(body["path"], bin.display().to_string());
    let target = body["target"].as_str().unwrap();
    assert!(
        target.ends_with("-unknown-linux-gnu") || target.ends_with("-apple-darwin"),
        "{target}"
    );
    let installed = fs::read_to_string(&bin).unwrap();
    assert!(installed.starts_with("#!/bin/sh"), "{installed}");
    let requests = server.received_requests().await.unwrap();
    assert!(requests
        .iter()
        .all(|request| request.headers.get("authorization").is_none()));
}

#[tokio::test]
async fn upgrade_uses_winks_version_and_a_checksum_mismatch_keeps_the_binary() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let bin = install_copy(dir.path());
    let before = fs::read(&bin).unwrap();
    let name = archive_name();
    let bytes = archive_bytes(
        dir.path(),
        &name,
        "#!/bin/sh\nprintf '%s\\n' 'winks 1.2.3'\n",
    );
    Mock::given(method("GET"))
        .and(path(format!("/releases/download/v1.2.3/{name}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/releases/download/v1.2.3/SHA256SUMS"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            "0000000000000000000000000000000000000000000000000000000000000000  {name}\n"
        )))
        .expect(1)
        .mount(&server)
        .await;

    let (code, stdout, stderr) = run(
        &bin,
        &["--json", "upgrade"],
        &[
            ("WINKS_RELEASE_BASE", server.uri().as_str()),
            ("WINKS_INSTALL_DIR", bin.parent().unwrap().to_str().unwrap()),
            ("WINKS_VERSION", "1.2.3"),
        ],
    );
    assert_eq!(code, 8, "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    let error = json(&stderr);
    assert_eq!(error["code"], "server");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("checksum mismatch"));
    assert_eq!(fs::read(&bin).unwrap(), before);
    let requests = server.received_requests().await.unwrap();
    assert!(requests
        .iter()
        .all(|request| request.url.path().starts_with("/releases/download/v1.2.3/")));
    assert!(requests
        .iter()
        .all(|request| request.headers.get("authorization").is_none()));
}

#[tokio::test]
async fn upgrade_refuses_a_release_redirect_off_https() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let bin = install_copy(dir.path());
    let before = fs::read(&bin).unwrap();
    Mock::given(method("GET"))
        .and(path("/releases/latest/download/SHA256SUMS"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", "http://example.com/SHA256SUMS"),
        )
        .mount(&server)
        .await;

    let (code, stdout, stderr) = run(
        &bin,
        &["--json", "upgrade"],
        &[
            ("WINKS_RELEASE_BASE", server.uri().as_str()),
            ("WINKS_INSTALL_DIR", bin.parent().unwrap().to_str().unwrap()),
        ],
    );
    assert_eq!(code, 8, "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    let error = json(&stderr);
    assert_eq!(error["code"], "server");
    assert!(error["message"].as_str().unwrap().contains("redirect"));
    assert_eq!(fs::read(&bin).unwrap(), before);
}

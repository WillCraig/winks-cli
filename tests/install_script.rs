use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn manifest(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}

fn executable(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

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

fn archive_of(dir: &Path, name: &str, script: &str) -> Vec<u8> {
    let stage = dir.join("stage");
    fs::create_dir_all(&stage).unwrap();
    executable(&stage.join("winks"), script);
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

fn run_completions(home: Option<&Path>, binary: &Path, extra: &[(&str, &str)]) -> (i32, String) {
    let mut command = Command::new("sh");
    command
        .arg(manifest("install.sh"))
        .arg(binary)
        .env("WINKS_INSTALL_TEST", "completions")
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("WINKS_INSTALL_DIR");
    match home {
        Some(home) => {
            command.env("HOME", home);
        }
        None => {
            command.env_remove("HOME");
        }
    }
    for (key, value) in extra {
        command.env(key, value);
    }
    let output = command.output().unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    (output.status.code().unwrap_or(1), stderr)
}

const POWERSHELL_LINE: &str = "winks completions powershell | Out-String | Invoke-Expression";
const ELVISH_LINE: &str = "winks completions elvish >> ~/.config/elvish/rc.elv";

#[test]
fn install_script_writes_bash_zsh_and_fish_completions_under_home() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    let binary = dir.path().join("winks");
    executable(
        &binary,
        "#!/bin/sh\nif [ \"$1\" = completions ]; then printf 'ok-%s\\n' \"$2\"; exit 0; fi\nexit 1\n",
    );
    let (code, stderr) = run_completions(Some(&home), &binary, &[]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        fs::read_to_string(home.join(".local/share/bash-completion/completions/winks")).unwrap(),
        "ok-bash\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".local/share/zsh/site-functions/_winks")).unwrap(),
        "ok-zsh\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".config/fish/completions/winks.fish")).unwrap(),
        "ok-fish\n"
    );
    assert!(stderr.contains(POWERSHELL_LINE), "{stderr}");
    assert!(stderr.contains(ELVISH_LINE), "{stderr}");
    assert!(stderr.contains("fpath="), "{stderr}");
    let readme = fs::read_to_string(manifest("README.md")).unwrap();
    assert!(readme.contains(POWERSHELL_LINE));
    assert!(readme.contains(ELVISH_LINE));
}

#[test]
fn completions_follow_xdg_directories_that_stay_under_home() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    let binary = dir.path().join("winks");
    executable(
        &binary,
        "#!/bin/sh\nif [ \"$1\" = completions ]; then printf 'ok-%s\\n' \"$2\"; exit 0; fi\nexit 1\n",
    );
    let data = home.join("data");
    let config = home.join("cfg");
    let (code, stderr) = run_completions(
        Some(&home),
        &binary,
        &[
            ("XDG_DATA_HOME", data.to_str().unwrap()),
            ("XDG_CONFIG_HOME", config.to_str().unwrap()),
        ],
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        fs::read_to_string(data.join("bash-completion/completions/winks")).unwrap(),
        "ok-bash\n"
    );
    assert_eq!(
        fs::read_to_string(data.join("zsh/site-functions/_winks")).unwrap(),
        "ok-zsh\n"
    );
    assert_eq!(
        fs::read_to_string(config.join("fish/completions/winks.fish")).unwrap(),
        "ok-fish\n"
    );
    assert!(!home
        .join(".local/share/bash-completion/completions/winks")
        .exists());
}

#[test]
fn xdg_directories_outside_home_are_not_used() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let outside = dir.path().join("outside");
    fs::create_dir(&home).unwrap();
    fs::create_dir(&outside).unwrap();
    let binary = dir.path().join("winks");
    executable(
        &binary,
        "#!/bin/sh\nif [ \"$1\" = completions ]; then printf 'ok-%s\\n' \"$2\"; exit 0; fi\nexit 1\n",
    );
    let (code, stderr) = run_completions(
        Some(&home),
        &binary,
        &[
            ("XDG_DATA_HOME", outside.to_str().unwrap()),
            ("XDG_CONFIG_HOME", outside.to_str().unwrap()),
        ],
    );
    assert_eq!(code, 0, "{stderr}");
    assert!(home
        .join(".local/share/bash-completion/completions/winks")
        .is_file());
    assert!(home.join(".config/fish/completions/winks.fish").is_file());
    assert!(!outside.join("bash-completion").exists());
    assert!(!outside.join("fish").exists());
}

#[test]
fn a_failed_shell_does_not_abort_the_other_completions() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    let binary = dir.path().join("winks");
    executable(
        &binary,
        "#!/bin/sh\nif [ \"$1\" = completions ] && [ \"$2\" = zsh ]; then exit 1; fi\nif [ \"$1\" = completions ]; then printf 'ok-%s\\n' \"$2\"; exit 0; fi\nexit 1\n",
    );
    let (code, stderr) = run_completions(Some(&home), &binary, &[]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("skipping zsh completions"), "{stderr}");
    assert_eq!(
        fs::read_to_string(home.join(".local/share/bash-completion/completions/winks")).unwrap(),
        "ok-bash\n"
    );
    assert!(!home.join(".local/share/zsh/site-functions/_winks").exists());
    assert!(home.join(".config/fish/completions/winks.fish").is_file());
}

#[test]
fn missing_home_skips_completion_files_and_still_prints_the_other_shells() {
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("winks");
    executable(&binary, "#!/bin/sh\nexit 1\n");
    let (code, stderr) = run_completions(None, &binary, &[]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("HOME is unset"), "{stderr}");
    assert!(stderr.contains(POWERSHELL_LINE), "{stderr}");
    assert!(stderr.contains(ELVISH_LINE), "{stderr}");
}

#[test]
fn an_unwritable_home_skips_completions_without_failing_the_installer() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    let mut permissions = fs::metadata(&home).unwrap().permissions();
    permissions.set_mode(0o555);
    fs::set_permissions(&home, permissions).unwrap();
    let binary = dir.path().join("winks");
    executable(
        &binary,
        "#!/bin/sh\nif [ \"$1\" = completions ]; then printf 'ok-%s\\n' \"$2\"; exit 0; fi\nexit 1\n",
    );
    let (code, stderr) = run_completions(Some(&home), &binary, &[]);
    let mut restore = fs::metadata(&home).unwrap().permissions();
    restore.set_mode(0o755);
    fs::set_permissions(&home, restore).unwrap();
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("could not create"), "{stderr}");
    assert!(stderr.contains(POWERSHELL_LINE), "{stderr}");
}

#[test]
fn the_install_script_installs_completions_after_a_verified_download() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let fixtures = dir.path().join("fixtures");
    let fakebin = dir.path().join("fakebin");
    fs::create_dir(&home).unwrap();
    fs::create_dir(&fixtures).unwrap();
    fs::create_dir(&fakebin).unwrap();
    let name = archive_name();
    let bytes = archive_of(
        dir.path(),
        &name,
        "#!/bin/sh\nif [ \"$1\" = --version ]; then printf '%s\\n' 'winks 0.0.0-test'; exit 0; fi\nif [ \"$1\" = completions ]; then printf 'ok-%s\\n' \"$2\"; exit 0; fi\nexit 1\n",
    );
    let hash = sha256_file(&bytes, dir.path());
    let sums = fixtures.join("SHA256SUMS");
    let archive = fixtures.join("archive.tar.gz");
    fs::write(&sums, format!("{hash}  {name}\n")).unwrap();
    fs::write(&archive, bytes).unwrap();
    executable(
        &fakebin.join("curl"),
        "#!/bin/sh\nout=\"\"\nurl=\"\"\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    -o) out=\"$2\"; shift 2 ;;\n    -*) shift ;;\n    *)\n      case \"$1\" in\n        http*) url=\"$1\" ;;\n      esac\n      shift\n      ;;\n  esac\ndone\ncase \"$url\" in\n  *SHA256SUMS) cp \"$WINKS_FIXTURE_SUMS\" \"$out\" ;;\n  *.tar.gz) cp \"$WINKS_FIXTURE_ARCHIVE\" \"$out\" ;;\n  *) echo \"unexpected $url\" >&2; exit 1 ;;\nesac\n",
    );
    let path = format!(
        "{}:{}",
        fakebin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = Command::new("sh")
        .arg(manifest("install.sh"))
        .env("HOME", &home)
        .env("PATH", path)
        .env("WINKS_FIXTURE_SUMS", &sums)
        .env("WINKS_FIXTURE_ARCHIVE", &archive)
        .env_remove("WINKS_INSTALL_TEST")
        .env_remove("WINKS_VERSION")
        .env_remove("WINKS_INSTALL_DIR")
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("checksum OK"), "{stderr}");
    assert!(stderr.contains("winks 0.0.0-test"), "{stderr}");
    assert!(stderr.contains("installed bash completions"), "{stderr}");
    assert!(stderr.contains(POWERSHELL_LINE), "{stderr}");
    assert!(stderr.contains(ELVISH_LINE), "{stderr}");
    assert_eq!(
        fs::read_to_string(home.join(".local/share/bash-completion/completions/winks")).unwrap(),
        "ok-bash\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".local/share/zsh/site-functions/_winks")).unwrap(),
        "ok-zsh\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".config/fish/completions/winks.fish")).unwrap(),
        "ok-fish\n"
    );
    let installed = fs::read_to_string(home.join(".local/bin/winks")).unwrap();
    assert!(installed.contains("--version"), "{installed}");
}

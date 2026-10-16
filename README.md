# winks

[![CI](https://github.com/WillCraig/winks-cli/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/WillCraig/winks-cli/actions/workflows/ci.yml)

Server: [winks-LTS](https://github.com/WillCraig/winks-LTS). Remote servers must use https; plain http is accepted only for localhost.

Command-line client for the [Winks](https://willc.pro) link shortener. It creates, lists, updates, and deletes short links, and it prints click counts and SVG QR codes.

The same interface is meant for people and for agents. Every command has a stable JSON schema, a machine-readable error code, and a documented exit status. The admin token is stored in the OS keychain and is never printed.

## Install

### Homebrew (macOS and Linux)

```sh
brew install WillCraig/winks/winks
```

Upgrade with `brew upgrade winks`. The formula installs shell completions for bash, zsh, and fish.

### Install script (Linux servers, CI, macOS without Homebrew)

```sh
curl -fsSL https://raw.githubusercontent.com/WillCraig/winks-cli/main/install.sh | sh
```

The script detects your OS and CPU, downloads the matching archive from the latest [GitHub Release](https://github.com/WillCraig/winks-cli/releases), checks it against `SHA256SUMS`, and installs `winks` to `~/.local/bin`. It needs `curl` (or `wget`), `tar`, and `sha256sum` (or `shasum`). It never uses `sudo`.

| Variable | Default | Effect |
| --- | --- | --- |
| `WINKS_VERSION` | latest release | Install a specific tag, e.g. `v0.1.0`. |
| `WINKS_INSTALL_DIR` | `~/.local/bin` | Install somewhere else. |

```sh
curl -fsSL https://raw.githubusercontent.com/WillCraig/winks-cli/main/install.sh | WINKS_VERSION=v0.1.0 WINKS_INSTALL_DIR=/usr/local/bin sh
```

To upgrade, run the script again. To uninstall, delete the binary (`rm ~/.local/bin/winks`), then optionally the config file (`winks config path`) and the keychain item (`winks auth logout`).

### Manual download

Each release has archives for macOS (`aarch64-apple-darwin`, `x86_64-apple-darwin`) and Linux glibc (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`). Each archive contains `winks`, `README.md`, and `LICENSE`. `SHA256SUMS` lists every archive.

```sh
curl -fsSLO https://github.com/WillCraig/winks-cli/releases/latest/download/winks-x86_64-unknown-linux-gnu.tar.gz
curl -fsSLO https://github.com/WillCraig/winks-cli/releases/latest/download/SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf winks-x86_64-unknown-linux-gnu.tar.gz
install -m 755 winks ~/.local/bin/winks
```

### From source

```sh
cargo install --locked --git https://github.com/WillCraig/winks-cli
```

## Quickstart

```sh
winks auth login
winks create https://example.com/docs --slug docs
winks list
winks qr docs -o docs.svg
winks --yes delete docs
```

`winks --help` prints examples. `winks create --help` explains `--idempotent`.

## Agent usage

Agents should use `--json` (or rely on the default: JSON when stdout is not a terminal) and branch on the process status and the `code` field. The bundled skill is the full contract:

```sh
winks skill
```

The same document is `skills/winks/SKILL.md` and matches this package version (`metadata.version` and the `CLI version` line). Point an agent at that file, or have it run `winks skill`.

```sh
winks --json create https://example.com/docs --slug docs --idempotent
winks --json list --target example.com --sort clicks --limit 10
winks --quiet create https://example.com/docs --slug docs --idempotent
```

Quiet mode prints only the short URL. Use `--json` when you need `existed`, `deleted`, or an error code.

Non-interactive runs never prompt. `delete` then requires `--yes`. `--dry-run` is valid for `create`, `update`, `delete`, `open`, and `copy`.

## Authentication and config

The token is never accepted as a flag, so it does not appear in the process list.

| Source | Precedence |
| --- | --- |
| `--token-stdin` | Highest. One raw token line, without a `Bearer ` prefix. |
| `WINKS_TOKEN` | An empty value is an error and does not fall through. |
| OS keychain | Service `winks-admin-token`, account `winks`. |

```sh
printf '%s\n' "$WINKS_TOKEN" | winks auth login --token-stdin
winks auth status --json
winks auth logout
```

`auth status` reports `token_present` and `token_source` (`stdin`, `env`, `keychain`, or `none`). It does not print the token.

macOS uses Keychain. Linux uses the Secret Service (the release binary links libdbus statically; a secret-service daemon still has to be running). `WINKS_TOKEN` works with no keychain. Set `WINKS_DISABLE_KEYCHAIN=1` in CI so the process does not touch the OS keychain.

Server URL, highest first: `--url`, `WINKS_URL`, the `url` key in the config file, then `https://willc.pro`. The value is an `http` or `https` origin with no userinfo, path, query, or fragment. A trailing slash is removed.

```sh
winks config set url https://willc.pro
winks config show --json
winks config path
winks config unset url
```

The config file is `$XDG_CONFIG_HOME/winks/config.toml`, or `~/Library/Application Support/winks/config.toml` on macOS. `WINKS_CONFIG` overrides the path. The file mode is `0600`.

`url_source` is `flag`, `env`, `config`, or `default`.

### Headless Linux servers

A server usually has no desktop keychain (no Secret Service daemon), so `winks auth login` will fail there. Use `WINKS_TOKEN` instead and keep it in a file only your user can read:

```sh
install -d -m 700 ~/.config/winks
umask 077
read -rs WINKS_TOKEN && printf 'WINKS_TOKEN=%s\n' "$WINKS_TOKEN" > ~/.config/winks/env && unset WINKS_TOKEN
winks config set url https://willc.pro
```

Load it only when you need it, so it is not exported to every process in your shell:

```sh
env $(cat ~/.config/winks/env) WINKS_DISABLE_KEYCHAIN=1 winks list
```

For a systemd unit or cron job, point `EnvironmentFile=` at the same `0600` file and set `WINKS_DISABLE_KEYCHAIN=1`. `winks auth status` should report `token_source: env`. The token is never printed in output or errors, and its Debug form is redacted.

## Commands

| Command | What it does |
| --- | --- |
| `winks create TARGET [--slug SLUG] [--idempotent]` | Create a link. Omit `--slug` for a server-generated slug. |
| `winks list [--slug SUBSTR] [--target SUBSTR] [--sort created\|clicks\|slug\|target] [--order asc\|desc] [--limit N]` | List links. Filter, sort, and limit run in the client. |
| `winks get LINK` | Fetch one link by UUID or slug. |
| `winks update LINK TARGET` | Change the destination. Alias: `edit`. |
| `winks delete LINK` | Delete a link. Requires `--yes` when it cannot prompt. |
| `winks stats [LINK]` | Click counts for one link, or every link. Alias: `clicks`. |
| `winks qr LINK [-o FILE]` | SVG QR code of the short URL. |
| `winks open LINK` | Open the short URL in a browser. This counts a click. |
| `winks copy LINK` | Copy the short URL to the clipboard. |
| `winks health` | `GET /health`. Liveness only. |
| `winks status` | Resolved URL, token source, and health. |
| `winks auth login\|logout\|status` | Keychain token. |
| `winks config show\|path\|set\|unset` | Config file. The only key is `url`. |
| `winks skill` | Print the bundled agent skill. |
| `winks completions bash\|zsh\|fish\|powershell\|elvish` | Print a completion script. |

`LINK` is a hyphenated UUID or a slug. Slugs are 1–32 ASCII letters or digits and are case-sensitive. Reserved, case-insensitively: `admin`, `login`, `logout`, `static`, `health`, `favicon.ico`, `robots.txt`, `api`, `qr`.

`--idempotent` requires `--slug`. When the stored `targetURL` is exactly the URL you sent, create returns that link with `existed: true`. A different destination is exit 5 and includes both URLs in `details`. The server normalizes destinations, so a repeat with a different spelling of the same URL can still conflict; read `details` and decide.

Global flags: `--json`, `--output json|table|plain|quiet`, `-q`/`--quiet`, `--non-interactive`, `-y`/`--yes`, `--dry-run`, `--retries N` (0–8, default 0), `--timeout SECS` (1–300, default 20), `--url`, `--token-stdin`.

`get`, `stats`, `qr`, and `copy` do not count a click. `open` does. Public QR and health requests do not send the token. `qr UUID` looks up the link first and needs the token. Redirects are not followed, so `--url` must be the final `https` origin.

Retries apply to idempotent GETs (`health`, `list`, `get`, `stats`, `qr`, and the reads inside `status`) on connection failures, timeouts, and HTTP 502, 503, and 504. Creates, updates, and deletes are not retried.

## JSON and exit codes

`schema_version` is `1`. Success is one JSON object on stdout. Failure writes nothing to stdout and one JSON object to stderr when the format is JSON or quiet (the default when stdout is not a terminal). Table and plain errors look like `error[not_found]: ...`.

```json
{"ok":true,"schema_version":1,"command":"get","link":{"id":"...","slug":"docs","targetURL":"https://example.com/docs","shortURL":"https://willc.pro/docs","createdAt":"2026-01-01T00:00:00Z","clickCount":0}}
```

```json
{"ok":false,"schema_version":1,"code":"not_found","message":"Not Found","exit_code":4,"status":404,"reason":"Not Found"}
```

`status`, `reason`, and `details` are present when the CLI has them. Link fields use the server names `targetURL`, `shortURL`, `createdAt`, and `clickCount`. Use `link.shortURL` from the response. The public host can differ from the API origin.

| Exit | `code` | Meaning |
| --- | --- | --- |
| 0 |  | Success, including a delete cancelled at a prompt. |
| 1 | `io` | Local file or unexpected IO failure. A broken pipe exits 0. |
| 2 | `usage` | Bad arguments, or `--dry-run` on a command that does not mutate. |
| 2 | `confirmation_required` | `delete` would prompt. Pass `--yes`. |
| 3 | `validation` | Local validation or HTTP 400. |
| 4 | `not_found` | No such link, or HTTP 404. |
| 5 | `conflict` | Duplicate slug (HTTP 409), or `--idempotent` found a different destination. |
| 6 | `unauthorized` | No token, or HTTP 401. |
| 7 | `network` | DNS, connection, or timeout. |
| 8 | `server` | HTTP 5xx, an unexpected status, or a body that was not JSON. |
| 9 | `unavailable` | Keychain, clipboard, or opener is unavailable. |

Per-command success fields are listed in `skills/winks/SKILL.md`.

## Shell completions

```sh
winks completions zsh > "${fpath[1]}/_winks"   # or another directory on fpath
winks completions bash > ~/.local/share/bash-completion/completions/winks
winks completions fish > ~/.config/fish/completions/winks.fish
```

## Development

Rust 1.85 or newer. This repo is developed with the Homebrew toolchain and has no `rust-toolchain.toml`.

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

Tests use a local mock server. They set `WINKS_DISABLE_KEYCHAIN=1` and a canary `WINKS_TOKEN`, and they fail if that canary appears on stdout or stderr.

GitHub Actions runs `fmt`, `clippy -D warnings`, and `cargo test --all-targets` on `ubuntu-latest` and `macos-latest`. A tag `v*` builds the release archives.

## Security

- The token is read from stdin, the environment, or the keychain. It is redacted from debug output and from HTTP client errors.
- Config files are written atomically with mode `0600`.
- The client does not follow redirects, so a bearer token stays on the origin you configured.
- `winks open` loads the short URL in a browser and the server counts a click.
- `GET /qr/:slug` and `GET /health` are public.

## Contributing and security

See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md). Licensed under MIT, see [LICENSE](LICENSE).

# winks

[![CI](https://github.com/WillCraig/winks-cli/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/WillCraig/winks-cli/actions/workflows/ci.yml)

Server: [winks-LTS](https://github.com/WillCraig/winks-LTS). iOS app: [winks-ios](https://github.com/WillCraig/winks-ios). Remote servers must use https; plain http is accepted only for localhost.

Command-line client for the [Winks](https://willc.pro) link shortener. It creates, lists, updates, and deletes short links, and it prints click counts and SVG QR codes.

The same interface is meant for people and for agents. Every command has a stable JSON schema, a machine-readable error code, and a documented exit status. The admin token is stored in the OS keychain and is never printed.

## How the pieces connect

Winks is one server and several clients of that server's HTTP API. This repo is only the command-line client; it does not store links itself.

| Piece | Repo | Role |
| --- | --- | --- |
| Server (Go + SQLite, plus the web admin dashboard) | [winks-LTS](https://github.com/WillCraig/winks-LTS) | Owns the link data. Exposes the bearer-protected management API under `/api/links`, public redirects at `/:slug`, `GET /health`, and `GET /qr/:slug`. In production it is served at `https://willc.pro`. |
| Rust CLI (this repo) | [winks-cli](https://github.com/WillCraig/winks-cli) | Calls that API over HTTPS with the admin token as a bearer token. Filtering, sorting, and slug lookup run in the CLI. |
| iOS app | [winks-ios](https://github.com/WillCraig/winks-ios) | A SwiftUI companion app. It is currently only a scaffold and does not call the API yet; the planned client work is tracked in [WillCraig/winks-LTS#3](https://github.com/WillCraig/winks-LTS/issues/3). When implemented, it will use the same server API instead of talking to the CLI. |

```text
                         Authorization: Bearer <admin-token>
  winks (this CLI) ─────────────────────────────────▶  Winks server (winks-LTS)
        │        GET /health, GET /qr/:slug (public)        │  SQLite link store
        │        /api/links, /api/links/:id (token)         │
        │                                                     │
        └─ winks open / a visitor opens https://willc.pro/:slug
                                                              └─▶ 302 to the destination, one click counted
```

Concretely, for each command the CLI sends requests to one server origin (see [Authentication and config](#authentication-and-config) for how that origin is chosen; the default is `https://willc.pro`):

| Server route | Token sent? | Used by |
| --- | --- | --- |
| `GET /health` | No | `winks health`, and the health part of `winks status` |
| `HEAD /api/links` | Yes | `winks status --auth`. Falls back to `GET /api/links` when HEAD is not implemented. |
| `GET /qr/:slug` | No | `winks qr` |
| `GET /api/links` | Yes | `winks list`, `winks stats`, and looking a link up by slug |
| `POST /api/links` | Yes | `winks create`, `winks import` |
| `GET /api/links/:id` | Yes | Looking a link up by UUID |
| `PATCH /api/links/:id` | Yes | `winks update`, and the deadline set by `winks create --expires` |
| `DELETE /api/links/:id` | Yes | `winks delete` |

A few consequences of that split:

- The server has no query or get-by-slug API. The CLI fetches `GET /api/links` and then filters, sorts, and finds slugs locally. Updates and deletes then act on the link's UUID.
- Responses carry the public `shortURL`. The CLI prints that value as-is; it never builds a short URL from the configured server origin, because the public host can differ from the API origin.
- `winks health` proves only that the server process answers. It sends no token, so a healthy result does not prove the token works. `winks status --auth` presents the token with `HEAD /api/links` (and falls back to `GET /api/links` when HEAD is not implemented) without treating the link list as the check.
- The CLI does not follow HTTP redirects. The configured URL must be the server's final origin, so the bearer token is only ever sent to that origin.
- A standalone API spec (such as OpenAPI) does not exist yet; adding one is tracked in [WillCraig/winks-LTS#3](https://github.com/WillCraig/winks-LTS/issues/3). Until then, the API table in the [winks-LTS README](https://github.com/WillCraig/winks-LTS#api) and the requests in [`src/client.rs`](src/client.rs) are the reference.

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

The script detects your OS and CPU, downloads the matching archive from the latest [GitHub Release](https://github.com/WillCraig/winks-cli/releases), checks it against `SHA256SUMS`, and installs `winks` to `~/.local/bin`. It needs `curl` (or `wget`), `tar`, and `sha256sum` (or `shasum`). It never uses `sudo`. When it can create the directories under `$HOME`, it also installs bash, zsh, and fish completions. It prints the PowerShell and Elvish one-liners below and does not install those.

| Variable | Default | Effect |
| --- | --- | --- |
| `WINKS_VERSION` | latest release | Install a specific tag, e.g. `v0.1.0`. |
| `WINKS_INSTALL_DIR` | `~/.local/bin` | Install somewhere else. |

```sh
curl -fsSL https://raw.githubusercontent.com/WillCraig/winks-cli/main/install.sh | WINKS_VERSION=v0.1.0 WINKS_INSTALL_DIR=/usr/local/bin sh
```

To upgrade a binary this script installed, run `winks upgrade`. It reads the latest GitHub Release (or `WINKS_VERSION`), checks `SHA256SUMS`, and replaces the executable in `WINKS_INSTALL_DIR` or `~/.local/bin`. It does not change the keychain or the config file. If the running binary is not in that directory, it exits 2 and tells you to use `brew upgrade winks` or `cargo install`. Running this script again also reinstalls. To uninstall, delete the binary (`rm ~/.local/bin/winks`), then optionally the config file (`winks config path`) and the keychain item (`winks auth logout`).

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

Setup is: install (above), give the CLI the server's admin token, then check the connection. Get the token from whoever runs the server (see [Where the token comes from](#where-the-token-comes-from)); the examples here only ever use the `$WINKS_TOKEN` placeholder, never a real token value.

```sh
winks auth login   # prompts without echoing, then stores the token in the OS keychain
winks health       # public liveness check; sends no token
winks status       # resolved server URL, token source, and health; sends no token
winks status --auth  # proves the token with HEAD /api/links, without printing the list
winks list         # downloads every link
```

Then manage links:

```sh
winks create https://example.com/docs --slug docs
winks list
winks qr docs -o docs.svg
winks --yes delete docs
```

Without a keychain (CI, headless servers), pass the token per invocation instead of storing it:

```sh
printf '%s\n' "$WINKS_TOKEN" | winks --token-stdin list
WINKS_DISABLE_KEYCHAIN=1 winks list   # with WINKS_TOKEN already in the environment
```

To talk to a server other than `https://willc.pro` — for example a self-hosted or local [winks-LTS](https://github.com/WillCraig/winks-LTS) instance — set the origin with `--url`, `WINKS_URL`, or the config file:

```sh
winks --url http://127.0.0.1:8080 health
WINKS_URL=https://links.example winks health
winks config set url https://links.example
```

`winks --help` prints examples. `winks create --help` explains `--idempotent`.

## Agent usage

Agents should use `--json` (or rely on the default: JSON when stdout is not a terminal) and branch on the process status and the `code` field. The bundled skill is the full contract:

```sh
winks skill
```

The same document is [`skills/winks/SKILL.md`](skills/winks/SKILL.md) and matches this package version (`metadata.version` and the `CLI version` line). Point an agent at that file, or have it run `winks skill`. It covers the same connection and auth setup as this README, plus the JSON contract, exit codes, and retry rules in full, so agents should read it instead of scraping `--help` output.

```sh
winks --json create https://example.com/docs --slug docs --idempotent
winks --json list --target example.com --sort clicks --limit 10
winks --quiet create https://example.com/docs --slug docs --idempotent
```

Quiet mode prints only the short URL. Use `--json` when you need `existed`, `deleted`, or an error code.

Non-interactive runs never prompt. `delete` then requires `--yes`. `--dry-run` is valid for `create`, `update`, `delete`, `open`, `copy`, and `resolve`.

## Authentication and config

The token is never accepted as a flag, so it does not appear in the process list. It is also never printed: not in output, not in errors, and not in debug form. Every example in this README uses the `$WINKS_TOKEN` placeholder rather than a token value; do the same in scripts, and never paste a real token into a command line, where shell history would keep it.

`winks auth login` only stores the token locally in the OS keychain. It does not contact the server and does not check that the token is correct. `winks status --auth` is the check that presents the token: it keeps the usual status fields, sends `HEAD /api/links`, and sets `authorized` when the server accepts the token. If HEAD is not implemented (HTTP 404, 405, or 501), it falls back to `GET /api/links` and accepts the body. A rejected token is exit 6 with HTTP status 401. HEAD has no body, so that error may omit `reason`. A missing token is exit 6 with no HTTP status. There is no whoami endpoint.

| Source | Precedence |
| --- | --- |
| `--token-stdin` | Highest. One raw token line, without a `Bearer ` prefix. |
| `WINKS_TOKEN` | An empty value is an error and does not fall through. |
| OS keychain | Service `winks-admin-token`; account `winks` for the default profile, `winks-<profile>` for a named profile. |

```sh
printf '%s\n' "$WINKS_TOKEN" | winks auth login --token-stdin
winks auth status --json
winks auth logout
```

`auth status` reports `token_present` and `token_source` (`stdin`, `env`, `keychain`, or `none`). It does not print the token.

macOS uses Keychain. Linux uses the Secret Service (the release binary links libdbus statically; a secret-service daemon still has to be running). `WINKS_TOKEN` works with no keychain. Set `WINKS_DISABLE_KEYCHAIN=1` in CI so the process does not touch the OS keychain.

### Profiles

One stored token and one configured origin means switching between production and a local server overwrites both. Named profiles keep them apart: `--profile NAME` or `WINKS_PROFILE` (the flag wins) selects a profile, and with neither the profile is `default`.

```sh
winks --profile local config set url http://127.0.0.1:8080
winks --profile local auth login
winks --profile local list
WINKS_PROFILE=local winks list
```

The config file stores only each profile's origin. The default profile keeps the top-level `url` key, so existing config files are unchanged; a named profile's origin is `[profiles.<name>] url`. A named profile with no stored url falls back to `--url`, `WINKS_URL`, then `https://willc.pro` — it never inherits the default profile's url, so a local profile cannot silently talk to production. `config set url` and `config unset url` act on the selected profile.

The token stays in the keychain under an account derived from the profile name: `winks` for `default` (existing installs keep working), `winks-local` for `local`, and so on, all under service `winks-admin-token`. `auth login`, `auth logout`, and `auth status` affect the selected profile, and keychain token reads use that profile's account. `--token-stdin` and `WINKS_TOKEN` still win for that invocation and skip the keychain. Profile names are 1-64 letters, digits, `-`, or `_`. `config show` reports the selected name as `profile`, as do `status`, `auth.status`, `auth.login`, `auth.logout`, `config.set`, and `config.unset`.

Server URL, highest first: `--url`, `WINKS_URL`, the `url` key in the config file, then `https://willc.pro`. The value is an `http` or `https` origin with no userinfo, path, query, or fragment. A trailing slash is removed.

```sh
winks config set url https://willc.pro
winks config show --json
winks config path
winks config unset url
```

The config file is `$XDG_CONFIG_HOME/winks/config.toml`, or `~/Library/Application Support/winks/config.toml` on macOS. `WINKS_CONFIG` overrides the path. The file mode is `0600`.

`url_source` is `flag`, `env`, `config`, or `default`.

### Where the token comes from

The CLI does not create tokens, and it calls no login or token-issuing endpoint: every authenticated request simply sends the configured value as a bearer token. That value is the single admin token configured on the server, shared by every bearer-authenticated client of that server.

On a [winks-LTS](https://github.com/WillCraig/winks-LTS) server it is the `WILLINKS_ADMIN_TOKEN` environment variable: the server setup generates one value (locally with `openssl rand -hex 32`; the production bootstrap generates it and prints it once) and the server operator keeps it in the server's environment file. See [Run locally](https://github.com/WillCraig/winks-LTS#run-locally) and the deployment notes in that repo. To use this CLI against a server you do not operate, the operator has to give you that value through a private channel.

Once you have it, hand it to the CLI exactly once, in a way that does not put it on a command line: type it at the hidden `winks auth login` prompt, or pipe it in from a variable with `--token-stdin` as above. From then on the keychain copy (service `winks-admin-token`, account `winks` for the default profile or `winks-<profile>` for a named one) is what authenticated commands use, unless `WINKS_TOKEN` or `--token-stdin` overrides it for an invocation.

For a local server started per the winks-LTS README, the same exported value works for both sides:

```sh
WINKS_URL=http://127.0.0.1:8080 WINKS_TOKEN="$WILLINKS_ADMIN_TOKEN" winks list
```

That example only copies one placeholder variable into another. It assumes `WILLINKS_ADMIN_TOKEN` is already set in your shell (for example by exporting the server's `.env`); never replace it with the literal token.

### Rotating the token

Rotation happens on the server: the operator sets a new `WILLINKS_ADMIN_TOKEN` value and restarts the service by whatever route that deployment uses. The server compares the bearer token exactly against that single configured value, so the old value stops working as soon as the server runs with the new one. Changing the token also invalidates web dashboard sessions (see the [winks-LTS](https://github.com/WillCraig/winks-LTS) admin dashboard notes).

Nothing on the CLI side detects a rotation in advance, and there is no overlap window for two tokens. After a rotation:

- Authenticated commands fail with exit 6 and HTTP status 401. `winks health` and plain `winks status` still succeed, because they send no token; `winks auth status` still reports a token as present, because it only reports the local source. `winks status --auth` is the command that fails when the stored token was rotated.
- Do not retry the old token. Replace the stored copy on each machine and user account that has one; the CLI keeps no central record of where copies live:

  ```sh
  winks auth login   # enter the new token at the prompt; this overwrites the stored item
  winks status --auth # confirm the new token is accepted
  ```

  Or non-interactively: `printf '%s\n' "$WINKS_TOKEN" | winks auth login --token-stdin`, with `$WINKS_TOKEN` holding the new value. With profiles, `auth login` (and `auth logout`) affect only the selected profile, so repeat it per profile whose server token rotated.
- Where the CLI runs without a keychain, update the `WINKS_TOKEN` value where it actually lives instead: the CI secret, the systemd `EnvironmentFile=`, or the `0600` env file described under [Headless Linux servers](#headless-linux-servers).
- `winks auth logout` only deletes the local keychain copy. It does not revoke or change the server token, so logging out everywhere is not a substitute for rotating on the server if the token leaked.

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
| `winks create TARGET [--slug SLUG] [--idempotent] [--expires TIMESTAMP]` | Create a link. `--expires` sets the server deadline after create. |
| `winks import FILE` | Create each row from list JSON or a slug/targetURL TSV. |
| `winks list [--slug SUBSTR] [--target SUBSTR] [--min-clicks N] [--max-clicks N] [--sort created\|clicks\|slug\|target] [--order asc\|desc] [--limit N]` | List links. Filter, sort, and limit run in the client. |
| `winks get LINK` | Fetch one link by UUID or slug. |
| `winks update LINK [TARGET] [--expires TIMESTAMP \| --clear-expires]` | Change the destination, the deadline, or both. Alias: `edit`. |
| `winks delete LINK` | Delete a link. Requires `--yes` when it cannot prompt. |
| `winks stats [LINK] [--min-clicks N] [--max-clicks N] [--sort created\|clicks\|slug\|target] [--order asc\|desc] [--limit N]` | Click counts. A link argument ignores the list filters. Alias: `clicks`. |
| `winks qr LINK [-o FILE] [--terminal]` | SVG QR code of the short URL, or a Unicode QR with `--terminal`. |
| `winks open LINK` | Open the short URL in a browser. This counts a click. |
| `winks resolve LINK` | HEAD the public short URL and print the redirect. This does not count a click. |
| `winks copy LINK` | Copy the short URL. On a terminal, also emit OSC 52. |
| `winks health` | `GET /health`. Liveness only. |
| `winks status [--auth]` | Resolved URL, token source, and health. `--auth` also proves the token. |
| `winks auth login\|logout\|status` | Keychain token. |
| `winks config show\|path\|set\|unset` | Config file. The only key is `url`, per selected profile. |
| `winks skill` | Print the bundled agent skill. |
| `winks completions bash\|zsh\|fish\|powershell\|elvish` | Print a completion script. |
| `winks upgrade` | Replace an `install.sh` binary with a checked GitHub Release. |

`winks import FILE` reads `winks list --json`, or a TSV of `slug` and `targetURL`. The header line is optional, and an empty slug lets the server generate one. Each row uses the create path. A row with a slug is idempotent. `--dry-run` prints the requests and does not POST. A conflict is recorded, later rows still run, and the process exits 5 with the summary on stdout. Import does not delete.

`winks list --min-clicks` and `--max-clicks` keep links whose `clickCount` is inside the inclusive range. `total` counts those matches before `--limit`. `--min-clicks` greater than `--max-clicks` is exit 3 and makes no request.

`winks stats` without a link uses that click window, plus `--sort`, `--order`, and `--limit`. `total_clicks` is the sum of `clickCount` after the window and before `--limit`. `matched` is how many links were in the window. Omit `--sort` to keep the server's order. `--order` without `--sort` sorts by `created`. `winks stats LINK` returns that one link and ignores those flags.

`LINK` is a hyphenated UUID or a slug. Slugs are 1–32 ASCII letters or digits and are case-sensitive. Reserved, case-insensitively, and checked before the character rules: `admin`, `login`, `logout`, `static`, `health`, `favicon.ico`, `robots.txt`, `api`, `qr`, `sitemap.xml`, `favicon.svg`, `apple-touch-icon.png`, `site.webmanifest`, `og.png`, `winks`, `assets`, `index.html`, `og-image.png`, `icon-32.png`, `icon-192.png`, `icon-512.png`.

`--idempotent` requires `--slug`. Create compares the stored `targetURL` with the destination after the server's normalization (percent-encoding and IDNA for a non-ASCII host; scheme case and ASCII host spelling stay as stored). When those forms are equal, create returns the stored link with `existed: true` and does not POST. A different destination is exit 5 and includes `existing_target_url`, `requested_target_url`, `existing_id`, and `existing_short_url`. The existing link stays in place. Self-loop checks stay on the server.

`--expires TIMESTAMP` sets `expiresAt`. The create endpoint does not store that field, so `winks create --expires` POSTs the link and then PATCHes `{ "expiresAt" }` with the id from the response. The printed link is the PATCH response. `winks update LINK --expires TIMESTAMP` sends only the deadline; add a destination to change both. `--clear-expires` sends `expiresAt: null`. The timestamp is RFC3339 with whole seconds and `Z` or a numeric offset. A bad value is exit 3, `Invalid expiresAt.`, and makes no request. When the stored time is no longer in the future, the redirect is a 404 and does not count a click. The slug and click count stay. The CLI does not delete a link to fake expiry. `list` prints `expiresAt`, including null when the server omits it.

Global flags: `--json`, `--output json|table|plain|quiet`, `-q`/`--quiet`, `--non-interactive`, `-y`/`--yes`, `--dry-run`, `--retries N` (0–8, default 0), `--timeout SECS` (1–300, default 20), `--url`, `--profile NAME` (or `WINKS_PROFILE`), `--token-stdin`.

`get`, `stats`, `qr`, `copy`, and `resolve` do not count a click. `open` does. `resolve` loads the link, then sends `HEAD` to `link.shortURL` with no bearer token and without following redirects. It prints the HTTP status and `Location`. `--dry-run` returns the link and performs no HEAD. A missing `Location`, or any status other than 302, is exit 8 and puts `status`, `location`, and `link` in `details`. Public QR and health requests do not send the token. `qr UUID` looks up the link first and needs the token. `qr LINK --terminal` prints a Unicode QR of `link.shortURL` (medium error correction, four-module border) and does not download the server SVG, so it needs the token too. `copy` tries the desktop clipboard and, when stdout is a terminal, also emits an OSC 52 sequence. A missing desktop tool with stdout redirected stays exit 9. Redirects are not followed, so `--url` must be the final `https` origin.

Retries apply to idempotent GETs (`health`, `list`, `get`, `stats`, `qr`, the reads inside `status`, including the `HEAD /api/links` from `status --auth` and its GET fallback, and the public HEAD from `resolve`) and to `update` (PATCH) on connection failures, timeouts, and HTTP 502, 503, and 504. POST and DELETE are not retried.

## JSON and exit codes

`schema_version` is `1`. Success is one JSON object on stdout. Failure writes nothing to stdout and one JSON object to stderr when the format is JSON or quiet (the default when stdout is not a terminal). Table and plain errors look like `error[not_found]: ...`.

```json
{"ok":true,"schema_version":1,"command":"get","link":{"id":"...","slug":"docs","targetURL":"https://example.com/docs","shortURL":"https://willc.pro/docs","createdAt":"2026-01-01T00:00:00Z","clickCount":0,"expiresAt":null}}
```

```json
{"ok":false,"schema_version":1,"code":"not_found","message":"Not Found","exit_code":4,"status":404,"reason":"Not Found"}
```

`status`, `reason`, and `details` are present when the CLI has them. Link fields use the server names `targetURL`, `shortURL`, `createdAt`, `clickCount`, and `expiresAt`. Use `link.shortURL` from the response. The public host can differ from the API origin. `expiresAt` is null when the link has no deadline.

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
winks completions powershell | Out-String | Invoke-Expression
winks completions elvish >> ~/.config/elvish/rc.elv
```

`install.sh` writes the bash, zsh, and fish scripts itself. Bash lands in `${XDG_DATA_HOME:-$HOME/.local/share}/bash-completion/completions/winks` when that directory is under `$HOME`, and otherwise in `~/.local/share/bash-completion/completions`. Fish uses `${XDG_CONFIG_HOME:-$HOME/.config}/fish/completions/winks.fish` on the same rule. Zsh is written to the data directory's `zsh/site-functions/_winks`; add that directory to `fpath` if it is not already there. The PowerShell and Elvish lines are printed, not installed.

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
- `winks resolve` HEADs `link.shortURL` with no token and does not follow the redirect, so it does not count a click. `winks open` loads that URL in a browser, and the server counts a click.
- `GET /qr/:slug` and `GET /health` are public.

## Contributing and security

See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md). Licensed under MIT, see [LICENSE](LICENSE).

Related: the [winks-LTS](https://github.com/WillCraig/winks-LTS) server this CLI talks to, the [winks-ios](https://github.com/WillCraig/winks-ios) companion app, and the planned shared API spec in [WillCraig/winks-LTS#3](https://github.com/WillCraig/winks-LTS/issues/3).

# Roadmap

`winks` 0.1.0 is the command-line client for Will's Winks shortener. The server in [winks-LTS](https://github.com/WillCraig/winks-LTS) owns the links (Go, SQLite, and the `/admin` dashboard). This repository only calls that server's HTTP API. It does not store links, and it does not talk to [winks-ios](https://github.com/WillCraig/winks-ios) or to the dashboard. Those clients use the same API on their own.

The product is a single-operator shortener at `https://willc.pro`, plus a local server when Will is developing. People, shell scripts, and agents share one command surface: stable JSON, a machine-readable error code, and a documented exit status. The admin token is a secret the CLI stores and sends, and never prints.

Shipped is what this tree and the published v0.1.0 release actually do. Next is work that fits the current API and would make that daily loop trustworthy. Later needs a server change or a new install target. There are no dates. Order inside a section is priority.

The server contract this plan uses is the API table and explicit v1 non-goals in winks-LTS `FEATURES.md`, plus the live checks in `internal/winks/validation.go`. A standalone OpenAPI document is still [winks-LTS#3](https://github.com/WillCraig/winks-LTS/issues/3).

## Shipped

Package version `0.1.0` (`Cargo.toml`). `schema_version` is `1`. Git tag `v0.1.0` (`c2b50ab`, published 2026-10-16) is the only GitHub Release. The three commits on `main` after that tag change CI, the Homebrew formula renderer, and the README. They do not change command behavior, so a binary from that release matches the commands below.

### Link commands

| Command | Behavior |
| --- | --- |
| `create TARGET [--slug SLUG] [--idempotent]` | `POST /api/links`. Omit `--slug` and the server generates a slug. `--idempotent` requires `--slug`. |
| `list` | `GET /api/links`, then filter, sort, and limit in the client. |
| `get LINK` | One link by hyphenated UUID (`GET /api/links/:id`) or by exact slug (full list, then scan). |
| `update LINK TARGET` | `PATCH /api/links/:id` with `targetURL` only. Alias `edit`. |
| `delete LINK` | `DELETE /api/links/:id`. Prompts on a terminal; otherwise requires `--yes`. |
| `stats [LINK]` | Click totals for one link or for every link. Alias `clicks`. |
| `qr LINK [-o FILE]` | SVG from public `GET /qr/:slug`. |
| `open LINK` | Opens `link.shortURL` in a browser. The server counts a click. |
| `copy LINK` | Copies `link.shortURL` to the clipboard. |
| `health` | Public `GET /health`. Process liveness only. |
| `status` | Resolved URL, token source, and `GET /health`. |
| `auth login\|logout\|status` | OS keychain item. Login does not call the server. |
| `config show\|path\|set\|unset` | One key, `url`. |
| `skill` | Prints `skills/winks/SKILL.md` for this package version. |
| `completions` | Shell script from `clap_complete` 4.6.11. The README documents bash, zsh, fish, powershell, and elvish. |

`LINK` is a 36-character hyphenated UUID (hex, case-insensitive, normalized to uppercase) or a slug. Slugs are 1–32 ASCII letters or digits and are case-sensitive. Local validation runs before the request.

List filters: `--slug` is a case-sensitive substring, `--target` is a case-insensitive substring of `targetURL`, `--sort` is `created`, `clicks`, `slug`, or `target`, `--order` overrides the default (clicks and created descend; slug and target ascend), `--limit` applies after the filter. `total` is the match count before the limit. The server itself returns every link, newest first, and has no query parameters. Created-at sorting parses RFC 3339, including fractional seconds, and breaks ties by id.

`get`, `stats`, `qr`, and `copy` do not request the redirect, so they do not count a click. `open` does. Public QR by slug sends no token; if a token is already configured, the CLI also loads the link so the JSON can include it. `qr UUID` needs the token. QR bytes are written atomically when `-o` is set, and the parent directory must already exist.

### Output, errors, and retries

Success is one JSON object on stdout when the format is JSON. The default format is a table on a terminal and JSON otherwise. `--output` also accepts `plain` and `quiet`. Quiet prints only the short URL (nothing, when the command has no short URL to show). Failures write nothing to stdout. JSON and quiet errors are one object on stderr; table and plain errors look like `error[code]: message`.

Link fields keep the server names `targetURL`, `shortURL`, `createdAt`, and `clickCount`. The CLI prints `shortURL` from the response. It does not build a short URL from `--url`, because `WILLINKS_SHORTENER_HOST` can differ from the API origin.

| Exit | `code` | When |
| --- | --- | --- |
| 0 |  | Success, including a delete cancelled at the prompt. A broken pipe is also 0. |
| 1 | `io` | Local IO other than a broken pipe. |
| 2 | `usage` | Bad arguments, or `--dry-run` on a command that does not support it. |
| 2 | `confirmation_required` | `delete` would prompt. Pass `--yes`. |
| 3 | `validation` | Local validation, or HTTP 400. |
| 4 | `not_found` | Unknown link, or HTTP 404. |
| 5 | `conflict` | Duplicate slug (HTTP 409), or `--idempotent` saw a different destination. |
| 6 | `unauthorized` | No token, or HTTP 401. |
| 7 | `network` | DNS, connect, or timeout. |
| 8 | `server` | Other HTTP statuses, or a body that was not the JSON the CLI expected. |
| 9 | `unavailable` | Keychain, clipboard, or opener. |

`--dry-run` is valid for `create`, `update`, `delete`, `open`, and `copy`. A dry-run create of a new slug makes no request and returns the POST it would send. Dry-run update and delete still read the current link. `--retries` (0–8, default 0) retries idempotent GETs on connection failure, timeout, and HTTP 502, 503, and 504. Backoff starts at 100 ms and caps at 2 s. Create, update, and delete are not retried. `--timeout` is 1–300 seconds, default 20, with a connect timeout of at most 10 seconds. Response bodies over 2_000_000 bytes are rejected. Redirects are not followed, so a 3xx is an error and the bearer token stays on the configured origin. The user agent is `winks/<version>`.

### Auth, URL, and files

Token precedence: `--token-stdin` (one raw line, no `Bearer ` prefix), then `WINKS_TOKEN`, then the OS keychain. An empty `WINKS_TOKEN` is an error and does not fall through. The token is never a flag, so it does not appear in the process list. Debug output and HTTP client errors redact it.

The keychain item is service `winks-admin-token`, account `winks`. macOS uses Keychain, Linux uses Secret Service (the release binary links libdbus statically; a daemon still has to be running), and the crate also selects the Windows keyring backend when built for Windows. `WINKS_DISABLE_KEYCHAIN=1` (also `true` or `yes`) skips the keychain. Login stores the token and does not check it with the server. The first authenticated command is the check. Logout deletes the local item and does not rotate the server token.

URL precedence: `--url`, `WINKS_URL`, the `url` key in the config file, then `https://willc.pro`. The value is an `http` or `https` origin with no userinfo, path, query, or fragment. Plain `http` is accepted only for localhost, `127.0.0.1`, and `::1`. The config file is `$XDG_CONFIG_HOME/winks/config.toml`, or `~/Library/Application Support/winks/config.toml` on macOS. `WINKS_CONFIG` overrides the path. Writes are atomic and mode `0600` on Unix, and unknown TOML keys are preserved. The only key the CLI sets is `url`.

`open` uses `open` on macOS, `cmd /C start` on Windows, and `xdg-open` elsewhere. `copy` uses `pbcopy`, `clip`, or `wl-copy` then `xclip`.

### Install

The v0.1.0 release attaches archives and `SHA256SUMS` for `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, and `x86_64-unknown-linux-gnu`. Those four artifacts were built locally; the release notes say later tags are built by `.github/workflows/release.yml`. `install.sh` detects OS and CPU, verifies `SHA256SUMS`, and installs the binary to `~/.local/bin` (or `WINKS_INSTALL_DIR`) without `sudo`. `scripts/render-formula.sh` renders a Homebrew formula that installs the binary and shell completions. The release workflow pushes that formula to `WillCraig/homebrew-winks` when `HOMEBREW_TAP_TOKEN` is set, and skips the tap with a warning when it is not. `cargo install --locked --git` remains the source path. Rust 1.85 or newer. There is no `rust-toolchain.toml`. `unsafe_code` is forbidden.

CI on this repo runs `fmt`, `clippy -D warnings`, and `cargo test --all-targets`. The macOS job is the self-hosted Mac runner. The Ubuntu job is skipped while the repository is private. Tests talk to a local wiremock server with `WINKS_DISABLE_KEYCHAIN=1` and fail if the canary token appears on stdout or stderr.

The repository is still private. [Issue #6](https://github.com/WillCraig/winks-cli/issues/6) is the open post-public checklist (hosted CI, fork-PR approval, private vulnerability reporting, a public Homebrew tap, and the tap token).

### Sharp edges that are already specified

These are current behavior, called out so Next does not pretend they are unset.

- `--idempotent` treats a slug as the same link only when the stored `targetURL` string equals the argument. The comparison happens before POST. A different string is exit 5, `conflict`, with both URLs in `details` and no HTTP status. The server has no idempotency key; a duplicate slug is always 409, and the stored destination is the normalized URL from `NormalizeTargetURL`.
- Local reserved slugs are `admin`, `login`, `logout`, `static`, `health`, `favicon.ico`, `robots.txt`, `api`, and `qr` (`src/validate.rs`). The server list in `validation.go` also reserves `winks`, `assets`, `sitemap.xml`, `favicon.svg`, `apple-touch-icon.png`, `site.webmanifest`, `og.png`, `index.html`, `og-image.png`, `icon-32.png`, `icon-192.png`, and `icon-512.png`. `winks` and `assets` pass the CLI and then fail on the server. Dotted names that are only on the server list fail the CLI as `invalidCharacters` instead of `reserved`.
- Self-loop and alias-host checks stay on the server (`Invalid targetURL: selfLoop`). The CLI does not know `WILLINKS_SHORTENER_HOST` or `WILLINKS_ALIAS_HOSTS`.
- `winks status` and `winks health` can succeed while the token is missing or wrong. `GET /health` sends no token.
- Slug lookup, idempotent create, unfiltered list, and unfiltered stats each download every link.
- Click totals on the server lag real clicks by up to one 250 ms flush. The CLI prints `clickCount` as the server sent it.
- The HTTP client is reqwest with default features off, including `system-proxy`, so `HTTPS_PROXY` is not applied. There is no custom CA flag.
- `install.sh` does not install shell completions. The formula does, for the shells Homebrew generates. The README examples cover bash, zsh, and fish. The binary also prints powershell and elvish.
- There is no Windows archive. Windows keychain, clipboard, and opener code is compiled only when the crate is built for Windows. `install.sh` stops on any OS other than Linux or macOS.

## Next

Work in this section uses the existing API. New JSON fields are additive, so `schema_version` stays `1`. Each command change updates `skills/winks/SKILL.md` in the same release as the binary, because `winks skill` is versioned with the package.

### 1. Reject the server's full reserved-slug list locally

`winks create --slug winks` and `--slug assets` should exit 3 with `Invalid slug: reserved` and make no request, the same way `--slug api` already does. Add every name in the server's `reservedSlugs` map, and keep the reserved check ahead of the character check so `sitemap.xml`, `index.html`, and the icon filenames report `reserved` rather than `invalidCharacters`.

Agents branch on those reason strings. A slug the CLI accepts and the server rejects spends a round trip and returns a different message than the skill describes. Copying the list is the whole change until [winks-LTS#3](https://github.com/WillCraig/winks-LTS/issues/3) can generate it. A new reserved name on the server is a CLI list update in the next release.

### 2. Make `--idempotent` follow server normalization

Today a second create with the same slug and a different spelling of the same destination exits 5 before POST. The server would have stored one normalized form (`NormalizeTargetURL`: percent-encoding, IDNA for non-ASCII hosts, and the component rules in `validation.go`) and still returned 409, because slug uniqueness does not compare destinations.

The idempotent match should compare normalized forms, using the server's own fixtures as the test vectors, and return `existed: true` plus the stored link when those forms are equal. A real destination change still exits 5 with `existing_target_url`, `requested_target_url`, `existing_id`, and `existing_short_url`. The existing row stays in place. The server still has no idempotency key; this remains a client-side compare.

Leave self-loop detection on the server. A local check against `--url` would miss `willc.pro` when the API origin is `127.0.0.1`, and it would miss alias hosts the CLI never sees.

### 3. Prove the token from `status`

`winks health` is the liveness probe. `winks status` adds the resolved URL and whether a token is configured locally. Neither one sends the token, so a green status is how a rotated token gets missed. The README already tells people to run `winks list` as the first authenticated call, and that downloads every link.

Add `winks status --auth`. It keeps the current fields and adds an authenticated check. Exit 6 with HTTP 401 when the token is rejected. Exit 6 with no HTTP status when no token is configured. On success, set `authorized` true. Prefer `HEAD /api/links` if this server answers HEAD on that route with the same auth as GET (the server feature list says GET routes also expose HEAD). If HEAD is not actually implemented, use `GET /api/links` and accept the body. Do not add a whoami endpoint for this. Login stays a local keychain write.

### 4. Inspect a redirect without counting a click

`winks open` always hands `shortURL` to a browser, and `GET /:slug` counts a click. The server's `HEAD /:slug` returns the same `Location` and does not increment `clickCount`. The CLI never sends HEAD.

Add `winks resolve LINK`. Load the link the way `open` does, then HEAD `link.shortURL` with no bearer token and with redirects still disabled. Print the HTTP status and the `Location` header. JSON fields: `dry_run`, `status`, `location`, `link`. `--dry-run` resolves nothing and still returns the link. A missing `Location`, or a status other than 302, is a server error (exit 8) with those fields in `details`. `open` stays the command that counts a click. Resolve uses the public short URL from the link record, not the API origin, for the same reason the CLI refuses to invent `shortURL`.

### 5. Profiles for willc.pro and the local server

One config key and one keychain account means the local server and production share a slot. Today the safe switch is `WINKS_URL` plus `WINKS_TOKEN` for a single invocation, or overwriting `winks config set url` and running `winks auth login` again.

Add named profiles. `winks --profile local` and `WINKS_PROFILE` select one. The config file stores the profile's origin only. The token stays in the keychain, under an account derived from the profile name, and the default profile keeps service `winks-admin-token` and account `winks` so existing installs keep working. `auth login` and `auth logout` affect the selected profile. `--token-stdin` and `WINKS_TOKEN` still win for that invocation and still skip the keychain. `config show` reports the profile name. Unknown TOML keys stay preserved, which is already how the file is written.

### 6. Click thresholds on `list` and `stats`

The dashboard already filters and sorts clicks in the browser, and it shows total clicks and top links. `winks list --sort clicks --limit 10` is the top-links view. `winks stats` always returns every selected link, with `total_clicks`, and has no sort or limit of its own.

Add `--min-clicks` and `--max-clicks` to `list`, applied in `apply_list_query` with the other filters, so `total` is the count after the threshold and before `--limit`. Add the same two flags, plus `--sort`, `--order`, and `--limit`, to `stats`. One link argument to `stats` stays a single-link lookup and ignores the list filters.

### 7. Retry PATCH when `--retries` is set

The skill tells agents that repeating `update` with the same destination is safe, and that create must not be repeated unless `--idempotent` and a slug are set. The client follows the create rule and also refuses to retry PATCH: `update` is sent with retries disabled. A 502 during `winks update` fails even when `--retries 3` was passed. The integration test for create locks this in: a 500 during create is a single POST.

Honor `--retries` for `PATCH /api/links/:id` on the same conditions as GET (connect, timeout, 502, 503, 504). Leave POST and DELETE unretried. A second delete of a link that already disappeared is exit 4, so a blind retry is the wrong default. A lost create is still the idempotent path, which already re-reads the list after a 409.

### 8. Import a file through the existing create path

`winks list --json` is already an export. There is no way to send that file back. The server's v1 non-goals include a bulk API, and this command should not ask for one.

Add `winks import FILE`. Accept either the list JSON (`links[]` with `slug` and `targetURL`) or a TSV of `slug` and `targetURL` with an optional empty slug. Each row uses the create path. A row with a slug uses `--idempotent` and the normalization rule from item 2. The command prints one JSON summary: `created`, `existed`, and `conflicts`, plus the per-row `link` or `details`. `--dry-run` prints the requests and performs no POST. A conflict stops that row and continues, and the process exits 5 if any row conflicted. Import does not delete.

### 9. A QR and a copy that work in the terminal

`winks copy` fails in SSH with exit 9 once `wl-copy` and `xclip` are absent, and the error already points at `link.shortURL`. When stdout is a terminal, also emit the short URL as an OSC 52 copy sequence, and still try the desktop clipboard tool when one exists. OSC 52 is best-effort: a terminal that ignores it does not fail the command if the desktop copy succeeded, and a missing desktop tool plus a non-terminal stdout stays exit 9.

`winks qr` should keep writing the server SVG, which is the image to hand someone (medium error correction, four-module border, black on white, encoding the short URL). Add `winks qr LINK --terminal` to print a Unicode QR of that same `shortURL` for a phone pointed at the terminal. The JSON names the rendering `terminal` and does not call it the server SVG.

### 10. Completions and upgrade for the curl install

Homebrew installs completions because the formula runs `winks completions`. `install.sh` copies the binary only. After a successful install, also install bash, zsh, and fish completions into the per-user completion directories when those directories can be created under `$HOME`. Print the one-liners for powershell and elvish the way the README already does.

Add `winks upgrade` for a binary that `install.sh` installed. It reads the latest GitHub Release (or `WINKS_VERSION`), checks `SHA256SUMS`, and replaces the executable in `WINKS_INSTALL_DIR` or `~/.local/bin`. If the running binary is not in that directory, exit 2 and tell the user to use `brew upgrade winks` or `cargo install`. Upgrade does not touch the keychain or the config file.

### 11. Publish the next tag after the correctness fixes

Items 1 and 2 change behavior agents already rely on. They belong in a `v0.1.1` (or whatever version bump matches the change) so `install.sh` and the Homebrew formula stop serving the October binary. The release workflow is already the path for that tag. The tap push still depends on `HOMEBREW_TAP_TOKEN`.

[Issue #6](https://github.com/WillCraig/winks-cli/issues/6) stays operator work for making the repo public: the Ubuntu CI job, fork-PR approval, private vulnerability reporting, and a public `WillCraig/homebrew-winks`. None of that is a missing command.

## Later

These are worth doing after Next. Each one names its dependency. None of them exist on the server today.

### Get one slug without downloading every link

`find_slug` is `GET /api/links` and a linear scan. Idempotent create, `get SLUG`, `update` by slug, `delete` by slug, `qr` by slug when a token is present, `open`, and `copy` all pay that cost. A personal collection can live with it. The break is the download, not the in-memory sort.

The server change to ask for, when the download becomes painful, is fetch-by-slug. The CLI would use it inside `find_slug` and would keep filtering and sorting the full list in the client. The server feature list calls server-side search, filter, and pagination a v1 non-goal, so this waits for a real list size.

### Rename a slug without resetting its clicks

`PATCH` can change `targetURL`, `paused`, and `expiresAt`. It preserves id, slug, `createdAt`, and `clickCount`. A rename today is delete plus create: the slug becomes free, the count goes back to 0, and the id changes. Slug editing is a stated v1 non-goal.

When the server can change a slug in place and keep the count, the CLI command is `winks update LINK --slug NEW`. It uses the same local reserved-slug check as create. Until that PATCH exists, `update` does not rename the slug.

### A deadline on a link

The server stores `expiresAt` on `PATCH /api/links/:id` (`null` clears it) and stops the redirect, without a click, once that time is no longer in the future. The slug and `clickCount` stay. `POST /api/links` still does not accept the field. Disable and scheduled redirects remain out of scope.

The CLI flag is `create --expires` (POST, then PATCH) and `update --expires` / `update --clear-expires`. `list` prints the `expiresAt` the server returns. The CLI does not delete a link to fake expiry.

### Watch a total after you share a link

Counts are one integer per link. The server stores no uniques, referrers, or visitor metadata, and the CLI should keep printing that integer. A later `winks stats LINK --watch SECONDS` can poll and print the delta since the command started, with an interval longer than the server's 250 ms flush, so the number on screen can catch up. That is a terminal view of `clickCount`, not an analytics product.

### Windows and musl archives

The crate already selects a Windows keychain backend, and `open` / `copy` already branch for Windows. The release matrix and `install.sh` do not. A later tag can attach a Windows zip built on a Windows runner.

A musl archive is for Alpine and other non-glibc hosts, where today's `unknown-linux-gnu` binary and `install.sh` stop. The Linux keychain backend needs a Secret Service daemon even though libdbus is vendored. A static musl build should keep `WINKS_TOKEN` and `--token-stdin` working if it has to ship without Secret Service. Decide that before adding the target, so the archive's keychain story is explicit in the release notes.

### Private CA and an explicit proxy

willc.pro is public HTTPS, and local development is loopback HTTP, so this has not been required. A self-hosted origin with a private CA, or a network that requires a proxy, fails today: rustls has no `--cacert`, and system proxy support is compiled out.

Add a config `cacert` path and a config `proxy` URL, overridable by flags, applied to the one configured origin. Keep redirects disabled. Send the admin token only to that origin, which means a proxy on another host is out of the design. `winks status` should show the configured proxy. Enabling reqwest's system-proxy feature would pick up `HTTPS_PROXY` with no field in `status` to show it.

### Check the client against a shared API spec

[winks-LTS#3](https://github.com/WillCraig/winks-LTS/issues/3) is the OpenAPI (or equivalent) document for every client. When it exists, CI should diff the CLI's routes, JSON names, and the reserved-slug list against it. Until it exists, `src/client.rs` and the server API table remain the reference. `schema_version` moves from 1 only when a JSON field is removed or renamed. Adding a field or a command does not.

### Complete link arguments with real slugs

`winks completions` emits clap's static script. Completing `winks delete <tab>` with live slugs means invoking `winks list` from the shell, which needs a token and currently downloads every link. Do this after fetch-by-slug, and keep the static script as the fallback when the token is missing.

## Out of scope

Winks stays one shared admin token. The CLI, scripts, and the iOS app send it as a bearer token. The dashboard signs in with a separate password and a cookie. Multiple users, roles, and extra tokens are a different product.

Click data stays the total on each link. Visitor metadata, unique counts, and referrers contradict the server's storage rules.

PNG QR codes, QR colors, per-link custom domains, destination malware checks, and a bulk endpoint are server v1 non-goals. Terminal QR and `winks import` cover the CLI-side needs without those server features.

The iOS app calls the server directly, as the README already describes.

## Keeping the contract

- The token stays out of flags, stdout, stderr, and debug text.
- `--url` stays an origin. The bearer token is sent only there. Redirects stay off.
- `shortURL` in output stays the server's value.
- Create and delete stay out of automatic retries.
- New commands are documented in `skills/winks/SKILL.md` at the same version as the binary.
- `schema_version` stays `1` until a breaking JSON change.

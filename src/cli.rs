use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;

use crate::config::config_path_from;
use crate::error::{Error, EXIT_OK};
use crate::keychain::{self, disabled_from_env};
use crate::ops::{self, App};
use crate::output::{self, OutputFormat, View};
use crate::query::{ListQuery, SortKey, SortOrder, StatsQuery};
use crate::token::{self, SecretStore};
use crate::validate::normalize_token;
use crate::SKILL_MD;

const EXAMPLES: &str = "\
Examples:
  winks auth login
  winks create https://example.com/docs --slug docs
  winks create https://example.com/talk --slug talk --expires 2026-12-31T23:59:59Z
  winks import links.json
  winks --json list --sort clicks --limit 10
  winks update docs https://example.com/handbook
  winks --yes delete docs
  winks status --auth
  winks resolve docs
  winks qr docs -o docs.svg
  winks qr docs --terminal
  winks --quiet create https://example.com --slug docs --idempotent

The admin token is never accepted as a flag and is never printed.
Set WINKS_TOKEN, run `winks auth login`, or pass --token-stdin.

Profiles keep a local and a production server apart:
  winks --profile local config set url http://127.0.0.1:8080
  winks --profile local auth login
  winks --profile local list
Without --profile or WINKS_PROFILE the default profile is used.";

#[derive(Parser)]
#[command(
    name = "winks",
    version = crate::VERSION,
    about = "Manage short links on a Winks server",
    long_about = "Manage short links on a Winks server.\n\nDesigned for people and for AI agents: stable JSON, distinct exit codes, and no prompts when stdin is not a terminal.",
    after_help = EXAMPLES,
    propagate_version = true,
    subcommand_required = true,
    arg_required_else_help = true
)]
struct Cli {
    /// Server origin. Overrides WINKS_URL and the config file.
    #[arg(long, global = true, value_name = "URL")]
    url: Option<String>,

    /// Named profile. Overrides WINKS_PROFILE. The default profile is
    /// `default`; a named profile's origin is `[profiles.NAME] url` in the
    /// config file and its token is stored under a per-profile keychain
    /// account.
    #[arg(long, global = true, value_name = "NAME")]
    profile: Option<String>,

    /// Read the admin token from stdin. Never pass the token as an argument.
    #[arg(long, global = true)]
    token_stdin: bool,

    /// Print JSON to stdout and JSON errors to stderr.
    #[arg(long, global = true, conflicts_with = "output")]
    json: bool,

    /// Output format. Default: table on a terminal, JSON otherwise.
    #[arg(long, global = true, value_enum, conflicts_with = "quiet")]
    output: Option<OutputFormat>,

    /// Print only the short URL.
    #[arg(short, long, global = true, conflicts_with = "json")]
    quiet: bool,

    /// Never prompt. Delete still requires --yes.
    #[arg(long, global = true)]
    non_interactive: bool,

    /// Skip the delete confirmation.
    #[arg(short = 'y', long, global = true)]
    yes: bool,

    /// Show a mutation without performing it. Reads may still run.
    #[arg(long, global = true)]
    dry_run: bool,

    /// Retry idempotent GETs and updates on network errors and HTTP 502, 503, and 504.
    #[arg(long, global = true, value_name = "N", default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=8))]
    retries: u32,

    /// HTTP timeout in seconds.
    #[arg(long, global = true, value_name = "SECS", default_value_t = 20, value_parser = clap::value_parser!(u64).range(1..=300))]
    timeout: u64,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Store, forget, or inspect the admin token.
    Auth {
        #[command(subcommand)]
        command: AuthCommand,
    },
    /// Show or change the client configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Create a short link.
    #[command(after_help = "\
Examples:
  winks create https://example.com/docs
  winks create https://example.com/docs --slug docs
  winks --json create https://example.com/docs --slug docs --idempotent

--idempotent requires --slug. It returns the existing link when the stored
targetURL and this destination match after the server's normalization
(percent-encoding and IDNA). A different destination is a conflict and
includes both URLs. Self-loop checks stay on the server.

--expires is a deadline. POST /api/links does not store expiresAt, so the
CLI creates the link and then PATCHes that field. It does not delete the
link to fake expiry. A timestamp the server no longer considers future
makes the redirect 404 and leaves the slug and click count in place.")]
    Create(CreateArgs),
    /// Create links from list JSON or a slug/targetURL TSV.
    #[command(after_help = "\
Examples:
  winks import links.json
  winks --dry-run import links.tsv

The file is `winks list --json` (a links array of slug and targetURL) or a
TSV of those two columns. An empty slug lets the server generate one. Each
row uses the create path, and a slug is idempotent. A conflict is recorded
and the rest of the file still runs. Import does not delete.")]
    Import {
        /// Path to the JSON or TSV file.
        file: PathBuf,
    },
    /// List links. Filtering and sorting happen in the client.
    List(ListArgs),
    /// Fetch one link by UUID or slug.
    Get(LinkArgs),
    /// Change a link's destination, deadline, or both.
    #[command(
        visible_alias = "edit",
        after_help = "\
Examples:
  winks update docs https://example.com/handbook
  winks update docs --expires 2026-12-31T23:59:59Z
  winks update docs https://example.com/handbook --expires 2026-12-31T23:59:59Z
  winks update docs --clear-expires

`--expires` uses the server's RFC3339 form (`2006-01-02T15:04:05Z07:00`).
`--clear-expires` sends expiresAt null. The slug and click count stay.
Pass a destination, `--expires`, or `--clear-expires`."
    )]
    Update(UpdateArgs),
    /// Permanently delete a link.
    Delete(LinkArgs),
    /// Show click counts for one link, or for every link.
    ///
    /// Without a link, `--min-clicks`, `--max-clicks`, `--sort`, `--order`, and
    /// `--limit` apply in the client. `total_clicks` is the sum after the click
    /// thresholds and before `--limit`. A link argument ignores those flags.
    #[command(visible_alias = "clicks")]
    Stats(StatsArgs),
    /// Download a link's SVG QR code, or print a Unicode QR with --terminal.
    Qr(QrArgs),
    /// Open a short URL in the browser. This counts a click.
    Open(LinkArgs),
    /// Print where a short URL redirects. This does not count a click.
    Resolve(LinkArgs),
    /// Copy a short URL to the clipboard. On a terminal, also emit OSC 52.
    Copy(LinkArgs),
    /// Check GET /health. This does not check the database.
    Health,
    /// Show the resolved URL, token source, and server health.
    Status {
        /// Present the admin token and report whether the server accepts it.
        #[arg(long)]
        auth: bool,
    },
    /// Print the agent skill bundled with this CLI version.
    Skill,
    /// Print a shell completion script.
    Completions {
        /// Shell to generate completions for.
        shell: Shell,
    },
    /// Replace an install.sh binary with a checked GitHub Release.
    ///
    /// Uses the latest release, or `WINKS_VERSION`. The executable must already
    /// be in `WINKS_INSTALL_DIR` or `~/.local/bin`. Does not touch the keychain
    /// or the config file.
    Upgrade,
}

#[derive(Subcommand)]
enum AuthCommand {
    /// Store the admin token in the OS keychain.
    Login,
    /// Remove the admin token from the OS keychain.
    Logout,
    /// Show whether a token is configured. The token is not printed.
    Status,
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Show the effective URL and token source. The token is not printed.
    Show,
    /// Print the config file path.
    Path,
    /// Set a config value. The only key is `url`.
    Set { key: String, value: String },
    /// Remove a config value. The only key is `url`.
    Unset { key: String },
}

#[derive(clap::Args)]
struct CreateArgs {
    /// Destination URL.
    target: String,
    /// Custom slug. Omit it to let the server generate one.
    #[arg(long)]
    slug: Option<String>,
    /// Return the existing link when the slug and destination already match.
    #[arg(long)]
    idempotent: bool,
    /// Deadline. Stored with PATCH expiresAt after the link is created.
    #[arg(long, value_name = "TIMESTAMP")]
    expires: Option<String>,
}

#[derive(clap::Args)]
struct ListArgs {
    /// Case-sensitive slug substring.
    #[arg(long)]
    slug: Option<String>,
    /// Case-insensitive destination substring.
    #[arg(long)]
    target: Option<String>,
    /// Keep links whose clickCount is at least this value.
    #[arg(long, allow_negative_numbers = true, value_name = "N")]
    min_clicks: Option<i64>,
    /// Keep links whose clickCount is at most this value.
    #[arg(long, allow_negative_numbers = true, value_name = "N")]
    max_clicks: Option<i64>,
    /// Sort key. `created` and `clicks` default to descending.
    #[arg(long, value_enum, default_value_t = SortKey::Created)]
    sort: SortKey,
    /// Sort direction. Overrides the key's default.
    #[arg(long, value_enum)]
    order: Option<SortOrder>,
    /// Maximum number of links to print after filtering.
    #[arg(long)]
    limit: Option<usize>,
}

#[derive(clap::Args)]
struct LinkArgs {
    /// Link UUID or slug.
    link: String,
}

#[derive(clap::Args)]
struct UpdateArgs {
    /// Link UUID or slug.
    link: String,
    /// New destination URL. Omit it to change only the deadline.
    target: Option<String>,
    /// Deadline. RFC3339 with `Z` or a numeric offset, and no fractional seconds.
    #[arg(long, value_name = "TIMESTAMP", conflicts_with = "clear_expires")]
    expires: Option<String>,
    /// Remove the deadline. The slug and click count stay.
    #[arg(long)]
    clear_expires: bool,
}

#[derive(clap::Args)]
struct StatsArgs {
    /// Link UUID or slug. Omit to summarize every link.
    link: Option<String>,
    /// Keep links whose clickCount is at least this value.
    #[arg(long, allow_negative_numbers = true, value_name = "N")]
    min_clicks: Option<i64>,
    /// Keep links whose clickCount is at most this value.
    #[arg(long, allow_negative_numbers = true, value_name = "N")]
    max_clicks: Option<i64>,
    /// Sort key. Omit it to keep the server order.
    #[arg(long, value_enum)]
    sort: Option<SortKey>,
    /// Sort direction. Without `--sort`, sorts by `created`.
    #[arg(long, value_enum)]
    order: Option<SortOrder>,
    /// Maximum number of links to print after filtering.
    #[arg(long)]
    limit: Option<usize>,
}

#[derive(clap::Args)]
struct QrArgs {
    /// Link UUID or slug.
    link: String,
    /// Write the SVG to this file instead of stdout.
    #[arg(short = 'o', long = "output-file", value_name = "FILE")]
    output_file: Option<PathBuf>,
    /// Print a Unicode QR of the short URL instead of the server SVG.
    #[arg(long)]
    terminal: bool,
}

struct PlatformStore {
    profile: String,
}

impl SecretStore for PlatformStore {
    fn get(&self) -> Result<Option<String>, Error> {
        keychain::get_for_profile(&self.profile)
    }
}

fn resolved_profile(cli: &Cli) -> Result<String, Error> {
    let env_profile = match std::env::var("WINKS_PROFILE") {
        Ok(value) => Some(value),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err(Error::validation("WINKS_PROFILE is not valid Unicode."));
        }
    };
    crate::config::resolve_profile(cli.profile.as_deref(), env_profile.as_deref())
}

pub fn execute() -> i32 {
    let json_errors = json_errors_requested();
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => return clap_failure(err, json_errors),
    };
    let format =
        output::resolve_format(cli.json, cli.quiet, cli.output, io::stdout().is_terminal());
    match dispatch(&cli) {
        Ok(view) => {
            if let Err(err) = write_sideband(view.stderr_prefix(format)) {
                return report(err, format);
            }
            match output::render(view.as_ref(), format)
                .and_then(|rendered| output::write_rendered(&rendered))
            {
                Ok(()) => view.exit_code(),
                Err(err) => report(err, format),
            }
        }
        Err(err) => report(err, format),
    }
}

fn write_sideband(prefix: Option<&str>) -> Result<(), Error> {
    let Some(prefix) = prefix else {
        return Ok(());
    };
    io::stderr().write_all(prefix.as_bytes()).map_err(Error::io)
}

fn dispatch(cli: &Cli) -> Result<Box<dyn View>, Error> {
    ensure_dry_run(cli)?;
    let stdin_is_terminal = io::stdin().is_terminal();
    let stdout_is_terminal = io::stdout().is_terminal();
    let stdin_token = if cli.token_stdin {
        Some(read_stdin_token()?)
    } else {
        None
    };
    if let Command::Auth {
        command: AuthCommand::Login,
    } = &cli.command
    {
        let profile = resolved_profile(cli)?;
        let token = login_secret(
            stdin_token.as_deref(),
            cli.non_interactive,
            stdin_is_terminal,
        )?;
        return ops::auth_login(&token, &profile);
    }
    if let Command::Auth {
        command: AuthCommand::Logout,
    } = &cli.command
    {
        let profile = resolved_profile(cli)?;
        return ops::auth_logout(&profile);
    }
    if let Command::Skill = &cli.command {
        return Ok(Box::new(output::DocumentView {
            text: SKILL_MD.to_string(),
        }));
    }
    if let Command::Completions { shell } = &cli.command {
        let mut buffer = Vec::new();
        clap_complete::generate(*shell, &mut Cli::command(), "winks", &mut buffer);
        let text = String::from_utf8(buffer)
            .map_err(|_| Error::io(io::Error::other("completion script was not UTF-8")))?;
        return Ok(Box::new(output::DocumentView { text }));
    }
    if let Command::Upgrade = &cli.command {
        return ops::upgrade(Duration::from_secs(cli.timeout));
    }

    let config_path = config_path_from(std::env::var("WINKS_CONFIG").ok().as_deref())?;
    if let Command::Config {
        command: ConfigCommand::Path,
    } = &cli.command
    {
        return ops::config_path(&config_path.display().to_string());
    }
    if let Command::Config {
        command: ConfigCommand::Set { key, value },
    } = &cli.command
    {
        let profile = resolved_profile(cli)?;
        return ops::config_set(&config_path, key, value, &profile);
    }
    if let Command::Config {
        command: ConfigCommand::Unset { key },
    } = &cli.command
    {
        let profile = resolved_profile(cli)?;
        return ops::config_unset(&config_path, key, &profile);
    }

    let read_file = matches!(
        cli.command,
        Command::Config {
            command: ConfigCommand::Show
        }
    ) || (cli.url.as_deref().map(str::trim).unwrap_or("").is_empty()
        && std::env::var("WINKS_URL")
            .ok()
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty());
    let profile = resolved_profile(cli)?;
    let (resolved, file_url) = ops::load_runtime_url(
        cli.url.as_deref(),
        std::env::var("WINKS_URL").ok().as_deref(),
        &config_path,
        read_file,
        &profile,
    )?;
    let allow_keychain = allow_keychain(&cli.command) && !disabled_from_env();
    let env_token = std::env::var("WINKS_TOKEN");
    let env_token = match &env_token {
        Ok(value) => Ok(value.as_str()),
        Err(err) => Err(err.clone()),
    };
    // --token-stdin and WINKS_TOKEN still win inside resolve_token and skip
    // the keychain; only the keychain fallback reads this profile's account.
    let token = token::resolve_token(
        stdin_token.as_deref(),
        env_token,
        allow_keychain,
        &PlatformStore {
            profile: profile.clone(),
        },
    )?;
    let app = App {
        profile,
        base_url: resolved.url,
        url_source: resolved.source,
        token: token.value().map(str::to_string),
        token_source: token.source.as_str(),
        keychain_disabled: disabled_from_env(),
        keychain_unavailable: token.keychain_unavailable,
        dry_run: cli.dry_run,
        yes: cli.yes,
        non_interactive: cli.non_interactive,
        stdin_is_terminal,
        stdout_is_terminal,
        token_from_stdin: cli.token_stdin,
        retries: cli.retries,
        timeout: Duration::from_secs(cli.timeout),
        config_path: config_path.display().to_string(),
        file_url,
    };

    match &cli.command {
        Command::Create(args) => ops::create(
            &app,
            &args.target,
            args.slug.as_deref(),
            args.idempotent,
            args.expires.as_deref(),
        ),
        Command::Import { file } => ops::import_file(&app, file),
        Command::List(args) => {
            if args.slug.as_deref().is_some_and(str::is_empty)
                || args.target.as_deref().is_some_and(str::is_empty)
            {
                return Err(Error::validation("List filters must not be empty."));
            }
            reject_inverted_clicks(args.min_clicks, args.max_clicks)?;
            ops::list(
                &app,
                ListQuery {
                    slug: args.slug.clone(),
                    target: args.target.clone(),
                    min_clicks: args.min_clicks,
                    max_clicks: args.max_clicks,
                    sort: args.sort,
                    order: args.order.unwrap_or_else(|| args.sort.default_order()),
                    limit: args.limit,
                },
            )
        }
        Command::Get(args) => ops::get(&app, &args.link),
        Command::Update(args) => ops::update(
            &app,
            &args.link,
            args.target.as_deref(),
            args.expires.as_deref(),
            args.clear_expires,
        ),
        Command::Delete(args) => ops::delete(&app, &args.link),
        Command::Stats(args) => {
            reject_inverted_clicks(args.min_clicks, args.max_clicks)?;
            ops::stats(
                &app,
                args.link.as_deref(),
                StatsQuery {
                    min_clicks: args.min_clicks,
                    max_clicks: args.max_clicks,
                    sort: args.sort,
                    order: args.order,
                    limit: args.limit,
                },
            )
        }
        Command::Qr(args) => ops::qr(&app, &args.link, args.output_file.as_deref(), args.terminal),
        Command::Open(args) => ops::open(&app, &args.link),
        Command::Resolve(args) => ops::resolve_redirect(&app, &args.link),
        Command::Copy(args) => ops::copy(&app, &args.link),
        Command::Health => ops::health(&app),
        Command::Status { auth } => ops::status(&app, *auth),
        Command::Config {
            command: ConfigCommand::Show,
        } => ops::config_show(&app),
        Command::Auth {
            command: AuthCommand::Status,
        } => ops::auth_status(&app),
        Command::Auth { .. }
        | Command::Config { .. }
        | Command::Skill
        | Command::Completions { .. }
        | Command::Upgrade => unreachable!("handled before the network app was built"),
    }
}

fn reject_inverted_clicks(min_clicks: Option<i64>, max_clicks: Option<i64>) -> Result<(), Error> {
    match (min_clicks, max_clicks) {
        (Some(min_clicks), Some(max_clicks)) if min_clicks > max_clicks => Err(Error::validation(
            "`--min-clicks` is greater than `--max-clicks`.",
        )),
        _ => Ok(()),
    }
}

fn allow_keychain(command: &Command) -> bool {
    match command {
        Command::Health
        | Command::Skill
        | Command::Completions { .. }
        | Command::Upgrade
        | Command::Auth {
            command: AuthCommand::Login | AuthCommand::Logout,
        }
        | Command::Config {
            command: ConfigCommand::Path,
        }
        | Command::Config {
            command: ConfigCommand::Set { .. } | ConfigCommand::Unset { .. },
        } => false,
        Command::Qr(args) => args.terminal || crate::validate::parse_id(&args.link).is_some(),
        _ => true,
    }
}

fn ensure_dry_run(cli: &Cli) -> Result<(), Error> {
    if !cli.dry_run {
        return Ok(());
    }
    let allowed = matches!(
        cli.command,
        Command::Create(_)
            | Command::Import { .. }
            | Command::Update(_)
            | Command::Delete(_)
            | Command::Open(_)
            | Command::Copy(_)
            | Command::Resolve(_)
    );
    if allowed {
        Ok(())
    } else {
        Err(Error::usage(
            "`--dry-run` applies to create, import, update, delete, open, copy, and resolve.",
        ))
    }
}

fn login_secret(
    stdin_token: Option<&str>,
    non_interactive: bool,
    stdin_is_terminal: bool,
) -> Result<String, Error> {
    if let Some(token) = stdin_token {
        return Ok(token.to_string());
    }
    match std::env::var("WINKS_TOKEN") {
        Ok(token) if token.is_empty() => Err(Error::validation("WINKS_TOKEN is set but empty.")),
        Ok(token) => normalize_token(&token),
        Err(_) if non_interactive || !stdin_is_terminal => Err(Error::usage(
            "Pass the admin token with --token-stdin or WINKS_TOKEN. winks will not prompt when stdin is not a terminal.",
        )),
        Err(_) => {
            let token = rpassword::prompt_password("Admin token: ").map_err(Error::io)?;
            normalize_token(&token)
        }
    }
}

fn read_stdin_token() -> Result<String, Error> {
    let mut buffer = String::new();
    io::stdin().read_to_string(&mut buffer).map_err(Error::io)?;
    if buffer.is_empty() {
        return Err(Error::validation("Expected an admin token on stdin."));
    }
    let mut lines = buffer.lines().filter(|line| !line.trim().is_empty());
    let Some(token) = lines.next() else {
        return Err(Error::validation("Expected an admin token on stdin."));
    };
    if lines.next().is_some() {
        return Err(Error::validation(
            "Stdin contained more than one token line. Pass only the raw admin token.",
        ));
    }
    normalize_token(token)
}

fn report(err: Error, format: OutputFormat) -> i32 {
    if err.exit_code == EXIT_OK {
        return EXIT_OK;
    }
    match output::write_error(&err, format) {
        Ok(()) => err.exit_code,
        Err(write_err) if write_err.exit_code == EXIT_OK => EXIT_OK,
        Err(_) => err.exit_code,
    }
}

fn json_errors_requested() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut json = false;
    let mut human = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--json" | "--output=json" | "--output=quiet" | "--quiet" | "-q" => json = true,
            "--output=table" | "--output=plain" => human = true,
            "--output" => {
                if let Some(next) = args.get(index + 1) {
                    match next.as_str() {
                        "json" | "quiet" => json = true,
                        "table" | "plain" => human = true,
                        _ => {}
                    }
                    index += 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    if json {
        return true;
    }
    if human {
        return false;
    }
    !io::stdout().is_terminal()
}

fn clap_failure(err: clap::error::Error, json_errors: bool) -> i32 {
    use clap::error::ErrorKind;
    if matches!(
        err.kind(),
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
    ) {
        err.exit();
    }
    if json_errors {
        let failure = Error::usage(err.to_string());
        let code = err.exit_code();
        let _ = output::write_error(&failure, OutputFormat::Json);
        return code;
    }
    err.exit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_is_wired_to_the_package_version() {
        let version = crate::VERSION;
        assert!(SKILL_MD.starts_with("---\n"));
        assert!(SKILL_MD.contains("name: winks\n"));
        assert!(SKILL_MD.contains(&format!("version: \"{version}\"")));
        assert!(SKILL_MD.contains(&format!("CLI version: {version}")));
        assert!(SKILL_MD.contains("| 4 | `not_found` |"));
        assert!(SKILL_MD.contains("| 5 | `conflict` |"));
        assert!(SKILL_MD.contains("| 6 | `unauthorized` |"));
        assert!(SKILL_MD.contains("confirmation_required"));
        assert!(SKILL_MD.contains("--idempotent"));
        assert!(SKILL_MD.contains("after server normalization"));
        assert!(SKILL_MD.contains("Invalid targetURL: selfLoop"));
        assert!(SKILL_MD.contains("WINKS_TOKEN"));
        assert!(SKILL_MD.contains("schema_version"));
        assert!(SKILL_MD.contains("winks status --auth"));
        assert!(SKILL_MD.contains("`authorized`"));
        assert!(SKILL_MD.contains("winks resolve LINK"));
        assert!(SKILL_MD.contains("does not count a click"));
        assert!(SKILL_MD.contains("counts a click"));
        assert!(SKILL_MD.contains("Invalid slug: reserved"));
        let reserved = SKILL_MD
            .lines()
            .find(|line| line.contains("checked before the character rules"))
            .expect("skill reserved-slug line");
        for slug in [
            "admin",
            "login",
            "logout",
            "static",
            "health",
            "favicon.ico",
            "robots.txt",
            "api",
            "qr",
            "winks",
            "assets",
            "sitemap.xml",
            "index.html",
            "favicon.svg",
            "apple-touch-icon.png",
            "site.webmanifest",
            "og.png",
            "og-image.png",
            "icon-32.png",
            "icon-192.png",
            "icon-512.png",
        ] {
            assert!(
                reserved.contains(&format!("`{slug}`")),
                "skill omits reserved slug {slug}"
            );
        }
        assert!(SKILL_MD.contains("`update` (PATCH)"));
        assert!(SKILL_MD.contains("POST and DELETE are not retried"));
        assert!(SKILL_MD.contains("OSC 52"));
        assert!(SKILL_MD.contains("`rendering` is `terminal`"));
        assert!(SKILL_MD.contains("`osc52`"));
        assert!(SKILL_MD.contains("--min-clicks"));
        assert!(SKILL_MD.contains("--max-clicks"));
        assert!(SKILL_MD.contains("ignores those flags"));
        assert!(SKILL_MD.contains("winks upgrade"));
        assert!(SKILL_MD.contains("brew upgrade winks"));
        assert!(SKILL_MD.contains("does not read or change the keychain"));
        assert!(SKILL_MD.contains("--profile"));
        assert!(SKILL_MD.contains("WINKS_PROFILE"));
        assert!(SKILL_MD.contains("--expires"));
        assert!(SKILL_MD.contains("--clear-expires"));
        assert!(SKILL_MD.contains("expiresAt"));
        assert!(SKILL_MD.contains("POST /api/links"));
        assert!(SKILL_MD.contains("does not delete the link"));
    }

    #[test]
    fn skill_documents_import() {
        assert!(SKILL_MD.contains("winks import FILE"));
        assert!(SKILL_MD.contains("`created`, `existed`, `conflicts`"));
        assert!(SKILL_MD.contains("Import does not delete"));
        assert!(SKILL_MD.contains("same destination comparison"));
    }
}

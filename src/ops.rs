use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use serde_json::json;

use crate::client::Client;
use crate::config::{self, ResolvedUrl};
use crate::error::{no_token, Error};
use crate::import::{parse_import, ImportSource};
use crate::keychain;
use crate::model::{Link, RequestPreview};
use crate::output::{
    AuthLoginView, AuthLogoutView, AuthStatusView, ConfigPathView, ConfigShowView, ConfigWriteView,
    CopyView, CreateView, DeleteView, GetView, HealthView, ImportRowView, ImportView, ListView,
    OpenView, QrBody, QrView, ResolveView, StatsView, StatusView, UpdateView, View,
};
use crate::qr_render;
use crate::query::{apply_list_query, apply_stats_query, ListQuery, StatsQuery};
use crate::system;
use crate::target_url::equivalent_target_urls;
use crate::validate::{
    classify_link_ref, validate_expires_at, validate_slug, validate_target_url, LinkRef,
};

pub struct App {
    pub base_url: String,
    pub url_source: &'static str,
    pub token: Option<String>,
    pub token_source: &'static str,
    pub keychain_disabled: bool,
    pub keychain_unavailable: bool,
    pub dry_run: bool,
    pub yes: bool,
    pub non_interactive: bool,
    pub stdin_is_terminal: bool,
    pub stdout_is_terminal: bool,
    pub token_from_stdin: bool,
    pub retries: u32,
    pub timeout: Duration,
    pub config_path: String,
    pub file_url: Option<String>,
}

pub fn create(
    app: &App,
    target: &str,
    slug: Option<&str>,
    idempotent: bool,
    expires: Option<&str>,
) -> Result<Box<dyn View>, Error> {
    let mut slug_index = None;
    create_indexed(app, target, slug, idempotent, expires, &mut slug_index)
}

fn create_indexed(
    app: &App,
    target: &str,
    slug: Option<&str>,
    idempotent: bool,
    expires: Option<&str>,
    slug_index: &mut Option<HashMap<String, Link>>,
) -> Result<Box<dyn View>, Error> {
    validate_target_url(target)?;
    if let Some(slug) = slug {
        validate_slug(slug)?;
    }
    let expires = expires.map(validate_expires_at).transpose()?;
    if idempotent && slug.is_none() {
        return Err(Error::usage("`--idempotent` requires `--slug`."));
    }
    if let Some(slug) = slug {
        if idempotent {
            if let Some(existing) = lookup_slug(app, slug, slug_index, false)? {
                return same_destination(app, existing, target, expires.as_deref());
            }
        }
    }
    let request = create_request(target, slug);
    if app.dry_run {
        return Ok(Box::new(CreateView {
            dry_run: true,
            existed: false,
            link: None,
            request: Some(request),
            deadline: expires.as_deref().map(unknown_deadline),
        }));
    }
    match authed(app)?.create(target, slug) {
        Ok(link) => {
            let link = save_deadline(app, link, expires.as_deref(), true)?;
            if let Some(index) = slug_index.as_mut() {
                index.insert(link.slug.clone(), link.clone());
            }
            Ok(Box::new(CreateView {
                dry_run: false,
                existed: false,
                link: Some(link),
                request: None,
                deadline: None,
            }))
        }
        Err(err) if idempotent && err.code == "conflict" => {
            let Some(slug) = slug else {
                return Err(err);
            };
            match lookup_slug(app, slug, slug_index, true)? {
                Some(existing) => same_destination(app, existing, target, expires.as_deref()),
                None => Err(err),
            }
        }
        Err(err) if err.code == "conflict" => Err(attach_slug(err, slug)),
        Err(err) => Err(err),
    }
}

pub fn list(app: &App, query: ListQuery) -> Result<Box<dyn View>, Error> {
    let links = authed(app)?.list()?;
    let listed = apply_list_query(links, &query);
    Ok(Box::new(ListView {
        total: listed.total,
        links: listed.links,
    }))
}

pub fn get(app: &App, name: &str) -> Result<Box<dyn View>, Error> {
    Ok(Box::new(GetView {
        link: resolve(app, name)?,
    }))
}

pub fn update(
    app: &App,
    name: &str,
    target: Option<&str>,
    slug: Option<&str>,
    expires: Option<&str>,
    clear_expires: bool,
) -> Result<Box<dyn View>, Error> {
    if target.is_none() && slug.is_none() && expires.is_none() && !clear_expires {
        return Err(Error::usage(
            "Pass a destination, `--slug`, `--expires`, or `--clear-expires`.",
        ));
    }
    if let Some(slug) = slug {
        validate_slug(slug)?;
    }
    if let Some(target) = target {
        validate_target_url(target)?;
    }
    let expires = expires.map(validate_expires_at).transpose()?;
    let current = resolve(app, name)?;
    let request = RequestPreview {
        method: "PATCH",
        path: format!("/api/links/{}", current.id),
        body: patch_body(target, slug, expires.as_deref(), clear_expires),
    };
    if app.dry_run {
        return Ok(Box::new(UpdateView {
            dry_run: true,
            link: current,
            request: Some(request),
        }));
    }
    let link = match authed(app)?.update(&current.id, request.body.clone()) {
        Ok(link) => link,
        Err(err) if err.code == "conflict" => return Err(attach_slug(err, slug)),
        Err(err) => return Err(err),
    };
    if let Some(requested) = slug {
        if link.slug != requested {
            return Err(slug_not_renamed(link, requested));
        }
    }
    Ok(Box::new(UpdateView {
        dry_run: false,
        link,
        request: None,
    }))
}

fn slug_not_renamed(link: Link, requested: &str) -> Error {
    let link_value = serde_json::to_value(&link).unwrap_or(serde_json::Value::Null);
    Error::server(format!(
        "The server did not rename the slug to '{requested}': it returned '{}'. \
         This server version does not support renaming a slug with PATCH, so the slug was not changed.",
        link.slug
    ))
    .with_details(json!({
        "slug": link.slug,
        "requested_slug": requested,
        "link": link_value,
    }))
}

pub fn delete(app: &App, name: &str) -> Result<Box<dyn View>, Error> {
    let link = resolve(app, name)?;
    if app.dry_run {
        return Ok(Box::new(DeleteView {
            dry_run: true,
            deleted: false,
            cancelled: false,
            link,
        }));
    }
    if !confirm_delete(app, &link)? {
        return Ok(Box::new(DeleteView {
            dry_run: false,
            deleted: false,
            cancelled: true,
            link,
        }));
    }
    authed(app)?.delete(&link.id)?;
    Ok(Box::new(DeleteView {
        dry_run: false,
        deleted: true,
        cancelled: false,
        link,
    }))
}

pub fn stats(app: &App, name: Option<&str>, query: StatsQuery) -> Result<Box<dyn View>, Error> {
    if let Some(name) = name {
        let link = resolve(app, name)?;
        let total_clicks = link.click_count;
        return Ok(Box::new(StatsView {
            total_clicks,
            matched: 1,
            links: vec![link],
        }));
    }
    let listed = apply_stats_query(authed(app)?.list()?, &query);
    Ok(Box::new(StatsView {
        total_clicks: listed.total_clicks,
        matched: listed.matched,
        links: listed.links,
    }))
}

pub fn qr(
    app: &App,
    name: &str,
    output_file: Option<&Path>,
    terminal: bool,
) -> Result<Box<dyn View>, Error> {
    if terminal {
        if output_file.is_some() {
            return Err(Error::usage(
                "`--terminal` prints a Unicode QR and cannot be combined with `-o`.",
            ));
        }
        let link = resolve(app, name)?;
        let text = qr_render::terminal_qr(&link.short_url)?;
        let slug = link.slug.clone();
        return Ok(Box::new(QrView {
            slug,
            link: Some(link),
            body: QrBody::Terminal(text),
        }));
    }
    let (slug, link) = match classify_link_ref(name)? {
        LinkRef::Id(id) => {
            let link = authed(app)?.get(&id)?;
            (link.slug.clone(), Some(link))
        }
        LinkRef::Slug(slug) => {
            if app.token.is_some() {
                let link = find_slug_required(app, &slug)?;
                (link.slug.clone(), Some(link))
            } else {
                (slug, None)
            }
        }
    };
    let bytes = anonymous(app)?.qr(&slug)?;
    let svg = String::from_utf8_lossy(&bytes).into_owned();
    let path = if let Some(path) = output_file {
        write_file(path, &bytes)?;
        Some(path.display().to_string())
    } else {
        None
    };
    Ok(Box::new(QrView {
        slug,
        link,
        body: QrBody::Svg {
            svg,
            path,
            bytes: bytes.len(),
        },
    }))
}

pub fn resolve_redirect(app: &App, name: &str) -> Result<Box<dyn View>, Error> {
    let link = resolve(app, name)?;
    if app.dry_run {
        return Ok(Box::new(ResolveView {
            dry_run: true,
            status: None,
            location: None,
            link,
        }));
    }
    let (status, location) = anonymous(app)?.head_public(&link.short_url)?;
    if status == 302 && location.is_some() {
        return Ok(Box::new(ResolveView {
            dry_run: false,
            status: Some(status),
            location,
            link,
        }));
    }
    Err(unexpected_redirect(&link, status, location))
}

fn unexpected_redirect(link: &Link, status: u16, location: Option<String>) -> Error {
    let message = if location.is_none() {
        format!(
            "HEAD {} returned HTTP {status} without a Location header.",
            link.short_url
        )
    } else {
        format!(
            "HEAD {} returned HTTP {status}, expected 302.",
            link.short_url
        )
    };
    let link_value = serde_json::to_value(link).unwrap_or(serde_json::Value::Null);
    Error::server(message)
        .with_status(status)
        .with_details(json!({
            "status": status,
            "location": location,
            "link": link_value,
        }))
}

pub fn open(app: &App, name: &str) -> Result<Box<dyn View>, Error> {
    let link = resolve(app, name)?;
    if app.dry_run {
        return Ok(Box::new(OpenView {
            dry_run: true,
            opened: false,
            link,
        }));
    }
    system::open_url(&link.short_url)?;
    Ok(Box::new(OpenView {
        dry_run: false,
        opened: true,
        link,
    }))
}

pub fn copy(app: &App, name: &str) -> Result<Box<dyn View>, Error> {
    let link = resolve(app, name)?;
    if app.dry_run {
        return Ok(Box::new(CopyView {
            dry_run: true,
            copied: false,
            sequence: None,
            link,
        }));
    }
    let delivery = system::deliver_copy(
        &link.short_url,
        app.stdout_is_terminal,
        std::env::var_os("TMUX").is_some(),
    )?;
    Ok(Box::new(CopyView {
        dry_run: false,
        copied: delivery.copied,
        sequence: delivery.sequence,
        link,
    }))
}

pub fn health(app: &App) -> Result<Box<dyn View>, Error> {
    match anonymous(app)?.health() {
        Ok(status) => Ok(Box::new(HealthView {
            url: app.base_url.clone(),
            status,
        })),
        Err(err) => Err(err.with_details(json!({
            "url": app.base_url,
            "healthy": false,
        }))),
    }
}

pub fn status(app: &App, auth: bool) -> Result<Box<dyn View>, Error> {
    let code = match anonymous(app)?.health() {
        Ok(code) => code,
        Err(err) => {
            return Err(err.with_details(json!({
                "url": app.base_url,
                "url_source": app.url_source,
                "token_present": app.token.is_some(),
                "token_source": app.token_source,
                "keychain_disabled": app.keychain_disabled,
                "keychain_unavailable": app.keychain_unavailable,
                "healthy": false,
            })));
        }
    };
    let authorized = if auth {
        prove_token(app)?;
        Some(true)
    } else {
        None
    };
    Ok(Box::new(StatusView {
        url: app.base_url.clone(),
        url_source: app.url_source,
        token_present: app.token.is_some(),
        token_source: app.token_source,
        keychain_disabled: app.keychain_disabled,
        keychain_unavailable: app.keychain_unavailable,
        status: code,
        authorized,
    }))
}

fn prove_token(app: &App) -> Result<(), Error> {
    authed(app)
        .and_then(|client| client.probe_auth())
        .map_err(|err| {
            err.with_details(json!({
                "url": app.base_url,
                "url_source": app.url_source,
                "token_present": app.token.is_some(),
                "token_source": app.token_source,
                "keychain_disabled": app.keychain_disabled,
                "keychain_unavailable": app.keychain_unavailable,
                "healthy": true,
                "authorized": false,
            }))
        })
}

pub fn auth_status(app: &App) -> Result<Box<dyn View>, Error> {
    Ok(Box::new(AuthStatusView {
        url: app.base_url.clone(),
        url_source: app.url_source,
        token_present: app.token.is_some(),
        token_source: app.token_source,
        keychain_disabled: app.keychain_disabled,
        keychain_unavailable: app.keychain_unavailable,
    }))
}

pub fn auth_login(token: &str) -> Result<Box<dyn View>, Error> {
    keychain::set(token)?;
    Ok(Box::new(AuthLoginView))
}

pub fn auth_logout() -> Result<Box<dyn View>, Error> {
    let removed = keychain::delete()?;
    Ok(Box::new(AuthLogoutView { removed }))
}

pub fn config_show(app: &App) -> Result<Box<dyn View>, Error> {
    Ok(Box::new(ConfigShowView {
        url: app.base_url.clone(),
        url_source: app.url_source,
        config_path: app.config_path.clone(),
        file_url: app.file_url.clone(),
        token_present: app.token.is_some(),
        token_source: app.token_source,
        keychain_disabled: app.keychain_disabled,
        keychain_unavailable: app.keychain_unavailable,
    }))
}

pub fn config_path(path: &str) -> Result<Box<dyn View>, Error> {
    Ok(Box::new(ConfigPathView {
        config_path: path.to_string(),
    }))
}

pub fn config_set(path: &Path, key: &str, value: &str) -> Result<Box<dyn View>, Error> {
    if key != "url" {
        return Err(Error::usage("The only config key is `url`."));
    }
    let url = config::normalize_base_url(value)?;
    config::write_file_url(path, Some(url.clone()))?;
    Ok(Box::new(ConfigWriteView {
        command_name: "config.set",
        config_path: path.display().to_string(),
        url: Some(url),
        removed: None,
    }))
}

pub fn config_unset(path: &Path, key: &str) -> Result<Box<dyn View>, Error> {
    if key != "url" {
        return Err(Error::usage("The only config key is `url`."));
    }
    let removed = if path.exists() {
        config::write_file_url(path, None)?
    } else {
        false
    };
    Ok(Box::new(ConfigWriteView {
        command_name: "config.unset",
        config_path: path.display().to_string(),
        url: None,
        removed: Some(removed),
    }))
}

pub fn load_runtime_url(
    flag: Option<&str>,
    env_url: Option<&str>,
    path: &Path,
    read_file: bool,
) -> Result<(ResolvedUrl, Option<String>), Error> {
    let file_url = if read_file {
        config::read_file_url(path)?
    } else {
        None
    };
    let resolved = config::resolve_url(flag, env_url, file_url.as_deref())?;
    Ok((resolved, file_url))
}

fn same_destination(
    app: &App,
    existing: Link,
    target: &str,
    expires: Option<&str>,
) -> Result<Box<dyn View>, Error> {
    if !equivalent_target_urls(&existing.target_url, target) {
        return Err(destination_mismatch(&existing, target));
    }
    let deadline = expires.map(|expires| deadline_request(&existing.id, expires));
    if app.dry_run {
        return Ok(Box::new(CreateView {
            dry_run: true,
            existed: true,
            link: Some(existing),
            request: None,
            deadline,
        }));
    }
    let link = save_deadline(app, existing, expires, false)?;
    Ok(Box::new(CreateView {
        dry_run: false,
        existed: true,
        link: Some(link),
        request: None,
        deadline: None,
    }))
}

fn save_deadline(
    app: &App,
    link: Link,
    expires: Option<&str>,
    created: bool,
) -> Result<Link, Error> {
    let Some(expires) = expires else {
        return Ok(link);
    };
    match authed(app)?.update(&link.id, json!({ "expiresAt": expires })) {
        Ok(updated) => Ok(updated),
        Err(err) => Err(deadline_not_saved(err, &link, expires, created)),
    }
}

fn deadline_not_saved(err: Error, link: &Link, expires: &str, created: bool) -> Error {
    let message = if created {
        format!(
            "Created '{}' but the deadline was not saved: {}. The link was not deleted. Retry with `winks update {} --expires {expires}`.",
            link.slug, err.message, link.slug
        )
    } else {
        format!(
            "Could not set the deadline on '{}': {}.",
            link.slug, err.message
        )
    };
    let link_value = serde_json::to_value(link).unwrap_or(serde_json::Value::Null);
    err.with_message(message).with_details(json!({
        "link": link_value,
        "expiresAt": expires,
    }))
}

fn deadline_request(id: &str, expires: &str) -> RequestPreview {
    RequestPreview {
        method: "PATCH",
        path: format!("/api/links/{id}"),
        body: json!({ "expiresAt": expires }),
    }
}

fn unknown_deadline(expires: &str) -> RequestPreview {
    deadline_request("{id}", expires)
}

fn patch_body(
    target: Option<&str>,
    slug: Option<&str>,
    expires: Option<&str>,
    clear_expires: bool,
) -> serde_json::Value {
    let mut body = serde_json::Map::new();
    if let Some(target) = target {
        body.insert("targetURL".into(), json!(target));
    }
    if let Some(slug) = slug {
        body.insert("slug".into(), json!(slug));
    }
    if let Some(expires) = expires {
        body.insert("expiresAt".into(), json!(expires));
    } else if clear_expires {
        body.insert("expiresAt".into(), serde_json::Value::Null);
    }
    serde_json::Value::Object(body)
}

fn destination_mismatch(existing: &Link, requested: &str) -> Error {
    Error::conflict(format!(
        "Slug '{}' already points at a different destination.",
        existing.slug
    ))
    .with_details(json!({
        "slug": existing.slug,
        "existing_id": existing.id,
        "existing_target_url": existing.target_url,
        "existing_short_url": existing.short_url,
        "requested_target_url": requested,
    }))
}

fn attach_slug(err: Error, slug: Option<&str>) -> Error {
    let Some(slug) = slug else {
        return err;
    };
    err.with_details(json!({ "slug": slug }))
}

fn create_request(target: &str, slug: Option<&str>) -> RequestPreview {
    let mut body = serde_json::Map::new();
    body.insert("targetURL".into(), json!(target));
    if let Some(slug) = slug {
        body.insert("slug".into(), json!(slug));
    }
    RequestPreview {
        method: "POST",
        path: "/api/links".into(),
        body: serde_json::Value::Object(body),
    }
}

fn confirm_delete(app: &App, link: &Link) -> Result<bool, Error> {
    if app.yes {
        return Ok(true);
    }
    if app.non_interactive || !app.stdin_is_terminal || app.token_from_stdin {
        return Err(Error::confirmation(format!(
            "Refusing to delete '{}' without --yes because winks will not prompt. Pass --yes to delete it.",
            link.slug
        )));
    }
    eprint!("Delete {} ({})? [y/N] ", link.short_url, link.target_url);
    std::io::Write::flush(&mut std::io::stderr()).map_err(Error::io)?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map_err(Error::io)?;
    let answer = line.trim();
    Ok(answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes"))
}

fn resolve(app: &App, name: &str) -> Result<Link, Error> {
    match classify_link_ref(name)? {
        LinkRef::Id(id) => authed(app)?.get(&id),
        LinkRef::Slug(slug) => find_slug_required(app, &slug),
    }
}

/// Resolve a slug for `create`. With a preloaded index (the `import` path)
/// the index answers and no list is downloaded; without one this is the
/// single-create path, which downloads the list. `refresh_on_miss` is only
/// for the POST-conflict fallback: a conflict the index did not predict
/// means the slug appeared after the preload (or the create response was
/// lost), so re-read the list once and index what it finds.
fn lookup_slug(
    app: &App,
    slug: &str,
    slug_index: &mut Option<HashMap<String, Link>>,
    refresh_on_miss: bool,
) -> Result<Option<Link>, Error> {
    let Some(index) = slug_index.as_mut() else {
        return find_slug(app, slug);
    };
    if let Some(existing) = index.get(slug) {
        return Ok(Some(existing.clone()));
    }
    if !refresh_on_miss {
        return Ok(None);
    }
    let existing = find_slug(app, slug)?;
    if let Some(existing) = &existing {
        index.insert(existing.slug.clone(), existing.clone());
    }
    Ok(existing)
}

fn find_slug(app: &App, slug: &str) -> Result<Option<Link>, Error> {
    let client = authed(app)?;
    // One slug via the fetch-by-slug route when the server has it (#30);
    // otherwise the slug is absent there or the route answered with a
    // different link, so fall through to the list scan below. Servers
    // without the route answer 404/405/501 and `get_by_slug` returns
    // `None`, which keeps today's behaviour against them.
    if let Some(link) = client.get_by_slug(slug)? {
        return Ok(Some(link));
    }
    let links = client.list()?;
    Ok(links.into_iter().find(|link| link.slug == slug))
}

fn find_slug_required(app: &App, slug: &str) -> Result<Link, Error> {
    find_slug(app, slug)?.ok_or_else(|| {
        Error::not_found(format!("No link with slug '{slug}'."))
            .with_details(json!({ "slug": slug }))
    })
}

fn authed(app: &App) -> Result<Client, Error> {
    let token = app
        .token
        .clone()
        .filter(|token| !token.is_empty())
        .ok_or_else(no_token)?;
    Client::new(&app.base_url, Some(token), app.timeout, app.retries)
}

fn anonymous(app: &App) -> Result<Client, Error> {
    Client::new(&app.base_url, None, app.timeout, app.retries)
}

/// Download the link list once and index it by slug for the whole import,
/// instead of once per idempotent row. A file with no slugged rows never
/// consulted the list, so it still does not fetch it. The index is updated
/// as rows create links, so a slug repeated later in the file resolves to
/// the link this import just made.
fn preload_slug_index(
    app: &App,
    sources: &[ImportSource],
) -> Result<Option<HashMap<String, Link>>, Error> {
    if !sources.iter().any(|source| source.slug.is_some()) {
        return Ok(None);
    }
    let mut index = HashMap::new();
    for link in authed(app)?.list()? {
        index.entry(link.slug.clone()).or_insert(link);
    }
    Ok(Some(index))
}

pub fn import_file(app: &App, path: &Path) -> Result<Box<dyn View>, Error> {
    let text = fs::read_to_string(path).map_err(|err| {
        Error::io(std::io::Error::other(format!(
            "Could not read {}: {err}",
            path.display()
        )))
    })?;
    let sources = parse_import(&text)?;
    for (index, source) in sources.iter().enumerate() {
        validate_import_source(index, source)?;
    }
    let mut slug_index = preload_slug_index(app, &sources).map_err(|err| {
        let first_slugged = sources
            .iter()
            .position(|source| source.slug.is_some())
            .unwrap_or(0);
        annotate_import_row(err, first_slugged)
    })?;
    let mut rows = Vec::with_capacity(sources.len());
    let mut created = 0;
    let mut existed = 0;
    let mut conflicts = 0;
    for (index, source) in sources.iter().enumerate() {
        let row = import_one(app, index, source, &mut slug_index)?;
        if row.details.is_some() {
            conflicts += 1;
        } else if row.existed {
            existed += 1;
        } else if row.link.is_some() {
            created += 1;
        }
        rows.push(row);
    }
    Ok(Box::new(ImportView {
        dry_run: app.dry_run,
        created,
        existed,
        conflicts,
        rows,
    }))
}

fn validate_import_source(index: usize, source: &ImportSource) -> Result<(), Error> {
    validate_target_url(&source.target_url).map_err(|err| annotate_import_row(err, index))?;
    if let Some(slug) = &source.slug {
        validate_slug(slug).map_err(|err| annotate_import_row(err, index))?;
    }
    Ok(())
}

fn import_one(
    app: &App,
    index: usize,
    source: &ImportSource,
    slug_index: &mut Option<HashMap<String, Link>>,
) -> Result<ImportRowView, Error> {
    let idempotent = source.slug.is_some();
    match create_indexed(
        app,
        &source.target_url,
        source.slug.as_deref(),
        idempotent,
        None,
        slug_index,
    ) {
        Ok(view) => Ok(row_from_create(index, source, view.as_ref())),
        Err(err) if err.code == "conflict" => Ok(ImportRowView {
            index,
            slug: source.slug.clone(),
            target_url: source.target_url.clone(),
            existed: false,
            link: None,
            request: None,
            details: Some(match err.details {
                Some(details) => details,
                None => json!({ "message": err.message }),
            }),
        }),
        Err(err) => Err(annotate_import_row(err, index)),
    }
}

fn row_from_create(index: usize, source: &ImportSource, view: &dyn View) -> ImportRowView {
    let body = view.json_body();
    let existed = body
        .get("existed")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    ImportRowView {
        index,
        slug: source.slug.clone(),
        target_url: source.target_url.clone(),
        existed,
        link: json_field(&body, "link"),
        request: json_field(&body, "request"),
        details: None,
    }
}

fn json_field(body: &serde_json::Value, key: &str) -> Option<serde_json::Value> {
    body.get(key).filter(|value| !value.is_null()).cloned()
}

fn annotate_import_row(mut err: Error, index: usize) -> Error {
    let mut details = match err.details.take() {
        Some(serde_json::Value::Object(map)) => map,
        Some(other) => {
            let mut map = serde_json::Map::new();
            map.insert("cause".into(), other);
            map
        }
        None => serde_json::Map::new(),
    };
    details.insert("index".into(), json!(index));
    err.with_details(serde_json::Value::Object(details))
}

pub fn upgrade(timeout: Duration) -> Result<Box<dyn View>, Error> {
    crate::upgrade::upgrade(timeout)
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            return Err(Error::usage(format!(
                "Directory does not exist: {}",
                parent.display()
            )));
        }
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("qr.svg");
    let tmp = path.with_file_name(format!(".{file_name}.tmp-{}", std::process::id()));
    if let Err(err) = fs::write(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io(err));
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io(err));
    }
    Ok(())
}

use std::io::{self, Write};

use clap::ValueEnum;
use comfy_table::{ContentArrangement, Table};
use serde_json::{Map, Value};

use crate::error::{Error, EXIT_CONFLICT};
use crate::model::{Link, RequestPreview};
use crate::SCHEMA_VERSION;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Json,
    Table,
    Plain,
    Quiet,
}

pub enum Rendered {
    Text(String),
    Bytes(Vec<u8>),
    Empty,
}

pub trait View {
    fn command(&self) -> &'static str;
    fn json_body(&self) -> Value;
    fn plain(&self) -> String;
    fn table(&self) -> String;
    fn quiet_line(&self) -> Option<String> {
        None
    }
    fn verbatim(&self) -> Option<&str> {
        None
    }
    fn raw_bytes(&self, _format: OutputFormat) -> Option<Vec<u8>> {
        None
    }
    fn stdout_prefix(&self, _format: OutputFormat) -> Option<&str> {
        None
    }
    fn stderr_prefix(&self, _format: OutputFormat) -> Option<&str> {
        None
    }
    fn exit_code(&self) -> i32 {
        0
    }
}

pub fn render(view: &dyn View, format: OutputFormat) -> Result<Rendered, Error> {
    let rendered = if let Some(text) = view.verbatim() {
        text_block(text)
    } else if let Some(bytes) = view.raw_bytes(format) {
        Rendered::Bytes(bytes)
    } else {
        match format {
            OutputFormat::Json => {
                text_block(&serde_json::to_string(&envelope(view)).map_err(|err| {
                    Error::io(io::Error::other(format!("Could not encode JSON: {err}")))
                })?)
            }
            OutputFormat::Plain => text_block(&view.plain()),
            OutputFormat::Table => text_block(&view.table()),
            OutputFormat::Quiet => match view.quiet_line() {
                Some(line) => text_block(&line),
                None => Rendered::Empty,
            },
        }
    };
    Ok(with_stdout_prefix(rendered, view.stdout_prefix(format)))
}

fn with_stdout_prefix(rendered: Rendered, prefix: Option<&str>) -> Rendered {
    let Some(prefix) = prefix else {
        return rendered;
    };
    match rendered {
        Rendered::Text(text) => Rendered::Text(format!("{prefix}{text}")),
        Rendered::Bytes(bytes) => {
            let mut out = prefix.as_bytes().to_vec();
            out.extend_from_slice(&bytes);
            Rendered::Bytes(out)
        }
        Rendered::Empty => text_block(prefix),
    }
}

pub fn write_rendered(rendered: &Rendered) -> Result<(), Error> {
    let mut stdout = io::stdout().lock();
    let result = match rendered {
        Rendered::Empty => Ok(()),
        Rendered::Text(text) => stdout.write_all(text.as_bytes()),
        Rendered::Bytes(bytes) => stdout.write_all(bytes),
    };
    result.map_err(Error::io)
}

pub fn write_error(err: &Error, format: OutputFormat) -> Result<(), Error> {
    let mut stderr = io::stderr().lock();
    let text = match format {
        OutputFormat::Json | OutputFormat::Quiet => serde_json::to_string(&error_json(err))
            .map_err(|encode| Error::io(io::Error::other(encode.to_string())))?,
        OutputFormat::Table | OutputFormat::Plain => {
            format!("error[{}]: {}", err.code, err.message)
        }
    };
    writeln!(stderr, "{text}").map_err(Error::io)
}

pub fn error_json(err: &Error) -> Value {
    let mut map = Map::new();
    map.insert("ok".into(), Value::Bool(false));
    map.insert("schema_version".into(), Value::from(SCHEMA_VERSION));
    map.insert("code".into(), Value::String(err.code.to_string()));
    map.insert("message".into(), Value::String(err.message.clone()));
    map.insert("exit_code".into(), Value::from(err.exit_code));
    if let Some(status) = err.status {
        map.insert("status".into(), Value::from(status));
    }
    if let Some(reason) = &err.reason {
        map.insert("reason".into(), Value::String(reason.clone()));
    }
    if let Some(details) = &err.details {
        map.insert("details".into(), details.clone());
    }
    Value::Object(map)
}

pub fn resolve_format(
    json: bool,
    quiet: bool,
    output: Option<OutputFormat>,
    stdout_is_terminal: bool,
) -> OutputFormat {
    if json {
        return OutputFormat::Json;
    }
    if quiet {
        return OutputFormat::Quiet;
    }
    match output {
        Some(format) => format,
        None if stdout_is_terminal => OutputFormat::Table,
        None => OutputFormat::Json,
    }
}

fn envelope(view: &dyn View) -> Value {
    let mut map = Map::new();
    map.insert("ok".into(), Value::Bool(view.exit_code() == 0));
    map.insert("schema_version".into(), Value::from(SCHEMA_VERSION));
    map.insert("command".into(), Value::String(view.command().to_string()));
    if let Value::Object(fields) = view.json_body() {
        for (key, value) in fields {
            map.insert(key, value);
        }
    }
    Value::Object(map)
}

fn text_block(text: &str) -> Rendered {
    let trimmed = text.trim_end_matches(['\n', '\r']);
    if trimmed.is_empty() {
        Rendered::Empty
    } else {
        Rendered::Text(format!("{trimmed}\n"))
    }
}

fn link_value(link: &Link) -> Value {
    serde_json::to_value(link).unwrap_or(Value::Null)
}

fn rows_plain(rows: &[(String, String)]) -> String {
    let mut out = String::new();
    for (key, value) in rows {
        out.push_str(key);
        out.push('=');
        out.push_str(&tsv_cell(value));
        out.push('\n');
    }
    out
}

fn rows_table(rows: &[(String, String)]) -> String {
    let mut table = Table::new();
    table.load_preset(comfy_table::presets::NOTHING);
    table.set_content_arrangement(ContentArrangement::Dynamic);
    for (key, value) in rows {
        table.add_row([key, value]);
    }
    table.to_string()
}

fn links_tsv(links: &[Link]) -> String {
    let mut out = String::from("id\tslug\ttargetURL\tshortURL\tcreatedAt\tclickCount\texpiresAt\n");
    for link in links {
        out.push_str(&tsv_cell(&link.id));
        out.push('\t');
        out.push_str(&tsv_cell(&link.slug));
        out.push('\t');
        out.push_str(&tsv_cell(&link.target_url));
        out.push('\t');
        out.push_str(&tsv_cell(&link.short_url));
        out.push('\t');
        out.push_str(&tsv_cell(&link.created_at));
        out.push('\t');
        out.push_str(&link.click_count.to_string());
        out.push('\t');
        out.push_str(&tsv_cell(&link.expires_at.clone().unwrap_or_default()));
        out.push('\n');
    }
    out
}

fn links_table(links: &[Link]) -> String {
    let mut table = Table::new();
    table.load_preset(comfy_table::presets::UTF8_HORIZONTAL_ONLY);
    table.set_content_arrangement(ContentArrangement::Dynamic);
    table.set_header([
        "Slug",
        "Clicks",
        "Short URL",
        "Target",
        "Created",
        "Expires",
        "ID",
    ]);
    for link in links {
        let expires = link.expires_at.clone().unwrap_or_default();
        table.add_row([
            link.slug.as_str(),
            &link.click_count.to_string(),
            link.short_url.as_str(),
            &truncate(&link.target_url, 64),
            link.created_at.as_str(),
            expires.as_str(),
            link.id.as_str(),
        ]);
    }
    table.to_string()
}

fn link_rows(link: &Link) -> Vec<(String, String)> {
    vec![
        ("slug".into(), link.slug.clone()),
        ("shortURL".into(), link.short_url.clone()),
        ("targetURL".into(), link.target_url.clone()),
        ("clickCount".into(), link.click_count.to_string()),
        ("createdAt".into(), link.created_at.clone()),
        (
            "expiresAt".into(),
            link.expires_at.clone().unwrap_or_default(),
        ),
        ("id".into(), link.id.clone()),
    ]
}

fn tsv_cell(value: &str) -> String {
    value.replace(['\t', '\n', '\r'], " ")
}

fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    let mut out: String = value.chars().take(max.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

fn request_rows(request: &RequestPreview) -> Vec<(String, String)> {
    vec![
        ("method".into(), request.method.to_string()),
        ("path".into(), request.path.clone()),
        ("body".into(), request.body.to_string()),
    ]
}

pub struct DocumentView {
    pub text: String,
}

impl View for DocumentView {
    fn command(&self) -> &'static str {
        "document"
    }
    fn json_body(&self) -> Value {
        Value::Object(Map::new())
    }
    fn plain(&self) -> String {
        self.text.clone()
    }
    fn table(&self) -> String {
        self.text.clone()
    }
    fn verbatim(&self) -> Option<&str> {
        Some(&self.text)
    }
}

pub struct CreateView {
    pub dry_run: bool,
    pub existed: bool,
    pub link: Option<Link>,
    pub request: Option<RequestPreview>,
    /// PATCH that sets `expiresAt` after create. Present on a dry run only.
    pub deadline: Option<RequestPreview>,
}

impl View for CreateView {
    fn command(&self) -> &'static str {
        "create"
    }
    fn json_body(&self) -> Value {
        object([
            ("dry_run", Value::Bool(self.dry_run)),
            ("existed", Value::Bool(self.existed)),
            ("link", optional_link(self.link.as_ref())),
            ("request", optional_request(self.request.as_ref())),
            ("deadline", optional_request(self.deadline.as_ref())),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
    fn quiet_line(&self) -> Option<String> {
        self.link.as_ref().map(|link| link.short_url.clone())
    }
}

pub struct ImportRowView {
    pub index: usize,
    pub slug: Option<String>,
    pub target_url: String,
    pub existed: bool,
    pub link: Option<Value>,
    pub request: Option<Value>,
    pub details: Option<Value>,
}

pub struct ImportView {
    pub dry_run: bool,
    pub created: usize,
    pub existed: usize,
    pub conflicts: usize,
    pub rows: Vec<ImportRowView>,
}

impl View for ImportView {
    fn command(&self) -> &'static str {
        "import"
    }
    fn json_body(&self) -> Value {
        object([
            ("dry_run", Value::Bool(self.dry_run)),
            ("created", Value::from(self.created)),
            ("existed", Value::from(self.existed)),
            ("conflicts", Value::from(self.conflicts)),
            (
                "rows",
                Value::Array(self.rows.iter().map(import_row_json).collect()),
            ),
        ])
    }
    fn plain(&self) -> String {
        import_plain(self)
    }
    fn table(&self) -> String {
        import_plain(self)
    }
    fn quiet_line(&self) -> Option<String> {
        let urls: Vec<_> = self
            .rows
            .iter()
            .filter_map(|row| row.link.as_ref()?.get("shortURL")?.as_str())
            .map(str::to_string)
            .collect();
        if urls.is_empty() {
            None
        } else {
            Some(urls.join("\n"))
        }
    }
    fn exit_code(&self) -> i32 {
        if self.conflicts == 0 {
            0
        } else {
            EXIT_CONFLICT
        }
    }
}

fn import_row_json(row: &ImportRowView) -> Value {
    let mut map = Map::new();
    map.insert("index".into(), Value::from(row.index));
    map.insert(
        "slug".into(),
        match &row.slug {
            Some(slug) => Value::String(slug.clone()),
            None => Value::Null,
        },
    );
    map.insert("targetURL".into(), Value::String(row.target_url.clone()));
    if row.existed {
        map.insert("existed".into(), Value::Bool(true));
    }
    if let Some(link) = &row.link {
        map.insert("link".into(), link.clone());
    }
    if let Some(request) = &row.request {
        map.insert("request".into(), request.clone());
    }
    if let Some(details) = &row.details {
        map.insert("details".into(), details.clone());
    }
    Value::Object(map)
}

fn import_plain(view: &ImportView) -> String {
    let mut out = format!(
        "dry_run={}\ncreated={}\nexisted={}\nconflicts={}\n",
        view.dry_run, view.created, view.existed, view.conflicts
    );
    for row in &view.rows {
        let outcome = if row.details.is_some() {
            "conflict"
        } else if row.request.is_some() {
            "request"
        } else if row.existed {
            "existed"
        } else {
            "created"
        };
        let slug = row.slug.as_deref().unwrap_or("");
        out.push_str(&format!(
            "{}\t{slug}\t{outcome}\t{}\n",
            row.index, row.target_url
        ));
    }
    out
}

impl CreateView {
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![
            ("dry_run".into(), self.dry_run.to_string()),
            ("existed".into(), self.existed.to_string()),
        ];
        if let Some(link) = &self.link {
            rows.extend(link_rows(link));
        }
        if let Some(request) = &self.request {
            rows.extend(request_rows(request));
        }
        if let Some(deadline) = &self.deadline {
            rows.push(("deadline.method".into(), deadline.method.to_string()));
            rows.push(("deadline.path".into(), deadline.path.clone()));
            rows.push(("deadline.body".into(), deadline.body.to_string()));
        }
        rows
    }
}

pub struct GetView {
    pub link: Link,
}

impl View for GetView {
    fn command(&self) -> &'static str {
        "get"
    }
    fn json_body(&self) -> Value {
        object([("link", link_value(&self.link))])
    }
    fn plain(&self) -> String {
        rows_plain(&link_rows(&self.link))
    }
    fn table(&self) -> String {
        rows_table(&link_rows(&self.link))
    }
    fn quiet_line(&self) -> Option<String> {
        Some(self.link.short_url.clone())
    }
}

pub struct ListView {
    pub total: usize,
    pub links: Vec<Link>,
}

impl View for ListView {
    fn command(&self) -> &'static str {
        "list"
    }
    fn json_body(&self) -> Value {
        object([
            ("total", Value::from(self.total)),
            ("returned", Value::from(self.links.len())),
            (
                "links",
                Value::Array(self.links.iter().map(link_value).collect()),
            ),
        ])
    }
    fn plain(&self) -> String {
        format!(
            "total={}\nreturned={}\n{}",
            self.total,
            self.links.len(),
            links_tsv(&self.links)
        )
    }
    fn table(&self) -> String {
        if self.links.is_empty() {
            return format!("No links. {} matched.", self.total);
        }
        format!(
            "{}\n{} shown, {} matched.",
            links_table(&self.links),
            self.links.len(),
            self.total
        )
    }
    fn quiet_line(&self) -> Option<String> {
        let urls: Vec<_> = self
            .links
            .iter()
            .map(|link| link.short_url.clone())
            .collect();
        if urls.is_empty() {
            None
        } else {
            Some(urls.join("\n"))
        }
    }
}

pub struct UpdateView {
    pub dry_run: bool,
    pub link: Link,
    pub request: Option<RequestPreview>,
}

impl View for UpdateView {
    fn command(&self) -> &'static str {
        "update"
    }
    fn json_body(&self) -> Value {
        object([
            ("dry_run", Value::Bool(self.dry_run)),
            ("link", link_value(&self.link)),
            ("request", optional_request(self.request.as_ref())),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
    fn quiet_line(&self) -> Option<String> {
        if self.dry_run {
            None
        } else {
            Some(self.link.short_url.clone())
        }
    }
}

impl UpdateView {
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![("dry_run".into(), self.dry_run.to_string())];
        rows.extend(link_rows(&self.link));
        if let Some(request) = &self.request {
            rows.extend(request_rows(request));
        }
        rows
    }
}

pub struct DeleteView {
    pub dry_run: bool,
    pub deleted: bool,
    pub cancelled: bool,
    pub link: Link,
}

impl View for DeleteView {
    fn command(&self) -> &'static str {
        "delete"
    }
    fn json_body(&self) -> Value {
        object([
            ("dry_run", Value::Bool(self.dry_run)),
            ("deleted", Value::Bool(self.deleted)),
            ("cancelled", Value::Bool(self.cancelled)),
            ("link", link_value(&self.link)),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
    fn quiet_line(&self) -> Option<String> {
        self.deleted.then(|| self.link.short_url.clone())
    }
}

impl DeleteView {
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![
            ("dry_run".into(), self.dry_run.to_string()),
            ("deleted".into(), self.deleted.to_string()),
            ("cancelled".into(), self.cancelled.to_string()),
        ];
        rows.extend(link_rows(&self.link));
        rows
    }
}

pub struct StatsView {
    pub total_clicks: i64,
    pub matched: usize,
    pub links: Vec<Link>,
}

impl View for StatsView {
    fn command(&self) -> &'static str {
        "stats"
    }
    fn json_body(&self) -> Value {
        object([
            ("total_clicks", Value::from(self.total_clicks)),
            ("matched", Value::from(self.matched)),
            ("returned", Value::from(self.links.len())),
            (
                "links",
                Value::Array(self.links.iter().map(link_value).collect()),
            ),
        ])
    }
    fn plain(&self) -> String {
        format!(
            "total_clicks={}\nmatched={}\nreturned={}\n{}",
            self.total_clicks,
            self.matched,
            self.links.len(),
            links_tsv(&self.links)
        )
    }
    fn table(&self) -> String {
        let summary = if self.links.len() == self.matched {
            format!(
                "{} clicks across {} links.",
                self.total_clicks, self.matched
            )
        } else {
            format!(
                "{} clicks across {} links, {} shown.",
                self.total_clicks,
                self.matched,
                self.links.len()
            )
        };
        format!("{}\n{summary}", links_table(&self.links))
    }
    fn quiet_line(&self) -> Option<String> {
        let urls: Vec<_> = self
            .links
            .iter()
            .map(|link| link.short_url.clone())
            .collect();
        if urls.is_empty() {
            None
        } else {
            Some(urls.join("\n"))
        }
    }
}

pub enum QrBody {
    Svg {
        svg: String,
        path: Option<String>,
        bytes: usize,
    },
    Terminal(String),
}

pub struct QrView {
    pub slug: String,
    pub link: Option<Link>,
    pub body: QrBody,
}

impl View for QrView {
    fn command(&self) -> &'static str {
        "qr"
    }
    fn json_body(&self) -> Value {
        let mut map = Map::new();
        map.insert("slug".into(), Value::String(self.slug.clone()));
        if let Some(link) = &self.link {
            map.insert("link".into(), link_value(link));
        }
        match &self.body {
            QrBody::Svg { bytes, path, svg } => {
                map.insert("bytes".into(), Value::from(*bytes));
                if let Some(path) = path {
                    map.insert("path".into(), Value::String(path.clone()));
                } else {
                    map.insert("svg".into(), Value::String(svg.clone()));
                }
            }
            QrBody::Terminal(text) => {
                map.insert("rendering".into(), Value::String("terminal".into()));
                map.insert("qr".into(), Value::String(text.clone()));
            }
        }
        Value::Object(map)
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
    fn quiet_line(&self) -> Option<String> {
        self.link.as_ref().map(|link| link.short_url.clone())
    }
    fn raw_bytes(&self, format: OutputFormat) -> Option<Vec<u8>> {
        if !matches!(format, OutputFormat::Table | OutputFormat::Plain) {
            return None;
        }
        match &self.body {
            QrBody::Svg { path: Some(_), .. } => None,
            QrBody::Svg {
                svg, path: None, ..
            } => Some(svg.as_bytes().to_vec()),
            QrBody::Terminal(text) => Some(text.as_bytes().to_vec()),
        }
    }
}

impl QrView {
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![("slug".into(), self.slug.clone())];
        match &self.body {
            QrBody::Svg { bytes, path, .. } => {
                rows.push(("bytes".into(), bytes.to_string()));
                if let Some(path) = path {
                    rows.push(("path".into(), path.clone()));
                }
            }
            QrBody::Terminal(_) => {
                rows.push(("rendering".into(), "terminal".into()));
            }
        }
        if let Some(link) = &self.link {
            rows.extend(link_rows(link));
        }
        rows
    }
}

pub struct OpenView {
    pub dry_run: bool,
    pub opened: bool,
    pub link: Link,
}

impl View for OpenView {
    fn command(&self) -> &'static str {
        "open"
    }
    fn json_body(&self) -> Value {
        object([
            ("dry_run", Value::Bool(self.dry_run)),
            ("opened", Value::Bool(self.opened)),
            ("link", link_value(&self.link)),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
    fn quiet_line(&self) -> Option<String> {
        Some(self.link.short_url.clone())
    }
}

impl OpenView {
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![
            ("dry_run".into(), self.dry_run.to_string()),
            ("opened".into(), self.opened.to_string()),
        ];
        rows.extend(link_rows(&self.link));
        rows
    }
}

pub struct ResolveView {
    pub dry_run: bool,
    pub status: Option<u16>,
    pub location: Option<String>,
    pub link: Link,
}

impl View for ResolveView {
    fn command(&self) -> &'static str {
        "resolve"
    }
    fn json_body(&self) -> Value {
        let mut value = object([
            ("dry_run", Value::Bool(self.dry_run)),
            ("link", link_value(&self.link)),
        ]);
        if let Value::Object(fields) = &mut value {
            if let Some(status) = self.status {
                fields.insert("status".into(), Value::from(status));
            }
            if let Some(location) = &self.location {
                fields.insert("location".into(), Value::String(location.clone()));
            }
        }
        value
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
    fn quiet_line(&self) -> Option<String> {
        Some(self.link.short_url.clone())
    }
}

impl ResolveView {
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![("dry_run".into(), self.dry_run.to_string())];
        if let Some(status) = self.status {
            rows.push(("status".into(), status.to_string()));
        }
        if let Some(location) = &self.location {
            rows.push(("location".into(), location.clone()));
        }
        rows.extend(link_rows(&self.link));
        rows
    }
}

pub struct CopyView {
    pub dry_run: bool,
    pub copied: bool,
    pub sequence: Option<String>,
    pub link: Link,
}

impl View for CopyView {
    fn command(&self) -> &'static str {
        "copy"
    }
    fn json_body(&self) -> Value {
        object([
            ("dry_run", Value::Bool(self.dry_run)),
            ("copied", Value::Bool(self.copied)),
            ("osc52", Value::Bool(self.sequence.is_some())),
            ("link", link_value(&self.link)),
        ])
    }
    fn stdout_prefix(&self, format: OutputFormat) -> Option<&str> {
        match format {
            OutputFormat::Json => None,
            OutputFormat::Table | OutputFormat::Plain | OutputFormat::Quiet => {
                self.sequence.as_deref()
            }
        }
    }
    fn stderr_prefix(&self, format: OutputFormat) -> Option<&str> {
        match format {
            OutputFormat::Json => self.sequence.as_deref(),
            OutputFormat::Table | OutputFormat::Plain | OutputFormat::Quiet => None,
        }
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
    fn quiet_line(&self) -> Option<String> {
        Some(self.link.short_url.clone())
    }
}

impl CopyView {
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![
            ("dry_run".into(), self.dry_run.to_string()),
            ("copied".into(), self.copied.to_string()),
            ("osc52".into(), self.sequence.is_some().to_string()),
        ];
        rows.extend(link_rows(&self.link));
        rows
    }
}

pub struct HealthView {
    pub url: String,
    pub status: u16,
}

impl View for HealthView {
    fn command(&self) -> &'static str {
        "health"
    }
    fn json_body(&self) -> Value {
        object([
            ("url", Value::String(self.url.clone())),
            ("healthy", Value::Bool(true)),
            ("status", Value::from(self.status)),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&[
            ("url".into(), self.url.clone()),
            ("healthy".into(), "true".into()),
            ("status".into(), self.status.to_string()),
        ])
    }
    fn table(&self) -> String {
        rows_table(&[
            ("url".into(), self.url.clone()),
            ("healthy".into(), "true".into()),
            ("status".into(), self.status.to_string()),
        ])
    }
}

pub struct UpgradeView {
    pub version: String,
    pub path: String,
    pub target: String,
}

impl View for UpgradeView {
    fn command(&self) -> &'static str {
        "upgrade"
    }
    fn json_body(&self) -> Value {
        object([
            ("version", Value::String(self.version.clone())),
            ("path", Value::String(self.path.clone())),
            ("target", Value::String(self.target.clone())),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
    fn quiet_line(&self) -> Option<String> {
        Some(self.path.clone())
    }
}

impl UpgradeView {
    fn rows(&self) -> Vec<(String, String)> {
        vec![
            ("version".into(), self.version.clone()),
            ("path".into(), self.path.clone()),
            ("target".into(), self.target.clone()),
        ]
    }
}

pub struct StatusView {
    pub profile: String,
    pub url: String,
    pub url_source: &'static str,
    pub token_present: bool,
    pub token_source: &'static str,
    pub keychain_disabled: bool,
    pub keychain_unavailable: bool,
    pub status: u16,
    /// Set only by `status --auth`. Absent on a plain status check.
    pub authorized: Option<bool>,
}

impl View for StatusView {
    fn command(&self) -> &'static str {
        "status"
    }
    fn json_body(&self) -> Value {
        let mut value = object([
            ("profile", Value::String(self.profile.clone())),
            ("url", Value::String(self.url.clone())),
            ("url_source", Value::String(self.url_source.to_string())),
            ("token_present", Value::Bool(self.token_present)),
            ("token_source", Value::String(self.token_source.to_string())),
            ("keychain_disabled", Value::Bool(self.keychain_disabled)),
            (
                "keychain_unavailable",
                Value::Bool(self.keychain_unavailable),
            ),
            ("healthy", Value::Bool(true)),
            ("status", Value::from(self.status)),
        ]);
        if let Some(authorized) = self.authorized {
            if let Value::Object(fields) = &mut value {
                fields.insert("authorized".into(), Value::Bool(authorized));
            }
        }
        value
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
}

impl StatusView {
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![
            ("profile".into(), self.profile.clone()),
            ("url".into(), self.url.clone()),
            ("url_source".into(), self.url_source.to_string()),
            ("token_present".into(), self.token_present.to_string()),
            ("token_source".into(), self.token_source.to_string()),
            (
                "keychain_disabled".into(),
                self.keychain_disabled.to_string(),
            ),
            (
                "keychain_unavailable".into(),
                self.keychain_unavailable.to_string(),
            ),
            ("healthy".into(), "true".into()),
            ("status".into(), self.status.to_string()),
        ];
        if let Some(authorized) = self.authorized {
            rows.push(("authorized".into(), authorized.to_string()));
        }
        rows
    }
}

pub struct AuthStatusView {
    pub profile: String,
    pub url: String,
    pub url_source: &'static str,
    pub token_present: bool,
    pub token_source: &'static str,
    pub keychain_disabled: bool,
    pub keychain_unavailable: bool,
}

impl View for AuthStatusView {
    fn command(&self) -> &'static str {
        "auth.status"
    }
    fn json_body(&self) -> Value {
        object([
            ("profile", Value::String(self.profile.clone())),
            ("url", Value::String(self.url.clone())),
            ("url_source", Value::String(self.url_source.to_string())),
            ("token_present", Value::Bool(self.token_present)),
            ("token_source", Value::String(self.token_source.to_string())),
            ("keychain_disabled", Value::Bool(self.keychain_disabled)),
            (
                "keychain_unavailable",
                Value::Bool(self.keychain_unavailable),
            ),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
}

impl AuthStatusView {
    fn rows(&self) -> Vec<(String, String)> {
        vec![
            ("profile".into(), self.profile.clone()),
            ("url".into(), self.url.clone()),
            ("url_source".into(), self.url_source.to_string()),
            ("token_present".into(), self.token_present.to_string()),
            ("token_source".into(), self.token_source.to_string()),
            (
                "keychain_disabled".into(),
                self.keychain_disabled.to_string(),
            ),
            (
                "keychain_unavailable".into(),
                self.keychain_unavailable.to_string(),
            ),
        ]
    }
}

pub struct AuthLoginView {
    pub profile: String,
}

impl View for AuthLoginView {
    fn command(&self) -> &'static str {
        "auth.login"
    }
    fn json_body(&self) -> Value {
        object([
            ("profile", Value::String(self.profile.clone())),
            ("stored", Value::Bool(true)),
            ("token_source", Value::String("keychain".into())),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        if self.profile == crate::config::DEFAULT_PROFILE {
            "Stored the admin token in the OS keychain.".into()
        } else {
            format!(
                "Stored the admin token in the OS keychain for profile '{}'.",
                self.profile
            )
        }
    }
}

impl AuthLoginView {
    fn rows(&self) -> Vec<(String, String)> {
        vec![
            ("profile".into(), self.profile.clone()),
            ("stored".into(), "true".into()),
            ("token_source".into(), "keychain".into()),
        ]
    }
}

pub struct AuthLogoutView {
    pub removed: bool,
    pub profile: String,
}

impl View for AuthLogoutView {
    fn command(&self) -> &'static str {
        "auth.logout"
    }
    fn json_body(&self) -> Value {
        object([
            ("profile", Value::String(self.profile.clone())),
            ("removed", Value::Bool(self.removed)),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&[
            ("profile".into(), self.profile.clone()),
            ("removed".into(), self.removed.to_string()),
        ])
    }
    fn table(&self) -> String {
        if self.profile == crate::config::DEFAULT_PROFILE {
            if self.removed {
                "Removed the admin token from the OS keychain.".into()
            } else {
                "No admin token was stored in the OS keychain.".into()
            }
        } else if self.removed {
            format!(
                "Removed the admin token from the OS keychain for profile '{}'.",
                self.profile
            )
        } else {
            format!(
                "No admin token was stored in the OS keychain for profile '{}'.",
                self.profile
            )
        }
    }
}

pub struct ConfigShowView {
    pub profile: String,
    pub url: String,
    pub url_source: &'static str,
    pub config_path: String,
    pub file_url: Option<String>,
    pub token_present: bool,
    pub token_source: &'static str,
    pub keychain_disabled: bool,
    pub keychain_unavailable: bool,
}

impl View for ConfigShowView {
    fn command(&self) -> &'static str {
        "config.show"
    }
    fn json_body(&self) -> Value {
        object([
            ("profile", Value::String(self.profile.clone())),
            ("url", Value::String(self.url.clone())),
            ("url_source", Value::String(self.url_source.to_string())),
            ("config_path", Value::String(self.config_path.clone())),
            ("file_url", optional_string(self.file_url.as_deref())),
            ("token_present", Value::Bool(self.token_present)),
            ("token_source", Value::String(self.token_source.to_string())),
            ("keychain_disabled", Value::Bool(self.keychain_disabled)),
            (
                "keychain_unavailable",
                Value::Bool(self.keychain_unavailable),
            ),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
}

impl ConfigShowView {
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![
            ("profile".into(), self.profile.clone()),
            ("url".into(), self.url.clone()),
            ("url_source".into(), self.url_source.to_string()),
            ("config_path".into(), self.config_path.clone()),
        ];
        if let Some(file_url) = &self.file_url {
            rows.push(("file_url".into(), file_url.clone()));
        }
        rows.push(("token_present".into(), self.token_present.to_string()));
        rows.push(("token_source".into(), self.token_source.to_string()));
        rows.push((
            "keychain_disabled".into(),
            self.keychain_disabled.to_string(),
        ));
        rows.push((
            "keychain_unavailable".into(),
            self.keychain_unavailable.to_string(),
        ));
        rows
    }
}

pub struct ConfigPathView {
    pub config_path: String,
}

impl View for ConfigPathView {
    fn command(&self) -> &'static str {
        "config.path"
    }
    fn json_body(&self) -> Value {
        object([("config_path", Value::String(self.config_path.clone()))])
    }
    fn plain(&self) -> String {
        rows_plain(&[("config_path".into(), self.config_path.clone())])
    }
    fn table(&self) -> String {
        self.config_path.clone()
    }
    fn quiet_line(&self) -> Option<String> {
        Some(self.config_path.clone())
    }
}

pub struct ConfigWriteView {
    pub command_name: &'static str,
    pub config_path: String,
    pub profile: String,
    pub url: Option<String>,
    pub removed: Option<bool>,
}

impl View for ConfigWriteView {
    fn command(&self) -> &'static str {
        self.command_name
    }
    fn json_body(&self) -> Value {
        object([
            ("config_path", Value::String(self.config_path.clone())),
            ("profile", Value::String(self.profile.clone())),
            ("url", optional_string(self.url.as_deref())),
            (
                "removed",
                match self.removed {
                    Some(removed) => Value::Bool(removed),
                    None => Value::Null,
                },
            ),
        ])
    }
    fn plain(&self) -> String {
        rows_plain(&self.rows())
    }
    fn table(&self) -> String {
        rows_table(&self.rows())
    }
}

impl ConfigWriteView {
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![
            ("config_path".into(), self.config_path.clone()),
            ("profile".into(), self.profile.clone()),
        ];
        if let Some(url) = &self.url {
            rows.push(("url".into(), url.clone()));
        }
        if let Some(removed) = self.removed {
            rows.push(("removed".into(), removed.to_string()));
        }
        rows
    }
}

fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    let mut map = Map::new();
    for (key, value) in fields {
        if !value.is_null() {
            map.insert(key.to_string(), value);
        }
    }
    Value::Object(map)
}

fn optional_link(link: Option<&Link>) -> Value {
    link.map(link_value).unwrap_or(Value::Null)
}

fn optional_request(request: Option<&RequestPreview>) -> Value {
    request
        .and_then(|request| serde_json::to_value(request).ok())
        .unwrap_or(Value::Null)
}

fn optional_string(value: Option<&str>) -> Value {
    value
        .map(|value| Value::String(value.to_string()))
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_link() -> Link {
        Link {
            id: "ID".into(),
            slug: "docs".into(),
            target_url: "https://example.com".into(),
            short_url: "https://willc.pro/docs".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            click_count: 2,
            expires_at: None,
        }
    }

    #[test]
    fn json_envelope_and_error_shape() {
        let view = GetView {
            link: sample_link(),
        };
        let rendered = render(&view, OutputFormat::Json).unwrap();
        let Rendered::Text(text) = rendered else {
            panic!("expected text");
        };
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["ok"], true);
        assert_eq!(value["schema_version"], SCHEMA_VERSION);
        assert_eq!(value["command"], "get");
        assert_eq!(value["link"]["shortURL"], "https://willc.pro/docs");
        assert_eq!(value["link"]["clickCount"], 2);

        let err = Error::not_found("No link with slug 'docs'.")
            .with_status(404)
            .with_reason("Not Found");
        let error = error_json(&err);
        assert_eq!(error["ok"], false);
        assert_eq!(error["code"], "not_found");
        assert_eq!(error["exit_code"], 4);
        assert_eq!(error["status"], 404);
        assert_eq!(error["reason"], "Not Found");
    }

    #[test]
    fn quiet_is_only_the_short_url() {
        let view = GetView {
            link: sample_link(),
        };
        let rendered = render(&view, OutputFormat::Quiet).unwrap();
        assert!(matches!(rendered, Rendered::Text(text) if text == "https://willc.pro/docs\n"));
    }

    #[test]
    fn copy_osc52_stays_out_of_the_json_object() {
        let sequence = "\u{1b}]52;c;abc\u{7}";
        let view = CopyView {
            dry_run: false,
            copied: true,
            sequence: Some(sequence.to_string()),
            link: sample_link(),
        };
        let rendered = render(&view, OutputFormat::Json).unwrap();
        let Rendered::Text(text) = rendered else {
            panic!("expected text");
        };
        assert!(!text.contains('\u{1b}'));
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["osc52"], true);
        assert_eq!(view.stderr_prefix(OutputFormat::Json), Some(sequence));
        let table = render(&view, OutputFormat::Table).unwrap();
        let Rendered::Text(table) = table else {
            panic!("expected text");
        };
        assert!(table.starts_with(sequence));
        assert_eq!(view.stdout_prefix(OutputFormat::Table), Some(sequence));
    }

    #[test]
    fn format_auto_uses_json_off_a_terminal() {
        assert_eq!(
            resolve_format(false, false, None, false),
            OutputFormat::Json
        );
        assert_eq!(
            resolve_format(false, false, None, true),
            OutputFormat::Table
        );
        assert_eq!(resolve_format(true, false, None, true), OutputFormat::Json);
    }
}

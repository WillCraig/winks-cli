use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use assert_cmd::Command;
use serde_json::{json, Value};
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const TOKEN: &str = "test-token-canary";

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

fn command() -> Command {
    let mut cmd = Command::cargo_bin("winks").expect("winks binary");
    cmd.env("WINKS_DISABLE_KEYCHAIN", "1")
        .env_remove("WINKS_TOKEN")
        .env_remove("WINKS_URL")
        .env_remove("WINKS_CONFIG")
        .env("NO_PROXY", "*")
        .env("no_proxy", "*")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("ALL_PROXY")
        .env_remove("all_proxy");
    cmd
}

fn authed(url: &str) -> Command {
    let mut cmd = command();
    cmd.env("WINKS_URL", url).env("WINKS_TOKEN", TOKEN);
    cmd
}

fn execute(cmd: &mut Command) -> Run {
    let output = cmd.output().expect("run winks");
    let stdout = String::from_utf8(output.stdout).expect("stdout utf-8");
    let stderr = String::from_utf8(output.stderr).expect("stderr utf-8");
    assert!(!stdout.contains(TOKEN), "stdout contained the test token");
    assert!(!stderr.contains(TOKEN), "stderr contained the test token");
    Run {
        code: output.status.code().unwrap_or(1),
        stdout,
        stderr,
    }
}

fn json_value(text: &str) -> Value {
    serde_json::from_str(text.trim()).unwrap_or_else(|err| panic!("invalid JSON ({err}): {text}"))
}

fn link(id: &str, slug: &str, target: &str, created: &str, clicks: i64) -> Value {
    json!({
        "id": id,
        "slug": slug,
        "targetURL": target,
        "shortURL": format!("https://willc.pro/{slug}"),
        "createdAt": created,
        "clickCount": clicks,
    })
}

fn docs() -> Value {
    link(
        "550E8400-E29B-41D4-A716-446655440000",
        "docs",
        "https://example.com/docs",
        "2026-01-02T03:04:05Z",
        0,
    )
}

struct CountingJson {
    hits: AtomicUsize,
    first: Value,
    rest: Value,
}

impl Respond for CountingJson {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        let hit = self.hits.fetch_add(1, Ordering::SeqCst);
        let body = if hit == 0 { &self.first } else { &self.rest };
        ResponseTemplate::new(200).set_body_json(body)
    }
}

#[tokio::test]
async fn create_list_get_update_delete_stats_and_qr() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .and(body_json(json!({
            "targetURL": "https://example.com/docs",
            "slug": "docs"
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(docs()))
        .mount(&server)
        .await;
    let created = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
    ]));
    assert_eq!(created.code, 0, "{}", created.stderr);
    let created = json_value(&created.stdout);
    assert_eq!(created["command"], "create");
    assert_eq!(created["schema_version"], 1);
    assert_eq!(created["existed"], false);
    assert_eq!(created["link"]["shortURL"], "https://willc.pro/docs");
    assert_eq!(created["link"]["clickCount"], 0);

    let catalog = json!({
        "links": [
            link("B", "beta", "https://example.com/b", "2026-01-03T00:00:00Z", 9),
            link("A", "alpha", "https://example.com/a", "2026-01-01T00:00:00Z", 1),
            link("C", "gamma", "https://other.test/a", "2026-01-02T00:00:00Z", 4),
        ]
    });
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(catalog))
        .mount(&server)
        .await;

    let listed = execute(authed(&server.uri()).args([
        "--json",
        "list",
        "--target",
        "example.com",
        "--sort",
        "clicks",
        "--order",
        "desc",
        "--limit",
        "1",
    ]));
    assert_eq!(listed.code, 0, "{}", listed.stderr);
    let listed = json_value(&listed.stdout);
    assert_eq!(listed["total"], 2);
    assert_eq!(listed["returned"], 1);
    assert_eq!(listed["links"][0]["slug"], "beta");

    let fetched = execute(authed(&server.uri()).args(["--json", "get", "docs"]));
    assert_eq!(fetched.code, 4, "{}", fetched.stderr);
    assert_eq!(json_value(&fetched.stderr)["code"], "not_found");

    let by_slug = execute(authed(&server.uri()).args(["--json", "get", "beta"]));
    assert_eq!(by_slug.code, 0, "{}", by_slug.stderr);
    assert_eq!(json_value(&by_slug.stdout)["link"]["id"], "B");

    Mock::given(method("GET"))
        .and(path("/api/links/550E8400-E29B-41D4-A716-446655440000"))
        .respond_with(ResponseTemplate::new(200).set_body_json(docs()))
        .mount(&server)
        .await;
    let by_id = execute(authed(&server.uri()).args([
        "--json",
        "get",
        "550e8400-e29b-41d4-a716-446655440000",
    ]));
    assert_eq!(by_id.code, 0, "{}", by_id.stderr);
    assert_eq!(json_value(&by_id.stdout)["link"]["slug"], "docs");

    Mock::given(method("PATCH"))
        .and(path("/api/links/B"))
        .and(body_json(json!({"targetURL": "https://example.com/new"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(link(
            "B",
            "beta",
            "https://example.com/new",
            "2026-01-03T00:00:00Z",
            9,
        )))
        .mount(&server)
        .await;
    let updated =
        execute(authed(&server.uri()).args(["--json", "edit", "beta", "https://example.com/new"]));
    assert_eq!(updated.code, 0, "{}", updated.stderr);
    assert_eq!(
        json_value(&updated.stdout)["link"]["targetURL"],
        "https://example.com/new"
    );

    Mock::given(method("DELETE"))
        .and(path("/api/links/B"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let deleted = execute(authed(&server.uri()).args(["--json", "--yes", "delete", "beta"]));
    assert_eq!(deleted.code, 0, "{}", deleted.stderr);
    let deleted = json_value(&deleted.stdout);
    assert_eq!(deleted["deleted"], true);
    assert_eq!(deleted["link"]["shortURL"], "https://willc.pro/beta");

    let stats = execute(authed(&server.uri()).args(["--json", "clicks", "beta"]));
    assert_eq!(stats.code, 0, "{}", stats.stderr);
    let stats = json_value(&stats.stdout);
    assert_eq!(stats["command"], "stats");
    assert_eq!(stats["total_clicks"], 9);
    assert_eq!(stats["returned"], 1);

    Mock::given(method("GET"))
        .and(path("/qr/beta"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/svg+xml")
                .set_body_string("<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"),
        )
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("beta.svg");
    let qr =
        execute(authed(&server.uri()).args(["--json", "qr", "beta", "-o", file.to_str().unwrap()]));
    assert_eq!(qr.code, 0, "{}", qr.stderr);
    let qr = json_value(&qr.stdout);
    assert!(qr.get("svg").is_none());
    let svg = std::fs::read_to_string(&file).unwrap();
    assert_eq!(qr["bytes"], svg.len());
    assert_eq!(svg, "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>");
    let qr_requests = server.received_requests().await.unwrap();
    assert!(qr_requests.iter().any(|request| {
        request.url.path() == "/qr/beta" && request.headers.get("authorization").is_none()
    }));
}

#[tokio::test]
async fn agent_safety_paths() {
    let server = MockServer::start().await;
    let unauthenticated = execute(command().env("WINKS_URL", server.uri()).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
    ]));
    assert_eq!(unauthenticated.code, 6, "{}", unauthenticated.stderr);
    assert_eq!(json_value(&unauthenticated.stderr)["code"], "unauthorized");
    assert!(server.received_requests().await.unwrap().is_empty());

    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": true,
            "reason": "Unauthorized"
        })))
        .expect(1)
        .with_priority(4)
        .mount(&server)
        .await;
    let rejected = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
    ]));
    assert_eq!(rejected.code, 6, "{}", rejected.stderr);
    let rejected = json_value(&rejected.stderr);
    assert_eq!(rejected["status"], 401);
    assert_eq!(rejected["reason"], "Unauthorized");

    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "error": true,
            "reason": "Slug 'docs' is already in use."
        })))
        .expect(1)
        .with_priority(3)
        .mount(&server)
        .await;
    let conflict = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
    ]));
    assert_eq!(conflict.code, 5, "{}", conflict.stderr);
    let conflict = json_value(&conflict.stderr);
    assert_eq!(conflict["code"], "conflict");
    assert_eq!(conflict["details"]["slug"], "docs");

    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": true,
            "reason": "Invalid targetURL: selfLoop"
        })))
        .expect(1)
        .with_priority(2)
        .mount(&server)
        .await;
    let looped = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://willc.pro/already",
        "--slug",
        "docs",
    ]));
    assert_eq!(looped.code, 3, "{}", looped.stderr);
    assert_eq!(
        json_value(&looped.stderr)["reason"],
        "Invalid targetURL: selfLoop"
    );

    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": true,
            "reason": "Something went wrong."
        })))
        .expect(1)
        .with_priority(1)
        .mount(&server)
        .await;
    let failed = execute(authed(&server.uri()).args([
        "--retries",
        "3",
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
    ]));
    assert_eq!(failed.code, 8, "{}", failed.stderr);
    let posts = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.method.as_str() == "POST")
        .count();
    assert_eq!(posts, 4);
}

#[tokio::test]
async fn idempotent_create_matches_the_stored_destination() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [docs()]})))
        .mount(&server)
        .await;

    let same = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
        "--idempotent",
    ]));
    assert_eq!(same.code, 0, "{}", same.stderr);
    let same = json_value(&same.stdout);
    assert_eq!(same["existed"], true);
    assert_eq!(same["link"]["id"], "550E8400-E29B-41D4-A716-446655440000");
    assert!(server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .all(|request| request.method.as_str() == "GET"));

    let different = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/other",
        "--slug",
        "docs",
        "--idempotent",
    ]));
    assert_eq!(different.code, 5, "{}", different.stderr);
    let different = json_value(&different.stderr);
    assert_eq!(different["status"], Value::Null);
    assert_eq!(
        different["details"]["existing_target_url"],
        "https://example.com/docs"
    );
    assert_eq!(
        different["details"]["requested_target_url"],
        "https://example.com/other"
    );
    assert_eq!(
        different["details"]["existing_id"],
        "550E8400-E29B-41D4-A716-446655440000"
    );
    assert_eq!(
        different["details"]["existing_short_url"],
        "https://willc.pro/docs"
    );
}

#[tokio::test]
async fn slug_lookup_uses_fetch_by_slug_and_never_downloads_the_list() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links/by-slug/beta"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(link(
            "B",
            "beta",
            "https://example.com/b",
            "2026-01-03T00:00:00Z",
            9,
        )))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;

    let fetched = execute(authed(&server.uri()).args(["--json", "get", "beta"]));
    assert_eq!(fetched.code, 0, "{}", fetched.stderr);
    let fetched = json_value(&fetched.stdout);
    assert_eq!(fetched["link"]["id"], "B");
    assert_eq!(fetched["link"]["slug"], "beta");
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url.path(), "/api/links/by-slug/beta");
}

#[tokio::test]
async fn slug_lookup_falls_back_to_the_list_when_the_server_has_no_fetch_by_slug() {
    // A server without the by-slug route (every current server) answers
    // 404 for it, and the lookup must still succeed from the list.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links/by-slug/beta"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "error": true,
            "reason": "Not Found"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [
            link("B", "beta", "https://example.com/b", "2026-01-03T00:00:00Z", 9),
        ]})))
        .expect(1)
        .mount(&server)
        .await;

    let fetched = execute(authed(&server.uri()).args(["--json", "get", "beta"]));
    assert_eq!(fetched.code, 0, "{}", fetched.stderr);
    assert_eq!(json_value(&fetched.stdout)["link"]["id"], "B");
}

#[tokio::test]
async fn slug_lookup_of_a_missing_slug_is_not_found_after_the_fallback() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links/by-slug/nope"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "error": true,
            "reason": "Not Found"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [docs()]})))
        .mount(&server)
        .await;

    let fetched = execute(authed(&server.uri()).args(["--json", "get", "nope"]));
    assert_eq!(fetched.code, 4, "{}", fetched.stderr);
    assert!(fetched.stdout.is_empty());
    let fetched = json_value(&fetched.stderr);
    assert_eq!(fetched["code"], "not_found");
    assert_eq!(fetched["details"]["slug"], "nope");
}

#[tokio::test]
async fn slug_lookup_does_not_fall_back_to_the_list_on_unauthorized() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links/by-slug/beta"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": true,
            "reason": "Unauthorized"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": []})))
        .expect(0)
        .mount(&server)
        .await;

    let fetched = execute(authed(&server.uri()).args(["--json", "get", "beta"]));
    assert_eq!(fetched.code, 6, "{}", fetched.stderr);
    let fetched = json_value(&fetched.stderr);
    assert_eq!(fetched["code"], "unauthorized");
    assert_eq!(fetched["status"], 401);
}

#[tokio::test]
async fn idempotent_create_resolves_an_existing_slug_by_fetch_by_slug() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links/by-slug/docs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(docs()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;

    let created = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
        "--idempotent",
    ]));
    assert_eq!(created.code, 0, "{}", created.stderr);
    let created = json_value(&created.stdout);
    assert_eq!(created["existed"], true);
    assert_eq!(
        created["link"]["id"],
        "550E8400-E29B-41D4-A716-446655440000"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn idempotent_create_matches_a_normalized_destination() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [
            link(
                "550E8400-E29B-41D4-A716-446655440000",
                "docs",
                "https://example.com/a%20b",
                "2026-01-02T03:04:05Z",
                0,
            ),
            link(
                "550E8400-E29B-41D4-A716-446655440001",
                "jp",
                "https://xn--r8jz45g.xn--zckzah/x",
                "2026-01-02T03:04:05Z",
                0,
            ),
        ]})))
        .mount(&server)
        .await;

    let spaced = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/a b",
        "--slug",
        "docs",
        "--idempotent",
    ]));
    assert_eq!(spaced.code, 0, "{}", spaced.stderr);
    let spaced = json_value(&spaced.stdout);
    assert_eq!(spaced["existed"], true);
    assert_eq!(spaced["link"]["targetURL"], "https://example.com/a%20b");
    assert_eq!(spaced["link"]["slug"], "docs");

    let idna = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://例え.テスト/x",
        "--slug",
        "jp",
        "--idempotent",
    ]));
    assert_eq!(idna.code, 0, "{}", idna.stderr);
    let idna = json_value(&idna.stdout);
    assert_eq!(idna["existed"], true);
    assert_eq!(
        idna["link"]["targetURL"],
        "https://xn--r8jz45g.xn--zckzah/x"
    );
    assert!(server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .all(|request| request.method.as_str() == "GET"));
}

#[tokio::test]
async fn idempotent_create_recovers_a_normalized_lost_create() {
    let server = MockServer::start().await;
    let stored = link(
        "550E8400-E29B-41D4-A716-446655440000",
        "docs",
        "https://example.com/a%20b",
        "2026-01-02T03:04:05Z",
        0,
    );
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(CountingJson {
            hits: AtomicUsize::new(0),
            first: json!({"links": []}),
            rest: json!({"links": [stored]}),
        })
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "error": true,
            "reason": "Slug 'docs' is already in use."
        })))
        .mount(&server)
        .await;
    let recovered = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/a b",
        "--slug",
        "docs",
        "--idempotent",
    ]));
    assert_eq!(recovered.code, 0, "{}", recovered.stderr);
    let recovered = json_value(&recovered.stdout);
    assert_eq!(recovered["existed"], true);
    assert_eq!(recovered["link"]["targetURL"], "https://example.com/a%20b");
}

#[tokio::test]
async fn self_loop_detection_stays_on_the_server() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": []})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": true,
            "reason": "Invalid targetURL: selfLoop"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let rejected = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://willc.pro/x",
        "--slug",
        "loop",
        "--idempotent",
    ]));
    assert_eq!(rejected.code, 3, "{}", rejected.stderr);
    let rejected = json_value(&rejected.stderr);
    assert_eq!(rejected["reason"], "Invalid targetURL: selfLoop");
    assert_eq!(rejected["status"], 400);
}

#[tokio::test]
async fn idempotent_create_recovers_from_a_lost_create() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(CountingJson {
            hits: AtomicUsize::new(0),
            first: json!({"links": []}),
            rest: json!({"links": [docs()]}),
        })
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "error": true,
            "reason": "Slug 'docs' is already in use."
        })))
        .mount(&server)
        .await;
    let recovered = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
        "--idempotent",
    ]));
    assert_eq!(recovered.code, 0, "{}", recovered.stderr);
    assert_eq!(json_value(&recovered.stdout)["existed"], true);
}

#[tokio::test]
async fn dry_run_and_local_validation_do_not_call_the_network() {
    let offline = "http://127.0.0.1:1";
    let dry = execute(authed(offline).args([
        "--dry-run",
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
    ]));
    assert_eq!(dry.code, 0, "{}", dry.stderr);
    assert_eq!(json_value(&dry.stdout)["request"]["method"], "POST");

    let reserved = execute(authed(offline).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "API",
    ]));
    assert_eq!(reserved.code, 3, "{}", reserved.stderr);
    assert_eq!(
        json_value(&reserved.stderr)["message"],
        "Invalid slug: reserved"
    );

    let usage = execute(authed(offline).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--idempotent",
    ]));
    assert_eq!(usage.code, 2, "{}", usage.stderr);
    assert_eq!(json_value(&usage.stderr)["code"], "usage");
}

#[tokio::test]
async fn delete_without_yes_does_not_delete() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [docs()]})))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let refused = execute(authed(&server.uri()).args(["--json", "delete", "docs"]));
    assert_eq!(refused.code, 2, "{}", refused.stderr);
    assert_eq!(json_value(&refused.stderr)["code"], "confirmation_required");
    assert!(server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .all(|request| request.method.as_str() != "DELETE"));

    let preview = execute(authed(&server.uri()).args(["--dry-run", "--json", "delete", "docs"]));
    assert_eq!(preview.code, 0, "{}", preview.stderr);
    let preview = json_value(&preview.stdout);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["deleted"], false);
}

#[tokio::test]
async fn quiet_plain_health_and_public_qr() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(201).set_body_json(docs()))
        .mount(&server)
        .await;
    let quiet = execute(authed(&server.uri()).args([
        "--quiet",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
    ]));
    assert_eq!(quiet.code, 0, "{}", quiet.stderr);
    assert_eq!(quiet.stdout, "https://willc.pro/docs\n");

    let plain = execute(authed(&server.uri()).args([
        "--output",
        "plain",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
    ]));
    assert_eq!(plain.code, 0, "{}", plain.stderr);
    assert!(plain.stdout.contains("shortURL=https://willc.pro/docs"));

    let table = execute(authed(&server.uri()).args([
        "--output",
        "table",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
    ]));
    assert_eq!(table.code, 0, "{}", table.stderr);
    assert!(table.stdout.contains("docs"));
    assert!(table.stderr.is_empty());

    Mock::given(method("GET"))
        .and(path("/health"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let health = execute(
        command()
            .env("WINKS_URL", server.uri())
            .args(["--json", "health"]),
    );
    assert_eq!(health.code, 0, "{}", health.stderr);
    let health_body = json_value(&health.stdout);
    assert_eq!(health_body["healthy"], true);
    assert_eq!(health_body["status"], 200);
    assert!(server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .any(|request| {
            request.url.path() == "/health" && request.headers.get("authorization").is_none()
        }));

    Mock::given(method("GET"))
        .and(path("/qr/docs"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<svg></svg>"))
        .mount(&server)
        .await;
    let qr = execute(
        command()
            .env("WINKS_URL", server.uri())
            .args(["--json", "qr", "docs"]),
    );
    assert_eq!(qr.code, 0, "{}", qr.stderr);
    assert_eq!(json_value(&qr.stdout)["svg"], "<svg></svg>");
}

struct FlakyHealth {
    hits: AtomicUsize,
}

impl Respond for FlakyHealth {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        if self.hits.fetch_add(1, Ordering::SeqCst) == 0 {
            ResponseTemplate::new(503)
                .set_body_json(json!({"error": true, "reason": "unavailable"}))
        } else {
            ResponseTemplate::new(200)
        }
    }
}

#[tokio::test]
async fn health_retries_then_succeeds_and_a_closed_port_is_a_network_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/health"))
        .respond_with(FlakyHealth {
            hits: AtomicUsize::new(0),
        })
        .mount(&server)
        .await;
    let health = execute(command().env("WINKS_URL", server.uri()).args([
        "--retries",
        "2",
        "--json",
        "health",
    ]));
    assert_eq!(health.code, 0, "{}", health.stderr);
    assert_eq!(server.received_requests().await.unwrap().len(), 2);

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let down = execute(command().args([
        "--timeout",
        "2",
        "--json",
        "--url",
        &format!("http://127.0.0.1:{port}"),
        "health",
    ]));
    assert_eq!(down.code, 7, "{}", down.stderr);
    assert_eq!(json_value(&down.stderr)["code"], "network");
}

#[test]
fn help_version_skill_completions_config_and_auth_status() {
    let help = execute(command().arg("--help"));
    assert_eq!(help.code, 0, "{}", help.stderr);
    assert!(help.stdout.contains("create"));
    assert!(help.stdout.contains("--json"));
    assert!(help.stdout.contains("--idempotent"));

    let version = execute(command().arg("--version"));
    assert_eq!(version.code, 0, "{}", version.stderr);
    let reported = version.stdout.trim();
    let core = reported
        .strip_prefix("winks ")
        .expect("version must name the winks binary");
    let semver = core.split('+').next().unwrap_or("");
    let parts: Vec<&str> = semver.split('.').collect();
    assert_eq!(
        parts.len(),
        3,
        "version must be MAJOR.MINOR.PATCH: {reported}"
    );
    assert!(
        parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())),
        "version must be numeric: {reported}"
    );

    let skill = execute(command().args(["--json", "skill"]));
    assert_eq!(skill.code, 0, "{}", skill.stderr);
    assert!(skill.stdout.starts_with("---\n"));
    assert!(skill.stdout.contains(&format!("version: \"{core}\"")));
    assert!(skill.stdout.contains(&format!("CLI version: {core}")));

    let completions = execute(command().args(["completions", "zsh"]));
    assert_eq!(completions.code, 0, "{}", completions.stderr);
    assert!(completions.stdout.contains("winks"));

    let usage = execute(command().args(["--json", "create"]));
    assert_eq!(usage.code, 2, "{}", usage.stderr);
    assert_eq!(json_value(&usage.stderr)["code"], "usage");

    let conflict = execute(command().args(["--json", "--quiet", "skill"]));
    assert_eq!(conflict.code, 2);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let set = execute(command().env("WINKS_CONFIG", &path).args([
        "--json",
        "config",
        "set",
        "url",
        "https://links.example/",
    ]));
    assert_eq!(set.code, 0, "{}", set.stderr);
    assert_eq!(json_value(&set.stdout)["url"], "https://links.example");

    let shown = execute(
        command()
            .env("WINKS_CONFIG", &path)
            .env("WINKS_TOKEN", TOKEN)
            .args(["--json", "config", "show"]),
    );
    assert_eq!(shown.code, 0, "{}", shown.stderr);
    let shown = json_value(&shown.stdout);
    assert_eq!(shown["url"], "https://links.example");
    assert_eq!(shown["url_source"], "config");
    assert_eq!(shown["token_present"], true);
    assert_eq!(shown["token_source"], "env");

    let unset = execute(
        command()
            .env("WINKS_CONFIG", &path)
            .args(["--json", "config", "unset", "url"]),
    );
    assert_eq!(unset.code, 0, "{}", unset.stderr);
    assert_eq!(json_value(&unset.stdout)["removed"], true);
    assert!(!path.exists());

    let status = execute(
        command()
            .env("WINKS_TOKEN", TOKEN)
            .args(["--json", "auth", "status"]),
    );
    assert_eq!(status.code, 0, "{}", status.stderr);
    let status = json_value(&status.stdout);
    assert_eq!(status["token_present"], true);
    assert_eq!(status["token_source"], "env");
    assert_eq!(status["keychain_disabled"], true);

    let mut login = command();
    login.args(["--token-stdin", "--json", "auth", "login"]);
    login.write_stdin(format!("{TOKEN}\n"));
    let login = execute(&mut login);
    assert_eq!(login.code, 9, "{}", login.stderr);
    assert_eq!(json_value(&login.stderr)["code"], "unavailable");

    let missing = execute(command().args(["--json", "get", "docs"]));
    assert_eq!(missing.code, 6, "{}", missing.stderr);
}

#[tokio::test]
async fn status_without_auth_does_not_present_the_token() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/health"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    Mock::given(method("HEAD"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;

    let status = execute(authed(&server.uri()).args(["--json", "status"]));
    assert_eq!(status.code, 0, "{}", status.stderr);
    let body = json_value(&status.stdout);
    assert_eq!(body["command"], "status");
    assert_eq!(body["healthy"], true);
    assert_eq!(body["status"], 200);
    assert_eq!(body["token_present"], true);
    assert!(body.get("authorized").is_none());
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(|request| {
        request.url.path() == "/health" && request.headers.get("authorization").is_none()
    }));
}

#[tokio::test]
async fn status_auth_proves_the_token_with_head_and_falls_back_to_get() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/health"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    Mock::given(method("HEAD"))
        .and(path("/api/links"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

    let proved = execute(authed(&server.uri()).args(["--json", "status", "--auth"]));
    assert_eq!(proved.code, 0, "{}", proved.stderr);
    let proved = json_value(&proved.stdout);
    assert_eq!(proved["healthy"], true);
    assert_eq!(proved["status"], 200);
    assert_eq!(proved["token_present"], true);
    assert_eq!(proved["token_source"], "env");
    assert_eq!(proved["authorized"], true);
    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.url.path() == "/api/links")
            .count(),
        1
    );
    assert!(requests
        .iter()
        .all(|request| { request.url.path() == "/health" || request.method.as_str() == "HEAD" }));

    let rejected_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/health"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&rejected_server)
        .await;
    Mock::given(method("HEAD"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": true,
            "reason": "Unauthorized"
        })))
        .expect(1)
        .mount(&rejected_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": []})))
        .expect(0)
        .mount(&rejected_server)
        .await;
    let rejected = execute(authed(&rejected_server.uri()).args(["--json", "status", "--auth"]));
    assert_eq!(rejected.code, 6, "{}", rejected.stderr);
    let rejected = json_value(&rejected.stderr);
    assert_eq!(rejected["code"], "unauthorized");
    assert_eq!(rejected["status"], 401);
    assert_eq!(rejected["message"], "HTTP 401");
    // HEAD has no body, so the server's JSON reason is not available.
    assert!(rejected.get("reason").is_none());
    assert_eq!(rejected["details"]["authorized"], false);
    assert_eq!(rejected["details"]["healthy"], true);

    let missing = execute(
        command()
            .env("WINKS_URL", rejected_server.uri())
            .args(["--json", "status", "--auth"]),
    );
    assert_eq!(missing.code, 6, "{}", missing.stderr);
    let missing = json_value(&missing.stderr);
    assert_eq!(missing["code"], "unauthorized");
    assert!(missing.get("status").is_none());
    assert_eq!(missing["details"]["token_present"], false);
    assert_eq!(missing["details"]["authorized"], false);

    let fallback = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/health"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&fallback)
        .await;
    Mock::given(method("HEAD"))
        .and(path("/api/links"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .respond_with(ResponseTemplate::new(405).set_body_string("method not allowed"))
        .expect(1)
        .mount(&fallback)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [docs()]})))
        .expect(1)
        .mount(&fallback)
        .await;
    let fell_back = execute(authed(&fallback.uri()).args(["--json", "status", "--auth"]));
    assert_eq!(fell_back.code, 0, "{}", fell_back.stderr);
    assert_eq!(json_value(&fell_back.stdout)["authorized"], true);
    let methods: Vec<_> = fallback
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.url.path() == "/api/links")
        .map(|request| request.method.to_string())
        .collect();
    assert_eq!(methods, vec!["HEAD".to_string(), "GET".to_string()]);
}

fn redirect_record(server: &MockServer) -> Value {
    let mut record = docs();
    record["shortURL"] = json!(format!("{}/docs", server.uri()));
    record
}

#[tokio::test]
async fn resolve_heads_the_public_short_url_without_a_click() {
    let server = MockServer::start().await;
    let record = redirect_record(&server);
    let short_url = record["shortURL"].as_str().unwrap().to_string();
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [record]})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/docs"))
        .respond_with(ResponseTemplate::new(500).set_body_string("click"))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("HEAD"))
        .and(path("/docs"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("Location", "https://example.com/docs"),
        )
        .expect(1)
        .mount(&server)
        .await;

    let resolved = execute(authed(&server.uri()).args(["--json", "resolve", "docs"]));
    assert_eq!(resolved.code, 0, "{}", resolved.stderr);
    let resolved = json_value(&resolved.stdout);
    assert_eq!(resolved["command"], "resolve");
    assert_eq!(resolved["dry_run"], false);
    assert_eq!(resolved["status"], 302);
    assert_eq!(resolved["location"], "https://example.com/docs");
    assert_eq!(resolved["link"]["slug"], "docs");
    assert_eq!(resolved["link"]["shortURL"], short_url);
    assert_eq!(resolved["link"]["clickCount"], 0);

    let requests = server.received_requests().await.unwrap();
    let heads: Vec<_> = requests
        .iter()
        .filter(|request| request.url.path() == "/docs")
        .collect();
    assert_eq!(heads.len(), 1);
    assert_eq!(heads[0].method.as_str(), "HEAD");
    assert!(heads[0].headers.get("authorization").is_none());
    assert!(requests
        .iter()
        .any(|request| request.url.path() == "/api/links" && request.method.as_str() == "GET"));

    let dry = execute(authed(&server.uri()).args(["--dry-run", "--json", "resolve", "docs"]));
    assert_eq!(dry.code, 0, "{}", dry.stderr);
    let dry = json_value(&dry.stdout);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["link"]["shortURL"], short_url);
    assert!(dry.get("status").is_none());
    assert!(dry.get("location").is_none());
    let heads_after_dry = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.method.as_str() == "HEAD")
        .count();
    assert_eq!(heads_after_dry, 1);
}

#[tokio::test]
async fn resolve_treats_a_non_302_or_missing_location_as_a_server_error() {
    let wrong_status = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"links": [redirect_record(&wrong_status)]})),
        )
        .mount(&wrong_status)
        .await;
    Mock::given(method("HEAD"))
        .and(path("/docs"))
        .respond_with(
            ResponseTemplate::new(200).insert_header("Location", "https://example.com/docs"),
        )
        .expect(1)
        .mount(&wrong_status)
        .await;
    Mock::given(method("GET"))
        .and(path("/docs"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&wrong_status)
        .await;
    let failed = execute(authed(&wrong_status.uri()).args(["--json", "resolve", "docs"]));
    assert_eq!(failed.code, 8, "{}", failed.stderr);
    assert!(failed.stdout.is_empty());
    let failed = json_value(&failed.stderr);
    assert_eq!(failed["code"], "server");
    assert_eq!(failed["status"], 200);
    assert_eq!(failed["details"]["status"], 200);
    assert_eq!(failed["details"]["location"], "https://example.com/docs");
    assert_eq!(failed["details"]["link"]["slug"], "docs");

    let missing_location = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"links": [redirect_record(&missing_location)]})),
        )
        .mount(&missing_location)
        .await;
    Mock::given(method("HEAD"))
        .and(path("/docs"))
        .respond_with(ResponseTemplate::new(302))
        .expect(1)
        .mount(&missing_location)
        .await;
    let missing = execute(authed(&missing_location.uri()).args(["--json", "resolve", "docs"]));
    assert_eq!(missing.code, 8, "{}", missing.stderr);
    let missing = json_value(&missing.stderr);
    assert_eq!(missing["code"], "server");
    assert_eq!(missing["status"], 302);
    assert_eq!(missing["details"]["status"], 302);
    assert!(missing["details"]["location"].is_null());
    assert_eq!(
        missing["details"]["link"]["targetURL"],
        "https://example.com/docs"
    );
}

#[tokio::test]
async fn reserved_slugs_fail_locally_and_send_no_request() {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    for slug in [
        "winks",
        "ASSETS",
        "sitemap.xml",
        "index.html",
        "icon-32.png",
        "icon-192.png",
        "icon-512.png",
        "og-image.png",
        "apple-touch-icon.png",
        "site.webmanifest",
        "favicon.svg",
        "og.png",
    ] {
        let rejected = execute(authed(&server.uri()).args([
            "--json",
            "create",
            "https://example.com/docs",
            "--slug",
            slug,
        ]));
        assert_eq!(rejected.code, 3, "{slug}: {}", rejected.stderr);
        let rejected = json_value(&rejected.stderr);
        assert_eq!(rejected["code"], "validation", "{slug}");
        assert_eq!(rejected["message"], "Invalid slug: reserved", "{slug}");
        assert!(rejected.get("status").is_none(), "{slug}");
    }
    assert!(
        server.received_requests().await.unwrap().is_empty(),
        "a reserved slug must not reach the server"
    );
}

const LINK_ID: &str = "550E8400-E29B-41D4-A716-446655440000";

fn patch_count(requests: &[wiremock::Request]) -> usize {
    requests
        .iter()
        .filter(|request| request.method.as_str() == "PATCH")
        .count()
}

struct StatusThenSuccess {
    hits: AtomicUsize,
    first_status: u16,
    success: Value,
}

impl Respond for StatusThenSuccess {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        if self.hits.fetch_add(1, Ordering::SeqCst) == 0 {
            ResponseTemplate::new(self.first_status)
                .set_body_json(json!({"error": true, "reason": "unavailable"}))
        } else {
            ResponseTemplate::new(200).set_body_json(self.success.clone())
        }
    }
}

struct DelayedThenSuccess {
    hits: AtomicUsize,
    success: Value,
}

impl Respond for DelayedThenSuccess {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        if self.hits.fetch_add(1, Ordering::SeqCst) == 0 {
            ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(3))
        } else {
            ResponseTemplate::new(200).set_body_json(self.success.clone())
        }
    }
}

async fn mount_link_lookup(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(docs()))
        .mount(server)
        .await;
}

#[tokio::test]
async fn update_retries_gateway_timeouts_and_leaves_post_and_delete_alone() {
    let updated = link(
        LINK_ID,
        "docs",
        "https://example.com/new",
        "2026-01-02T03:04:05Z",
        0,
    );
    for status in [502_u16, 503, 504] {
        let server = MockServer::start().await;
        mount_link_lookup(&server).await;
        Mock::given(method("PATCH"))
            .and(path(format!("/api/links/{LINK_ID}")))
            .and(body_json(json!({"targetURL": "https://example.com/new"})))
            .respond_with(StatusThenSuccess {
                hits: AtomicUsize::new(0),
                first_status: status,
                success: updated.clone(),
            })
            .mount(&server)
            .await;
        let run = execute(authed(&server.uri()).args([
            "--retries",
            "1",
            "--json",
            "update",
            LINK_ID,
            "https://example.com/new",
        ]));
        assert_eq!(run.code, 0, "HTTP {status}: {}", run.stderr);
        assert_eq!(
            json_value(&run.stdout)["link"]["targetURL"],
            "https://example.com/new"
        );
        let requests = server.received_requests().await.unwrap();
        assert_eq!(patch_count(&requests), 2, "HTTP {status}");
    }

    let timed_out = MockServer::start().await;
    mount_link_lookup(&timed_out).await;
    Mock::given(method("PATCH"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .respond_with(DelayedThenSuccess {
            hits: AtomicUsize::new(0),
            success: updated.clone(),
        })
        .mount(&timed_out)
        .await;
    let run = execute(authed(&timed_out.uri()).args([
        "--timeout",
        "1",
        "--retries",
        "1",
        "--json",
        "update",
        LINK_ID,
        "https://example.com/new",
    ]));
    assert_eq!(run.code, 0, "timeout: {}", run.stderr);
    assert_eq!(
        patch_count(&timed_out.received_requests().await.unwrap()),
        2
    );

    let once = MockServer::start().await;
    mount_link_lookup(&once).await;
    Mock::given(method("PATCH"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": true,
            "reason": "Something went wrong."
        })))
        .mount(&once)
        .await;
    let failed = execute(authed(&once.uri()).args([
        "--retries",
        "3",
        "--json",
        "update",
        LINK_ID,
        "https://example.com/new",
    ]));
    assert_eq!(failed.code, 8, "{}", failed.stderr);
    assert_eq!(json_value(&failed.stderr)["status"], 500);
    assert_eq!(
        patch_count(&once.received_requests().await.unwrap()),
        1,
        "HTTP 500 is not retried"
    );

    let create_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(502).set_body_json(json!({
            "error": true,
            "reason": "bad gateway"
        })))
        .mount(&create_server)
        .await;
    let created = execute(authed(&create_server.uri()).args([
        "--retries",
        "3",
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
    ]));
    assert_eq!(created.code, 8, "{}", created.stderr);
    let posts = create_server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.method.as_str() == "POST")
        .count();
    assert_eq!(posts, 1, "POST stays unretried");

    let delete_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [docs()]})))
        .mount(&delete_server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({
            "error": true,
            "reason": "unavailable"
        })))
        .mount(&delete_server)
        .await;
    let deleted = execute(authed(&delete_server.uri()).args([
        "--retries",
        "3",
        "--yes",
        "--json",
        "delete",
        "docs",
    ]));
    assert_eq!(deleted.code, 8, "{}", deleted.stderr);
    let deletes = delete_server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.method.as_str() == "DELETE")
        .count();
    assert_eq!(deletes, 1, "DELETE stays unretried");
}

#[tokio::test]
async fn terminal_qr_encodes_the_short_url_and_skips_the_server_svg() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "links": [docs()]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/qr/docs"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;

    let qr = execute(authed(&server.uri()).args(["--json", "qr", "docs", "--terminal"]));
    assert_eq!(qr.code, 0, "{}", qr.stderr);
    let body = json_value(&qr.stdout);
    assert_eq!(body["rendering"], "terminal");
    assert!(
        body.get("svg").is_none(),
        "terminal JSON must not carry the server SVG"
    );
    assert!(body.get("bytes").is_none());
    assert_eq!(body["link"]["shortURL"], "https://willc.pro/docs");
    let text = body["qr"].as_str().expect("qr text");
    assert_eq!(
        decode_terminal_qr(text),
        "https://willc.pro/docs",
        "unicode QR payload"
    );
    assert!(!text.contains(&server.uri()));

    let unauthed = execute(command().env("WINKS_URL", server.uri()).args([
        "--json",
        "qr",
        "docs",
        "--terminal",
    ]));
    assert_eq!(unauthed.code, 6, "{}", unauthed.stderr);
    assert_eq!(json_value(&unauthed.stderr)["code"], "unauthorized");

    let file = tempfile::NamedTempFile::new().unwrap();
    let both = execute(authed(&server.uri()).args([
        "--json",
        "qr",
        "docs",
        "--terminal",
        "-o",
        file.path().to_str().unwrap(),
    ]));
    assert_eq!(both.code, 2, "{}", both.stderr);
    assert_eq!(json_value(&both.stderr)["code"], "usage");
}

#[tokio::test]
async fn copy_uses_a_desktop_tool_and_refuses_a_missing_one_off_a_terminal() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "links": [docs()]
        })))
        .mount(&server)
        .await;

    let tools = tempfile::tempdir().unwrap();
    let sink = tools.path().join("copied.txt");
    install_clipboard_tool(tools.path(), &sink);

    let copied = execute(
        authed(&server.uri())
            .env("PATH", tools.path())
            .args(["--json", "copy", "docs"]),
    );
    assert_eq!(copied.code, 0, "{}", copied.stderr);
    let copied_body = json_value(&copied.stdout);
    assert_eq!(copied_body["copied"], true);
    assert_eq!(copied_body["osc52"], false);
    assert!(!copied.stdout.contains('\u{1b}'));
    assert!(!copied.stderr.contains('\u{1b}'));
    assert_eq!(fs::read_to_string(&sink).unwrap(), "https://willc.pro/docs");

    if cfg!(target_os = "linux") {
        let xclip_dir = tempfile::tempdir().unwrap();
        let xclip_sink = xclip_dir.path().join("copied.txt");
        install_named_tool(xclip_dir.path(), "xclip", &xclip_sink);
        let via_xclip = execute(
            authed(&server.uri())
                .env("PATH", xclip_dir.path())
                .args(["--json", "copy", "docs"]),
        );
        assert_eq!(via_xclip.code, 0, "{}", via_xclip.stderr);
        assert_eq!(
            fs::read_to_string(&xclip_sink).unwrap(),
            "https://willc.pro/docs"
        );
    }

    let empty = tempfile::tempdir().unwrap();
    let dry_run = execute(authed(&server.uri()).env("PATH", empty.path()).args([
        "--json",
        "--dry-run",
        "copy",
        "docs",
    ]));
    assert_eq!(dry_run.code, 0, "{}", dry_run.stderr);
    let dry_run = json_value(&dry_run.stdout);
    assert_eq!(dry_run["dry_run"], true);
    assert_eq!(dry_run["copied"], false);
    assert_eq!(dry_run["osc52"], false);

    let missing = execute(
        authed(&server.uri())
            .env("PATH", empty.path())
            .args(["--json", "copy", "docs"]),
    );
    assert_eq!(missing.code, 9, "{}", missing.stderr);
    let missing_body = json_value(&missing.stderr);
    assert_eq!(missing_body["code"], "unavailable");
    assert!(missing_body["message"]
        .as_str()
        .unwrap()
        .contains("link.shortURL"));
    assert!(missing.stdout.is_empty());
}

#[tokio::test]
async fn open_hands_the_short_url_to_the_opener_and_dry_run_never_runs_it() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "links": [docs()]
        })))
        .mount(&server)
        .await;

    let tools = tempfile::tempdir().unwrap();
    let sink = tools.path().join("opened.txt");
    install_opener(tools.path(), &sink);

    let opened = execute(
        authed(&server.uri())
            .env("PATH", tools.path())
            .args(["--json", "open", "docs"]),
    );
    assert_eq!(opened.code, 0, "{}", opened.stderr);
    let opened_body = json_value(&opened.stdout);
    assert_eq!(opened_body["command"], "open");
    assert_eq!(opened_body["dry_run"], false);
    assert_eq!(opened_body["opened"], true);
    assert_eq!(opened_body["link"]["shortURL"], "https://willc.pro/docs");
    let recorded = fs::read_to_string(&sink).unwrap();
    assert_eq!(
        recorded.lines().collect::<Vec<_>>(),
        ["https://willc.pro/docs"],
        "the opener must receive exactly the short URL as its single argument"
    );

    fs::remove_file(&sink).unwrap();
    let dry_run = execute(authed(&server.uri()).env("PATH", tools.path()).args([
        "--json",
        "--dry-run",
        "open",
        "docs",
    ]));
    assert_eq!(dry_run.code, 0, "{}", dry_run.stderr);
    let dry_run = json_value(&dry_run.stdout);
    assert_eq!(dry_run["dry_run"], true);
    assert_eq!(dry_run["opened"], false);
    assert_eq!(dry_run["link"]["shortURL"], "https://willc.pro/docs");
    assert!(!sink.exists(), "the opener ran during --dry-run");
}

fn install_clipboard_tool(dir: &Path, sink: &Path) {
    let name = if cfg!(target_os = "macos") {
        "pbcopy"
    } else if cfg!(target_os = "windows") {
        "clip"
    } else {
        "wl-copy"
    };
    install_named_tool(dir, name, sink);
}

fn install_opener(dir: &Path, sink: &Path) {
    let name = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "cmd"
    } else {
        "xdg-open"
    };
    install_named_arg_tool(dir, name, sink);
}

fn install_named_tool(dir: &Path, name: &str, sink: &Path) {
    let script = format!("#!/bin/sh\n/bin/cat > '{}'\n", sink.display());
    install_tool_script(dir, name, &script);
}

fn install_named_arg_tool(dir: &Path, name: &str, sink: &Path) {
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", sink.display());
    install_tool_script(dir, name, &script);
}

fn install_tool_script(dir: &Path, name: &str, script: &str) {
    let path = dir.join(name);
    fs::write(&path, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).unwrap();
    }
}

fn decode_terminal_qr(image: &str) -> String {
    let modules = modules_from_unicode(image);
    let zone = 4;
    assert!(
        modules.len() > zone * 2,
        "unicode QR is too small to include a four-module border"
    );
    let width = modules[0].len();
    assert!(modules.iter().all(|row| row.len() == width));
    for row in modules
        .iter()
        .take(zone)
        .chain(modules.iter().rev().take(zone))
    {
        assert!(row.iter().all(|dark| !dark), "quiet-zone row was not light");
    }
    for row in &modules {
        assert!(
            row.iter().take(zone).all(|dark| !dark)
                && row.iter().rev().take(zone).all(|dark| !dark),
            "quiet-zone column was not light"
        );
    }
    let inner = width - zone * 2;
    let grid = rqrr::SimpleGrid::from_func(inner, |x, y| modules[y + zone][x + zone]);
    let (meta, content) = rqrr::Grid::new(grid)
        .decode()
        .expect("unicode QR did not decode");
    assert_eq!(
        meta.ecc_level, 0,
        "medium error correction is format-info level 0"
    );
    content
}

fn write_import(contents: &str) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().expect("import file");
    std::io::Write::write_all(&mut file, contents.as_bytes()).expect("write import file");
    file
}

#[tokio::test]
async fn import_json_creates_new_rows_and_reuses_an_exact_slug() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [docs()]})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .and(body_json(json!({
            "targetURL": "https://example.com/alpha",
            "slug": "alpha"
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(link(
            "550E8400-E29B-41D4-A716-446655440010",
            "alpha",
            "https://example.com/alpha",
            "2026-01-03T00:00:00Z",
            0,
        )))
        .expect(1)
        .mount(&server)
        .await;
    let file = write_import(
        r#"{"links":[
            {"slug":"docs","targetURL":"https://example.com/docs","shortURL":"https://willc.pro/docs"},
            {"slug":"alpha","targetURL":"https://example.com/alpha"}
        ]}"#,
    );
    let imported =
        execute(authed(&server.uri()).args(["--json", "import", file.path().to_str().unwrap()]));
    assert_eq!(imported.code, 0, "{}", imported.stderr);
    let imported = json_value(&imported.stdout);
    assert_eq!(imported["command"], "import");
    assert_eq!(imported["created"], 1);
    assert_eq!(imported["existed"], 1);
    assert_eq!(imported["conflicts"], 0);
    assert_eq!(imported["rows"][0]["link"]["slug"], "docs");
    assert_eq!(imported["rows"][0]["existed"], true);
    assert_eq!(imported["rows"][1]["link"]["slug"], "alpha");
    assert!(imported["rows"][1].get("existed").is_none());
    assert!(server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .all(|request| request.method.as_str() != "DELETE"));
}

#[tokio::test]
async fn import_tsv_can_omit_the_slug() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": []})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .and(body_json(
            json!({"targetURL": "https://example.com/generated"}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(link(
            "550E8400-E29B-41D4-A716-446655440011",
            "abcd123",
            "https://example.com/generated",
            "2026-01-03T00:00:00Z",
            0,
        )))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .and(body_json(json!({
            "targetURL": "https://example.com/docs",
            "slug": "docs"
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(docs()))
        .expect(1)
        .mount(&server)
        .await;
    let file = write_import(
        "slug\ttargetURL\n\thttps://example.com/generated\ndocs\thttps://example.com/docs\n",
    );
    let imported =
        execute(authed(&server.uri()).args(["--json", "import", file.path().to_str().unwrap()]));
    assert_eq!(imported.code, 0, "{}", imported.stderr);
    let imported = json_value(&imported.stdout);
    assert_eq!(imported["created"], 2);
    assert_eq!(imported["rows"][0]["slug"], Value::Null);
    assert_eq!(imported["rows"][0]["link"]["slug"], "abcd123");
    assert_eq!(imported["rows"][1]["slug"], "docs");
}

#[tokio::test]
async fn plain_list_output_round_trips_into_import() {
    // Source server: the two links the plain export is taken from.
    let source = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "links": [
                docs(),
                link(
                    "550E8400-E29B-41D4-A716-446655440001",
                    "alpha",
                    "https://example.com/alpha",
                    "2026-01-03T00:00:00Z",
                    3,
                ),
            ]
        })))
        .mount(&source)
        .await;
    let listed = execute(authed(&source.uri()).args(["--output", "plain", "list"]));
    assert_eq!(listed.code, 0, "{}", listed.stderr);
    assert!(
        listed
            .stdout
            .starts_with("total=2\nreturned=2\nid\tslug\ttargetURL\t"),
        "{}",
        listed.stdout
    );

    // Destination server: empty, so every imported row is created.
    let dest = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": []})))
        .mount(&dest)
        .await;
    for (id, slug) in [
        ("550E8400-E29B-41D4-A716-446655440000", "docs"),
        ("550E8400-E29B-41D4-A716-446655440001", "alpha"),
    ] {
        Mock::given(method("POST"))
            .and(path("/api/links"))
            .and(body_json(json!({
                "targetURL": format!("https://example.com/{slug}"),
                "slug": slug
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(link(
                id,
                slug,
                &format!("https://example.com/{slug}"),
                "2026-01-04T00:00:00Z",
                0,
            )))
            .expect(1)
            .mount(&dest)
            .await;
    }
    let file = write_import(&listed.stdout);
    let imported =
        execute(authed(&dest.uri()).args(["--json", "import", file.path().to_str().unwrap()]));
    assert_eq!(imported.code, 0, "{}", imported.stderr);
    let imported = json_value(&imported.stdout);
    assert_eq!(imported["created"], 2);
    assert_eq!(imported["conflicts"], 0);
    // List order is the server's order (newest first), so compare as a set.
    let mut rows: Vec<(String, String)> = imported["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["slug"].as_str().unwrap().to_string(),
                row["targetURL"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    rows.sort();
    assert_eq!(
        rows,
        vec![
            ("alpha".to_string(), "https://example.com/alpha".to_string()),
            ("docs".to_string(), "https://example.com/docs".to_string()),
        ]
    );
}

#[tokio::test]
async fn import_conflict_continues_and_exits_5() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [docs()]})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(201).set_body_json(link(
            "550E8400-E29B-41D4-A716-446655440012",
            "made",
            "https://example.com/made",
            "2026-01-03T00:00:00Z",
            0,
        )))
        .mount(&server)
        .await;
    let file = write_import(
        "alpha\thttps://example.com/alpha\ndocs\thttps://example.com/else\nbeta\thttps://example.com/beta\n",
    );
    let imported =
        execute(authed(&server.uri()).args(["--json", "import", file.path().to_str().unwrap()]));
    assert_eq!(imported.code, 5, "{}", imported.stderr);
    assert!(imported.stderr.is_empty(), "{}", imported.stderr);
    let imported = json_value(&imported.stdout);
    assert_eq!(imported["ok"], false);
    assert_eq!(imported["created"], 2);
    assert_eq!(imported["existed"], 0);
    assert_eq!(imported["conflicts"], 1);
    assert_eq!(
        imported["rows"][1]["details"]["existing_target_url"],
        "https://example.com/docs"
    );
    assert_eq!(
        imported["rows"][1]["details"]["requested_target_url"],
        "https://example.com/else"
    );
    assert_eq!(
        imported["rows"][1]["details"]["existing_id"],
        "550E8400-E29B-41D4-A716-446655440000"
    );
    assert_eq!(
        imported["rows"][1]["details"]["existing_short_url"],
        "https://willc.pro/docs"
    );
    assert!(imported["rows"][1].get("link").is_none());
    let requests = server.received_requests().await.unwrap();
    let posts = requests
        .iter()
        .filter(|request| request.method.as_str() == "POST")
        .count();
    let deletes = requests
        .iter()
        .filter(|request| request.method.as_str() == "DELETE")
        .count();
    assert_eq!(posts, 2);
    assert_eq!(deletes, 0);
}

#[tokio::test]
async fn import_dry_run_prints_requests_and_does_not_post() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [docs()]})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let file = write_import("docs\thttps://example.com/docs\nalpha\thttps://example.com/alpha\n");
    let imported = execute(authed(&server.uri()).args([
        "--dry-run",
        "--json",
        "import",
        file.path().to_str().unwrap(),
    ]));
    assert_eq!(imported.code, 0, "{}", imported.stderr);
    let imported = json_value(&imported.stdout);
    assert_eq!(imported["dry_run"], true);
    assert_eq!(imported["created"], 0);
    assert_eq!(imported["existed"], 1);
    assert_eq!(imported["rows"][0]["link"]["slug"], "docs");
    assert_eq!(imported["rows"][1]["request"]["method"], "POST");
    assert_eq!(imported["rows"][1]["request"]["path"], "/api/links");
    assert_eq!(imported["rows"][1]["request"]["body"]["slug"], "alpha");
    assert!(imported["rows"][1].get("link").is_none());
}

#[tokio::test]
async fn import_rejects_a_bad_file_before_any_request() {
    let offline = "http://127.0.0.1:1";
    let bad = write_import("{");
    let rejected =
        execute(authed(offline).args(["--json", "import", bad.path().to_str().unwrap()]));
    assert_eq!(rejected.code, 3, "{}", rejected.stderr);
    assert!(json_value(&rejected.stderr)["message"]
        .as_str()
        .unwrap()
        .contains("JSON"));

    let reserved = write_import("api\thttps://example.com/docs\n");
    let rejected =
        execute(authed(offline).args(["--json", "import", reserved.path().to_str().unwrap()]));
    assert_eq!(rejected.code, 3, "{}", rejected.stderr);
    assert_eq!(
        json_value(&rejected.stderr)["message"],
        "Invalid slug: reserved"
    );

    let missing = execute(authed(offline).args(["--json", "import", "/no/such/import-file"]));
    assert_eq!(missing.code, 1, "{}", missing.stderr);
}

#[tokio::test]
async fn import_stops_when_a_row_is_not_a_conflict() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": []})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .and(body_json(json!({
            "targetURL": "https://example.com/alpha",
            "slug": "alpha"
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(link(
            "550E8400-E29B-41D4-A716-446655440013",
            "alpha",
            "https://example.com/alpha",
            "2026-01-03T00:00:00Z",
            0,
        )))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .and(body_json(json!({
            "targetURL": "https://example.com/beta",
            "slug": "beta"
        })))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": true,
            "reason": "Something went wrong."
        })))
        .expect(1)
        .mount(&server)
        .await;
    let file = write_import(
        "alpha\thttps://example.com/alpha\nbeta\thttps://example.com/beta\ngamma\thttps://example.com/gamma\n",
    );
    let failed =
        execute(authed(&server.uri()).args(["--json", "import", file.path().to_str().unwrap()]));
    assert_eq!(failed.code, 8, "{}", failed.stderr);
    assert!(failed.stdout.is_empty(), "{}", failed.stdout);
    assert_eq!(json_value(&failed.stderr)["details"]["index"], 1);
    let requests = server.received_requests().await.unwrap();
    let posts: Vec<String> = requests
        .iter()
        .filter(|request| request.method.as_str() == "POST")
        .map(|request| String::from_utf8(request.body.clone()).expect("post body"))
        .collect();
    assert_eq!(posts.len(), 2);
    assert!(posts.iter().all(|body| !body.contains("gamma")));
}

#[tokio::test]
async fn import_downloads_the_link_list_once_for_a_three_row_file() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [docs()]})))
        .mount(&server)
        .await;
    for (id, slug) in [
        ("550E8400-E29B-41D4-A716-446655440020", "alpha"),
        ("550E8400-E29B-41D4-A716-446655440021", "beta"),
    ] {
        Mock::given(method("POST"))
            .and(path("/api/links"))
            .and(body_json(json!({
                "targetURL": format!("https://example.com/{slug}"),
                "slug": slug
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(link(
                id,
                slug,
                &format!("https://example.com/{slug}"),
                "2026-01-03T00:00:00Z",
                0,
            )))
            .mount(&server)
            .await;
    }
    let file = write_import(
        "docs\thttps://example.com/docs\nalpha\thttps://example.com/alpha\nbeta\thttps://example.com/beta\n",
    );
    let imported =
        execute(authed(&server.uri()).args(["--json", "import", file.path().to_str().unwrap()]));
    assert_eq!(imported.code, 0, "{}", imported.stderr);
    let imported = json_value(&imported.stdout);
    assert_eq!(imported["created"], 2);
    assert_eq!(imported["existed"], 1);
    assert_eq!(imported["conflicts"], 0);
    assert_eq!(imported["rows"][0]["link"]["slug"], "docs");
    assert_eq!(imported["rows"][0]["existed"], true);
    let requests = server.received_requests().await.unwrap();
    let lists = requests
        .iter()
        .filter(|request| request.method.as_str() == "GET")
        .count();
    let posts = requests
        .iter()
        .filter(|request| request.method.as_str() == "POST")
        .count();
    assert_eq!(lists, 1, "one list download for the whole import");
    assert_eq!(posts, 2);
}

#[tokio::test]
async fn import_reuses_a_slug_created_earlier_in_the_same_file() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": []})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .and(body_json(json!({
            "targetURL": "https://example.com/alpha",
            "slug": "alpha"
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(link(
            "550E8400-E29B-41D4-A716-446655440022",
            "alpha",
            "https://example.com/alpha",
            "2026-01-03T00:00:00Z",
            0,
        )))
        .mount(&server)
        .await;
    let file = write_import("alpha\thttps://example.com/alpha\nalpha\thttps://example.com/alpha\n");
    let imported =
        execute(authed(&server.uri()).args(["--json", "import", file.path().to_str().unwrap()]));
    assert_eq!(imported.code, 0, "{}", imported.stderr);
    let imported = json_value(&imported.stdout);
    assert_eq!(imported["created"], 1);
    assert_eq!(imported["existed"], 1);
    assert_eq!(imported["conflicts"], 0);
    assert_eq!(imported["rows"][1]["existed"], true);
    assert_eq!(imported["rows"][1]["link"]["slug"], "alpha");
    let requests = server.received_requests().await.unwrap();
    let lists = requests
        .iter()
        .filter(|request| request.method.as_str() == "GET")
        .count();
    let posts = requests
        .iter()
        .filter(|request| request.method.as_str() == "POST")
        .count();
    assert_eq!(lists, 1, "one list download for the whole import");
    assert_eq!(posts, 1);
}

#[tokio::test]
async fn list_and_stats_honor_click_thresholds() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "links": [
                link("B", "beta", "https://example.com/b", "2026-01-03T00:00:00Z", 9),
                link("A", "alpha", "https://example.com/a", "2026-01-01T00:00:00Z", 1),
                link("C", "gamma", "https://other.test/a", "2026-01-02T00:00:00Z", 4),
            ]
        })))
        .mount(&server)
        .await;

    let listed = execute(authed(&server.uri()).args([
        "--json",
        "list",
        "--min-clicks",
        "4",
        "--max-clicks",
        "9",
        "--sort",
        "clicks",
        "--order",
        "desc",
        "--limit",
        "1",
    ]));
    assert_eq!(listed.code, 0, "{}", listed.stderr);
    let listed = json_value(&listed.stdout);
    assert_eq!(listed["total"], 2);
    assert_eq!(listed["returned"], 1);
    assert_eq!(listed["links"][0]["slug"], "beta");

    let exact = execute(authed(&server.uri()).args([
        "--json",
        "list",
        "--min-clicks",
        "4",
        "--max-clicks",
        "4",
    ]));
    assert_eq!(exact.code, 0, "{}", exact.stderr);
    let exact = json_value(&exact.stdout);
    assert_eq!(exact["total"], 1);
    assert_eq!(exact["links"][0]["slug"], "gamma");

    let capped = execute(authed(&server.uri()).args(["--json", "list", "--max-clicks", "4"]));
    assert_eq!(capped.code, 0, "{}", capped.stderr);
    let capped = json_value(&capped.stdout);
    assert_eq!(capped["total"], 2);
    assert_eq!(capped["links"][0]["slug"], "gamma");
    assert_eq!(capped["links"][1]["slug"], "alpha");

    let stats = execute(authed(&server.uri()).args([
        "--json",
        "stats",
        "--min-clicks",
        "4",
        "--sort",
        "clicks",
        "--limit",
        "1",
    ]));
    assert_eq!(stats.code, 0, "{}", stats.stderr);
    let stats = json_value(&stats.stdout);
    assert_eq!(stats["total_clicks"], 13);
    assert_eq!(stats["matched"], 2);
    assert_eq!(stats["returned"], 1);
    assert_eq!(stats["links"][0]["slug"], "beta");

    let ordered = execute(authed(&server.uri()).args(["--json", "stats", "--min-clicks", "4"]));
    assert_eq!(ordered.code, 0, "{}", ordered.stderr);
    let ordered = json_value(&ordered.stdout);
    assert_eq!(ordered["links"][0]["slug"], "beta");
    assert_eq!(ordered["links"][1]["slug"], "gamma");
    assert_eq!(ordered["total_clicks"], 13);
    assert_eq!(ordered["returned"], 2);

    let asc = execute(authed(&server.uri()).args(["--json", "stats", "--order", "asc"]));
    assert_eq!(asc.code, 0, "{}", asc.stderr);
    let asc = json_value(&asc.stdout);
    assert_eq!(asc["links"][0]["slug"], "alpha");
    assert_eq!(asc["links"][1]["slug"], "gamma");
    assert_eq!(asc["links"][2]["slug"], "beta");

    let one = execute(authed(&server.uri()).args([
        "--json",
        "stats",
        "alpha",
        "--min-clicks",
        "100",
        "--limit",
        "0",
    ]));
    assert_eq!(one.code, 0, "{}", one.stderr);
    let one = json_value(&one.stdout);
    assert_eq!(one["links"][0]["slug"], "alpha");
    assert_eq!(one["total_clicks"], 1);
    assert_eq!(one["matched"], 1);
    assert_eq!(one["returned"], 1);
}

#[tokio::test]
async fn inverted_click_range_makes_no_request() {
    let server = MockServer::start().await;
    let listed = execute(authed(&server.uri()).args([
        "--json",
        "list",
        "--min-clicks",
        "5",
        "--max-clicks",
        "1",
    ]));
    assert_eq!(listed.code, 3, "{}", listed.stderr);
    assert_eq!(json_value(&listed.stderr)["code"], "validation");
    assert!(listed.stdout.is_empty(), "{}", listed.stdout);
    assert!(server.received_requests().await.unwrap().is_empty());

    let stats = execute(authed(&server.uri()).args([
        "--json",
        "clicks",
        "beta",
        "--min-clicks",
        "9",
        "--max-clicks",
        "0",
    ]));
    assert_eq!(stats.code, 3, "{}", stats.stderr);
    assert_eq!(json_value(&stats.stderr)["code"], "validation");
    assert!(server.received_requests().await.unwrap().is_empty());
}

fn request_json(request: &wiremock::Request) -> Value {
    serde_json::from_slice(&request.body).unwrap_or(Value::Null)
}

fn count_method(requests: &[wiremock::Request], method_name: &str) -> usize {
    requests
        .iter()
        .filter(|request| request.method.as_str() == method_name)
        .count()
}

#[tokio::test]
async fn expires_at_is_validated_locally_and_create_then_patches_it() {
    let offline = "http://127.0.0.1:1";
    for bad in [
        "tomorrow",
        "2026-12-31T23:59:59.5Z",
        "2026-12-31t23:59:59Z",
        "2026-02-29T00:00:00Z",
        "",
    ] {
        let rejected = execute(authed(offline).args([
            "--json",
            "create",
            "https://example.com/docs",
            "--slug",
            "docs",
            "--expires",
            bad,
        ]));
        assert_eq!(rejected.code, 3, "{bad}: {}", rejected.stderr);
        assert_eq!(
            json_value(&rejected.stderr)["message"],
            "Invalid expiresAt.",
            "{bad}"
        );
        assert!(json_value(&rejected.stderr)["status"].is_null(), "{bad}");
        assert!(rejected.stdout.is_empty(), "{bad}: {}", rejected.stdout);
    }

    let dry = execute(authed(offline).args([
        "--dry-run",
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
        "--expires",
        "2026-12-31T23:59:59Z",
    ]));
    assert_eq!(dry.code, 0, "{}", dry.stderr);
    let dry = json_value(&dry.stdout);
    assert_eq!(dry["dry_run"], true);
    assert!(dry["link"].is_null());
    assert_eq!(dry["request"]["method"], "POST");
    assert_eq!(dry["request"]["path"], "/api/links");
    assert_eq!(
        dry["request"]["body"],
        json!({"targetURL": "https://example.com/docs", "slug": "docs"})
    );
    assert!(dry["request"]["body"].get("expiresAt").is_none());
    assert_eq!(dry["deadline"]["method"], "PATCH");
    assert_eq!(dry["deadline"]["path"], "/api/links/{id}");
    assert_eq!(
        dry["deadline"]["body"],
        json!({"expiresAt": "2026-12-31T23:59:59Z"})
    );

    let server = MockServer::start().await;
    let created = docs();
    let saved = {
        let mut link = docs();
        link["expiresAt"] = json!("2026-12-31T23:59:59Z");
        link["clickCount"] = json!(4);
        link
    };
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .and(body_json(json!({
            "targetURL": "https://example.com/docs",
            "slug": "docs"
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(created))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/links/550E8400-E29B-41D4-A716-446655440000"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .and(body_json(json!({"expiresAt": "2026-12-31T23:59:59+00:00"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(saved.clone()))
        .expect(1)
        .mount(&server)
        .await;
    let run = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
        "--expires",
        "2026-12-31T23:59:59+00:00",
    ]));
    assert_eq!(run.code, 0, "{}", run.stderr);
    let run = json_value(&run.stdout);
    assert_eq!(run["existed"], false);
    assert!(run.get("deadline").is_none());
    assert!(run.get("request").is_none());
    assert_eq!(run["link"]["expiresAt"], "2026-12-31T23:59:59Z");
    assert_eq!(run["link"]["clickCount"], 4);
    assert_eq!(run["link"]["targetURL"], "https://example.com/docs");

    let failed = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(201).set_body_json(docs()))
        .expect(1)
        .mount(&failed)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/links/550E8400-E29B-41D4-A716-446655440000"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": true,
            "reason": "Something went wrong."
        })))
        .expect(1)
        .mount(&failed)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&failed)
        .await;
    let broken = execute(authed(&failed.uri()).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
        "--expires",
        "2026-12-31T23:59:59Z",
    ]));
    assert_eq!(broken.code, 8, "{}", broken.stderr);
    assert!(broken.stdout.is_empty(), "{}", broken.stdout);
    let broken = json_value(&broken.stderr);
    assert_eq!(broken["status"], 500);
    assert_eq!(broken["reason"], "Something went wrong.");
    assert_eq!(
        broken["details"]["link"]["id"],
        "550E8400-E29B-41D4-A716-446655440000"
    );
    assert_eq!(broken["details"]["expiresAt"], "2026-12-31T23:59:59Z");
    assert!(broken["message"]
        .as_str()
        .unwrap()
        .contains("was not deleted"));
    let requests = failed.received_requests().await.unwrap();
    assert_eq!(count_method(&requests, "POST"), 1);
    assert_eq!(count_method(&requests, "PATCH"), 1);
    assert_eq!(count_method(&requests, "DELETE"), 0);

    let retry = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(201).set_body_json(docs()))
        .expect(1)
        .mount(&retry)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/links/550E8400-E29B-41D4-A716-446655440000"))
        .and(body_json(json!({"expiresAt": "2026-12-31T23:59:59Z"})))
        .respond_with(StatusThenSuccess {
            hits: AtomicUsize::new(0),
            first_status: 502,
            success: saved,
        })
        .mount(&retry)
        .await;
    let retried = execute(authed(&retry.uri()).args([
        "--retries",
        "1",
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
        "--expires",
        "2026-12-31T23:59:59Z",
    ]));
    assert_eq!(retried.code, 0, "{}", retried.stderr);
    assert_eq!(
        json_value(&retried.stdout)["link"]["expiresAt"],
        "2026-12-31T23:59:59Z"
    );
    let requests = retry.received_requests().await.unwrap();
    assert_eq!(count_method(&requests, "POST"), 1);
    assert_eq!(count_method(&requests, "PATCH"), 2);
}

#[tokio::test]
async fn idempotent_create_patches_expires_at_only_when_the_destination_matches() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [docs()]})))
        .mount(&server)
        .await;
    let dry = execute(authed(&server.uri()).args([
        "--dry-run",
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
        "--idempotent",
        "--expires",
        "2026-06-01T12:00:00-07:00",
    ]));
    assert_eq!(dry.code, 0, "{}", dry.stderr);
    let dry = json_value(&dry.stdout);
    assert_eq!(dry["existed"], true);
    assert_eq!(dry["link"]["id"], "550E8400-E29B-41D4-A716-446655440000");
    assert!(dry.get("request").is_none());
    assert_eq!(
        dry["deadline"]["path"],
        "/api/links/550E8400-E29B-41D4-A716-446655440000"
    );
    assert_eq!(
        dry["deadline"]["body"],
        json!({"expiresAt": "2026-06-01T12:00:00-07:00"})
    );
    assert!(server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .all(|request| request.method.as_str() == "GET"));

    let mut saved = docs();
    saved["expiresAt"] = json!("2026-06-01T19:00:00Z");
    Mock::given(method("PATCH"))
        .and(path("/api/links/550E8400-E29B-41D4-A716-446655440000"))
        .and(body_json(json!({"expiresAt": "2026-06-01T12:00:00-07:00"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(saved))
        .expect(1)
        .mount(&server)
        .await;
    let run = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/docs",
        "--slug",
        "docs",
        "--idempotent",
        "--expires",
        "2026-06-01T12:00:00-07:00",
    ]));
    assert_eq!(run.code, 0, "{}", run.stderr);
    let run = json_value(&run.stdout);
    assert_eq!(run["existed"], true);
    assert_eq!(run["link"]["expiresAt"], "2026-06-01T19:00:00Z");
    assert_eq!(run["link"]["clickCount"], 0);
    let requests = server.received_requests().await.unwrap();
    assert_eq!(count_method(&requests, "POST"), 0);
    assert_eq!(count_method(&requests, "PATCH"), 1);

    let mismatch = execute(authed(&server.uri()).args([
        "--json",
        "create",
        "https://example.com/other",
        "--slug",
        "docs",
        "--idempotent",
        "--expires",
        "2026-06-01T12:00:00Z",
    ]));
    assert_eq!(mismatch.code, 5, "{}", mismatch.stderr);
    assert_eq!(
        json_value(&mismatch.stderr)["details"]["existing_target_url"],
        "https://example.com/docs"
    );
    assert_eq!(
        count_method(&server.received_requests().await.unwrap(), "PATCH"),
        1,
        "a destination conflict must not change the deadline"
    );
}

#[tokio::test]
async fn list_shows_the_expires_at_field_the_server_returns() {
    let server = MockServer::start().await;
    let mut dated = link(
        "A",
        "alpha",
        "https://example.com/a",
        "2026-01-01T00:00:00Z",
        1,
    );
    dated["expiresAt"] = json!("2026-06-01T00:00:00Z");
    let open = link(
        "B",
        "beta",
        "https://example.com/b",
        "2026-01-03T00:00:00Z",
        2,
    );
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "links": [open, dated]
        })))
        .mount(&server)
        .await;
    let listed = execute(authed(&server.uri()).args(["--json", "list", "--sort", "slug"]));
    assert_eq!(listed.code, 0, "{}", listed.stderr);
    let listed = json_value(&listed.stdout);
    assert_eq!(listed["links"][0]["slug"], "alpha");
    assert_eq!(listed["links"][0]["expiresAt"], "2026-06-01T00:00:00Z");
    assert!(listed["links"][1]["expiresAt"].is_null());

    let plain =
        execute(authed(&server.uri()).args(["--output", "plain", "list", "--sort", "slug"]));
    assert_eq!(plain.code, 0, "{}", plain.stderr);
    assert!(plain
        .stdout
        .contains("id\tslug\ttargetURL\tshortURL\tcreatedAt\tclickCount\texpiresAt\n"));
    assert!(plain.stdout.contains("2026-06-01T00:00:00Z"));

    let table =
        execute(authed(&server.uri()).args(["--output", "table", "list", "--sort", "slug"]));
    assert_eq!(table.code, 0, "{}", table.stderr);
    assert!(table.stdout.contains("Expires"));
    assert!(table.stdout.contains("2026-06-01T00:00:00Z"));
}

#[tokio::test]
async fn update_sets_or_clears_expires_at_without_rewriting_the_destination() {
    let server = MockServer::start().await;
    mount_link_lookup(&server).await;
    let mut saved = docs();
    saved["expiresAt"] = json!("2026-12-31T23:59:59Z");
    saved["clickCount"] = json!(7);
    Mock::given(method("PATCH"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .and(body_json(json!({"expiresAt": "2026-12-31T23:59:59Z"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(saved))
        .expect(1)
        .mount(&server)
        .await;
    let set = execute(authed(&server.uri()).args([
        "--json",
        "update",
        "550e8400-e29b-41d4-a716-446655440000",
        "--expires",
        "2026-12-31T23:59:59Z",
    ]));
    assert_eq!(set.code, 0, "{}", set.stderr);
    let set = json_value(&set.stdout);
    assert_eq!(set["link"]["expiresAt"], "2026-12-31T23:59:59Z");
    assert_eq!(set["link"]["targetURL"], "https://example.com/docs");
    assert_eq!(set["link"]["clickCount"], 7);
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(|request| {
        request.method.as_str() != "PATCH" || request_json(request).get("targetURL").is_none()
    }));

    let dry_server = MockServer::start().await;
    mount_link_lookup(&dry_server).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&dry_server)
        .await;
    let dry = execute(authed(&dry_server.uri()).args([
        "--dry-run",
        "--json",
        "edit",
        LINK_ID,
        "https://example.com/new",
        "--expires",
        "2026-01-02T03:04:05Z",
    ]));
    assert_eq!(dry.code, 0, "{}", dry.stderr);
    let dry = json_value(&dry.stdout);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["link"]["targetURL"], "https://example.com/docs");
    assert_eq!(
        dry["request"]["body"],
        json!({
            "targetURL": "https://example.com/new",
            "expiresAt": "2026-01-02T03:04:05Z"
        })
    );
    assert_eq!(
        count_method(&dry_server.received_requests().await.unwrap(), "PATCH"),
        0
    );

    let cleared_server = MockServer::start().await;
    mount_link_lookup(&cleared_server).await;
    let mut cleared = docs();
    cleared["targetURL"] = json!("https://example.com/new");
    cleared["expiresAt"] = Value::Null;
    Mock::given(method("PATCH"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .and(body_json(json!({
            "targetURL": "https://example.com/new",
            "expiresAt": null
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(cleared))
        .expect(1)
        .mount(&cleared_server)
        .await;
    let clear = execute(authed(&cleared_server.uri()).args([
        "--json",
        "update",
        LINK_ID,
        "https://example.com/new",
        "--clear-expires",
    ]));
    assert_eq!(clear.code, 0, "{}", clear.stderr);
    assert!(json_value(&clear.stdout)["link"]["expiresAt"].is_null());

    let usage = execute(authed(&server.uri()).args(["--json", "update", LINK_ID]));
    assert_eq!(usage.code, 2, "{}", usage.stderr);
    assert_eq!(json_value(&usage.stderr)["code"], "usage");

    let bad = execute(authed(&server.uri()).args([
        "--json",
        "update",
        LINK_ID,
        "--expires",
        "2026-12-31T23:59:59.000Z",
    ]));
    assert_eq!(bad.code, 3, "{}", bad.stderr);
    assert_eq!(json_value(&bad.stderr)["message"], "Invalid expiresAt.");
    assert_eq!(
        count_method(&server.received_requests().await.unwrap(), "PATCH"),
        1,
        "a bad deadline does not send another PATCH"
    );
}

#[tokio::test]
async fn update_renames_the_slug_in_place_without_resetting_clicks() {
    let current = link(
        LINK_ID,
        "docs",
        "https://example.com/docs",
        "2026-01-02T03:04:05Z",
        7,
    );

    // Rename only, addressed by id: one PATCH carrying just the new slug.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(current.clone()))
        .mount(&server)
        .await;
    let renamed = link(
        LINK_ID,
        "handbook",
        "https://example.com/docs",
        "2026-01-02T03:04:05Z",
        7,
    );
    Mock::given(method("PATCH"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .and(body_json(json!({"slug": "handbook"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(renamed))
        .expect(1)
        .mount(&server)
        .await;
    let run =
        execute(authed(&server.uri()).args(["--json", "update", LINK_ID, "--slug", "handbook"]));
    assert_eq!(run.code, 0, "{}", run.stderr);
    let run = json_value(&run.stdout);
    assert_eq!(run["link"]["slug"], "handbook");
    assert_eq!(run["link"]["shortURL"], "https://willc.pro/handbook");
    assert_eq!(run["link"]["id"], LINK_ID);
    assert_eq!(run["link"]["clickCount"], 7);
    assert_eq!(run["link"]["createdAt"], "2026-01-02T03:04:05Z");

    // Rename plus a new destination in a single PATCH, addressed by slug.
    let combined = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"links": [current.clone()]})))
        .mount(&combined)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .and(body_json(json!({
            "targetURL": "https://example.com/handbook",
            "slug": "handbook"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(link(
            LINK_ID,
            "handbook",
            "https://example.com/handbook",
            "2026-01-02T03:04:05Z",
            7,
        )))
        .expect(1)
        .mount(&combined)
        .await;
    let run = execute(authed(&combined.uri()).args([
        "--json",
        "update",
        "docs",
        "https://example.com/handbook",
        "--slug",
        "handbook",
    ]));
    assert_eq!(run.code, 0, "{}", run.stderr);
    let run = json_value(&run.stdout);
    assert_eq!(run["link"]["slug"], "handbook");
    assert_eq!(run["link"]["targetURL"], "https://example.com/handbook");
    assert_eq!(run["link"]["clickCount"], 7);
    assert_eq!(
        count_method(&combined.received_requests().await.unwrap(), "PATCH"),
        1
    );

    // Dry run shows the PATCH it would send and sends none.
    let dry_server = MockServer::start().await;
    mount_link_lookup(&dry_server).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&dry_server)
        .await;
    let dry = execute(authed(&dry_server.uri()).args([
        "--dry-run",
        "--json",
        "update",
        LINK_ID,
        "--slug",
        "handbook",
    ]));
    assert_eq!(dry.code, 0, "{}", dry.stderr);
    let dry = json_value(&dry.stdout);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["link"]["slug"], "docs");
    assert_eq!(dry["request"]["body"], json!({"slug": "handbook"}));
    assert_eq!(
        count_method(&dry_server.received_requests().await.unwrap(), "PATCH"),
        0
    );

    // A slug already in use is the usual conflict, with details.slug set.
    let conflict_server = MockServer::start().await;
    mount_link_lookup(&conflict_server).await;
    Mock::given(method("PATCH"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "error": true,
            "reason": "Slug 'taken' is already in use."
        })))
        .mount(&conflict_server)
        .await;
    let conflict = execute(
        authed(&conflict_server.uri()).args(["--json", "update", LINK_ID, "--slug", "taken"]),
    );
    assert_eq!(conflict.code, 5, "{}", conflict.stderr);
    let conflict = json_value(&conflict.stderr);
    assert_eq!(conflict["code"], "conflict");
    assert_eq!(conflict["details"]["slug"], "taken");

    // An older server that ignores `slug` in PATCH returns the old slug;
    // the CLI must fail rather than claim the rename happened.
    let old_server = MockServer::start().await;
    mount_link_lookup(&old_server).await;
    Mock::given(method("PATCH"))
        .and(path(format!("/api/links/{LINK_ID}")))
        .and(body_json(json!({
            "targetURL": "https://example.com/handbook",
            "slug": "handbook"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(link(
            LINK_ID,
            "docs",
            "https://example.com/handbook",
            "2026-01-02T03:04:05Z",
            7,
        )))
        .mount(&old_server)
        .await;
    let ignored = execute(authed(&old_server.uri()).args([
        "--json",
        "update",
        LINK_ID,
        "https://example.com/handbook",
        "--slug",
        "handbook",
    ]));
    assert_eq!(ignored.code, 8, "{}", ignored.stderr);
    let ignored = json_value(&ignored.stderr);
    assert_eq!(ignored["code"], "server");
    assert!(
        ignored["message"]
            .as_str()
            .unwrap()
            .contains("did not rename the slug"),
        "{}",
        ignored["message"]
    );
    assert_eq!(ignored["details"]["slug"], "docs");
    assert_eq!(ignored["details"]["requested_slug"], "handbook");
    assert_eq!(ignored["details"]["link"]["slug"], "docs");

    // The new slug gets create's local check before any request, including
    // the reserved list ahead of the character rules.
    let local = MockServer::start().await;
    for (slug, message) in [
        ("admin", "Invalid slug: reserved"),
        ("sitemap.xml", "Invalid slug: reserved"),
        ("bad-slug", "Invalid slug: invalidCharacters"),
    ] {
        let rejected =
            execute(authed(&local.uri()).args(["--json", "update", LINK_ID, "--slug", slug]));
        assert_eq!(rejected.code, 3, "{slug}: {}", rejected.stderr);
        let rejected = json_value(&rejected.stderr);
        assert_eq!(rejected["code"], "validation", "{slug}");
        assert_eq!(rejected["message"], message, "{slug}");
    }
    let usage = execute(authed(&local.uri()).args(["--json", "update", LINK_ID]));
    assert_eq!(usage.code, 2, "{}", usage.stderr);
    assert!(
        json_value(&usage.stderr)["message"]
            .as_str()
            .unwrap()
            .contains("--slug"),
        "{}",
        usage.stderr
    );
    assert!(
        local.received_requests().await.unwrap().is_empty(),
        "a locally rejected rename must not reach the server"
    );
}

fn modules_from_unicode(image: &str) -> Vec<Vec<bool>> {
    let lines: Vec<&str> = image.lines().filter(|line| !line.is_empty()).collect();
    let mut rows = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let last = index + 1 == lines.len();
        let mut top = Vec::new();
        let mut bottom = Vec::new();
        for symbol in line.chars() {
            let (upper, lower) = match symbol {
                ' ' => (false, false),
                '\u{2584}' => (false, true),
                '\u{2580}' => (true, false),
                '\u{2588}' => (true, true),
                other => panic!("unexpected QR symbol {other:?}"),
            };
            top.push(upper);
            if !last {
                bottom.push(lower);
            }
        }
        rows.push(top);
        if !last {
            rows.push(bottom);
        }
    }
    rows
}

macro_rules! activity {
    ($($args:tt)*) => {{
        let now: chrono::DateTime<chrono::Utc> = std::time::SystemTime::now().into();
        eprintln!("[{}] {}", now.format("%Y-%m-%d %H:%M:%S UTC"), format_args!($($args)*));
    }};
}

mod assessment;
mod audit;
mod codex;
mod db;
mod dictionary;
mod docs;
mod english;
mod import;
mod issues;
mod learning;
mod mcp;
mod queue;
mod repaso;
mod trace;
mod verbs;
mod verification;

use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header::CACHE_CONTROL},
    response::Html,
    routing::{get, post},
};
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{Value, json};
use std::hash::{DefaultHasher, Hash, Hasher};
use tower_http::services::ServeDir;

#[derive(Clone)]
struct Store(String);
impl Store {
    fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn =
            Connection::open_with_flags(&self.0, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        f(&conn)
    }
    fn write<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut conn = db::open(&self.0)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = f(&tx)?;
        tx.commit()?;
        Ok(value)
    }
    fn insert(&self, entries: &[db::Entry]) -> Result<Value> {
        self.write(|db| {
            let ids = entries
                .iter()
                .map(|e| db::add(db, e))
                .collect::<Result<Vec<_>>>()?;
            learning::refresh(db)?;
            Ok(json!({"ids":ids}))
        })
    }
}
type Response = Result<Json<Value>, (StatusCode, String)>;
fn respond(data: Result<Value>) -> Response {
    data.map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}
async fn log_request(
    path: axum::extract::MatchedPath,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let start = std::time::Instant::now();
    let method = req.method().clone();
    let response = next.run(req).await;
    if method == axum::http::Method::POST {
        activity!(
            "{} {} · {} · {} ms",
            method,
            path.as_str(),
            response.status(),
            start.elapsed().as_millis()
        );
    }
    response
}
async fn search(State(store): State<Store>, Query(q): Query<db::Search>) -> Response {
    respond(store.read(|c| db::search(c, q)))
}
async fn english_search(State(store): State<Store>, Query(q): Query<db::Search>) -> Response {
    respond(store.read(|c| english::search(c, q)))
}
async fn english_detail(State(store): State<Store>, Path(id): Path<i64>) -> Response {
    respond(store.read(|c| english::detail(c, id)))
}
async fn library(State(store): State<Store>, Query(q): Query<db::Search>) -> Response {
    respond(store.read(|c| db::library(c, q)))
}
async fn detail(State(store): State<Store>, Path(id): Path<i64>) -> Response {
    respond(store.read(|c| db::detail(c, id)))
}
async fn edit_issue(
    State(store): State<Store>,
    Path(id): Path<i64>,
    Json(edit): Json<issues::Edit>,
) -> Response {
    respond(store.write(|db| issues::edit(db, id, edit)))
}
async fn assess(State(store): State<Store>, Json(req): Json<assessment::Request>) -> Response {
    respond(assessment::schedule(&store, req))
}
async fn review(State(store): State<Store>, Json(input): Json<learning::Review>) -> Response {
    respond(store.write(|db| learning::edit(db, input)))
}
async fn insert(State(store): State<Store>, Json(e): Json<db::Entry>) -> Response {
    let Json(result) = respond(store.insert(&[e]))?;
    activity!("Saved entry #{}", result["ids"][0]);
    Ok(Json(result))
}
fn build_label(commit: Option<&str>) -> &str {
    commit
        .filter(|sha| sha.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|sha| sha.get(..6))
        .unwrap_or("local")
}

// Use one revision for the page and its assets.
fn web_page(dir: &str, build: &str) -> Result<(String, String)> {
    let html = std::fs::read_to_string(format!("{dir}/web/index.html"))?
        .replace(
            "{{repaso}}",
            &std::fs::read_to_string(format!("{dir}/web/repaso.html"))?,
        )
        .replace("{{build}}", build);
    let mut hash = DefaultHasher::new();
    html.hash(&mut hash);
    for name in [
        "app.js",
        "ambiguous.js",
        "learning.js",
        "style.css",
        "repaso.js",
        "repaso.css",
    ] {
        std::fs::read(format!("{dir}/web/{name}"))?.hash(&mut hash);
    }
    let revision = format!("{:016x}", hash.finish());
    Ok((html.replace("{{revision}}", &revision), revision))
}

#[tokio::main]
async fn main() -> Result<()> {
    let dir = env!("CARGO_MANIFEST_DIR");
    let path = std::env::var("BASE_DB").unwrap_or_else(|_| format!("{dir}/data/base.sqlite"));
    let mode = std::env::args().nth(1);
    if mode.as_deref() == Some("resolve-ambiguities") {
        return repaso::resolve::cli(Store(path), std::env::args().skip(2)).await;
    }
    if mode.as_deref() == Some("rate") {
        return assessment::cli(&path).await;
    }
    if mode.as_deref() == Some("schema") {
        let name = std::env::args().nth(2).unwrap_or_else(|| "import".into());
        let schema = match assessment::contract(&name) {
            Ok((_, schema)) => schema,
            Err(_) => codex::Question::named(&name)?.schema(),
        };
        anyhow::ensure!(
            std::env::args().nth(3).is_none(),
            "Usage: base schema [FUNCTION]"
        );
        println!("{}", serde_json::to_string_pretty(&schema)?);
        return Ok(());
    }
    if mode.as_deref() == Some("ask") {
        return queue::ask(Store(path), std::env::args().skip(2)).await;
    }
    if let Some(name @ ("audit" | "repair")) = mode.as_deref() {
        return audit::run(Store(path), name, std::env::args().skip(2).collect()).await;
    }
    if mode.as_deref() == Some("mcp-read") {
        return mcp::serve(Store(path), true).await;
    }
    if let Some(parent) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(parent)?;
    }
    db::init(&path)?;
    let store = Store(path);
    if mode.as_deref() == Some("mcp") {
        return mcp::serve(store, false).await;
    }
    let configured = std::env::var("BASE_MODEL").is_ok() && std::env::var("BASE_CHAT_URL").is_ok();
    let codex = codex::binary().is_some();
    let root = std::env::var("BASE_ROOT").unwrap_or_else(|_| dir.to_owned());
    let release = std::env::var("BASE_RELEASE").ok();
    let practice = std::env::var("BASE_START_MODE").as_deref() == Ok("repaso");
    let deployed = practice && release.as_ref().is_some_and(|r| !r.is_empty());
    let build = build_label(release.as_deref().or(option_env!("BASE_BUILD_COMMIT")));
    let (html, revision) = web_page(&root, build)?;
    let index = get(move || async move { ([(CACHE_CONTROL, "no-store")], Html(html)) });
    let app = Router::new()
        .merge(docs::routes(build))
        .merge(repaso::routes(store.clone()))
        .route("/", index.clone())
        .route("/index.html", index)
        .route("/api/search", get(search))
        .route("/api/english", get(english_search))
        .route("/api/english/{id}", get(english_detail))
        .route("/api/library", get(library))
        .route("/api/entries/{id}", get(detail))
        .route("/api/entries", post(insert))
        .route("/api/entries/{id}/issues", post(edit_issue))
        .route("/api/review", post(review))
        .route("/api/assess", post(assess))
        .route("/api/import", post(queue::submit))
        .route("/api/imports", get(queue::list))
        .route("/api/imports/{id}/retry", post(queue::retry))
        .route(
            "/api/config",
            get(move || async move {
                (
                    [(CACHE_CONTROL, "no-store")],
                    Json(json!({"model":configured,"codex":codex,"revision":revision,
                        "release":release,"practice":practice})),
                )
            }),
        )
        .route_layer(axum::middleware::from_fn(log_request))
        .fallback_service(ServeDir::new(format!("{root}/web")))
        .with_state(store.clone());
    let port = std::env::var("BASE_PORT").unwrap_or_else(|_| "4317".into());
    let listener = tokio::net::TcpListener::bind(format!("127.0.0.1:{port}")).await?;
    queue::start(store.clone())?;
    if deployed {
        repaso::resolve::start(store.clone());
    }
    assessment::start(store);
    activity!(
        "Base is running at http://{} · import worker ready",
        listener.local_addr()?
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate()).expect("SIGTERM handler");
        tokio::select! {
            _ = terminate.recv() => {},
            _ = tokio::signal::ctrl_c() => {},
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    activity!("Stopping Base. Unfinished imports will restart on startup.");
}

#[cfg(test)]
mod tests;

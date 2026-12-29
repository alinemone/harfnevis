//! The web app, its API, and OpenAI-compatible endpoints.

use std::convert::Infallible;
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use axum::body::{Body, Bytes};
use axum::extract::multipart::{Field, Multipart};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_stream::wrappers::{BroadcastStream, UnboundedReceiverStream};
use tokio_stream::{Stream, StreamExt};
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::app::{App, Keep, Settings};
use crate::audio::{AudioReader, EXTENSIONS, known_extension, level};
use crate::engine::{available, model_named};
use crate::text::{Word, corrected, export, join_words, plain, segments, srt, vtt};

const GB: usize = 1 << 30;
const COOKIE: &str = "harfnevis";
/// Any model name is accepted; these are listed for programs that only offer what /v1/models names.
const MODEL_NAMES: [&str; 4] = ["whisper-1", "gpt-4o-transcribe", "gpt-4o-mini-transcribe", "harfnevis"];

#[derive(rust_embed::RustEmbed)]
#[folder = "ui"]
struct Ui;

pub struct Config {
    pub addr: SocketAddr,
    /// Needed by everyone who connects. Without it only this computer (and its containers) may.
    pub key: Option<String>,
    /// Set by the desktop app, whose web view may have no access to the microphone.
    pub microphone: Option<Microphone>,
}

pub type Microphone = Arc<dyn Fn() -> Result<Capture> + Send + Sync>;

/// Audio of a microphone, until `stop` is called.
pub struct Capture {
    pub chunks: std::sync::mpsc::Receiver<Vec<f32>>,
    pub stop: Box<dyn FnOnce() + Send>,
}

struct Shared {
    app: Arc<App>,
    config: Config,
}

type S = State<Arc<Shared>>;

/// An error as OpenAI's API writes it; the web app reads the same shape.
struct Fail(StatusCode, String);

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        let kind = if self.0.is_server_error() { "server_error" } else { "invalid_request_error" };
        (self.0, Json(json!({"error": {"message": self.1, "type": kind, "param": null, "code": null}}))).into_response()
    }
}

impl From<anyhow::Error> for Fail {
    fn from(e: anyhow::Error) -> Fail {
        Fail(StatusCode::BAD_REQUEST, format!("{e:#}"))
    }
}

type Reply<T> = Result<T, Fail>;

fn not_found() -> Fail {
    Fail(StatusCode::NOT_FOUND, "not found".into())
}

/// Runs blocking work (recognition, disk) off the server's threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Reply<T> {
    match tokio::task::spawn_blocking(f).await {
        Ok(r) => Ok(r?),
        Err(e) => Err(Fail(StatusCode::INTERNAL_SERVER_ERROR, format!("internal error: {e}"))),
    }
}

pub fn router(app: Arc<App>, config: Config) -> Router {
    let shared = Arc::new(Shared { app, config });
    let private = Router::new()
        .route("/api/state", get(state))
        .route("/api/settings", put(set_settings))
        .route("/api/events", get(events))
        .route("/api/desktop/{command}", post(desktop_command))
        .route("/api/items", get(items).post(upload))
        .route("/api/items/{id}", get(one_item).patch(rename).delete(delete_item))
        .route("/api/items/{id}/segments/{n}", patch(edit_segment))
        .route("/api/items/{id}/text", put(edit_text))
        .route("/api/items/{id}/media", get(media))
        .route("/api/items/{id}/export/{format}", get(export_item))
        .route("/api/items/{id}/retry", post(retry))
        .route("/api/search", get(search))
        .route("/api/models/{id}", post(install_model).merge(delete(remove_model)))
        .route("/live", get(live))
        .route("/v1/models", get(openai_models))
        .route("/v1/audio/transcriptions", post(transcriptions))
        .route("/v1/chat/completions", post(chat_completions))
        .layer(DefaultBodyLimit::max(4 * GB))
        .layer(from_fn_with_state(shared.clone(), guard));
    Router::new().merge(private).route("/health", get(health)).route("/api/login", post(login)).fallback(ui).with_state(shared)
}

pub async fn bind(addr: SocketAddr) -> Result<tokio::net::TcpListener> {
    tokio::net::TcpListener::bind(addr).await.with_context(|| format!("cannot listen on {addr}"))
}

/// Nobody opens a microphone archive to the network by accident.
pub fn check(addr: SocketAddr, key: Option<&str>) -> Result<()> {
    if key.is_none() && !addr.ip().is_loopback() {
        bail!("refusing to open {addr} to the network without a key: set --key");
    }
    Ok(())
}

pub async fn serve(listener: tokio::net::TcpListener, app: Arc<App>, config: Config, stop: impl Future<Output = ()> + Send + 'static) -> Result<()> {
    check(config.addr, config.key.as_deref())?;
    axum::serve(listener, router(app, config)).with_graceful_shutdown(stop).await?;
    Ok(())
}

// ---- who may call ----

fn same(a: &str, b: &str) -> bool {
    // Hashes are compared, so the time taken says nothing about the key.
    Sha256::digest(a) == Sha256::digest(b)
}

/// The cookie holds a hash, not the key itself.
fn cookie_value(key: &str) -> String {
    Sha256::digest(format!("harfnevis cookie {key}")).iter().map(|b| format!("{b:02x}")).collect()
}

fn text(h: &HeaderMap, name: header::HeaderName) -> &str {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
}

fn allowed(config: &Config, h: &HeaderMap) -> Result<(), Fail> {
    let host = text(h, header::HOST);
    // Another website open in the same browser must not reach this server.
    let origin = text(h, header::ORIGIN);
    if !origin.is_empty() && origin.split_once("://").map(|(_, o)| o) != Some(host) {
        return Err(Fail(StatusCode::FORBIDDEN, "requests from other websites are not allowed".into()));
    }
    match &config.key {
        None => {
            // A foreign name that points to 127.0.0.1 is the other way in (DNS rebinding).
            let name = host.rsplit_once(':').map_or(host, |(n, p)| if p.bytes().all(|b| b.is_ascii_digit()) { n } else { host });
            if ["localhost", "127.0.0.1", "[::1]", "host.docker.internal"].contains(&name) {
                Ok(())
            } else {
                Err(Fail(StatusCode::FORBIDDEN, format!("the host name '{name}' needs the server to have a key (--key)")))
            }
        }
        Some(key) => {
            let bearer = text(h, header::AUTHORIZATION).strip_prefix("Bearer ").unwrap_or("").trim();
            let cookie = text(h, header::COOKIE).split(';').filter_map(|c| c.trim().split_once('=')).find(|(n, _)| *n == COOKIE).map_or("", |(_, v)| v);
            if same(bearer, key) || same(cookie, &cookie_value(key)) { Ok(()) } else { Err(Fail(StatusCode::UNAUTHORIZED, "Incorrect API key provided".into())) }
        }
    }
}

async fn guard(State(s): S, req: Request, next: Next) -> Response {
    match allowed(&s.config, req.headers()) {
        Ok(()) => next.run(req).await,
        Err(e) => e.into_response(),
    }
}

#[derive(Deserialize)]
struct Login {
    key: String,
}

async fn login(State(s): S, h: HeaderMap, Json(l): Json<Login>) -> Response {
    let key = s.config.key.as_deref().unwrap_or("");
    if !same(&l.key, key) {
        tokio::time::sleep(Duration::from_millis(700)).await;
        return Fail(StatusCode::UNAUTHORIZED, "wrong key".into()).into_response();
    }
    let secure = if h.get("x-forwarded-proto").is_some_and(|p| p == "https") { "; Secure" } else { "" };
    let cookie = format!("{COOKIE}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000{secure}", cookie_value(key));
    ([(header::SET_COOKIE, cookie)], Json(json!({}))).into_response()
}

async fn health(State(s): S) -> Json<Value> {
    Json(json!({"status": "ok", "version": env!("CARGO_PKG_VERSION"), "ready": s.app.engine.ready(), "key_required": s.config.key.is_some()}))
}

async fn ui(req: Request) -> Response {
    let path = req.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let Some(f) = Ui::get(path) else { return not_found().into_response() };
    let kind = match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "webmanifest" => "application/manifest+json",
        _ => "application/octet-stream",
    };
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, if path.ends_with(".woff2") { "max-age=31536000" } else { "no-cache" }),
            (header::CONTENT_SECURITY_POLICY, "default-src 'self'; style-src 'self' 'unsafe-inline'; media-src 'self' blob:; frame-ancestors 'none'"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        f.data,
    )
        .into_response()
}

// ---- the web app's API ----

async fn state(State(s): S) -> Json<Value> {
    let installed = s.app.engine.installed();
    let models: Vec<Value> = available().map(|(id, size)| json!({"id": id, "size": size, "installed": installed.iter().any(|i| i == id)})).collect();
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "desktop": s.config.microphone.is_some(),
        "ready": s.app.engine.ready(),
        "languages": s.app.engine.languages(),
        "models": models,
        "update": *s.app.update.lock().unwrap_or_else(|e| e.into_inner()),
        "settings": s.app.settings(),
        "extensions": EXTENSIONS.iter().map(|(e, _)| e).collect::<Vec<_>>(),
    }))
}

async fn set_settings(State(s): S, Json(new): Json<Settings>) -> Reply<Json<Settings>> {
    blocking(move || {
        s.app.set_settings(new)?;
        Ok(Json(s.app.settings()))
    })
    .await
}

async fn events(State(s): S) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    // A client that fell behind is told to load everything again.
    let stream = BroadcastStream::new(s.app.events.subscribe()).map(|m| Ok(Event::default().data(m.unwrap_or_else(|_| json!({"type": "reload"})).to_string())));
    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// For the desktop app, which listens for this event: "toggle" starts or stops dictation, "send" also presses Enter,
/// "menu" and "idle" change the bar, "open" shows the main window, "update" installs a new version.
async fn desktop_command(State(s): S, Path(command): Path<String>) -> Json<Value> {
    s.app.send(json!({"type": "desktop", "command": command}));
    Json(json!({}))
}

#[derive(Deserialize)]
struct ListQuery {
    before: Option<i64>,
}

async fn items(State(s): S, Query(q): Query<ListQuery>) -> Reply<Json<Value>> {
    blocking(move || Ok(Json(json!(s.app.store.list(q.before, 50)?)))).await
}

async fn one_item(State(s): S, Path(id): Path<i64>) -> Reply<Json<Value>> {
    let r = blocking(move || {
        let Some(item) = s.app.store.get(id)? else { return Ok(None) };
        Ok(Some(json!({"item": item, "segments": s.app.store.segments(id)?})))
    });
    r.await?.map(Json).ok_or_else(not_found)
}

async fn save_field(field: &mut Field<'_>, app: &App) -> Reply<tempfile::TempPath> {
    let bad = |e: axum::extract::multipart::MultipartError| Fail(e.status(), format!("the upload broke off: {}", e.body_text()));
    let io = |e: std::io::Error| Fail(StatusCode::INTERNAL_SERVER_ERROR, format!("cannot save the upload: {e}"));
    let mut tmp = tempfile::NamedTempFile::new_in(&app.data).map_err(io)?;
    while let Some(chunk) = field.chunk().await.map_err(bad)? {
        tmp.write_all(&chunk).map_err(io)?;
    }
    tmp.flush().map_err(io)?;
    Ok(tmp.into_temp_path())
}

async fn next_field(form: &mut Multipart) -> Reply<Option<Field<'_>>> {
    form.next_field().await.map_err(|e| Fail(e.status(), e.body_text()))
}

/// Form fields: `lang` (before the files) and any number of `file`s.
async fn upload(State(s): S, mut form: Multipart) -> Reply<Json<Value>> {
    let (mut lang, mut added) = (String::new(), Vec::new());
    while let Some(mut f) = next_field(&mut form).await? {
        match f.name().unwrap_or("") {
            "lang" => lang = f.text().await.map_err(|e| Fail(e.status(), e.body_text()))?,
            "file" => {
                let name = f.file_name().unwrap_or("").to_string();
                if known_extension(&name).is_none() {
                    return Err(anyhow!("'{name}' is not a supported audio or video type").into());
                }
                let tmp = save_field(&mut f, &s.app).await?;
                let (s, lang) = (s.clone(), lang.clone());
                added.push(blocking(move || s.app.import(tmp, &name, &lang)).await?);
            }
            _ => {}
        }
    }
    Ok(Json(json!(added)))
}

#[derive(Deserialize)]
struct Title {
    title: String,
}

async fn rename(State(s): S, Path(id): Path<i64>, Json(t): Json<Title>) -> Reply<Json<Value>> {
    let title = t.title.trim().to_string();
    if title.is_empty() {
        return Err(anyhow!("the title is empty").into());
    }
    let done = blocking(move || Ok(s.app.store.rename(id, &title)? && s.app.announce(id)?.is_some())).await?;
    if done { Ok(Json(json!({}))) } else { Err(not_found()) }
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

async fn edit_segment(State(s): S, Path((id, n)): Path<(i64, i64)>, Json(t): Json<Text>) -> Reply<Json<Value>> {
    let text = t.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let done = blocking(move || Ok(s.app.store.edit_segment(id, n, &text)? && s.app.announce(id)?.is_some())).await?;
    if done { Ok(Json(json!({}))) } else { Err(not_found()) }
}

/// The whole transcript, corrected by hand.
async fn edit_text(State(s): S, Path(id): Path<i64>, Json(t): Json<Text>) -> Reply<Json<Value>> {
    let done = blocking(move || {
        let store = &s.app.store;
        let Some(item) = store.get(id)?.filter(|i| i.status == "done") else { return Ok(false) };
        store.finish(id, &item.lang, item.duration, &corrected(&store.segments(id)?, &t.text))?;
        Ok(s.app.announce(id)?.is_some())
    });
    if done.await? { Ok(Json(json!({}))) } else { Err(not_found()) }
}

async fn delete_item(State(s): S, Path(id): Path<i64>) -> Reply<Json<Value>> {
    if blocking(move || s.app.delete(id)).await? { Ok(Json(json!({}))) } else { Err(not_found()) }
}

#[derive(Deserialize)]
struct Lang {
    #[serde(default)]
    lang: String,
}

async fn retry(State(s): S, Path(id): Path<i64>, Json(l): Json<Lang>) -> Reply<Json<Value>> {
    if blocking(move || s.app.retry(id, &l.lang)).await? { Ok(Json(json!({}))) } else { Err(anyhow!("there is no recording to transcribe again").into()) }
}

async fn media(State(s): S, Path(id): Path<i64>, req: Request) -> Reply<Response> {
    let item = blocking(move || s.app.store.get(id)).await?.ok_or_else(not_found)?;
    let path: PathBuf = item.media.ok_or_else(not_found)?;
    let ext = path.to_str().and_then(known_extension).ok_or_else(not_found)?;
    let mime = EXTENSIONS.iter().find(|(e, _)| *e == ext).map_or("application/octet-stream", |(_, m)| m);
    let mut res = ServeFile::new(path).oneshot(req).await.into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    res.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    Ok(res)
}

fn percent(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

async fn export_item(State(s): S, Path((id, format)): Path<(i64, String)>) -> Reply<Response> {
    let (item, segs) = blocking(move || Ok((s.app.store.get(id)?, s.app.store.segments(id)?))).await?;
    let item = item.ok_or_else(not_found)?;
    let body = export(&segs, &format).ok_or_else(not_found)?;
    let name = percent(&format!("{}.{format}", item.title));
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename*=UTF-8''{name}"))], body).into_response())
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}

async fn search(State(s): S, Query(q): Query<SearchQuery>) -> Reply<Json<Value>> {
    blocking(move || Ok(Json(json!(s.app.store.search(&q.q)?)))).await
}

async fn install_model(State(s): S, Path(id): Path<String>) -> Reply<Json<Value>> {
    let id = model_named(&id).ok_or_else(not_found)?;
    s.app.install_model(id);
    Ok(Json(json!({"id": id})))
}

async fn remove_model(State(s): S, Path(id): Path<String>) -> Reply<Json<Value>> {
    blocking(move || s.app.engine.remove(&id)).await?;
    Ok(Json(json!({})))
}

// ---- live microphone audio ----

#[derive(Deserialize)]
struct LiveQuery {
    #[serde(default)]
    lang: String,
    #[serde(default)]
    save: bool,
    /// Listen to the microphone of the desktop app instead of audio from the socket.
    #[serde(default)]
    native: bool,
}

/// Binary messages: mono 16 kHz little-endian f32. The text message "finish" ends it; then the last events and
/// `{"type": "done", "item": id or null}` follow.
async fn live(State(s): S, Query(q): Query<LiveQuery>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| live_socket(s, q, socket))
}

async fn live_socket(s: Arc<Shared>, q: LiveQuery, mut ws: WebSocket) {
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    // What feeds the recognizer; it ends when `audio` is dropped or the microphone stopped.
    let (mut audio, mut stop, chunks) = match s.config.microphone.clone().filter(|_| q.native) {
        Some(open) => match tokio::task::spawn_blocking(move || open()).await {
            Ok(Ok(c)) => (None, Some(c.stop), c.chunks),
            failed => {
                let message = match failed { Ok(Err(e)) => format!("{e:#}"), _ => "the microphone cannot be opened".into() };
                let _ = ws.send(Message::Text(json!({"type": "error", "message": message}).to_string().into())).await;
                return;
            }
        },
        None => {
            let (audio, chunks) = std::sync::mpsc::channel::<Vec<f32>>();
            (Some(audio), None, chunks)
        }
    };
    let app = s.app.clone();
    std::thread::spawn(move || {
        let keep = q.save.then_some(Keep { kind: "live", audio: true });
        let (events, levels) = (tx.clone(), tx.clone());
        let chunks = chunks.into_iter().inspect(|c| {
            if q.native {
                let _ = levels.send(json!({"type": "level", "level": level(c)}));
            }
        });
        let r = app.live(chunks, &app.recognition(&q.lang), keep, |e| {
            let _ = events.send(json!(e));
        });
        let _ = tx.send(match r {
            Ok(item) => json!({"type": "done", "item": item}),
            Err(e) => json!({"type": "error", "message": format!("{e:#}")}),
        });
    });
    let mut open = true;
    loop {
        tokio::select! {
            event = rx.recv() => {
                let Some(e) = event else { break };
                if ws.send(Message::Text(e.to_string().into())).await.is_err() {
                    break;
                }
            }
            message = ws.recv(), if open => match message {
                Some(Ok(Message::Binary(b))) => {
                    let pcm = b.as_chunks().0.iter().map(|x| f32::from_le_bytes(*x)).map(|x| if x.is_finite() { x } else { 0.0 }).collect();
                    if let Some(a) = &audio {
                        let _ = a.send(pcm);
                    }
                }
                Some(Ok(Message::Text(t))) if t.as_str() == "finish" => {
                    (open, audio) = (false, None);
                    if let Some(stop) = stop.take() {
                        stop();
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => break, // the thread still saves what was said
                Some(Ok(_)) => {}
            }
        }
    }
    if let Some(stop) = stop {
        stop();
    }
    let _ = ws.send(Message::Close(None)).await;
}

// ---- OpenAI-compatible ----

/// 2.92, not the 2.9200000762939453 of an f32 as f64.
fn secs(t: f32) -> f64 {
    (f64::from(t) * 100.0).round() / 100.0
}

async fn openai_models() -> Json<Value> {
    let data: Vec<Value> = MODEL_NAMES.iter().map(|id| json!({"id": id, "object": "model", "created": 0, "owned_by": "harfnevis"})).collect();
    Json(json!({"object": "list", "data": data}))
}

#[derive(Default)]
struct Ask {
    file: Option<(tempfile::TempPath, String)>,
    lang: String,
    prompt: String,
    format: String,
    stream: bool,
    granularities: Vec<String>,
}

async fn read_form(s: &Shared, mut form: Multipart) -> Reply<Ask> {
    let mut a = Ask { format: "json".into(), ..Default::default() };
    while let Some(mut f) = next_field(&mut form).await? {
        let name = f.name().unwrap_or("").to_string();
        if name == "file" {
            let file_name = f.file_name().unwrap_or("").to_string();
            a.file = Some((save_field(&mut f, &s.app).await?, file_name));
            continue;
        }
        let value = f.text().await.map_err(|e| Fail(e.status(), e.body_text()))?;
        match name.as_str() {
            "language" => a.lang = value,
            "prompt" => a.prompt = value,
            "response_format" => a.format = value,
            "stream" => a.stream = matches!(value.to_ascii_lowercase().as_str(), "true" | "1"),
            "timestamp_granularities[]" | "timestamp_granularities" => a.granularities.push(value),
            _ => {} // model, temperature, ...: nothing to choose here
        }
    }
    Ok(a)
}

/// Recognizes on another thread; pieces come as they are ready.
fn recognize(s: &Arc<Shared>, audio: AudioReader, lang: &str, prompt: &str, tmp: Option<tempfile::TempPath>) -> mpsc::UnboundedReceiver<Piece> {
    let (tx, rx) = mpsc::unbounded_channel();
    let mut opt = s.app.recognition(lang);
    // OpenAI's prompt is mostly used for names and terms: take its phrases as vocabulary.
    opt.vocabulary.extend(prompt.split([',', '،', '\n', '.', ';', '؛']).map(str::trim).filter(|p| !p.is_empty()).map(String::from));
    let s = s.clone();
    tokio::task::spawn_blocking(move || {
        let r = s.app.engine.transcribe(audio, &opt, |w, _| tx.send(Piece::Words(w.to_vec())).is_ok());
        drop(tmp);
        let _ = tx.send(match r {
            Ok(t) => Piece::End { lang: t.lang, duration: t.duration },
            Err(e) => Piece::Failed(format!("{e:#}")),
        });
    });
    rx
}

enum Piece {
    Words(Vec<Word>),
    End { lang: String, duration: f32 },
    Failed(String),
}

struct Whole {
    words: Vec<Word>,
    lang: String,
    duration: f32,
}

async fn collect(mut rx: mpsc::UnboundedReceiver<Piece>) -> Reply<Whole> {
    let mut words = Vec::new();
    while let Some(p) = rx.recv().await {
        match p {
            Piece::Words(w) => words.extend(w),
            Piece::End { lang, duration } => return Ok(Whole { words, lang, duration }),
            Piece::Failed(e) => return Err(anyhow!(e).into()),
        }
    }
    Err(Fail(StatusCode::INTERNAL_SERVER_ERROR, "recognition stopped unexpectedly".into()))
}

async fn transcriptions(State(s): S, form: Multipart) -> Reply<Response> {
    let ask = read_form(&s, form).await?;
    if !["json", "text", "srt", "vtt", "verbose_json"].contains(&ask.format.as_str()) {
        return Err(anyhow!("response_format '{}' is not supported; use json, text, srt, vtt or verbose_json", ask.format).into());
    }
    let (tmp, name) = ask.file.ok_or_else(|| anyhow!("the form field 'file' is missing"))?;
    let (audio, tmp) = blocking(move || Ok((AudioReader::open(Box::new(std::fs::File::open(&tmp)?), &name)?, tmp))).await?;
    let mut rx = recognize(&s, audio, &ask.lang, &ask.prompt, Some(tmp));

    if ask.stream {
        let (tx, out) = mpsc::unbounded_channel::<Result<Event, Infallible>>();
        tokio::spawn(async move {
            let send = |v: Value| tx.send(Ok(Event::default().data(v.to_string()))).is_ok();
            let mut text = String::new();
            while let Some(p) = rx.recv().await {
                match p {
                    Piece::Words(w) => {
                        let all = join_words(&w);
                        let delta = if text.is_empty() { all.trim_start() } else { &all };
                        if !delta.is_empty() {
                            text.push_str(delta);
                            if !send(json!({"type": "transcript.text.delta", "delta": delta})) {
                                return;
                            }
                        }
                    }
                    Piece::End { .. } => {
                        send(json!({"type": "transcript.text.done", "text": text}));
                        let _ = tx.send(Ok(Event::default().data("[DONE]")));
                    }
                    Piece::Failed(e) => {
                        send(json!({"type": "error", "error": {"message": e, "type": "invalid_request_error"}}));
                    }
                }
            }
        });
        return Ok(Sse::new(UnboundedReceiverStream::new(out)).into_response());
    }

    let t = collect(rx).await?;
    let text = join_words(&t.words).trim().to_string();
    let plain_text = |body: String| ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], body).into_response();
    let usage = json!({"type": "duration", "seconds": t.duration.ceil() as u32});
    Ok(match ask.format.as_str() {
        "text" => plain_text(text + "\n"),
        "srt" => plain_text(srt(&segments(&t.words))),
        "vtt" => plain_text(vtt(&segments(&t.words))),
        "json" => Json(json!({"text": text, "usage": usage})).into_response(),
        _ => {
            let wants = |g: &str| ask.granularities.iter().any(|x| x == g);
            let mut out = json!({"task": "transcribe", "language": t.lang, "duration": secs(t.duration), "text": text, "usage": usage});
            if wants("word") {
                out["words"] = t.words.iter().filter(|w| !w.text.trim().is_empty()).map(|w| json!({"word": w.text, "start": secs(w.start), "end": secs(w.end)})).collect();
            }
            if ask.granularities.is_empty() || wants("segment") {
                // There are no token ids or probabilities: neutral values, for programs that require the fields.
                out["segments"] = segments(&t.words)
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        json!({"id": i, "seek": 0, "start": secs(g.start), "end": secs(g.end), "text": g.text, "tokens": [], "temperature": 0.0,
                               "avg_logprob": 0.0, "compression_ratio": 1.0, "no_speech_prob": 0.0})
                    })
                    .collect();
            }
            Json(out).into_response()
        }
    })
}

/// For programs that send speech to a chat model: answers with the transcript of the last `input_audio`.
async fn chat_completions(State(s): S, Json(body): Json<Value>) -> Reply<Response> {
    let parts = body["messages"].as_array().into_iter().flatten().filter_map(|m| m["content"].as_array()).flatten();
    let data = parts.filter(|p| p["type"] == "input_audio").filter_map(|p| p["input_audio"]["data"].as_str()).next_back();
    let data = data.ok_or_else(|| anyhow!("this server only transcribes speech: send an 'input_audio' content part"))?;
    let data = data.rsplit_once(',').map_or(data, |(_, d)| d);
    let raw = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| anyhow!("input_audio.data is not valid base64"))?;
    let audio = blocking(move || AudioReader::open(Box::new(std::io::Cursor::new(raw)), "")).await?;
    let t = collect(recognize(&s, audio, "", "", None)).await?;
    let words = segments(&t.words);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut out = json!({"id": format!("chatcmpl-{:x}", now.as_nanos()), "created": now.as_secs(), "model": body["model"].as_str().unwrap_or("harfnevis")});
    if body["stream"] == true {
        out["object"] = "chat.completion.chunk".into();
        let mut lines = String::new();
        for (delta, end) in [(json!({"role": "assistant", "content": plain(&words)}), Value::Null), (json!({}), json!("stop"))] {
            out["choices"] = json!([{"index": 0, "delta": delta, "finish_reason": end}]);
            lines.push_str(&format!("data: {out}\n\n"));
        }
        lines.push_str("data: [DONE]\n\n");
        return Ok(([(header::CONTENT_TYPE, "text/event-stream")], Body::from(Bytes::from(lines))).into_response());
    }
    out["object"] = "chat.completion".into();
    out["choices"] = json!([{"index": 0, "message": {"role": "assistant", "content": plain(&words)}, "finish_reason": "stop"}]);
    out["usage"] = json!({"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0});
    Ok(Json(out).into_response())
}

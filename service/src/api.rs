//! HTTP API. Every route except /health, static assets and the viewer page
//! needs `Authorization: Bearer <AGENTPC_TOKEN>`. The VNC websocket accepts a
//! short-lived per-agent ticket instead, so the token never lands in a browser.

use crate::{desktop::{self, CreateOpts, Desktop, Holder}, screen, sys, vnc, Shared, Ticket};
use axum::{
    body::Body,
    extract::{ws::WebSocketUpgrade, Path, Query, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, sync::{atomic::Ordering, Arc}, time::{Duration, Instant}};
use tower_http::{cors::CorsLayer, services::ServeDir};

pub struct ApiError(StatusCode, String);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}
impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self { ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")) }
}
type R<T> = Result<T, ApiError>;
fn bad(m: impl Into<String>) -> ApiError { ApiError(StatusCode::BAD_REQUEST, m.into()) }

pub fn router(st: Shared) -> Router {
    let protected = Router::new()
        .route("/status", get(status))
        .route("/agents", get(list).post(create))
        .route("/agents/{id}", get(info).delete(remove))
        .route("/agents/{id}/screenshot", get(screenshot))
        .route("/agents/{id}/action", post(action))
        .route("/agents/{id}/input/{kind}", post(action_alias))
        .route("/agents/{id}/exec", post(exec))
        .route("/agents/{id}/open", post(open))
        .route("/agents/{id}/control", post(control))
        .route("/agents/{id}/ticket", post(ticket))
        .layer(middleware::from_fn_with_state(st.clone(), auth));
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/agents/{id}/vnc", get(vnc_ws))
        .route("/view/{id}", get(viewer_page))
        .nest_service("/novnc", ServeDir::new(&st.cfg.novnc_dir))
        .nest_service("/web", ServeDir::new(&st.cfg.web_dir))
        .merge(protected)
        .layer(CorsLayer::permissive())
        .with_state(st)
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn auth(State(st): State<Shared>, headers: HeaderMap, req: Request, next: Next) -> Response {
    let ok = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| ct_eq(t.as_bytes(), st.cfg.token.as_bytes()));
    if !ok {
        return ApiError(StatusCode::UNAUTHORIZED, "missing or bad bearer token".into()).into_response();
    }
    next.run(req).await
}

async fn get_desktop(st: &Shared, id: &str) -> R<Arc<Desktop>> {
    st.desktops.read().await.get(id).cloned().ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no desktop '{id}'")))
}

fn desktop_json(d: &Desktop, with_rss: bool, pgids: &[i32]) -> Value {
    let mut v = json!({
        "id": d.id,
        "display": format!(":{}", d.display),
        "user": d.user,
        "home": d.home,
        "width": d.width,
        "height": d.height,
        "holder": d.holder(),
        "agent_paused": d.holder() == Holder::User,
        "created_unix": d.created_unix,
        "last_action": *d.last_action.lock().unwrap(),
        "last_action_unix": d.last_action_unix.load(Ordering::Relaxed),
        "vnc_ws": format!("/agents/{}/vnc", d.id),
    });
    if with_rss {
        let (mb, n) = sys::rss_mb(pgids, d.isolated.then_some(d.uid));
        v["pss_mb"] = json!(mb);
        v["processes"] = json!(n);
    }
    v
}

async fn status(State(st): State<Shared>) -> R<Json<Value>> {
    let m = sys::machine(&st.cfg.data_dir).await;
    let ds: Vec<_> = st.desktops.read().await.values().cloned().collect();
    let mut list = vec![];
    for d in ds {
        let pg = d.pgids.lock().await.clone();
        list.push(desktop_json(&d, true, &pg));
    }
    Ok(Json(json!({
        "machine": m,
        "isolation": if st.cfg.isolate_users { "users" } else { "none" },
        "max_desktops": st.cfg.max_desktops,
        "desktops": list,
    })))
}

async fn list(State(st): State<Shared>) -> Json<Value> {
    let ds: Vec<_> = st.desktops.read().await.values().map(|d| desktop_json(d, false, &[])).collect();
    Json(json!({ "desktops": ds }))
}

#[derive(Deserialize)]
struct CreateReq { id: String, width: Option<u32>, height: Option<u32> }

async fn create(State(st): State<Shared>, Json(r): Json<CreateReq>) -> R<(StatusCode, Json<Value>)> {
    if !desktop::valid_id(&r.id) {
        return Err(bad("id must be 1-24 chars of [a-z0-9-]"));
    }
    let _g = st.lifecycle.lock().await;
    if let Some(d) = st.desktops.read().await.get(&r.id) {
        return Ok((StatusCode::OK, Json(desktop_json(d, false, &[]))));
    }
    let used: Vec<u32> = st.desktops.read().await.values().map(|d| d.display).collect();
    if used.len() >= st.cfg.max_desktops {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, format!("limit of {} desktops reached", st.cfg.max_desktops)));
    }
    let w = r.width.unwrap_or(st.cfg.default_width).clamp(640, 3840);
    let h = r.height.unwrap_or(st.cfg.default_height).clamp(480, 2160);
    let d = Desktop::create(&st.cfg, &r.id, &used, CreateOpts { width: w, height: h }).await?;
    tracing::info!(agent = %d.id, display = d.display, user = %d.user, "desktop created");
    let v = desktop_json(&d, false, &[]);
    st.desktops.write().await.insert(r.id.clone(), Arc::new(d));
    Ok((StatusCode::CREATED, Json(v)))
}

async fn info(State(st): State<Shared>, Path(id): Path<String>) -> R<Json<Value>> {
    let d = get_desktop(&st, &id).await?;
    let pg = d.pgids.lock().await.clone();
    Ok(Json(desktop_json(&d, true, &pg)))
}

#[derive(Deserialize)]
struct DelQ { purge: Option<bool> }

async fn remove(State(st): State<Shared>, Path(id): Path<String>, Query(q): Query<DelQ>) -> R<Json<Value>> {
    let _g = st.lifecycle.lock().await;
    let d = st.desktops.write().await.remove(&id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no desktop '{id}'")))?;
    d.stop(q.purge.unwrap_or(false)).await;
    tracing::info!(agent = %id, "desktop removed");
    Ok(Json(json!({ "deleted": id, "purged": q.purge.unwrap_or(false) })))
}

#[derive(Deserialize)]
struct ShotQ { scale: Option<f32>, max_width: Option<u32>, format: Option<String>, cursor: Option<bool> }

async fn screenshot(State(st): State<Shared>, Path(id): Path<String>, Query(q): Query<ShotQ>) -> R<Response> {
    let d = get_desktop(&st, &id).await?;
    let (disp, cookie) = (d.display, d.cookie.clone());
    let jpeg = q.format.as_deref() == Some("jpeg");
    let shot = tokio::task::spawn_blocking(move || screen::capture(disp, &cookie, q.max_width, q.scale, jpeg, q.cursor.unwrap_or(true)))
        .await
        .map_err(|e| anyhow::anyhow!(e))??;
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, shot.mime)
        .header("X-Screen-Size", format!("{}x{}", shot.screen_w, shot.screen_h))
        .header("X-Image-Size", format!("{}x{}", shot.out_w, shot.out_h))
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(shot.png_or_jpeg))
        .unwrap())
}

// ---------------------------------------------------------------- input ---

#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum Keys { One(String), Many(Vec<String>) }

/// The computer-use action set (mirrors the LLM tool schema in INTEGRATION.md).
#[derive(Deserialize, Debug)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Action {
    MouseMove { x: i32, y: i32 },
    Click { x: Option<i32>, y: Option<i32>, button: Option<String>, count: Option<u32> },
    DoubleClick { x: Option<i32>, y: Option<i32> },
    RightClick { x: Option<i32>, y: Option<i32> },
    Drag { from: [i32; 2], to: [i32; 2] },
    Scroll { x: Option<i32>, y: Option<i32>, direction: String, amount: Option<u32> },
    Type { text: String, method: Option<String>, delay_ms: Option<u32> },
    Key { keys: Keys },
    CursorPosition,
    Wait { ms: u64 },
}

fn key_name(k: &str) -> String {
    let parts: Vec<String> = k.split('+').map(|p| {
        let l = p.trim().to_lowercase();
        match l.as_str() {
            "ctrl" | "control" => "ctrl".into(),
            "alt" | "option" => "alt".into(),
            "shift" => "shift".into(),
            "super" | "win" | "cmd" | "meta" | "command" => "super".into(),
            "enter" | "return" => "Return".into(),
            "esc" | "escape" => "Escape".into(),
            "tab" => "Tab".into(),
            "backspace" => "BackSpace".into(),
            "delete" | "del" => "Delete".into(),
            "space" => "space".into(),
            "up" | "arrowup" => "Up".into(),
            "down" | "arrowdown" => "Down".into(),
            "left" | "arrowleft" => "Left".into(),
            "right" | "arrowright" => "Right".into(),
            "home" => "Home".into(),
            "end" => "End".into(),
            "pageup" | "page_up" => "Page_Up".into(),
            "pagedown" | "page_down" => "Page_Down".into(),
            "insert" => "Insert".into(),
            f if f.len() <= 3 && f.starts_with('f') && f[1..].parse::<u8>().is_ok() => f.to_uppercase(),
            _ => p.trim().to_string(),
        }
    }).collect();
    parts.join("+")
}

fn s<T: ToString>(v: T) -> String { v.to_string() }

async fn run_action(d: &Desktop, a: Action) -> R<Value> {
    let inb = |x: i32, y: i32| -> R<()> {
        if x < 0 || y < 0 || x >= d.width as i32 || y >= d.height as i32 {
            Err(bad(format!("({x},{y}) outside screen {}x{}", d.width, d.height)))
        } else { Ok(()) }
    };
    let mv = |x: Option<i32>, y: Option<i32>| -> R<Vec<String>> {
        match (x, y) {
            (Some(x), Some(y)) => { inb(x, y)?; Ok(vec![s("mousemove"), s("--sync"), s(x), s(y)]) }
            (None, None) => Ok(vec![]),
            _ => Err(bad("give both x and y or neither")),
        }
    };
    let summary = format!("{a:?}");
    let out: Value = match a {
        Action::MouseMove { x, y } => { d.xdotool(&mv(Some(x), Some(y))?).await?; json!({}) }
        Action::Click { x, y, button, count } => {
            let b = match button.as_deref().unwrap_or("left") { "left" => "1", "middle" => "2", "right" => "3", o => return Err(bad(format!("bad button {o}"))) };
            let mut args = mv(x, y)?;
            args.extend([s("click"), s("--repeat"), s(count.unwrap_or(1).clamp(1, 3)), s("--delay"), s(80), s(b)]);
            d.xdotool(&args).await?; json!({})
        }
        Action::DoubleClick { x, y } => { let mut a = mv(x, y)?; a.extend([s("click"), s("--repeat"), s(2), s("--delay"), s(80), s(1)]); d.xdotool(&a).await?; json!({}) }
        Action::RightClick { x, y } => { let mut a = mv(x, y)?; a.extend([s("click"), s(3)]); d.xdotool(&a).await?; json!({}) }
        Action::Drag { from, to } => {
            inb(from[0], from[1])?; inb(to[0], to[1])?;
            let mut a = vec![s("mousemove"), s("--sync"), s(from[0]), s(from[1]), s("mousedown"), s(1)];
            for i in 1..=8 {
                let x = from[0] + (to[0] - from[0]) * i / 8; let y = from[1] + (to[1] - from[1]) * i / 8;
                a.extend([s("sleep"), s("0.03"), s("mousemove"), s("--sync"), s(x), s(y)]);
            }
            a.extend([s("mouseup"), s(1)]);
            d.xdotool(&a).await?; json!({})
        }
        Action::Scroll { x, y, direction, amount } => {
            let b = match direction.as_str() { "up" => 4, "down" => 5, "left" => 6, "right" => 7, o => return Err(bad(format!("bad direction {o}"))) };
            let mut a = mv(x, y)?;
            a.extend([s("click"), s("--repeat"), s(amount.unwrap_or(3).clamp(1, 50)), s("--delay"), s(30), s(b)]);
            d.xdotool(&a).await?; json!({})
        }
        Action::Type { text, method, delay_ms } => {
            if text.chars().count() > 5000 { return Err(bad("text too long (max 5000 chars)")); }
            match method.as_deref().unwrap_or("type") {
                "paste" => {
                    d.set_clipboard(&text).await?;
                    d.xdotool(&[s("key"), s("--clearmodifiers"), s("ctrl+v")]).await?;
                }
                _ => {
                    // xdotool remaps a spare keycode for symbols missing from the
                    // keymap, so Cyrillic/emoji work without switching layouts.
                    for chunk in text.chars().collect::<Vec<_>>().chunks(200) {
                        let c: String = chunk.iter().collect();
                        d.xdotool(&[s("type"), s("--delay"), s(delay_ms.unwrap_or(12)), s("--"), c]).await?;
                    }
                }
            }
            json!({ "typed_chars": text.chars().count() })
        }
        Action::Key { keys } => {
            let list = match keys { Keys::One(k) => vec![k], Keys::Many(v) => v };
            if list.is_empty() || list.len() > 30 { return Err(bad("1-30 keys")); }
            let mut a = vec![s("key"), s("--clearmodifiers"), s("--delay"), s(40)];
            a.extend(list.iter().map(|k| key_name(k)));
            d.xdotool(&a).await?; json!({ "keys": a[4..] })
        }
        Action::CursorPosition => {
            let o = d.xdotool(&[s("getmouselocation"), s("--shell")]).await?;
            let mut m = HashMap::new();
            for l in o.lines() { if let Some((k, v)) = l.split_once('=') { m.insert(k.to_string(), v.parse::<i64>().unwrap_or(0)); } }
            json!({ "x": m.get("X"), "y": m.get("Y") })
        }
        Action::Wait { ms } => { tokio::time::sleep(Duration::from_millis(ms.min(10_000))).await; json!({}) }
    };
    d.touch(summary.chars().take(120).collect::<String>());
    Ok(out)
}

fn ensure_agent_holds(d: &Desktop) -> R<()> {
    if d.holder() == Holder::User {
        Err(ApiError(StatusCode::LOCKED, "agent is paused: the user has taken control".into()))
    } else { Ok(()) }
}

async fn action(State(st): State<Shared>, Path(id): Path<String>, Json(body): Json<Value>) -> R<Json<Value>> {
    let d = get_desktop(&st, &id).await?;
    let a: Action = serde_json::from_value(body).map_err(|e| bad(format!("bad action: {e}")))?;
    if !matches!(a, Action::CursorPosition | Action::Wait { .. }) { ensure_agent_holds(&d)?; }
    let v = run_action(&d, a).await?;
    Ok(Json(json!({ "ok": true, "result": v })))
}

async fn action_alias(State(st): State<Shared>, Path((id, kind)): Path<(String, String)>, body: Option<Json<Value>>) -> R<Json<Value>> {
    let mut b = body.map(|j| j.0).unwrap_or_else(|| json!({}));
    if !b.is_object() { return Err(bad("body must be a JSON object")); }
    b["action"] = json!(kind);
    action(State(st), Path(id), Json(b)).await
}

#[derive(Deserialize)]
struct ExecReq { cmd: String, timeout_s: Option<u64>, background: Option<bool> }

async fn exec(State(st): State<Shared>, Path(id): Path<String>, Json(r): Json<ExecReq>) -> R<Json<Value>> {
    let d = get_desktop(&st, &id).await?;
    ensure_agent_holds(&d)?;
    let res = d.exec(&r.cmd, Duration::from_secs(r.timeout_s.unwrap_or(30).clamp(1, 600)), r.background.unwrap_or(false)).await?;
    d.touch(format!("exec: {}", r.cmd.chars().take(100).collect::<String>()));
    Ok(Json(serde_json::to_value(res).unwrap()))
}

#[derive(Deserialize)]
struct OpenReq { app: String, url: Option<String> }

/// Convenience launcher for the common GUI apps (runs in background).
async fn open(State(st): State<Shared>, Path(id): Path<String>, Json(r): Json<OpenReq>) -> R<Json<Value>> {
    let d = get_desktop(&st, &id).await?;
    ensure_agent_holds(&d)?;
    let q = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let cmd = match r.app.as_str() {
        "browser" => format!("agent-browser {}", r.url.as_deref().map(q).unwrap_or_default()),
        "terminal" => "xfce4-terminal --geometry=110x30".to_string(),
        "files" => "thunar || xdg-open ~".to_string(),
        o => return Err(bad(format!("unknown app {o} (browser|terminal|files)"))),
    };
    let res = d.exec(&cmd, Duration::from_secs(5), true).await?;
    d.touch(format!("open {}", r.app));
    Ok(Json(serde_json::to_value(res).unwrap()))
}

#[derive(Deserialize)]
struct ControlReq { holder: String }

/// User takes over (agent paused, input endpoints return 423) or hands back.
async fn control(State(st): State<Shared>, Path(id): Path<String>, Json(r): Json<ControlReq>) -> R<Json<Value>> {
    let d = get_desktop(&st, &id).await?;
    let h = match r.holder.as_str() { "user" => Holder::User, "agent" => Holder::Agent, o => return Err(bad(format!("holder must be user|agent, got {o}"))) };
    d.holder_tx.send_replace(h);
    d.touch(format!("control -> {}", r.holder));
    Ok(Json(json!({ "holder": h, "agent_paused": h == Holder::User })))
}

async fn ticket(State(st): State<Shared>, Path(id): Path<String>) -> R<Json<Value>> {
    get_desktop(&st, &id).await?;
    let t = hex::encode(rand::random::<[u8; 24]>());
    let ttl = Duration::from_secs(300);
    let mut tickets = st.tickets.lock().await;
    let now = Instant::now();
    tickets.retain(|_, v| v.expires > now);
    tickets.insert(t.clone(), Ticket { agent: id.clone(), expires: now + ttl });
    Ok(Json(json!({
        "ticket": t,
        "expires_in": ttl.as_secs(),
        "viewer_url": format!("/view/{id}?ticket={t}"),
    })))
}

#[derive(Deserialize)]
struct VncQ { ticket: Option<String>, mode: Option<String> }

async fn vnc_ws(State(st): State<Shared>, Path(id): Path<String>, Query(q): Query<VncQ>, headers: HeaderMap, ws: WebSocketUpgrade) -> R<Response> {
    let by_token = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| ct_eq(t.as_bytes(), st.cfg.token.as_bytes()));
    let by_ticket = match &q.ticket {
        Some(t) => st.tickets.lock().await.get(t).is_some_and(|tk| tk.agent == id && tk.expires > Instant::now()),
        None => false,
    };
    if !by_token && !by_ticket {
        return Err(ApiError(StatusCode::UNAUTHORIZED, "bad ticket".into()));
    }
    let d = get_desktop(&st, &id).await?;
    let control = q.mode.as_deref() == Some("control");
    if control && d.holder() != Holder::User {
        return Err(ApiError(StatusCode::CONFLICT, "take control first: POST /agents/{id}/control {\"holder\":\"user\"}".into()));
    }
    Ok(ws.protocols(["binary"]).on_upgrade(move |sock| vnc::bridge(sock, d, control)))
}

async fn viewer_page(State(st): State<Shared>) -> R<Response> {
    let html = tokio::fs::read_to_string(st.cfg.web_dir.join("viewer.html")).await.map_err(|e| anyhow::anyhow!("viewer.html: {e}"))?;
    Ok(([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], html).into_response())
}

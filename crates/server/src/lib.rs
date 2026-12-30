//! getlog-server —— 把 getlog-core 暴露为本地 HTTP REST + WebSocket 服务
//! 仅绑定 127.0.0.1，零外部系统依赖，前端可嵌入单文件 exe 或替换为任意框架

pub mod api;
pub mod ws;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::{Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{extract::State, Json, Router};
use serde_json::json;
use tower_http::services::ServeDir;

use getlog_core::engine::SerialEngine;

#[derive(Clone)]
pub struct AppState {
    pub engine: Arc<SerialEngine>,
    pub token: Option<String>,
    pub web_dir: Option<PathBuf>,
    pub allow_any_origin: bool,
    /// 最近一次前端活动（心跳 / WebSocket 消息）时间，用于桌面窗口模式的空闲退出
    pub last_seen: Arc<Mutex<Instant>>,
    /// 空闲退出阈值（秒）；None 表示不启用
    pub idle_exit_secs: Option<u64>,
    /// 统一序列化后的引擎事件广播：所有 WebSocket 客户端共享同一份文本
    pub events: tokio::sync::broadcast::Sender<Arc<str>>,
}

impl AppState {
    pub fn touch(&self) {
        if let Ok(mut t) = self.last_seen.lock() {
            *t = Instant::now();
        }
    }
}

/// 本地服务启动参数
#[derive(Debug, Clone)]
pub struct ServerOptions {
    pub bind: SocketAddr,
    /// 访问令牌（可选）
    pub token: Option<String>,
    /// 前端静态资源目录（默认使用嵌入的界面）
    pub web_dir: Option<PathBuf>,
    /// 允许任意 Origin（仅局域网部署时使用）
    pub allow_any_origin: bool,
    /// 超过该时长没有任何前端心跳时自动退出（桌面窗口模式用；None 表示常驻）
    pub idle_exit: Option<Duration>,
}

pub fn build_router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(api::health))
        .route("/heartbeat", post(api::heartbeat))
        .route("/auto-send", get(api::auto_send_status))
        .route("/auto-send/start", post(api::auto_send_start))
        .route("/auto-send/stop", post(api::auto_send_stop))
        .route("/auto-send/import", post(api::auto_send_import))
        .route("/auto-send/export", get(api::auto_send_export))
        .route("/auto-send/items", put(api::auto_send_set_items))
        .route("/auto-send/items/{id}/send", post(api::auto_send_send_item))
        .route("/ports", get(api::list_ports))
        .route("/baud_rates", get(api::baud_rates))
        .route("/config", get(api::get_config).put(api::update_config))
        .route("/status", get(api::get_status))
        .route("/connect", post(api::connect))
        .route("/disconnect", post(api::disconnect))
        .route("/reconnect", post(api::reconnect))
        .route("/send", post(api::send))
        .route("/timer/start", post(api::timer_start))
        .route("/timer/stop", post(api::timer_stop))
        .route("/frames", get(api::get_frames))
        .route("/export", get(api::export_frames))
        .route("/frames/clear", post(api::clear_frames))
        .route("/counters/clear", post(api::clear_counters))
        .route("/presets", get(api::list_presets).post(api::create_preset))
        .route(
            "/presets/{id}",
            put(api::update_preset).delete(api::delete_preset),
        )
        .route("/presets/{id}/send", post(api::send_preset))
        .route("/log", get(api::get_log).put(api::update_log))
        .route("/highlights/export", get(api::export_highlights))
        .route("/highlights/import", post(api::import_highlights))
        .route("/log/start", post(api::log_start))
        .route("/log/stop", post(api::log_stop))
        .route("/dtr", post(api::set_dtr))
        .route("/rts", post(api::set_rts))
        .route("/break", post(api::send_break));

    let mut app = Router::new()
        .nest("/api", api)
        .route("/ws", get(ws::ws_handler));
    if let Some(dir) = &state.web_dir {
        if dir.exists() {
            app = app.fallback_service(ServeDir::new(dir));
        } else {
            app =
                app.fallback(|| async { Json(json!({ "message": "GetLog backend is running" })) });
        }
    } else {
        #[cfg(feature = "embed-web")]
        {
            app = app.fallback(embedded_asset);
        }
        #[cfg(not(feature = "embed-web"))]
        {
            app =
                app.fallback(|| async { Json(json!({ "message": "GetLog backend is running" })) });
        }
    }

    app.layer(middleware::from_fn_with_state(
        state.clone(),
        auth_middleware,
    ))
    .with_state(state)
}

async fn auth_middleware(
    State(state): State<AppState>,
    req: Request<axum::body::Body>,
    next: Next,
) -> Result<Response, StatusCode> {
    if let Some(token) = &state.token {
        let header = req
            .headers()
            .get("x-auth-token")
            .and_then(|v| v.to_str().ok());
        let query_token = req
            .uri()
            .query()
            .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=")));
        if header != Some(token.as_str()) && query_token != Some(token.as_str()) {
            return Err(StatusCode::UNAUTHORIZED);
        }
    }
    if !state.allow_any_origin {
        if let Some(origin) = req.headers().get("origin").and_then(|v| v.to_str().ok()) {
            if origin != "null" {
                let allowed = origin.starts_with("http://127.0.0.1")
                    || origin.starts_with("http://localhost")
                    || origin.starts_with("http://[::1]")
                    || origin.starts_with("https://127.0.0.1")
                    || origin.starts_with("https://localhost");
                if !allowed {
                    return Err(StatusCode::FORBIDDEN);
                }
            }
        }
    }
    Ok(next.run(req).await)
}

/// 启动本地服务；绑定完成后立即回调 on_ready(实际地址)，随后阻塞服务
///
/// 桌面窗口模式可传入 `idle_exit`：界面关闭后心跳停止，超过阈值服务自动退出，
/// 这样双击启动的 exe 不会在后台残留进程。
pub async fn run_server(
    engine: Arc<SerialEngine>,
    opts: ServerOptions,
    on_ready: impl FnOnce(SocketAddr),
) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(opts.bind).await?;
    let actual = listener.local_addr()?;
    on_ready(actual);
    let last_seen = Arc::new(Mutex::new(Instant::now()));
    // 引擎事件只序列化一次，广播给所有 WebSocket 客户端，避免每个连接重复编码
    let (events_tx, _) = tokio::sync::broadcast::channel::<Arc<str>>(1024);
    {
        let json_tx = events_tx.clone();
        let engine_events = engine.clone();
        let mut engine_rx = engine_events.subscribe();
        tokio::spawn(async move {
            loop {
                match engine_rx.recv().await {
                    Ok(evt) => {
                        if json_tx.receiver_count() == 0 {
                            continue;
                        }
                        if let Ok(text) = serde_json::to_string(&evt) {
                            let _ = json_tx.send(Arc::from(text));
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        if json_tx.receiver_count() > 0 {
                            let msg = json!({ "type": "lagged", "skipped": skipped });
                            let _ = json_tx.send(Arc::from(msg.to_string()));
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
    let state = AppState {
        engine,
        token: opts.token,
        web_dir: opts.web_dir,
        allow_any_origin: opts.allow_any_origin,
        last_seen: last_seen.clone(),
        idle_exit_secs: opts.idle_exit.map(|d| d.as_secs().max(1)),
        events: events_tx,
    };
    let router = build_router(state);
    match opts.idle_exit {
        None => axum::serve(listener, router).await,
        Some(idle) => {
            let (tx, rx) = tokio::sync::oneshot::channel::<()>();
            tokio::spawn(async move {
                let mut ticker = tokio::time::interval(Duration::from_millis(500));
                loop {
                    ticker.tick().await;
                    let idle_for = last_seen.lock().map(|t| t.elapsed()).unwrap_or_default();
                    if idle_for >= idle {
                        let _ = tx.send(());
                        // 极端情况下（例如残留的长连接）优雅退出可能被阻塞，兜底强制结束进程
                        tokio::spawn(async {
                            tokio::time::sleep(Duration::from_secs(3)).await;
                            std::process::exit(0);
                        });
                        return;
                    }
                }
            });
            axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = rx.await;
                })
                .await
        }
    }
}

#[cfg(feature = "embed-web")]
#[derive(rust_embed::RustEmbed)]
#[folder = "../../web"]
struct EmbeddedWeb;

#[cfg(feature = "embed-web")]
async fn embedded_asset(uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    match EmbeddedWeb::get(path) {
        Some(file) => (
            [(axum::http::header::CONTENT_TYPE, mime_for(path))],
            file.data.into_owned(),
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "Not Found").into_response(),
    }
}

#[cfg(feature = "embed-web")]
fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

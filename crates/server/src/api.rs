use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use getlog_core::autosend::AutoSendItem;
use getlog_core::config::{ConfigPatch, LogConfig};
use getlog_core::engine::PresetPatch;
use getlog_core::error::CoreError;
use getlog_core::models::{PortSettings, SendRequest};
use getlog_core::preset::PresetCommand;

use crate::AppState;

pub type ApiResult<T> = std::result::Result<Json<T>, ApiError>;

pub struct ApiError(pub CoreError);

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let status = match &self.0 {
            CoreError::NotConnected | CoreError::InvalidHex(_) | CoreError::Config(_) => {
                StatusCode::BAD_REQUEST
            }
            CoreError::PresetNotFound(_) => StatusCode::NOT_FOUND,
            CoreError::Serial(_) => StatusCode::BAD_GATEWAY,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, Json(json!({ "error": self.0.to_string() }))).into_response()
    }
}

impl From<CoreError> for ApiError {
    fn from(e: CoreError) -> Self {
        Self(e)
    }
}

pub async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "config_path": state.engine.config_path().to_string_lossy(),
        "auth_enabled": state.token.is_some(),
    }))
}

pub async fn list_ports(State(state): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(state.engine.list_ports()).unwrap())
}

pub async fn baud_rates(State(state): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(state.engine.standard_baud_rates()).unwrap())
}

pub async fn get_config(State(state): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(state.engine.config()).unwrap())
}

pub async fn update_config(
    State(state): State<AppState>,
    Json(patch): Json<ConfigPatch>,
) -> ApiResult<Value> {
    let cfg = state.engine.update_config(patch)?;
    Ok(Json(serde_json::to_value(cfg).unwrap()))
}

pub async fn get_status(State(state): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(state.engine.status()).unwrap())
}

pub async fn connect(
    State(state): State<AppState>,
    body: Option<Json<Option<PortSettings>>>,
) -> ApiResult<Value> {
    let settings = body.and_then(|Json(s)| s);
    let status = state.engine.connect(settings)?;
    Ok(Json(serde_json::to_value(status).unwrap()))
}

pub async fn disconnect(State(state): State<AppState>) -> ApiResult<Value> {
    let status = state.engine.disconnect()?;
    Ok(Json(serde_json::to_value(status).unwrap()))
}

pub async fn reconnect(State(state): State<AppState>) -> ApiResult<Value> {
    let status = state.engine.reconnect()?;
    Ok(Json(serde_json::to_value(status).unwrap()))
}

pub async fn send(
    State(state): State<AppState>,
    Json(req): Json<SendRequest>,
) -> ApiResult<Value> {
    let frame = state.engine.send(req)?;
    Ok(Json(serde_json::to_value(frame).unwrap()))
}

#[derive(Debug, Deserialize)]
pub struct TimerStartBody {
    pub interval_ms: u64,
    #[serde(default)]
    pub repeat: u32,
    pub request: SendRequest,
}

pub async fn timer_start(
    State(state): State<AppState>,
    Json(body): Json<TimerStartBody>,
) -> ApiResult<Value> {
    state.engine.start_timer(body.interval_ms, body.repeat, body.request)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn timer_stop(State(state): State<AppState>) -> Json<Value> {
    state.engine.stop_timer();
    Json(json!({ "ok": true }))
}

/// 前端心跳：桌面窗口模式据此判断界面是否仍在前台存活
pub async fn heartbeat(State(state): State<AppState>) -> Json<Value> {
    state.touch();
    Json(json!({ "ok": true, "idle_exit": state.idle_exit_secs }))
}

pub async fn auto_send_status(State(state): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(state.engine.auto_send_status()).unwrap())
}

pub async fn auto_send_start(State(state): State<AppState>) -> ApiResult<Value> {
    let status = state.engine.start_auto_send()?;
    Ok(Json(serde_json::to_value(status).unwrap()))
}

pub async fn auto_send_stop(State(state): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(state.engine.stop_auto_send()).unwrap())
}

#[derive(Debug, Deserialize)]
pub struct AutoSendImportBody {
    /// send_list.json 文件原文
    pub data: String,
}

/// 导入 send_list.json，整体替换自动发送列表
pub async fn auto_send_import(
    State(state): State<AppState>,
    Json(body): Json<AutoSendImportBody>,
) -> ApiResult<Value> {
    let (imported, status) = state.engine.import_auto_send(&body.data)?;
    Ok(Json(json!({
        "ok": true,
        "imported": imported,
        "status": status,
    })))
}

/// 导出当前自动发送列表为 send_list.json
pub async fn auto_send_export(State(state): State<AppState>) -> impl IntoResponse {
    let content = state.engine.export_auto_send();
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/json; charset=utf-8".to_string(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                "attachment; filename=\"send_list.json\"".to_string(),
            ),
        ],
        content,
    )
}

#[derive(Debug, Deserialize)]
pub struct AutoSendItemsBody {
    pub items: Vec<AutoSendItem>,
}

pub async fn auto_send_set_items(
    State(state): State<AppState>,
    Json(body): Json<AutoSendItemsBody>,
) -> ApiResult<Value> {
    let status = state.engine.set_auto_send_items(body.items)?;
    Ok(Json(serde_json::to_value(status).unwrap()))
}

pub async fn auto_send_send_item(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let frame = state.engine.send_auto_item(&id)?;
    Ok(Json(serde_json::to_value(frame).unwrap()))
}

#[derive(Debug, Deserialize)]
pub struct FramesQuery {
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub include_filtered: bool,
}

fn default_limit() -> usize {
    500
}

pub async fn get_frames(
    State(state): State<AppState>,
    Query(q): Query<FramesQuery>,
) -> Json<Value> {
    let frames = state.engine.frames(q.limit.min(20_000), q.include_filtered);
    Json(serde_json::to_value(frames).unwrap())
}

#[derive(Debug, Deserialize)]
pub struct ExportQuery {
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub format: String,
}

pub async fn export_frames(
    State(state): State<AppState>,
    Query(q): Query<ExportQuery>,
) -> impl IntoResponse {
    let content = state.engine.export_frames(&q.format, q.limit.min(20_000));
    let ext = if q.format == "hex" { "hex.log" } else { "log" };
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "text/plain; charset=utf-8".to_string(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"GetLog-export.{}\"", ext),
            ),
        ],
        content,
    )
}

pub async fn clear_frames(State(state): State<AppState>) -> Json<Value> {
    state.engine.clear_frames();
    Json(json!({ "ok": true }))
}

pub async fn clear_counters(State(state): State<AppState>) -> Json<Value> {
    state.engine.clear_counters();
    Json(json!({ "ok": true }))
}

pub async fn list_presets(State(state): State<AppState>) -> Json<Value> {
    let presets: Vec<PresetCommand> = state.engine.config().presets;
    Json(serde_json::to_value(presets).unwrap())
}

pub async fn create_preset(
    State(state): State<AppState>,
    Json(preset): Json<PresetCommand>,
) -> ApiResult<Value> {
    let created = state.engine.add_preset(preset)?;
    Ok(Json(serde_json::to_value(created).unwrap()))
}

pub async fn update_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(patch): Json<PresetPatch>,
) -> ApiResult<Value> {
    let updated = state.engine.update_preset(&id, patch)?;
    Ok(Json(serde_json::to_value(updated).unwrap()))
}

pub async fn delete_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    state.engine.delete_preset(&id)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn send_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let frame = state.engine.send_preset(&id)?;
    Ok(Json(serde_json::to_value(frame).unwrap()))
}

/// 导出当前高亮规则为 filter.json（与外部串口日志工具的过滤文件格式互通）
pub async fn export_highlights(State(state): State<AppState>) -> impl IntoResponse {
    let rules = state.engine.config().highlights;
    let content = getlog_core::rulefile::render_filter_file(&rules);
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/json; charset=utf-8".to_string(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                "attachment; filename=\"filter.json\"".to_string(),
            ),
        ],
        content,
    )
}

#[derive(Debug, Deserialize)]
pub struct ImportHighlightsBody {
    /// filter.json 文件原文
    pub data: String,
}

/// 导入 filter.json，整体替换当前高亮规则
pub async fn import_highlights(
    State(state): State<AppState>,
    Json(body): Json<ImportHighlightsBody>,
) -> ApiResult<Value> {
    let rules = getlog_core::rulefile::parse_filter_file(&body.data)?;
    let count = rules.len();
    let cfg = state.engine.update_config(ConfigPatch {
        highlights: Some(rules),
        ..Default::default()
    })?;
    Ok(Json(json!({
        "ok": true,
        "imported": count,
        "highlights": cfg.highlights,
    })))
}

pub async fn get_log(State(state): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(state.engine.log_status()).unwrap())
}

pub async fn update_log(
    State(state): State<AppState>,
    Json(cfg): Json<LogConfig>,
) -> ApiResult<Value> {
    state.engine.update_config(ConfigPatch {
        log: Some(cfg),
        ..Default::default()
    })?;
    Ok(Json(serde_json::to_value(state.engine.log_status()).unwrap()))
}

#[derive(Debug, Deserialize)]
pub struct LogStartBody {
    pub dir: Option<std::path::PathBuf>,
}

pub async fn log_start(
    State(state): State<AppState>,
    body: Option<Json<LogStartBody>>,
) -> ApiResult<Value> {
    let dir = body.and_then(|Json(b)| b.dir);
    let status = state.engine.start_logging(dir)?;
    Ok(Json(serde_json::to_value(status).unwrap()))
}

pub async fn log_stop(State(state): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(state.engine.stop_logging()).unwrap())
}

#[derive(Debug, Deserialize)]
pub struct LevelBody {
    pub level: bool,
}pub async fn set_dtr(
    State(state): State<AppState>,
    Json(body): Json<LevelBody>,
) -> ApiResult<Value> {
    state.engine.set_dtr(body.level)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn set_rts(
    State(state): State<AppState>,
    Json(body): Json<LevelBody>,
) -> ApiResult<Value> {
    state.engine.set_rts(body.level)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
pub struct BreakBody {
    #[serde(default = "default_break_ms")]
    pub duration_ms: u64,
}

fn default_break_ms() -> u64 {
    200
}

pub async fn send_break(
    State(state): State<AppState>,
    Json(body): Json<BreakBody>,
) -> ApiResult<Value> {
    state.engine.send_break(body.duration_ms)?;
    Ok(Json(json!({ "ok": true })))
}

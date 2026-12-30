use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use getlog_core::autosend::{AutoSendItem, AutoSendStatus};
use getlog_core::config::{AppConfig, ConfigPatch, LogConfig};
use getlog_core::engine::PresetPatch;
use getlog_core::error::CoreError;
use getlog_core::models::{
    ConnectionStatus, LogFrame, LogStatus, PortInfo, PortSettings, SendRequest,
};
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

/// 把可能阻塞的引擎调用（串口读写、磁盘保存、历史帧渲染、延时发送）放到阻塞线程池，
/// 避免占住 tokio 工作线程；同时把 panic/取消统一转换为接口错误。
async fn blocking<T, F>(f: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce() -> getlog_core::Result<T> + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(res) => Ok(res?),
        Err(e) => Err(ApiError(CoreError::Config(format!("后台任务执行失败: {}", e)))),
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

pub async fn list_ports(State(state): State<AppState>) -> ApiResult<Vec<PortInfo>> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || Ok(engine.list_ports())).await?))
}

pub async fn baud_rates(State(state): State<AppState>) -> Json<Vec<u32>> {
    Json(state.engine.standard_baud_rates())
}

pub async fn get_config(State(state): State<AppState>) -> ApiResult<AppConfig> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || Ok(engine.config())).await?))
}

pub async fn update_config(
    State(state): State<AppState>,
    Json(patch): Json<ConfigPatch>,
) -> ApiResult<AppConfig> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || engine.update_config(patch)).await?))
}

pub async fn get_status(State(state): State<AppState>) -> ApiResult<ConnectionStatus> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || Ok(engine.status())).await?))
}

pub async fn connect(
    State(state): State<AppState>,
    body: Option<Json<Option<PortSettings>>>,
) -> ApiResult<ConnectionStatus> {
    let settings = body.and_then(|Json(s)| s);
    let engine = state.engine.clone();
    Ok(Json(blocking(move || engine.connect(settings)).await?))
}

pub async fn disconnect(State(state): State<AppState>) -> ApiResult<ConnectionStatus> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || engine.disconnect()).await?))
}

pub async fn reconnect(State(state): State<AppState>) -> ApiResult<ConnectionStatus> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || engine.reconnect()).await?))
}

pub async fn send(
    State(state): State<AppState>,
    Json(req): Json<SendRequest>,
) -> ApiResult<LogFrame> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || engine.send(req)).await?))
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
    let TimerStartBody {
        interval_ms,
        repeat,
        request,
    } = body;
    let engine = state.engine.clone();
    blocking(move || {
        engine.start_timer(interval_ms, repeat, request)?;
        Ok(json!({ "ok": true }))
    })
    .await
    .map(Json)
}

pub async fn timer_stop(State(state): State<AppState>) -> ApiResult<Value> {
    let engine = state.engine.clone();
    blocking(move || {
        engine.stop_timer();
        Ok(json!({ "ok": true }))
    })
    .await
    .map(Json)
}

/// 前端心跳：桌面窗口模式据此判断界面是否仍在前台存活
pub async fn heartbeat(State(state): State<AppState>) -> Json<Value> {
    state.touch();
    Json(json!({ "ok": true, "idle_exit": state.idle_exit_secs }))
}

pub async fn auto_send_status(State(state): State<AppState>) -> ApiResult<AutoSendStatus> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || Ok(engine.auto_send_status())).await?))
}

pub async fn auto_send_start(State(state): State<AppState>) -> ApiResult<AutoSendStatus> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || engine.start_auto_send()).await?))
}

pub async fn auto_send_stop(State(state): State<AppState>) -> ApiResult<AutoSendStatus> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || Ok(engine.stop_auto_send())).await?))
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
    let data = body.data;
    let engine = state.engine.clone();
    blocking(move || {
        let (imported, status) = engine.import_auto_send(&data)?;
        Ok(json!({
            "ok": true,
            "imported": imported,
            "status": status,
        }))
    })
    .await
    .map(Json)
}

/// 导出当前自动发送列表为 send_list.json
pub async fn auto_send_export(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, ApiError> {
    let engine = state.engine.clone();
    let content = blocking(move || Ok(engine.export_auto_send())).await?;
    Ok((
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
    ))
}

#[derive(Debug, Deserialize)]
pub struct AutoSendItemsBody {
    pub items: Vec<AutoSendItem>,
}

pub async fn auto_send_set_items(
    State(state): State<AppState>,
    Json(body): Json<AutoSendItemsBody>,
) -> ApiResult<AutoSendStatus> {
    let items = body.items;
    let engine = state.engine.clone();
    Ok(Json(
        blocking(move || engine.set_auto_send_items(items)).await?,
    ))
}

pub async fn auto_send_send_item(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<LogFrame> {
    let engine = state.engine.clone();
    Ok(Json(
        blocking(move || engine.send_auto_item(&id)).await?,
    ))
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
) -> ApiResult<Vec<LogFrame>> {
    let engine = state.engine.clone();
    let limit = q.limit.min(20_000);
    let include_filtered = q.include_filtered;
    Ok(Json(
        blocking(move || Ok(engine.frames(limit, include_filtered))).await?,
    ))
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
) -> Result<impl IntoResponse, ApiError> {
    let engine = state.engine.clone();
    let format = q.format;
    let limit = q.limit.min(20_000);
    let ext = if format == "hex" { "hex.log" } else { "log" };
    let content = blocking(move || Ok(engine.export_frames(&format, limit))).await?;
    Ok((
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
    ))
}

pub async fn clear_frames(State(state): State<AppState>) -> ApiResult<Value> {
    let engine = state.engine.clone();
    blocking(move || {
        engine.clear_frames();
        Ok(json!({ "ok": true }))
    })
    .await
    .map(Json)
}

pub async fn clear_counters(State(state): State<AppState>) -> ApiResult<Value> {
    let engine = state.engine.clone();
    blocking(move || {
        engine.clear_counters();
        Ok(json!({ "ok": true }))
    })
    .await
    .map(Json)
}

pub async fn list_presets(State(state): State<AppState>) -> ApiResult<Vec<PresetCommand>> {
    let engine = state.engine.clone();
    Ok(Json(
        blocking(move || Ok(engine.config().presets)).await?,
    ))
}

pub async fn create_preset(
    State(state): State<AppState>,
    Json(preset): Json<PresetCommand>,
) -> ApiResult<PresetCommand> {
    let engine = state.engine.clone();
    Ok(Json(
        blocking(move || engine.add_preset(preset)).await?,
    ))
}

pub async fn update_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(patch): Json<PresetPatch>,
) -> ApiResult<PresetCommand> {
    let engine = state.engine.clone();
    Ok(Json(
        blocking(move || engine.update_preset(&id, patch)).await?,
    ))
}

pub async fn delete_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let engine = state.engine.clone();
    blocking(move || {
        engine.delete_preset(&id)?;
        Ok(json!({ "ok": true }))
    })
    .await
    .map(Json)
}

pub async fn send_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<LogFrame> {
    let engine = state.engine.clone();
    Ok(Json(
        blocking(move || engine.send_preset(&id)).await?,
    ))
}

/// 导出当前高亮规则为 filter.json（与外部串口日志工具的过滤文件格式互通）
pub async fn export_highlights(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, ApiError> {
    let engine = state.engine.clone();
    let content = blocking(move || {
        let rules = engine.config().highlights;
        Ok(getlog_core::rulefile::render_filter_file(&rules))
    })
    .await?;
    Ok((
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
    ))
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
    let data = body.data.clone();
    let engine = state.engine.clone();
    blocking(move || {
        let rules = getlog_core::rulefile::parse_filter_file(&data)?;
        let count = rules.len();
        let cfg = engine.update_config(ConfigPatch {
            highlights: Some(rules),
            ..Default::default()
        })?;
        Ok(json!({
            "ok": true,
            "imported": count,
            "highlights": cfg.highlights,
        }))
    })
    .await
    .map(Json)
}

pub async fn get_log(State(state): State<AppState>) -> ApiResult<LogStatus> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || Ok(engine.log_status())).await?))
}

pub async fn update_log(
    State(state): State<AppState>,
    Json(cfg): Json<LogConfig>,
) -> ApiResult<LogStatus> {
    let engine = state.engine.clone();
    blocking(move || {
        engine.update_config(ConfigPatch {
            log: Some(cfg),
            ..Default::default()
        })?;
        Ok(engine.log_status())
    })
    .await
    .map(Json)
}

#[derive(Debug, Deserialize)]
pub struct LogStartBody {
    pub dir: Option<std::path::PathBuf>,
}

pub async fn log_start(
    State(state): State<AppState>,
    body: Option<Json<LogStartBody>>,
) -> ApiResult<LogStatus> {
    let dir = body.and_then(|Json(b)| b.dir);
    let engine = state.engine.clone();
    Ok(Json(
        blocking(move || engine.start_logging(dir)).await?,
    ))
}

pub async fn log_stop(State(state): State<AppState>) -> ApiResult<LogStatus> {
    let engine = state.engine.clone();
    Ok(Json(blocking(move || Ok(engine.stop_logging())).await?))
}

#[derive(Debug, Deserialize)]
pub struct LevelBody {
    pub level: bool,
}

pub async fn set_dtr(
    State(state): State<AppState>,
    Json(body): Json<LevelBody>,
) -> ApiResult<Value> {
    let engine = state.engine.clone();
    blocking(move || {
        engine.set_dtr(body.level)?;
        Ok(json!({ "ok": true }))
    })
    .await
    .map(Json)
}

pub async fn set_rts(
    State(state): State<AppState>,
    Json(body): Json<LevelBody>,
) -> ApiResult<Value> {
    let engine = state.engine.clone();
    blocking(move || {
        engine.set_rts(body.level)?;
        Ok(json!({ "ok": true }))
    })
    .await
    .map(Json)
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
    let engine = state.engine.clone();
    blocking(move || {
        engine.send_break(body.duration_ms)?;
        Ok(json!({ "ok": true }))
    })
    .await
    .map(Json)
}

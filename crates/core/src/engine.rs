use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use serialport::SerialPort;
use tokio::sync::broadcast;

use crate::autosend::{
    render_send_list, AutoSendItem, AutoSendItemStatus, AutoSendStatus, MAX_INTERVAL_MS,
    MIN_INTERVAL_MS,
};
use crate::codec::{append_line_ending, decode_bytes, encode_text, format_hex, parse_hex};
use crate::config::{
    default_config_path, is_writable_dir, legacy_config_paths, migrate_log_dir, portable_log_dir,
    portable_temp_dir, resolve_log_dir, AppConfig, ConfigPatch, DisplayConfig, UiConfig,
    DEFAULT_LOG_DIR_NAME,
};
use crate::error::{CoreError, Result};
use crate::filter::FilterMatcher;
use crate::frame::{FrameConfig, Framer};
use crate::highlight::HighlightMatcher;
use crate::logger::{empty_status, LogWriter};
use crate::models::{
    ConnectionStatus, Direction, EngineEvent, HighlightSpan, LogFormat, LogFrame, LogStatus,
    PortInfo, PortSettings, SendRequest, StoredFrame,
};
use crate::port;
use crate::preset::{new_id, PresetCommand};
use crate::transfer::RawDoc;

struct PortHandle {
    generation: u64,
    port: Arc<Mutex<Box<dyn SerialPort>>>,
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
}

struct TimerHandle {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// 自动发送调度线程句柄
struct AutoSendHandle {
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    progress: Arc<Mutex<HashMap<String, u32>>>,
    thread: JoinHandle<()>,
}

struct ScannerHandle {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// 断线自动重连线程句柄
struct ReconnectHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

struct RenderCache {
    display: DisplayConfig,
    filter: FilterMatcher,
    highlight: HighlightMatcher,
    /// 日志写入相关配置缓存，避免接收热路径每帧读取配置锁
    log_include_tx: bool,
    log_format: LogFormat,
    /// 已显示帧的高亮冻结记录（帧 id -> 当时的文本与命中区间）。
    /// 过滤规则的勾选变更只影响之后到达的新帧，历史帧保持原高亮，不回溯也不消失。
    frozen_highlights: Arc<Mutex<HashMap<u64, (String, Vec<HighlightSpan>)>>>,
}

impl RenderCache {
    fn build(cfg: &AppConfig) -> Self {
        Self {
            display: cfg.display.clone(),
            filter: FilterMatcher::new(&cfg.filter),
            highlight: HighlightMatcher::new(&cfg.highlights),
            log_include_tx: cfg.log.include_tx,
            log_format: cfg.log.format,
            frozen_highlights: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 规则变更重建匹配器时沿用已有帧的高亮冻结记录
    fn rebuild(&self, cfg: &AppConfig) -> Self {
        let mut next = Self::build(cfg);
        next.frozen_highlights = self.frozen_highlights.clone();
        next
    }
}

/// 连接状态与接收统计合并到同一把锁，减少接收热路径的锁操作次数
struct RuntimeStats {
    status: ConnectionStatus,
    last_frame_at: Option<DateTime<Local>>,
    rx_samples: VecDeque<(Instant, u64)>,
    last_stats_emit: Option<Instant>,
}

impl RuntimeStats {
    fn new() -> Self {
        Self {
            status: ConnectionStatus::default(),
            last_frame_at: None,
            rx_samples: VecDeque::new(),
            last_stats_emit: None,
        }
    }
}

struct EngineInner {
    config: RwLock<AppConfig>,
    config_path: PathBuf,
    /// 配置文件读写的串行化锁，避免同步保存与后台防抖保存互相覆盖临时文件
    config_io: Mutex<()>,
    stats: Mutex<RuntimeStats>,
    frames: Mutex<VecDeque<Arc<StoredFrame>>>,
    /// 配置版本号：读线程据此判断分帧配置是否需要刷新
    config_version: AtomicU64,
    /// 引擎事件回调（GUI 用于事件驱动重绘，避免空转轮询）
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    render: RwLock<Arc<RenderCache>>,
    event_tx: broadcast::Sender<EngineEvent>,
    port: Mutex<Option<PortHandle>>,
    log: Mutex<Option<LogWriter>>,
    /// 手动录制写入器（与自动会话日志独立，先写入 temp/ 再重命名保存）
    record: Mutex<Option<LogWriter>>,
    timer: Mutex<Option<TimerHandle>>,
    auto_send: Mutex<Option<AutoSendHandle>>,
    scanner: Mutex<Option<ScannerHandle>>,
    reconnect: Mutex<Option<ReconnectHandle>>,
    /// 发送历史防抖落盘：脏标记 + 条件变量唤醒后台保存线程
    save_dirty: Arc<(Mutex<bool>, Condvar)>,
    saver_stop: Arc<AtomicBool>,
    saver: Mutex<Option<JoinHandle<()>>>,
    next_frame_id: AtomicU64,
    next_generation: AtomicU64,
}

impl EngineInner {
    /// 所有配置文件保存都经过这里串行化；调用方通常已持有 config 读/写锁，
    /// 统一按 config → config_io 的顺序加锁以避免死锁。
    fn save_config_locked(&self, cfg: &AppConfig) -> Result<()> {
        let _io = self.config_io.lock().unwrap();
        cfg.save(&self.config_path)
    }
}

/// 串口后端核心引擎：与 UI 完全解耦，可被 egui / Tauri / Web 服务 / CLI 任意复用
pub struct SerialEngine {
    inner: Arc<EngineInner>,
}

impl SerialEngine {
    pub fn new(config_path: Option<PathBuf>) -> Result<Arc<Self>> {
        let path = config_path.unwrap_or_else(default_config_path);
        // 首次运行：自动从旧版位置（exe 根目录 config.json / config/getlog.json）
        // 迁移到新的 config/config.json，旧文件保留不删除
        if !path.exists() {
            for legacy in legacy_config_paths() {
                if legacy != path && legacy.exists() {
                    let cfg = AppConfig::load_or_default(&legacy);
                    if cfg.save(&path).is_ok() {
                        break;
                    }
                }
            }
        }
        let legacy_log_dir = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| {
                v.get("log")
                    .and_then(|l| l.get("dir"))
                    .and_then(|d| d.as_str())
                    .map(|s| migrate_log_dir(std::path::Path::new(s)))
            })
            .unwrap_or(false);
        let mut cfg = AppConfig::load_or_default(&path);
        let migrated_log_dir = migrate_log_dir(&cfg.log.dir) || legacy_log_dir;
        if migrate_log_dir(&cfg.log.dir) {
            cfg.log.dir = PathBuf::from(DEFAULT_LOG_DIR_NAME);
        }
        // 解析实际目录（默认 log 为 exe 同目录下的 log/，不存在则自动创建）
        let resolved_log_dir = resolve_log_dir(&cfg.log.dir);
        if !is_writable_dir(&resolved_log_dir) {
            cfg.log.dir = portable_temp_dir();
        }
        cfg.log.enabled = true;
        cfg.log.auto_start_on_connect = true;
        let _ = std::fs::create_dir_all(resolve_log_dir(&cfg.log.dir));
        let _ = std::fs::create_dir_all(portable_temp_dir());
        // 首次运行（或从旧默认 D:\LOG 迁移）时写回配置，便于直接拷贝迁移设置
        if !path.exists() || migrated_log_dir {
            let _ = cfg.save(&path);
        }
        let (event_tx, _) = broadcast::channel(1024);
        let render = Arc::new(RenderCache::build(&cfg));

        let inner = Arc::new(EngineInner {
            render: RwLock::new(render),
            config: RwLock::new(cfg),
            config_path: path,
            config_io: Mutex::new(()),
            stats: Mutex::new(RuntimeStats::new()),
            frames: Mutex::new(VecDeque::new()),
            config_version: AtomicU64::new(0),
            wake: Mutex::new(None),
            event_tx,
            port: Mutex::new(None),
            log: Mutex::new(None),
            record: Mutex::new(None),
            timer: Mutex::new(None),
            auto_send: Mutex::new(None),
            scanner: Mutex::new(None),
            reconnect: Mutex::new(None),
            save_dirty: Arc::new((Mutex::new(false), Condvar::new())),
            saver_stop: Arc::new(AtomicBool::new(false)),
            saver: Mutex::new(None),
            next_frame_id: AtomicU64::new(1),
            next_generation: AtomicU64::new(1),
        });

        start_scanner(&inner);
        start_config_saver(&inner);
        Ok(Arc::new(Self { inner }))
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.inner.event_tx.subscribe()
    }

    /// 注册事件唤醒回调：每次事件广播后调用，桌面端用它触发即时重绘
    pub fn set_event_wake<F>(&self, f: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        *self.inner.wake.lock().unwrap() = Some(Arc::new(f));
    }

    pub fn config_path(&self) -> PathBuf {
        self.inner.config_path.clone()
    }

    pub fn config(&self) -> AppConfig {
        self.inner.config.read().unwrap().clone()
    }

    pub fn status(&self) -> ConnectionStatus {
        compute_status(&self.inner)
    }

    pub fn log_status(&self) -> LogStatus {
        let guard = self.inner.log.lock().unwrap();
        match guard.as_ref() {
            Some(w) => w.status(),
            None => {
                let cfg = self.inner.config.read().unwrap();
                empty_status(&cfg.log)
            }
        }
    }

    pub fn list_ports(&self) -> Vec<PortInfo> {
        port::list_ports()
    }

    pub fn standard_baud_rates(&self) -> Vec<u32> {
        crate::config::standard_baud_rates()
    }

    /// 打开串口；传入 settings 时同时更新持久配置
    pub fn connect(&self, settings: Option<PortSettings>) -> Result<ConnectionStatus> {
        connect_inner(&self.inner, settings)
    }

    pub fn disconnect(&self) -> Result<ConnectionStatus> {
        disconnect_inner(&self.inner)
    }

    pub fn reconnect(&self) -> Result<ConnectionStatus> {
        let settings = self.inner.config.read().unwrap().port.clone();
        connect_inner(&self.inner, Some(settings))
    }

    /// 仅保存界面布局偏好（栏宽、折叠状态、列宽、窗口尺寸等），不触发重渲染与配置事件
    pub fn update_ui_config(&self, ui: UiConfig) -> Result<()> {
        let mut cfg = self.inner.config.write().unwrap();
        if cfg.ui == ui {
            return Ok(());
        }
        cfg.ui = ui;
        self.inner.save_config_locked(&cfg)
    }

    pub fn update_config(&self, patch: ConfigPatch) -> Result<AppConfig> {
        update_config_inner(&self.inner, patch)
    }

    pub fn save_config(&self) -> Result<()> {
        let cfg = self.inner.config.read().unwrap();
        self.inner.save_config_locked(&cfg)
    }

    /// 发送指令：支持文本/HEX、独立行尾，失败时不写入统计
    pub fn send(&self, req: SendRequest) -> Result<LogFrame> {
        send_inner(&self.inner, req)
    }

    pub fn send_preset(&self, id: &str) -> Result<LogFrame> {
        let cfg = self.inner.config.read().unwrap();
        let preset = cfg
            .presets
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| CoreError::PresetNotFound(id.into()))?
            .clone();
        drop(cfg);
        // 固定指令点击即发，delay/delay_ms 参数仅为兼容导入格式保留，不再延时；
        // 内容按原样发送，行尾始终跟随左侧「发送设置」的全局 \r\n 勾选
        send_inner(
            &self.inner,
            SendRequest {
                data: preset.content,
                format: Some(preset.format),
                line_ending: None,
            },
        )
    }

    pub fn start_timer(&self, interval_ms: u64, repeat: u32, req: SendRequest) -> Result<()> {
        start_timer_inner(&self.inner, interval_ms, repeat, req)
    }

    pub fn stop_timer(&self) {
        stop_timer_inner(&self.inner);
    }

    /// 自动发送列表与运行状态
    pub fn auto_send_status(&self) -> AutoSendStatus {
        auto_send_status_inner(&self.inner)
    }

    /// 开始自动发送（按每条指令的周期循环发送，repeat=0 表示不限次数）
    pub fn start_auto_send(&self) -> Result<AutoSendStatus> {
        start_auto_send_inner(&self.inner)
    }

    /// 停止自动发送
    pub fn stop_auto_send(&self) -> AutoSendStatus {
        stop_auto_send_inner(&self.inner)
    }

    /// 整体替换自动发送列表（前端表格编辑后保存）
    pub fn set_auto_send_items(&self, items: Vec<AutoSendItem>) -> Result<AutoSendStatus> {
        set_auto_send_items_inner(&self.inner, items)
    }

    /// 导入 send_list.json，返回 (导入条数, 最新状态)
    pub fn import_auto_send(&self, data: &str) -> Result<(usize, AutoSendStatus)> {
        let default_interval = self.inner.config.read().unwrap().send.timer_interval_ms;
        let items = crate::autosend::parse_send_list(data, default_interval)?;
        let count = items.len();
        let status = set_auto_send_items_inner(&self.inner, items)?;
        Ok((count, status))
    }

    /// 导出为 send_list.json 文本
    pub fn export_auto_send(&self) -> String {
        let items = self.inner.config.read().unwrap().auto_send.items.clone();
        render_send_list(&items)
    }

    /// 记录 / 清除自动发送导入来源（原始 JSON 与字段快照），用于原样导出
    pub fn set_auto_raw(&self, raw: Option<RawDoc>) -> Result<()> {
        let mut cfg = self.inner.config.write().unwrap();
        cfg.auto_raw = raw;
        self.inner.save_config_locked(&cfg)
    }

    /// 记录 / 清除固定指令导入来源（原始 JSON 与字段快照），用于原样导出
    pub fn set_preset_raw(&self, raw: Option<RawDoc>) -> Result<()> {
        let mut cfg = self.inner.config.write().unwrap();
        cfg.preset_raw = raw;
        self.inner.save_config_locked(&cfg)
    }

    /// 立即发送自动发送列表中的某一条
    pub fn send_auto_item(&self, id: &str) -> Result<LogFrame> {
        let item = self
            .inner
            .config
            .read()
            .unwrap()
            .auto_send
            .items
            .iter()
            .find(|i| i.id == id)
            .cloned()
            .ok_or_else(|| CoreError::Config(format!("找不到自动发送项: {}", id)))?;
        send_inner_opts(
            &self.inner,
            SendRequest {
                data: item.content,
                format: Some(item.format),
                // 内容按原样发送，行尾始终跟随全局 \r\n 勾选
                line_ending: None,
            },
            false,
        )
    }

    /// 渲染最近 limit 帧（JSON / 导出用，强制生成 HEX 字段）
    pub fn frames(&self, limit: usize, include_filtered: bool) -> Vec<LogFrame> {
        self.frames_inner(limit, include_filtered, true)
    }

    /// 渲染最近 limit 帧（GUI 显示用：文本模式下不生成 HEX，减少无用计算）
    pub fn frames_for_display(&self, limit: usize, include_filtered: bool) -> Vec<LogFrame> {
        self.frames_inner(limit, include_filtered, false)
    }

    fn frames_inner(&self, limit: usize, include_filtered: bool, force_hex: bool) -> Vec<LogFrame> {
        let cache = self.inner.render.read().unwrap().clone();
        // 仅在锁内做 Arc 快照，渲染过程不再持有帧锁，避免阻塞串口接收线程写入新帧
        let snapshot: Vec<Arc<StoredFrame>> = {
            let frames = self.inner.frames.lock().unwrap();
            frames.iter().cloned().collect()
        };
        let need_hex = force_hex
            || cache.display.mode == crate::models::DisplayMode::Hex
            || cache.log_format == LogFormat::Hex;
        let mut out = Vec::new();
        for stored in snapshot.iter().rev() {
            let rendered = render_stored_frame(stored, &cache, need_hex);
            if include_filtered || !rendered.filtered_out {
                out.push(rendered);
                if out.len() >= limit {
                    break;
                }
            }
        }
        out.reverse();
        out
    }

    /// 导出当前接收缓冲（text / hex / raw），对应设计稿「导出」按钮
    pub fn export_frames(&self, format: &str, limit: usize) -> String {
        let frames = self.frames_inner(limit, true, format == "hex");
        let mut out = String::new();
        for f in frames {
            if f.direction == Direction::System {
                continue;
            }
            let body = if format == "hex" { &f.hex } else { &f.text };
            match format {
                "raw" => out.push_str(body),
                _ => {
                    let dir = match f.direction {
                        Direction::Rx => "RX",
                        Direction::Tx => "TX",
                        Direction::System => "系统",
                    };
                    if f.timestamp_text.is_empty() {
                        out.push_str(&format!("{} {}\n", dir, body));
                    } else {
                        out.push_str(&format!("{} {} {}\n", f.timestamp_text, dir, body));
                    }
                }
            }
        }
        out
    }

    pub fn clear_frames(&self) {
        self.inner.frames.lock().unwrap().clear();
        let mut rt = self.inner.stats.lock().unwrap();
        rt.last_frame_at = None;
        rt.rx_samples.clear();
    }

    pub fn clear_counters(&self) {
        let status = {
            let mut rt = self.inner.stats.lock().unwrap();
            rt.status.tx_bytes = 0;
            rt.status.rx_bytes = 0;
            rt.status.frames = 0;
            rt.status.clone()
        };
        emit(&self.inner, EngineEvent::ConnectionChanged { status });
    }

    pub fn set_presets(&self, presets: Vec<PresetCommand>) -> Result<Vec<PresetCommand>> {
        let mut cfg = self.inner.config.write().unwrap();
        cfg.presets = presets.clone();
        let result = cfg.presets.clone();
        self.inner.save_config_locked(&cfg)?;
        drop(cfg);
        emit(
            &self.inner,
            EngineEvent::PresetsChanged {
                presets: result.clone(),
            },
        );
        Ok(result)
    }

    pub fn add_preset(&self, mut preset: PresetCommand) -> Result<PresetCommand> {
        let mut cfg = self.inner.config.write().unwrap();
        if preset.id.is_empty() {
            preset.id = new_id();
        }
        if preset.order == 0 {
            preset.order = cfg.presets.len() as i32;
        }
        cfg.presets.push(preset.clone());
        cfg.presets.sort_by_key(|p| p.order);
        let all = cfg.presets.clone();
        self.inner.save_config_locked(&cfg)?;
        drop(cfg);
        emit(&self.inner, EngineEvent::PresetsChanged { presets: all });
        Ok(preset)
    }

    pub fn update_preset(&self, id: &str, patch: PresetPatch) -> Result<PresetCommand> {
        let mut cfg = self.inner.config.write().unwrap();
        let item = cfg
            .presets
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| CoreError::PresetNotFound(id.into()))?;
        if let Some(v) = patch.title {
            item.title = v;
        }
        if let Some(v) = patch.description {
            item.description = v;
        }
        if let Some(v) = patch.delay_ms {
            item.delay_ms = v;
        }
        if let Some(v) = patch.content {
            item.content = v;
        }
        if let Some(v) = patch.format {
            item.format = v;
        }
        if let Some(v) = patch.line_ending {
            item.line_ending = v;
        }
        if let Some(v) = patch.pinned {
            item.pinned = v;
        }
        if let Some(v) = patch.group {
            item.group = v;
        }
        if let Some(v) = patch.enabled {
            item.enabled = v;
        }
        if let Some(v) = patch.shortcut {
            item.shortcut = v;
        }
        if let Some(v) = patch.order {
            item.order = v;
        }
        let updated = item.clone();
        cfg.presets.sort_by_key(|p| p.order);
        let all = cfg.presets.clone();
        self.inner.save_config_locked(&cfg)?;
        drop(cfg);
        emit(&self.inner, EngineEvent::PresetsChanged { presets: all });
        Ok(updated)
    }

    pub fn delete_preset(&self, id: &str) -> Result<()> {
        let mut cfg = self.inner.config.write().unwrap();
        let before = cfg.presets.len();
        cfg.presets.retain(|p| p.id != id);
        if cfg.presets.len() == before {
            return Err(CoreError::PresetNotFound(id.into()));
        }
        let all = cfg.presets.clone();
        self.inner.save_config_locked(&cfg)?;
        drop(cfg);
        emit(&self.inner, EngineEvent::PresetsChanged { presets: all });
        Ok(())
    }

    pub fn start_logging(&self, dir_override: Option<PathBuf>) -> Result<LogStatus> {
        start_logging_inner(&self.inner, dir_override)
    }

    pub fn stop_logging(&self) -> LogStatus {
        stop_logging_inner(&self.inner)
    }

    /// 手动录制状态（与串口自动日志独立）
    pub fn record_status(&self) -> Option<LogStatus> {
        self.inner
            .record
            .lock()
            .unwrap()
            .as_ref()
            .map(|w| w.status())
    }

    /// 开始录制：在软件 temp/ 目录另建一个独立 .log 文件
    pub fn start_recording(&self) -> Result<LogStatus> {
        start_recording_inner(&self.inner)
    }

    /// 结束录制并关闭文件，返回临时文件路径，供界面弹窗重命名
    pub fn stop_recording(&self) -> Option<LogStatus> {
        stop_recording_inner(&self.inner)
    }

    /// 将录制完成的临时文件重命名 / 移动到用户指定的文件夹
    pub fn save_recorded_file(
        &self,
        from: &std::path::Path,
        new_name: &str,
        new_dir: &std::path::Path,
    ) -> Result<PathBuf> {
        let stem = sanitize_file_name(new_name);
        let stem = if stem.is_empty() {
            from.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "recording".into())
        } else {
            stem
        };
        std::fs::create_dir_all(new_dir)?;
        let base = new_dir.join(format!("{}.log", stem));
        let target = if base.exists() {
            next_available_path(&base)
        } else {
            base
        };
        match std::fs::rename(from, &target) {
            Ok(()) => {}
            Err(_) => {
                // 跨盘符移动时 rename 会失败，回退复制 + 删除
                std::fs::copy(from, &target)?;
                let _ = std::fs::remove_file(from);
            }
        }
        Ok(target)
    }

    pub fn set_dtr(&self, level: bool) -> Result<()> {
        with_port(&self.inner, |p| p.write_data_terminal_ready(level))?;
        let status = {
            let mut rt = self.inner.stats.lock().unwrap();
            rt.status.dtr = level;
            rt.status.clone()
        };
        emit(&self.inner, EngineEvent::ConnectionChanged { status });
        Ok(())
    }

    pub fn set_rts(&self, level: bool) -> Result<()> {
        with_port(&self.inner, |p| p.write_request_to_send(level))?;
        let status = {
            let mut rt = self.inner.stats.lock().unwrap();
            rt.status.rts = level;
            rt.status.clone()
        };
        emit(&self.inner, EngineEvent::ConnectionChanged { status });
        Ok(())
    }

    pub fn send_break(&self, duration_ms: u64) -> Result<()> {
        let dur = Duration::from_millis(duration_ms.min(5000));
        // 只短暂持有串口锁发送 break 起始信号，等待期间释放锁避免阻塞其他发送
        let port_arc = {
            let guard = self.inner.port.lock().unwrap();
            let handle = guard.as_ref().ok_or(CoreError::NotConnected)?;
            handle.port.clone()
        };
        {
            let port = port_arc.lock().unwrap();
            port.set_break()?;
        }
        thread::sleep(dur);
        let port = port_arc.lock().unwrap();
        port.clear_break()?;
        Ok(())
    }

    pub fn shutdown(&self) {
        stop_recording_inner(&self.inner);
        stop_timer_inner(&self.inner);
        stop_auto_send_inner(&self.inner);
        if let Some(scanner) = self.inner.scanner.lock().unwrap().take() {
            scanner.stop.store(true, Ordering::Relaxed);
            let _ = scanner.thread.join();
        }
        disconnect_inner(&self.inner).ok();
        // 停止后台配置保存线程并把最新配置（含发送历史）落盘
        self.inner.saver_stop.store(true, Ordering::Relaxed);
        self.inner.save_dirty.1.notify_all();
        if let Some(saver) = self.inner.saver.lock().unwrap().take() {
            let _ = saver.join();
        }
        let cfg = self.inner.config.read().unwrap();
        let _ = self.inner.save_config_locked(&cfg);
    }
}

#[derive(Debug, Default, serde::Deserialize)]
pub struct PresetPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub delay_ms: Option<u64>,
    pub content: Option<String>,
    pub format: Option<crate::models::SendFormat>,
    pub line_ending: Option<Option<crate::models::LineEnding>>,
    pub pinned: Option<bool>,
    pub group: Option<String>,
    pub enabled: Option<bool>,
    pub shortcut: Option<Option<String>>,
    pub order: Option<i32>,
}

fn emit(inner: &EngineInner, event: EngineEvent) {
    if let EngineEvent::Error { message } = &event {
        tracing::warn!(target: "getlog", "{}", message);
    }
    let _ = inner.event_tx.send(event);
    // 先克隆回调再释放锁，避免持锁调用外部代码
    let wake = inner.wake.lock().unwrap().clone();
    if let Some(wake) = wake {
        wake();
    }
}

fn compute_status_from(rt: &mut RuntimeStats) -> ConnectionStatus {
    let mut st = rt.status.clone();
    if st.connected {
        let now = Instant::now();
        while rt
            .rx_samples
            .front()
            .is_some_and(|&(t, _)| now.duration_since(t).as_secs_f64() > 3.0)
        {
            rt.rx_samples.pop_front();
        }
        let total: u64 = rt.rx_samples.iter().map(|&(_, n)| n).sum();
        st.rx_rate_bps = total as f64 / 3.0;
        if let Some(at) = st.connected_at {
            st.duration_secs = (Local::now() - at).num_seconds().max(0) as u64;
        }
    }
    st
}

fn compute_status(inner: &EngineInner) -> ConnectionStatus {
    let mut rt = inner.stats.lock().unwrap();
    compute_status_from(&mut rt)
}

fn frame_config(cfg: &AppConfig) -> FrameConfig {
    FrameConfig {
        mode: cfg.display.frame_mode,
        newline: cfg.display.newline_mode,
        frame_gap_ms: cfg.display.frame_gap_ms,
        hex_bytes_per_line: cfg.display.hex_bytes_per_line,
        max_frame_bytes: 64 * 1024,
    }
}

/// 仅影响历史帧渲染/日志写入的配置字段是否变化；
/// 自动滚动等与渲染无关的开关变化时无需重建过滤器与高亮正则
fn render_inputs_equal(a: &AppConfig, b: &AppConfig) -> bool {
    a.filter == b.filter
        && a.highlights == b.highlights
        && a.display.mode == b.display.mode
        && a.display.encoding == b.display.encoding
        && a.display.timestamp_format == b.display.timestamp_format
        && a.display.show_echo == b.display.show_echo
        && a.display.filter_tx == b.display.filter_tx
        && a.display.max_history_frames == b.display.max_history_frames
        && a.log.include_tx == b.log.include_tx
        && a.log.format == b.log.format
}

fn render_stored_frame(stored: &StoredFrame, cache: &RenderCache, need_hex: bool) -> LogFrame {
    let (hex, text) = if stored.direction == Direction::System {
        (
            String::new(),
            stored.system_text.clone().unwrap_or_default(),
        )
    } else {
        match cache.display.mode {
            crate::models::DisplayMode::Text => {
                let text = decode_bytes(stored.raw.as_slice(), cache.display.encoding);
                let hex = if need_hex {
                    format_hex(stored.raw.as_slice(), true)
                } else {
                    String::new()
                };
                (hex, text)
            }
            crate::models::DisplayMode::Hex => {
                let h = format_hex(stored.raw.as_slice(), true);
                (h.clone(), h)
            }
        }
    };
    // 过滤器与高亮共用同一份小写副本，避免同一帧重复 to_lowercase
    let lower_owned: Option<String> =
        if cache.filter.wants_lowercase(&text) || cache.highlight.wants_lowercase(&text) {
            Some(text.to_lowercase())
        } else {
            None
        };
    let lower = lower_owned.as_deref();
    let should_filter = stored.direction != Direction::System
        && (stored.direction == Direction::Rx || cache.display.filter_tx);
    let filtered_out = should_filter && cache.filter.is_filtered_prepared(&text, lower);
    let highlights = {
        let mut frozen = cache.frozen_highlights.lock().unwrap();
        match frozen.get(&stored.id) {
            // 同一帧文本未变时沿用首次渲染的高亮，避免勾选变化回溯历史
            Some((saved_text, spans)) if *saved_text == text => spans.clone(),
            _ => {
                let spans = cache.highlight.find_spans_prepared(&text, lower);
                if stored.direction != Direction::System {
                    if frozen.len() >= 8000 {
                        let cutoff = stored.id.saturating_sub(8000);
                        frozen.retain(|&id, _| id >= cutoff);
                        if frozen.len() >= 8000 {
                            frozen.clear();
                        }
                    }
                    frozen.insert(stored.id, (text.clone(), spans.clone()));
                }
                spans
            }
        }
    };
    LogFrame {
        id: stored.id,
        direction: stored.direction,
        timestamp: stored.timestamp,
        delta_ms: stored.delta_ms,
        timestamp_text: cache
            .display
            .timestamp_format
            .format(&stored.timestamp, stored.delta_ms),
        raw: stored.raw.clone(),
        text,
        hex,
        filtered_out,
        highlights,
    }
}

/// 日志分析（界面高亮汇总 / 过滤文件）的判定：仅当前会话中可见且命中高亮的帧
fn analyzed_for_log(frame: &LogFrame, direction: Direction, show_echo: bool) -> bool {
    let visible = !frame.filtered_out
        && direction != Direction::System
        && (direction == Direction::Rx || show_echo);
    visible && !frame.highlights.is_empty()
}

/// 把一帧写入自动日志与录制文件。
///
/// 与是否在界面上显示无关：只要设置里开启了「日志包含发送内容」，任何路径
/// （手动发送、固定指令、自动发送、定时发送）的接收与发送内容都会落盘；
/// 接收帧始终写入。日志内容基于原始字节与日志编码渲染，不受清屏或显示模式影响。
fn persist_frame(
    inner: &EngineInner,
    frame: &LogFrame,
    cache: &RenderCache,
    direction: Direction,
    now: DateTime<Local>,
) {
    let (include_tx, log_format) = (cache.log_include_tx, cache.log_format);
    if !(direction == Direction::Rx || include_tx) {
        return;
    }
    // Hex 显示 + 文本日志时才需要额外解码一次；其余组合直接复用已渲染字段
    let log_owned;
    let log_frame: &LogFrame =
        if log_format == LogFormat::Text && cache.display.mode == crate::models::DisplayMode::Hex {
            log_owned = LogFrame {
                id: frame.id,
                direction: frame.direction,
                timestamp: frame.timestamp,
                delta_ms: frame.delta_ms,
                timestamp_text: String::new(),
                raw: frame.raw.clone(),
                text: decode_bytes(frame.raw.as_slice(), cache.display.encoding),
                hex: String::new(),
                filtered_out: frame.filtered_out,
                highlights: Vec::new(),
            };
            &log_owned
        } else {
            frame
        };
    // 与界面「日志分析」一致：命中高亮规则、未被显示过滤器隐藏且会显示在当前会话中的帧
    let analyzed = analyzed_for_log(frame, direction, cache.display.show_echo);
    let mut log_err = None;
    let mut log_disabled = false;
    {
        let mut guard = inner.log.lock().unwrap();
        if let Some(writer) = guard.as_mut() {
            if let Err(e) = writer.write_frame_analyzed(log_frame, now, analyzed) {
                // 写失败后停止该写入器，只提示一次，避免磁盘满时每帧刷屏广播错误
                *guard = None;
                log_disabled = true;
                log_err = Some(format!("写入日志失败，已停止自动日志: {}", e));
            }
        }
    }
    if let Some(message) = log_err {
        emit(inner, EngineEvent::Error { message });
    }
    if log_disabled {
        let status = {
            let cfg = inner.config.read().unwrap();
            empty_status(&cfg.log)
        };
        emit(inner, EngineEvent::LogChanged { status });
    }

    let mut rec_err = None;
    let mut rec_failed = false;
    {
        let mut guard = inner.record.lock().unwrap();
        if let Some(writer) = guard.as_mut() {
            if let Err(e) = writer.write_frame(log_frame, now) {
                *guard = None;
                rec_failed = true;
                rec_err = Some(format!("写入录制文件失败，已停止录制: {}", e));
            }
        }
    }
    if let Some(message) = rec_err {
        emit(inner, EngineEvent::Error { message });
    }
    if rec_failed {
        emit(inner, EngineEvent::RecordChanged { status: None });
    }
}

/// 插入一行系统提示（对应设计稿「系统」徽标），同时进入历史与 WS 推送
fn post_system(inner: &EngineInner, level: &str, message: impl Into<String>) {
    let message = message.into();
    let now = Local::now();
    let id = inner.next_frame_id.fetch_add(1, Ordering::Relaxed);
    let stored = StoredFrame {
        id,
        direction: Direction::System,
        timestamp: now,
        delta_ms: 0.0,
        raw: Arc::new(Vec::new()),
        system_text: Some(message.clone()),
    };
    {
        let max_frames = inner
            .render
            .read()
            .unwrap()
            .display
            .max_history_frames
            .max(100);
        let mut frames = inner.frames.lock().unwrap();
        frames.push_back(Arc::new(stored));
        while frames.len() > max_frames {
            frames.pop_front();
        }
    }
    emit(
        inner,
        EngineEvent::System {
            id,
            message,
            level: level.to_string(),
            timestamp: now,
        },
    );
}

fn ingest_frame(
    inner: &EngineInner,
    direction: Direction,
    raw: Vec<u8>,
    started_at: DateTime<Local>,
    need_return: bool,
) -> Option<LogFrame> {
    if raw.is_empty() {
        return None;
    }
    let now = Local::now();
    let id = inner.next_frame_id.fetch_add(1, Ordering::Relaxed);
    let raw_len = raw.len() as u64;
    let raw = Arc::new(raw);
    let cache = inner.render.read().unwrap().clone();

    // 一次性完成帧间隔、接收速率采样与状态计数，减少热路径锁次数
    let delta_ms = {
        let mut rt = inner.stats.lock().unwrap();
        let delta = match rt.last_frame_at {
            Some(t) => (started_at - t).num_microseconds().unwrap_or(0) as f64 / 1000.0,
            None => 0.0,
        };
        rt.last_frame_at = Some(started_at);
        if direction == Direction::Rx {
            rt.status.rx_bytes = rt.status.rx_bytes.saturating_add(raw_len);
            rt.status.frames = rt.status.frames.saturating_add(1);
            let now_instant = Instant::now();
            rt.rx_samples.push_back((now_instant, raw_len));
            while rt
                .rx_samples
                .front()
                .is_some_and(|&(t, _)| now_instant.duration_since(t).as_secs_f64() > 3.0)
            {
                rt.rx_samples.pop_front();
            }
        }
        delta.max(0.0)
    };
    let stored = Arc::new(StoredFrame {
        id,
        direction,
        timestamp: started_at,
        delta_ms,
        raw: raw.clone(),
        system_text: None,
    });

    {
        let max_frames = cache.display.max_history_frames.max(100);
        let mut frames = inner.frames.lock().unwrap();
        frames.push_back(stored.clone());
        while frames.len() > max_frames {
            frames.pop_front();
        }
    }

    let need_hex = need_return
        || cache.display.mode == crate::models::DisplayMode::Hex
        || cache.log_format == LogFormat::Hex;
    let frame = Arc::new(render_stored_frame(&stored, &cache, need_hex));

    // 日志始终基于原始字节与显示编码渲染，与显示模式（Text/Hex）无关
    persist_frame(inner, frame.as_ref(), &cache, direction, now);

    let visible = !frame.filtered_out
        && direction != Direction::System
        && (direction == Direction::Rx || cache.display.show_echo);
    let result = if need_return {
        Some((*frame).clone())
    } else {
        None
    };
    if visible {
        emit(
            inner,
            EngineEvent::Frame {
                frame: frame.clone(),
            },
        );
    }
    // 节流推送统计（字节数 / 速率 / 时长），避免每帧都广播整份状态
    let status_to_emit = {
        let mut rt = inner.stats.lock().unwrap();
        let due = rt
            .last_stats_emit
            .map(|t| t.elapsed() >= Duration::from_millis(250))
            .unwrap_or(true);
        if due {
            rt.last_stats_emit = Some(Instant::now());
            Some(compute_status_from(&mut rt))
        } else {
            None
        }
    };
    if let Some(status) = status_to_emit {
        emit(inner, EngineEvent::ConnectionChanged { status });
    }
    result
}

fn with_port<F, T>(inner: &EngineInner, f: F) -> Result<T>
where
    F: FnOnce(&mut Box<dyn SerialPort>) -> serialport::Result<T>,
{
    let guard = inner.port.lock().unwrap();
    let handle = guard.as_ref().ok_or(CoreError::NotConnected)?;
    let mut port = handle.port.lock().unwrap();
    Ok(f(&mut port)?)
}

fn connect_inner(
    inner: &Arc<EngineInner>,
    override_settings: Option<PortSettings>,
) -> Result<ConnectionStatus> {
    // 手动连接：先取消可能正在进行的自动重连，再关闭旧连接
    cancel_reconnect(inner);
    drop_connection(inner)?;
    open_connection(inner, override_settings)
}

/// 实际打开串口并启动接收线程（调用方需确保当前未连接；重连线程也直接调用这里）
fn open_connection(
    inner: &Arc<EngineInner>,
    override_settings: Option<PortSettings>,
) -> Result<ConnectionStatus> {
    let settings = {
        let mut cfg = inner.config.write().unwrap();
        if let Some(s) = override_settings {
            cfg.port = s;
            let settings = cfg.port.clone();
            if settings.name.trim().is_empty() {
                return Err(CoreError::Config("请先选择串口".into()));
            }
            inner.save_config_locked(&cfg)?;
            settings
        } else {
            let settings = cfg.port.clone();
            if settings.name.trim().is_empty() {
                return Err(CoreError::Config("请先选择串口".into()));
            }
            settings
        }
    };

    let write_port = port::open_serial(&settings, true, true)?;
    // 读写分离：读线程使用独立句柄（dup），避免阻塞读与写入抢锁造成发送饥饿
    let read_port = write_port.try_clone()?;
    let port = Arc::new(Mutex::new(write_port));
    let stop = Arc::new(AtomicBool::new(false));
    let generation = inner.next_generation.fetch_add(1, Ordering::Relaxed);

    {
        let status = {
            let mut rt = inner.stats.lock().unwrap();
            rt.status.connected = true;
            rt.status.port = Some(settings.name.clone());
            rt.status.settings = Some(settings.clone());
            rt.status.connected_at = Some(Local::now());
            rt.status.dtr = true;
            rt.status.rts = true;
            rt.status.reconnecting = false;
            rt.status.reconnect_attempt = 0;
            rt.status.clone()
        };
        emit(inner, EngineEvent::ConnectionChanged { status });
    }

    let reader_stop = stop.clone();
    let reader_inner = inner.clone();
    let reader_name = settings.name.clone();
    let reader = thread::Builder::new()
        .name(format!("serial-read-{}", reader_name))
        .spawn(move || {
            read_loop(
                reader_inner,
                read_port,
                reader_stop,
                generation,
                &reader_name,
            );
        })
        .map_err(|e| CoreError::Config(format!("启动接收线程失败: {}", e)))?;

    {
        let mut guard = inner.port.lock().unwrap();
        *guard = Some(PortHandle {
            generation,
            port,
            stop,
            reader: Some(reader),
        });
    }

    // 每次打开串口都默认新建日志文件并实时写入
    let auto_log = inner.config.read().unwrap().log.auto_start_on_connect;
    if auto_log {
        if let Err(e) = start_logging_inner(inner, None) {
            emit(
                inner,
                EngineEvent::Error {
                    message: format!("自动开启日志失败: {}", e),
                },
            );
        }
    }

    post_system(
        inner,
        "info",
        format!("已连接 {}，{}", settings.name, settings.summary()),
    );
    Ok(inner.stats.lock().unwrap().status.clone())
}

fn read_loop(
    inner: Arc<EngineInner>,
    mut port: Box<dyn SerialPort>,
    stop: Arc<AtomicBool>,
    generation: u64,
    port_name: &str,
) {
    let (mut framer, mut cfg_version) = {
        let version = inner.config_version.load(Ordering::Acquire);
        let cfg = inner.config.read().unwrap();
        (Framer::new(frame_config(&cfg)), version)
    };
    let mut buf = vec![0u8; 4096];
    let mut fatal = false;

    while !stop.load(Ordering::Relaxed) {
        match port.read(&mut buf) {
            Ok(0) => {
                thread::sleep(Duration::from_millis(2));
            }
            Ok(n) => {
                let now = Local::now();
                // 仅在配置版本变化时读取并刷新分帧配置，避免每次 read 克隆整份配置
                let current_version = inner.config_version.load(Ordering::Acquire);
                if current_version != cfg_version {
                    let cfg_now = inner.config.read().unwrap();
                    framer.update_config(frame_config(&cfg_now));
                    cfg_version = current_version;
                }
                for piece in framer.push(&buf[..n], now) {
                    ingest_frame(&inner, Direction::Rx, piece.raw, piece.started_at, false);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                let now = Local::now();
                if let Some(piece) = framer.tick(now) {
                    ingest_frame(&inner, Direction::Rx, piece.raw, piece.started_at, false);
                }
                // 日志批量缓冲的定时刷新：空闲超时期间补一次检查，避免最后一帧滞留内存
                if let Some(w) = inner.log.lock().unwrap().as_mut() {
                    let _ = w.flush_if_due();
                }
                if let Some(w) = inner.record.lock().unwrap().as_mut() {
                    let _ = w.flush_if_due();
                }
            }
            Err(e) => {
                fatal = true;
                emit(
                    &inner,
                    EngineEvent::Error {
                        message: format!("串口 {} 读取异常: {}", port_name, e),
                    },
                );
                break;
            }
        }
    }

    // 退出前吐出未以换行结束的残余帧，并刷新日志缓冲，避免断开时丢失最后一条数据
    let now = Local::now();
    if let Some(piece) = framer.flush(now) {
        ingest_frame(&inner, Direction::Rx, piece.raw, piece.started_at, false);
    }
    if let Some(w) = inner.log.lock().unwrap().as_mut() {
        let _ = w.flush();
    }
    if let Some(w) = inner.record.lock().unwrap().as_mut() {
        let _ = w.flush();
    }

    if fatal {
        connection_lost_if_current(&inner, generation);
    }
}

fn connection_lost_if_current(inner: &Arc<EngineInner>, generation: u64) {
    let current = inner.port.lock().unwrap().as_ref().map(|h| h.generation);
    if current == Some(generation) {
        handle_connection_lost(inner);
    }
}

/// 意外断线：关闭当前连接，并在启用自动重连时启动退避重连线程
fn handle_connection_lost(inner: &Arc<EngineInner>) {
    let was_connected = inner.stats.lock().unwrap().status.connected;
    if !was_connected {
        return;
    }
    let auto_reconnect = inner.config.read().unwrap().port.auto_reconnect;
    let _ = drop_connection(inner);
    if auto_reconnect {
        schedule_reconnect(inner);
    } else {
        post_system(inner, "warn", "串口已断开（未开启自动重连）");
    }
}

fn schedule_reconnect(inner: &Arc<EngineInner>) {
    // 若已有重连线程则先停掉旧的
    cancel_reconnect(inner);
    let stop = Arc::new(AtomicBool::new(false));
    let status = {
        let mut rt = inner.stats.lock().unwrap();
        rt.status.reconnecting = true;
        rt.status.reconnect_attempt = 0;
        rt.status.clone()
    };
    emit(inner, EngineEvent::ConnectionChanged { status });
    post_system(
        inner,
        "warn",
        format!(
            "串口 {} 已断开，正在自动重连…",
            inner.config.read().unwrap().port.name
        ),
    );

    let thread_stop = stop.clone();
    let thread_inner = inner.clone();
    let spawned = thread::Builder::new()
        .name("serial-reconnect".into())
        .spawn(move || {
            let delays = [300u64, 700, 1500, 3000, 5000];
            let mut attempt = 0u32;
            loop {
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                if !thread_inner.config.read().unwrap().port.auto_reconnect {
                    break;
                }
                let delay = delays[(attempt as usize).min(delays.len() - 1)];
                sleep_interruptible(delay, &thread_stop);
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                attempt += 1;
                match open_connection(&thread_inner, None) {
                    Ok(_) => {
                        post_system(&thread_inner, "info", "串口已重新连接");
                        break;
                    }
                    Err(e) => {
                        tracing::debug!(attempt, error = %e, "自动重连失败，稍后重试");
                        let status = {
                            let mut rt = thread_inner.stats.lock().unwrap();
                            if rt.status.connected {
                                None
                            } else {
                                rt.status.reconnecting = true;
                                rt.status.reconnect_attempt = attempt;
                                Some(rt.status.clone())
                            }
                        };
                        if let Some(status) = status {
                            emit(&thread_inner, EngineEvent::ConnectionChanged { status });
                        }
                    }
                }
            }
            // 线程自行退出（取消 / 关闭自动重连）时清理重连状态
            let status = {
                let mut rt = thread_inner.stats.lock().unwrap();
                if rt.status.reconnecting && !rt.status.connected {
                    rt.status.reconnecting = false;
                    rt.status.reconnect_attempt = 0;
                    Some(rt.status.clone())
                } else {
                    None
                }
            };
            if let Some(status) = status {
                emit(&thread_inner, EngineEvent::ConnectionChanged { status });
            }
        });
    match spawned {
        Ok(thread) => {
            *inner.reconnect.lock().unwrap() = Some(ReconnectHandle {
                stop,
                thread: Some(thread),
            });
        }
        Err(e) => {
            emit(
                inner,
                EngineEvent::Error {
                    message: format!("启动自动重连线程失败: {}", e),
                },
            );
        }
    }
}

fn sleep_interruptible(ms: u64, stop: &AtomicBool) {
    let mut left = ms;
    while left > 0 && !stop.load(Ordering::Relaxed) {
        let step = left.min(25);
        thread::sleep(Duration::from_millis(step));
        left -= step;
    }
}

fn cancel_reconnect(inner: &EngineInner) {
    let handle = inner.reconnect.lock().unwrap().take();
    if let Some(mut h) = handle {
        h.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = h.thread.take() {
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
    }
}

fn disconnect_inner(inner: &EngineInner) -> Result<ConnectionStatus> {
    // 用户主动断开时取消自动重连
    cancel_reconnect(inner);
    drop_connection(inner)
}

fn drop_connection(inner: &EngineInner) -> Result<ConnectionStatus> {
    let was_connected = inner.stats.lock().unwrap().status.connected;
    stop_timer_inner(inner);
    stop_auto_send_inner(inner);
    let handle = inner.port.lock().unwrap().take();
    if let Some(mut h) = handle {
        h.stop.store(true, Ordering::Relaxed);
        if let Some(reader) = h.reader.take() {
            // 读线程因异常退出时会在自身线程里触发断开，不能 join 自己
            if reader.thread().id() != std::thread::current().id() {
                let _ = reader.join();
            }
        }
        drop(h.port); // RAII 关闭串口
    }
    stop_logging_inner(inner);

    if was_connected {
        post_system(inner, "info", "已断开连接");
    }
    let status = {
        let mut rt = inner.stats.lock().unwrap();
        rt.status.connected = false;
        rt.status.port = None;
        rt.status.settings = None;
        rt.status.connected_at = None;
        rt.status.dtr = false;
        rt.status.rts = false;
        rt.status.reconnecting = false;
        rt.status.reconnect_attempt = 0;
        rt.status.clone()
    };
    emit(
        inner,
        EngineEvent::ConnectionChanged {
            status: status.clone(),
        },
    );
    Ok(status)
}

fn send_inner(inner: &EngineInner, req: SendRequest) -> Result<LogFrame> {
    send_inner_opts(inner, req, true)
}

fn send_inner_opts(
    inner: &EngineInner,
    req: SendRequest,
    record_history: bool,
) -> Result<LogFrame> {
    let (format, encoding, line_ending, echo) = {
        let cfg = inner.config.read().unwrap();
        (
            req.format.unwrap_or(cfg.send.format),
            cfg.display.encoding,
            req.line_ending.unwrap_or(cfg.send.line_ending),
            cfg.send.echo,
        )
    };
    let bytes = match format {
        crate::models::SendFormat::Text => {
            let b = encode_text(&req.data, encoding);
            append_line_ending(b, line_ending)
        }
        crate::models::SendFormat::Hex => parse_hex(&req.data)?,
    };
    if bytes.is_empty() {
        return Err(CoreError::Config("发送内容为空".into()));
    }

    {
        let guard = inner.port.lock().unwrap();
        let handle = guard.as_ref().ok_or(CoreError::NotConnected)?;
        let mut port = handle.port.lock().unwrap();
        port.write_all(&bytes)?;
        port.flush()?;
    }

    {
        let mut rt = inner.stats.lock().unwrap();
        rt.status.tx_bytes = rt.status.tx_bytes.saturating_add(bytes.len() as u64);
    }

    if record_history {
        {
            let mut cfg_mut = inner.config.write().unwrap();
            record_send_history(&mut cfg_mut, &req.data);
        }
        // 发送历史防抖后台落盘，避免每次回车都在界面线程同步写配置
        notify_config_save(inner);
    }

    let started_at = Local::now();
    if echo {
        // 回显路径只渲染一次：ingest 的返回值即发送接口返回的帧
        ingest_frame(inner, Direction::Tx, bytes, started_at, true)
            .ok_or_else(|| CoreError::Config("发送内容为空".into()))
    } else {
        let cache = inner.render.read().unwrap().clone();
        let stored = StoredFrame {
            id: inner.next_frame_id.fetch_add(1, Ordering::Relaxed),
            direction: Direction::Tx,
            timestamp: started_at,
            delta_ms: 0.0,
            raw: Arc::new(bytes),
            system_text: None,
        };
        let frame = render_stored_frame(&stored, &cache, true);
        // 不回显的发送（自动发送 / 定时发送）同样写入日志与录制文件
        persist_frame(inner, &frame, &cache, Direction::Tx, started_at);
        Ok(frame)
    }
}

fn record_send_history(cfg: &mut AppConfig, data: &str) {
    if data.trim().is_empty() {
        return;
    }
    cfg.send_history.retain(|x| x != data);
    cfg.send_history.insert(0, data.to_string());
    cfg.send_history.truncate(50);
}

fn start_timer_inner(
    inner: &Arc<EngineInner>,
    interval_ms: u64,
    repeat: u32,
    req: SendRequest,
) -> Result<()> {
    if inner.port.lock().unwrap().is_none() {
        return Err(CoreError::NotConnected);
    }
    if interval_ms < 10 {
        return Err(CoreError::Config("定时发送间隔不能小于 10ms".into()));
    }
    stop_timer_inner(inner);
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    let thread_inner = inner.clone();
    let handle = thread::Builder::new()
        .name("serial-timer".into())
        .spawn(move || {
            let mut count = 0u32;
            while !thread_stop.load(Ordering::Relaxed) {
                if repeat > 0 && count >= repeat {
                    break;
                }
                // 定时发送不逐次写入发送历史与配置文件，避免高频写盘
                let result = send_inner_opts(&thread_inner, req.clone(), false);
                tracing::debug!(count, ok = result.is_ok(), "定时发送一轮");
                if let Err(e) = result {
                    emit(
                        &thread_inner,
                        EngineEvent::Error {
                            message: format!("定时发送失败: {}", e),
                        },
                    );
                    break;
                }
                count += 1;
                // 按到期时刻精确休眠，由停止操作 unpark 立即唤醒，避免 10ms 轮询
                let deadline = Instant::now() + Duration::from_millis(interval_ms);
                loop {
                    if thread_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        break;
                    }
                    thread::park_timeout(deadline - now);
                }
            }
            *thread_inner.timer.lock().unwrap() = None;
        })
        .map_err(|e| CoreError::Config(format!("启动定时发送失败: {}", e)))?;
    *inner.timer.lock().unwrap() = Some(TimerHandle {
        stop,
        thread: handle,
    });
    Ok(())
}

fn stop_timer_inner(inner: &EngineInner) {
    if let Some(timer) = inner.timer.lock().unwrap().take() {
        timer.stop.store(true, Ordering::Relaxed);
        timer.thread.thread().unpark();
        let _ = timer.thread.join();
    }
}

fn normalize_auto_items(items: Vec<AutoSendItem>) -> Vec<AutoSendItem> {
    items
        .into_iter()
        .enumerate()
        .map(|(idx, mut item)| {
            if item.id.trim().is_empty() {
                item.id = new_id();
            }
            item.interval_ms = item.interval_ms.clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS);
            item.order = idx as i32;
            item
        })
        .collect()
}

fn auto_send_status_inner(inner: &EngineInner) -> AutoSendStatus {
    let cfg = inner.config.read().unwrap();
    let (running, progress) = match inner.auto_send.lock().unwrap().as_ref() {
        Some(handle) => (
            handle.running.load(Ordering::Relaxed),
            handle.progress.lock().unwrap().clone(),
        ),
        None => (false, HashMap::new()),
    };
    let items = cfg
        .auto_send
        .items
        .iter()
        .map(|item| {
            let sent = progress.get(&item.id).copied().unwrap_or(0);
            AutoSendItemStatus {
                item: item.clone(),
                sent,
                done: item.repeat > 0 && sent >= item.repeat,
            }
        })
        .collect();
    AutoSendStatus { running, items }
}

fn stop_auto_send_inner(inner: &EngineInner) -> AutoSendStatus {
    let handle = inner.auto_send.lock().unwrap().take();
    let stopped = handle.is_some();
    if let Some(handle) = handle {
        handle.stop.store(true, Ordering::Relaxed);
        handle.thread.thread().unpark();
        let _ = handle.thread.join();
    }
    let status = auto_send_status_inner(inner);
    if stopped {
        emit(
            inner,
            EngineEvent::AutoSendChanged {
                status: status.clone(),
            },
        );
    }
    status
}

fn set_auto_send_items_inner(
    inner: &Arc<EngineInner>,
    items: Vec<AutoSendItem>,
) -> Result<AutoSendStatus> {
    stop_auto_send_inner(inner);
    let mut cfg = inner.config.write().unwrap();
    cfg.auto_send.items = normalize_auto_items(items);
    inner.save_config_locked(&cfg)?;
    drop(cfg);
    let status = auto_send_status_inner(inner);
    emit(
        inner,
        EngineEvent::AutoSendChanged {
            status: status.clone(),
        },
    );
    Ok(status)
}

fn start_auto_send_inner(inner: &Arc<EngineInner>) -> Result<AutoSendStatus> {
    if inner.port.lock().unwrap().is_none() {
        return Err(CoreError::NotConnected);
    }
    let items = inner.config.read().unwrap().auto_send.items.clone();
    let enabled: Vec<AutoSendItem> = items
        .into_iter()
        .filter(|i| i.enabled && !i.content.is_empty())
        .collect();
    if enabled.is_empty() {
        return Err(CoreError::Config("自动发送列表中没有启用的指令".into()));
    }
    if enabled.iter().any(|i| i.interval_ms < MIN_INTERVAL_MS) {
        return Err(CoreError::Config(format!(
            "自动发送间隔不能小于 {}ms",
            MIN_INTERVAL_MS
        )));
    }
    stop_auto_send_inner(inner);

    let progress: Arc<Mutex<HashMap<String, u32>>> = Arc::new(Mutex::new(HashMap::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let running = Arc::new(AtomicBool::new(true));
    let thread_inner = inner.clone();
    let thread_stop = stop.clone();
    let thread_running = running.clone();
    let thread_progress = progress.clone();
    let handle = thread::Builder::new()
        .name("getlog-autosend".into())
        .spawn(move || {
            // 列表在启动后不会变化（修改列表会停止自动发送），直接移动进线程，
            // 按最近到期时间休眠并由停止操作 unpark 唤醒，避免 5ms 轮询和反复克隆列表。
            let count = enabled.len();
            let mut next_due = vec![Instant::now(); count];
            let mut sent_counts = vec![0u32; count];
            while !thread_stop.load(Ordering::Relaxed) {
                let now = Instant::now();
                let mut next_wake: Option<Instant> = None;
                let mut failed = false;
                for (idx, item) in enabled.iter().enumerate() {
                    if item.repeat > 0 && sent_counts[idx] >= item.repeat {
                        continue;
                    }
                    if next_due[idx] > now {
                        next_wake = Some(match next_wake {
                            Some(t) => t.min(next_due[idx]),
                            None => next_due[idx],
                        });
                        continue;
                    }
                    let req = SendRequest {
                        data: item.content.clone(),
                        format: Some(item.format),
                        // 内容按原样发送，行尾始终跟随全局 \r\n 勾选
                        line_ending: None,
                    };
                    match send_inner_opts(&thread_inner, req, false) {
                        Ok(_) => {
                            sent_counts[idx] = sent_counts[idx].saturating_add(1);
                            *thread_progress
                                .lock()
                                .unwrap()
                                .entry(item.id.clone())
                                .or_insert(0) += 1;
                            let due = Instant::now()
                                + Duration::from_millis(item.interval_ms.max(MIN_INTERVAL_MS));
                            next_due[idx] = due;
                            next_wake = Some(match next_wake {
                                Some(t) => t.min(due),
                                None => due,
                            });
                        }
                        Err(e) => {
                            emit(
                                &thread_inner,
                                EngineEvent::Error {
                                    message: format!("自动发送已停止: {}", e),
                                },
                            );
                            thread_stop.store(true, Ordering::Relaxed);
                            failed = true;
                            break;
                        }
                    }
                }
                if failed || thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                match next_wake {
                    Some(t) => {
                        let wait = t.saturating_duration_since(Instant::now());
                        if wait.is_zero() {
                            thread::yield_now();
                        } else {
                            thread::park_timeout(wait);
                        }
                    }
                    None => {
                        // 所有条目均已完成，等待停止信号
                        thread::park_timeout(Duration::from_millis(500));
                    }
                }
            }
            thread_running.store(false, Ordering::Relaxed);
            emit(
                &thread_inner,
                EngineEvent::AutoSendChanged {
                    status: auto_send_status_inner(&thread_inner),
                },
            );
        })
        .map_err(|e| CoreError::Config(format!("启动自动发送失败: {}", e)))?;

    *inner.auto_send.lock().unwrap() = Some(AutoSendHandle {
        stop,
        running,
        progress,
        thread: handle,
    });
    let status = auto_send_status_inner(inner);
    emit(
        inner,
        EngineEvent::AutoSendChanged {
            status: status.clone(),
        },
    );
    Ok(status)
}

fn start_logging_inner(inner: &EngineInner, dir_override: Option<PathBuf>) -> Result<LogStatus> {
    let port_name = inner
        .stats
        .lock()
        .unwrap()
        .status
        .port
        .clone()
        .unwrap_or_else(|| "noport".into());
    let mut cfg = inner.config.write().unwrap();
    if let Some(dir) = dir_override {
        cfg.log.dir = dir;
        cfg.log.enabled = true;
        inner.save_config_locked(&cfg)?;
    }
    let mut log_cfg = cfg.log.clone();
    drop(cfg);

    // 目录无权限时自动回退到软件自带 temp/，不丢数据
    let mut writer = match LogWriter::open(&log_cfg, &port_name) {
        Ok(w) => w,
        Err(e) => {
            let temp = portable_temp_dir();
            if temp == resolve_log_dir(&log_cfg.dir) {
                return Err(e);
            }
            log_cfg.dir = temp;
            post_system(
                inner,
                "warn",
                format!("日志目录不可写，已改存到软件目录 temp/：{}", e),
            );
            LogWriter::open(&log_cfg, &port_name)?
        }
    };
    let _ = writer.flush();
    let status = writer.status();
    *inner.log.lock().unwrap() = Some(writer);
    emit(
        inner,
        EngineEvent::LogChanged {
            status: status.clone(),
        },
    );
    Ok(status)
}

fn stop_logging_inner(inner: &EngineInner) -> LogStatus {
    let mut writer = inner.log.lock().unwrap().take();
    if let Some(w) = writer.as_mut() {
        let _ = w.flush();
    }
    drop(writer);
    let cfg = inner.config.read().unwrap();
    let status = empty_status(&cfg.log);
    emit(
        inner,
        EngineEvent::LogChanged {
            status: status.clone(),
        },
    );
    status
}

fn start_recording_inner(inner: &EngineInner) -> Result<LogStatus> {
    let port_name = inner
        .stats
        .lock()
        .unwrap()
        .status
        .port
        .clone()
        .unwrap_or_else(|| "noport".into());
    let mut cfg = inner.config.read().unwrap().log.clone();
    cfg.dir = portable_temp_dir();
    // 录制文件保持单一文件，不额外生成 (filter).log
    cfg.save_filtered = false;
    let mut writer = match LogWriter::open_with_prefix(&cfg, &port_name, "REC_") {
        Ok(w) => w,
        Err(e) => {
            cfg.dir = std::env::temp_dir().join("GetLog");
            std::fs::create_dir_all(&cfg.dir)?;
            LogWriter::open_with_prefix(&cfg, &port_name, "REC_").map_err(|_| e)?
        }
    };
    let _ = writer.flush();
    let status = writer.status();
    *inner.record.lock().unwrap() = Some(writer);
    emit(
        inner,
        EngineEvent::RecordChanged {
            status: Some(status.clone()),
        },
    );
    Ok(status)
}

fn stop_recording_inner(inner: &EngineInner) -> Option<LogStatus> {
    let mut writer = inner.record.lock().unwrap().take();
    let status = writer.as_mut().map(|w| {
        let _ = w.flush();
        w.status()
    });
    drop(writer);
    emit(
        inner,
        EngineEvent::RecordChanged {
            status: status.clone(),
        },
    );
    status
}

fn sanitize_file_name(name: &str) -> String {
    let trimmed = name.trim();
    let without_ext = trimmed
        .strip_suffix(".log")
        .or_else(|| trimmed.strip_suffix(".LOG"))
        .unwrap_or(trimmed);
    without_ext
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ' ' || c.is_alphanumeric()
            {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn next_available_path(path: &std::path::Path) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "recording".into());
    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    for i in 1..1000 {
        let candidate = parent.join(format!("{}_{:03}.log", stem, i));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!(
        "{}_{}.log",
        stem,
        chrono::Local::now().timestamp_millis()
    ))
}

fn update_config_inner(inner: &Arc<EngineInner>, patch: ConfigPatch) -> Result<AppConfig> {
    let was_logging = inner.log.lock().unwrap().is_some();
    // 列表变化会重置发送进度，先停掉正在运行的自动发送，避免持锁时 join 线程造成死锁
    let auto_send_changed = patch.auto_send.is_some();
    if auto_send_changed {
        stop_auto_send_inner(inner);
    }
    let mut cfg = inner.config.write().unwrap();
    let old_cfg = cfg.clone();
    let old_log = old_cfg.log.clone();

    if let Some(p) = patch.port {
        cfg.port = p;
    }
    if let Some(d) = patch.display {
        cfg.display = d;
    }
    if let Some(f) = patch.filter {
        cfg.filter = f;
    }
    if let Some(h) = patch.highlights {
        cfg.highlights = h;
    }
    if let Some(l) = patch.log {
        cfg.log = l;
    }
    if let Some(s) = patch.send {
        cfg.send = s;
    }
    if let Some(u) = patch.ui {
        cfg.ui = u;
    }
    if let Some(a) = patch.auto_send {
        cfg.auto_send = a;
    }
    if let Some(r) = patch.preset_raw {
        cfg.preset_raw = r;
    }
    if let Some(r) = patch.auto_raw {
        cfg.auto_raw = r;
    }
    // 目录为空时回到默认 log（exe 同目录）；仅在用户更换目录时做可写探测
    if cfg.log.dir.as_os_str().is_empty() {
        cfg.log.dir = PathBuf::from(DEFAULT_LOG_DIR_NAME);
    } else if cfg.log.dir != old_log.dir && !is_writable_dir(&resolve_log_dir(&cfg.log.dir)) {
        cfg.log.dir = portable_log_dir();
    }
    cfg.log.enabled = true;
    cfg.log.auto_start_on_connect = true;
    inner.save_config_locked(&cfg)?;
    let new_cfg = cfg.clone();
    // 通知读线程分帧配置已更新（在持有写锁期间递增版本号）
    inner.config_version.fetch_add(1, Ordering::Release);
    drop(cfg);
    if auto_send_changed {
        emit(
            inner,
            EngineEvent::AutoSendChanged {
                status: auto_send_status_inner(inner),
            },
        );
    }
    // 用户修改保存目录后立即创建，无需等到开始录制
    let _ = std::fs::create_dir_all(resolve_log_dir(&new_cfg.log.dir));

    // 只有影响渲染/日志的字段变化时才重建过滤与高亮匹配器（重新编译正则）
    let cache = if render_inputs_equal(&old_cfg, &new_cfg) {
        inner.render.read().unwrap().clone()
    } else {
        let old_cache = inner.render.read().unwrap();
        Arc::new(old_cache.rebuild(&new_cfg))
    };
    *inner.render.write().unwrap() = cache;
    emit(
        inner,
        EngineEvent::ConfigChanged {
            config: new_cfg.clone(),
        },
    );

    // 串口参数在线重配（忽略自动重连开关等界面字段）
    if !old_cfg.port.same_serial(&new_cfg.port) && inner.stats.lock().unwrap().status.connected {
        if old_cfg.port.name == new_cfg.port.name {
            // 仅参数变化：以新参数重新打开
            connect_inner(inner, Some(new_cfg.port.clone()))?;
        } else {
            // 换了端口：需要先断开再连接（不自动打开新端口，由前端显式 connect）
            disconnect_inner(inner)?;
        }
    }

    // 日志配置变化：录制中则按新设置（新目录 / 新模板）重新打开日志文件，保持连续录制
    if old_log != new_cfg.log && was_logging {
        stop_logging_inner(inner);
        if let Err(e) = start_logging_inner(inner, None) {
            emit(
                inner,
                EngineEvent::Error {
                    message: format!("更新日志设置失败: {}", e),
                },
            );
        }
    }

    Ok(inner.config.read().unwrap().clone())
}

/// 标记配置需要落盘并唤醒后台保存线程（发送历史防抖保存）
fn notify_config_save(inner: &EngineInner) {
    let (lock, cv) = &*inner.save_dirty;
    let mut dirty = lock.lock().unwrap();
    *dirty = true;
    cv.notify_all();
}

fn start_config_saver(inner: &Arc<EngineInner>) {
    let pair = inner.save_dirty.clone();
    let stop = inner.saver_stop.clone();
    let weak = Arc::downgrade(inner);
    let handle = thread::Builder::new()
        .name("getlog-config-save".into())
        .spawn(move || {
            let (lock, cv) = &*pair;
            let mut dirty = lock.lock().unwrap();
            loop {
                while !*dirty && !stop.load(Ordering::Relaxed) {
                    dirty = cv.wait(dirty).unwrap();
                }
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                // 防抖 350ms：期间若又有新的保存请求则重新计时
                loop {
                    let (guard, timeout) =
                        cv.wait_timeout(dirty, Duration::from_millis(350)).unwrap();
                    dirty = guard;
                    if stop.load(Ordering::Relaxed) || timeout.timed_out() {
                        break;
                    }
                }
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                *dirty = false;
                drop(dirty);
                if let Some(inner) = weak.upgrade() {
                    let cfg = inner.config.read().unwrap();
                    if let Err(e) = inner.save_config_locked(&cfg) {
                        tracing::warn!("保存发送历史失败: {}", e);
                    }
                } else {
                    break;
                }
                dirty = lock.lock().unwrap();
            }
        })
        .expect("启动配置保存线程失败");
    *inner.saver.lock().unwrap() = Some(handle);
}

fn start_scanner(inner: &Arc<EngineInner>) {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_inner = inner.clone();
    let thread_stop = stop.clone();
    let mut last = port::list_ports();
    emit(
        inner,
        EngineEvent::PortsChanged {
            ports: last.clone(),
        },
    );

    let handle = thread::Builder::new()
        .name("serial-scanner".into())
        .spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(1000));
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                let current = port::list_ports();
                if current != last {
                    last = current.clone();
                    emit(
                        &thread_inner,
                        EngineEvent::PortsChanged {
                            ports: current.clone(),
                        },
                    );

                    // 当前已连接的端口被拔出
                    let connected = thread_inner.stats.lock().unwrap().status.port.clone();
                    if let Some(name) = connected {
                        if !current.iter().any(|p| p.name == name) {
                            emit(
                                &thread_inner,
                                EngineEvent::Error {
                                    message: format!("串口 {} 已断开", name),
                                },
                            );
                            handle_connection_lost(&thread_inner);
                        }
                    }
                }
            }
        })
        .expect("启动串口扫描线程失败");
    *inner.scanner.lock().unwrap() = Some(ScannerHandle {
        stop,
        thread: handle,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FilterConfig, HighlightRule};
    use crate::models::FilterMode;

    fn rx_stored(raw: &[u8]) -> StoredFrame {
        StoredFrame {
            id: 1,
            direction: Direction::Rx,
            timestamp: Local::now(),
            delta_ms: 0.0,
            raw: Arc::new(raw.to_vec()),
            system_text: None,
        }
    }

    #[test]
    fn filtered_out_frame_is_not_written_to_filter_file() {
        let mut cfg = AppConfig::default();
        cfg.filter = FilterConfig {
            enabled: true,
            mode: FilterMode::Exclude,
            keywords: vec!["ERROR".into()],
            case_sensitive: false,
            regex: false,
        };
        cfg.highlights = vec![HighlightRule {
            id: "err".into(),
            keyword: "ERROR".into(),
            color: "#ff0000".into(),
            enabled: true,
            ..Default::default()
        }];
        let cache = RenderCache::build(&cfg);
        let stored = rx_stored(b"ERROR disk full");
        let frame = render_stored_frame(&stored, &cache, false);
        assert!(frame.filtered_out, "命中排除过滤器应被隐藏");
        assert!(!frame.highlights.is_empty(), "仍应有高亮信息");
        assert!(
            !analyzed_for_log(&frame, Direction::Rx, true),
            "被显示过滤器隐藏的帧不应写入过滤文件，需与界面日志分析一致"
        );

        let visible_stored = rx_stored(b"ERROR timeout");
        let mut cfg2 = cfg.clone();
        cfg2.filter.enabled = false;
        let cache2 = RenderCache::build(&cfg2);
        let visible = render_stored_frame(&visible_stored, &cache2, false);
        assert!(!visible.filtered_out);
        assert!(analyzed_for_log(&visible, Direction::Rx, true));
    }

    #[test]
    fn highlight_toggle_only_affects_new_frames() {
        let mut cfg = AppConfig::default();
        cfg.highlights = vec![HighlightRule {
            id: "err".into(),
            keyword: "ERROR".into(),
            color: "#ff0000".into(),
            enabled: true,
            ..Default::default()
        }];
        let cache = RenderCache::build(&cfg);

        let old_stored = rx_stored(b"ERROR first");
        let old_frame = render_stored_frame(&old_stored, &cache, false);
        assert!(!old_frame.highlights.is_empty(), "首次命中的帧应高亮");

        // 取消勾选：重建匹配器沿用冻结记录，历史帧高亮不变，新帧不再命中
        cfg.highlights[0].enabled = false;
        let cache_off = cache.rebuild(&cfg);
        let hist = render_stored_frame(&old_stored, &cache_off, false);
        assert_eq!(hist.highlights, old_frame.highlights, "历史帧高亮不应消失");
        let new_stored = rx_stored(b"ERROR second");
        let new_off = render_stored_frame(&new_stored, &cache_off, false);
        assert!(new_off.highlights.is_empty(), "取消勾选后的新帧不应命中");

        // 再次勾选：历史帧仍保持原样，新帧才重新命中
        cfg.highlights[0].enabled = true;
        let cache_on = cache_off.rebuild(&cfg);
        let hist2 = render_stored_frame(&old_stored, &cache_on, false);
        assert_eq!(
            hist2.highlights, old_frame.highlights,
            "历史帧不应重复或改变"
        );
        let new_on = render_stored_frame(&new_stored, &cache_on, false);
        assert!(!new_on.highlights.is_empty(), "重新勾选后的新帧应命中");
    }

    #[test]
    fn render_skips_hex_until_needed_and_shares_raw() {
        let cfg = AppConfig::default();
        let cache = RenderCache::build(&cfg);
        let stored = rx_stored(b"hello");
        let frame = render_stored_frame(&stored, &cache, false);
        assert!(frame.hex.is_empty(), "文本显示模式无需预生成 HEX");
        assert!(
            Arc::ptr_eq(&frame.raw, &stored.raw),
            "原始字节应共享而非深拷贝"
        );

        let hex_frame = render_stored_frame(&stored, &cache, true);
        assert_eq!(hex_frame.hex, "68 65 6C 6C 6F");
    }

    #[test]
    fn send_history_keeps_recent_unique_items() {
        let mut cfg = AppConfig::default();
        record_send_history(&mut cfg, "a");
        record_send_history(&mut cfg, "b");
        record_send_history(&mut cfg, "a");
        assert_eq!(cfg.send_history, vec!["a".to_string(), "b".to_string()]);
        for i in 0..60 {
            record_send_history(&mut cfg, &format!("cmd-{}", i));
        }
        assert_eq!(cfg.send_history.len(), 50);
        assert_eq!(cfg.send_history[0], "cmd-59");
    }

    #[test]
    fn render_inputs_equality_ignores_unrelated_display_toggles() {
        let a = AppConfig::default();
        let mut b = a.clone();
        b.display.auto_scroll = !a.display.auto_scroll;
        assert!(render_inputs_equal(&a, &b), "自动滚动不影响历史帧渲染");
        let mut c = a.clone();
        c.display.encoding = crate::models::TextEncoding::Gbk;
        assert!(!render_inputs_equal(&a, &c), "编码变化需要重建渲染缓存");
    }
}

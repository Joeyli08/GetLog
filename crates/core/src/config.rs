use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::autosend::AutoSendConfig;
use crate::models::{
    AnaDock, DisplayMode, FilterMode, FrameMode, LineEnding, LogFormat, LogSplitMode, NewlineMode,
    PortSettings, SendFormat, TextEncoding, TimestampFormat,
};
use crate::preset::PresetCommand;
use crate::transfer::RawDoc;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayConfig {
    pub mode: DisplayMode,
    pub encoding: TextEncoding,
    pub timestamp_format: TimestampFormat,
    pub newline_mode: NewlineMode,
    pub frame_mode: FrameMode,
    /// HexFixed 模式下每行字节数
    pub hex_bytes_per_line: usize,
    /// TextLine 模式下，一帧超过该毫秒数无新数据则强制结束（兼容无换行输出）
    pub frame_gap_ms: u64,
    /// 显示 TX 回显
    pub show_echo: bool,
    /// 自动滚动
    pub auto_scroll: bool,
    /// 过滤规则是否也作用于 TX
    pub filter_tx: bool,
    /// 内存保留的最大原始帧数
    pub max_history_frames: usize,
    /// 打印内容框字号（Ctrl + 滚轮可缩放）
    #[serde(default = "default_log_font_size")]
    pub log_font_size: f32,
}

pub const MIN_LOG_FONT_SIZE: f32 = 8.0;
pub const MAX_LOG_FONT_SIZE: f32 = 28.0;
pub const DEFAULT_LOG_FONT_SIZE: f32 = 12.5;

fn default_log_font_size() -> f32 {
    DEFAULT_LOG_FONT_SIZE
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            mode: DisplayMode::Text,
            encoding: TextEncoding::Utf8,
            timestamp_format: TimestampFormat::DateTimeMs,
            newline_mode: NewlineMode::Auto,
            frame_mode: FrameMode::TextLine,
            hex_bytes_per_line: 16,
            frame_gap_ms: 60,
            show_echo: true,
            auto_scroll: true,
            filter_tx: false,
            max_history_frames: 20_000,
            log_font_size: DEFAULT_LOG_FONT_SIZE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilterConfig {
    pub enabled: bool,
    pub mode: FilterMode,
    pub keywords: Vec<String>,
    pub case_sensitive: bool,
    pub regex: bool,
}

impl Default for FilterConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: FilterMode::Exclude,
            keywords: Vec::new(),
            case_sensitive: false,
            regex: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HighlightRule {
    pub id: String,
    /// 规则名称（对应 filter.json 的 name，可为空）
    #[serde(default)]
    pub name: String,
    pub keyword: String,
    /// 文字颜色（对应 filter.json 的 foreground），如 "#ff5555"
    pub color: String,
    /// 背景高亮色（对应 filter.json 的 background），留空表示只改文字颜色
    #[serde(default)]
    pub background: String,
    pub enabled: bool,
    pub regex: bool,
    pub case_sensitive: bool,
    /// 外部 filter.json 里的 log_analyze_option，原样保留以便无损导出
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_analyze_option: Option<serde_json::Value>,
}

impl Default for HighlightRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            keyword: String::new(),
            color: "#ff5555".into(),
            background: String::new(),
            enabled: true,
            regex: false,
            case_sensitive: false,
            log_analyze_option: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogConfig {
    pub enabled: bool,
    /// 保存目录。默认 `log`（相对路径，解析为 exe 同目录下的 `log/` 文件夹，不存在时自动新建）；
    /// 填写绝对路径时按绝对路径保存。相对路径会跟随 exe 所在目录变化，
    /// 因此把 config/config.json 拷贝到另一台电脑也能直接使用。
    pub dir: PathBuf,
    /// 文件名模板，支持 %Y %m %d %H %M %S %PORT
    pub filename_pattern: String,
    pub timestamp_each_line: bool,
    pub format: LogFormat,
    pub include_tx: bool,
    /// 是否同时把日志分析（命中高亮规则）的内容写入 `<日志文件名>(filter).log`
    #[serde(default)]
    pub save_filtered: bool,
    /// 按大小分包时的单文件上限（MiB），默认 50 MiB
    pub max_file_size_mb: u64,
    /// 是否开启文件分包（默认开启）
    #[serde(default = "default_log_split_enabled")]
    pub split_enabled: bool,
    /// 分包方式：按文件大小 / 按时间周期（默认按大小）
    #[serde(default)]
    pub split_mode: LogSplitMode,
    /// 按时间分包时的周期（分钟），默认 60 分钟
    #[serde(default = "default_log_split_minutes")]
    pub split_interval_minutes: u64,
    pub auto_start_on_connect: bool,
}

fn default_log_split_enabled() -> bool {
    true
}

fn default_log_split_minutes() -> u64 {
    60
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            dir: PathBuf::from(DEFAULT_LOG_DIR_NAME),
            filename_pattern: "%PORT_%Y-%m-%d_%H-%M-%S.log".into(),
            timestamp_each_line: true,
            format: LogFormat::Text,
            // 默认同时记录发送内容
            include_tx: true,
            save_filtered: false,
            max_file_size_mb: 50,
            split_enabled: true,
            split_mode: LogSplitMode::Size,
            split_interval_minutes: default_log_split_minutes(),
            auto_start_on_connect: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SendConfig {
    pub format: SendFormat,
    pub line_ending: LineEnding,
    pub echo: bool,
    pub timer_interval_ms: u64,
    pub timer_repeat: u32,
}

impl Default for SendConfig {
    fn default() -> Self {
        Self {
            format: SendFormat::Text,
            line_ending: LineEnding::CrLf,
            echo: true,
            timer_interval_ms: 1000,
            timer_repeat: 0,
        }
    }
}

/// 界面布局等偏好设置，同样保存在 config/config.json 中，随配置文件一起迁移。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub left_width: f32,
    pub right_width: f32,
    pub left_collapsed: bool,
    pub right_collapsed: bool,
    pub ana_collapsed: bool,
    pub ana_dock: AnaDock,
    pub session_split: f32,
    pub session_split_x: f32,
    pub acc_preset: bool,
    pub acc_auto: bool,
    pub acc_filter: bool,
    pub card_weights: [f32; 3],
    pub preset_name_w: f32,
    pub auto_name_w: f32,
    pub filter_name_w: f32,
    pub clear_before_send: bool,
    pub window_width: f32,
    pub window_height: f32,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            left_width: 274.0,
            right_width: 416.0,
            left_collapsed: false,
            right_collapsed: false,
            ana_collapsed: false,
            ana_dock: AnaDock::Bottom,
            session_split: 0.58,
            session_split_x: 0.58,
            acc_preset: true,
            acc_auto: true,
            acc_filter: true,
            card_weights: [2.75, 1.5, 1.5],
            preset_name_w: 70.0,
            auto_name_w: 60.0,
            filter_name_w: 78.0,
            clear_before_send: false,
            window_width: 1500.0,
            window_height: 930.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub port: PortSettings,
    pub display: DisplayConfig,
    pub filter: FilterConfig,
    pub highlights: Vec<HighlightRule>,
    pub log: LogConfig,
    pub send: SendConfig,
    /// 界面布局偏好（栏宽、折叠状态、列宽、窗口尺寸等）
    pub ui: UiConfig,
    /// 边栏常用命令（pinned=true 的项固定显示在边栏）
    pub presets: Vec<PresetCommand>,
    /// 自动发送列表（支持 send_list.json 导入导出）
    #[serde(default)]
    pub auto_send: AutoSendConfig,
    /// 最近发送历史（去重，最新在前）
    pub send_history: Vec<String>,
    /// 导入固定指令时的原始 JSON 与条目快照，用于未修改时原样导出
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_raw: Option<RawDoc>,
    /// 导入自动发送时的原始 JSON 与条目快照，用于未修改时原样导出
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_raw: Option<RawDoc>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            port: PortSettings::default(),
            display: DisplayConfig::default(),
            filter: FilterConfig::default(),
            // 默认高亮色取自 GetLog 设计规范色板
            highlights: vec![
                HighlightRule {
                    id: "hl-error".into(),
                    keyword: "ERROR".into(),
                    color: "#BA1A1A".into(),
                    ..Default::default()
                },
                HighlightRule {
                    id: "hl-warn".into(),
                    keyword: "WARN".into(),
                    color: "#8A5100".into(),
                    ..Default::default()
                },
                HighlightRule {
                    id: "hl-ok".into(),
                    keyword: "OK".into(),
                    color: "#087C78".into(),
                    ..Default::default()
                },
            ],
            log: LogConfig::default(),
            send: SendConfig::default(),
            ui: UiConfig::default(),
            presets: Vec::new(),
            auto_send: AutoSendConfig::default(),
            send_history: Vec::new(),
            preset_raw: None,
            auto_raw: None,
        }
    }
}

/// 常见波特率列表（UI 下拉框可直接调用）
pub fn standard_baud_rates() -> Vec<u32> {
    vec![
        300, 600, 1200, 2400, 4800, 9600, 14_400, 19_200, 38_400, 57_600, 76_800, 115_200, 128_000,
        230_400, 256_000, 460_800, 512_000, 921_600, 1_000_000, 1_500_000, 2_000_000, 3_000_000,
        4_000_000,
    ]
}

/// 便携模式优先：优先使用可执行文件同目录的 config/，不可写时回退系统用户目录。
/// 这样 Windows / macOS 均无需安装、无需管理员权限，配置可随 U 盘带走。
pub fn portable_config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("SSCOM_CONFIG_DIR") {
        let p = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&p);
        return p;
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let candidate = parent.join("config");
            if is_writable_dir(&candidate) {
                return candidate;
            }
        }
    }

    if let Some(base) = dirs_fallback() {
        let candidate = base.join("GetLog");
        let _ = std::fs::create_dir_all(&candidate);
        return candidate;
    }

    std::env::temp_dir().join("GetLog")
}

/// 软件自带临时数据目录：exe 同目录 `temp/`，不可写时回退系统临时目录。
/// 录制文件先写入这里，待用户重命名并选定保存文件夹后再移出。
pub fn portable_temp_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let candidate = parent.join("temp");
            if is_writable_dir(&candidate) {
                return candidate;
            }
        }
    }
    let fallback = std::env::temp_dir().join("GetLog");
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

/// 默认日志目录名：exe 同目录下的 `log/` 文件夹
pub const DEFAULT_LOG_DIR_NAME: &str = "log";

/// 便携配置目录所在的可执行文件目录
pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

/// 默认日志目录：可执行文件同目录下的 `log/` 文件夹，不存在时自动创建；
/// 若该目录不可写，回退到软件自带 `temp/`。
pub fn portable_log_dir() -> PathBuf {
    if let Some(parent) = exe_dir() {
        let candidate = parent.join(DEFAULT_LOG_DIR_NAME);
        if is_writable_dir(&candidate) {
            return candidate;
        }
    }
    portable_temp_dir()
}

/// 将配置里的日志目录解析为实际路径：
/// - 空目录或相对路径（默认 `log`）：相对 exe 所在目录解析，随程序目录迁移；
/// - 绝对路径：原样使用。
pub fn resolve_log_dir(dir: &Path) -> PathBuf {
    if dir.as_os_str().is_empty() {
        return portable_log_dir();
    }
    if dir.is_relative() {
        if let Some(base) = exe_dir() {
            let candidate = base.join(dir);
            if is_writable_dir(&candidate) {
                return candidate;
            }
        }
        return portable_log_dir();
    }
    dir.to_path_buf()
}

/// 旧版本默认日志目录（Windows 为 `D:\LOG`，其他平台为 exe 同目录 `logs/`），
/// 升级后自动迁移为新的默认目录 `log`；用户自定义的其他路径保持不变。
pub fn migrate_log_dir(dir: &Path) -> bool {
    let raw = dir.to_string_lossy();
    let trimmed = raw.trim().trim_end_matches(['\\', '/']);
    let is_legacy_windows =
        trimmed.eq_ignore_ascii_case(r"D:\LOG") || trimmed.eq_ignore_ascii_case("D:/LOG");
    let is_legacy_exe_logs = dir.is_absolute()
        && exe_dir()
            .map(|base| base.join("logs") == dir)
            .unwrap_or(false);
    if dir.as_os_str().is_empty() || is_legacy_windows || is_legacy_exe_logs {
        return true;
    }
    false
}

pub(crate) fn is_writable_dir(path: &Path) -> bool {
    if !path.exists() && std::fs::create_dir_all(path).is_err() {
        return false;
    }
    let probe = path.join(".getlog_write_probe");
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn dirs_fallback() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }
}

/// 便携配置文件：放在软件目录 `config/config.json`（exe 同目录的 config 文件夹），
/// 便于用户直接拷贝该文件到另一台电脑替换即可带走全部设置；
/// 软件目录不可写时回退到系统用户配置目录下的 `config.json`。
pub fn default_config_path() -> PathBuf {
    portable_config_dir().join("config.json")
}

/// 旧版配置文件位置（仅用于首次运行自动迁移，不会删除旧文件）：
/// 1. exe 同目录根目录的 `config.json`
/// 2. 老版 `config/getlog.json`
pub fn legacy_config_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            paths.push(parent.join("config.json"));
            paths.push(parent.join("config").join("getlog.json"));
        }
    }
    let old = portable_config_dir().join("getlog.json");
    if !paths.contains(&old) {
        paths.push(old);
    }
    paths
}

impl AppConfig {
    pub fn load_or_default(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                // 旧版本配置文件没有 save_filtered 字段：升级后 TX 默认也写入日志
                let legacy_without_filter_file = !text.contains("\"save_filtered\"");
                match serde_json::from_str::<Self>(&text) {
                    Ok(mut cfg) => {
                        if legacy_without_filter_file {
                            cfg.log.include_tx = true;
                        }
                        // 新增字段在旧配置文件中缺失时补齐默认值
                        let def = Self::default();
                        if cfg.display.max_history_frames == 0 {
                            cfg.display.max_history_frames = def.display.max_history_frames;
                        }
                        if cfg.display.hex_bytes_per_line == 0 {
                            cfg.display.hex_bytes_per_line = def.display.hex_bytes_per_line;
                        }
                        if !(MIN_LOG_FONT_SIZE..=MAX_LOG_FONT_SIZE)
                            .contains(&cfg.display.log_font_size)
                        {
                            cfg.display.log_font_size = DEFAULT_LOG_FONT_SIZE;
                        }
                        if cfg.port.timeout_ms == 0 {
                            cfg.port.timeout_ms = def.port.timeout_ms;
                        }
                        if migrate_log_dir(&cfg.log.dir) {
                            cfg.log.dir = PathBuf::from(DEFAULT_LOG_DIR_NAME);
                        }
                        // 旧版默认模板迁移为「端口_年-月-日_时-分-秒.log」，如 COM7_2026-12-30_08-36-25.log
                        if cfg.log.filename_pattern == "GetLog_%Y%m%d_%H%M%S_%PORT.log" {
                            cfg.log.filename_pattern = def.log.filename_pattern.clone();
                        }
                        cfg
                    }
                    Err(e) => {
                        // 配置文件损坏时先备份原文件，避免默认配置直接覆盖导致用户设置彻底丢失
                        let backup = path.with_extension("json.bak");
                        let backed_up = std::fs::copy(path, &backup).is_ok();
                        tracing::warn!(
                            path = %path.display(),
                            backup = backed_up.then(|| backup.display().to_string()),
                            error = %e,
                            "配置文件解析失败，已备份并回退默认配置"
                        );
                        Self::default_with_dirs()
                    }
                }
            }
            Err(_) => Self::default_with_dirs(),
        }
    }

    pub fn default_with_dirs() -> Self {
        let mut cfg = Self::default();
        cfg.log.dir = PathBuf::from(DEFAULT_LOG_DIR_NAME);
        cfg
    }

    pub fn save(&self, path: &Path) -> crate::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_string_pretty(self)
                .map_err(|e| crate::CoreError::Config(e.to_string()))?,
        )?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// 多窗口实例租约：每个 GUI 窗口独占一个槽位锁，并拥有独立配置文件，
/// 避免多个窗口同时写同一份 config.json 与互相覆盖日志。
pub struct InstanceLease {
    pub slot: usize,
    pub config_path: PathBuf,
    _lock: std::fs::File,
}

impl std::fmt::Debug for InstanceLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstanceLease")
            .field("slot", &self.slot)
            .field("config_path", &self.config_path)
            .finish_non_exhaustive()
    }
}

/// 为 GUI 窗口申请实例槽位：
/// - 槽位 0 使用默认 `config/config.json`（保持单窗口行为完全不变）
/// - 槽位 N>0 使用 `config/instances/N/config.json`，首次创建时复制默认配置，
///   并给日志文件名模板插入 `_w{N+1}`，保证不同窗口的日志互不覆盖
/// - `force_new=true` 时跳过槽位 0（用于菜单「新建窗口」）
pub fn acquire_gui_instance(force_new: bool) -> InstanceLease {
    acquire_gui_instance_in(&portable_config_dir(), force_new)
}

fn acquire_gui_instance_in(base_dir: &Path, force_new: bool) -> InstanceLease {
    let instances_dir = base_dir.join("instances");
    let _ = std::fs::create_dir_all(&instances_dir);
    let base_config = base_dir.join("config.json");
    let start = if force_new { 1 } else { 0 };
    for slot in start..64 {
        let lock_path = instances_dir.join(format!("slot-{}.lock", slot));
        let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&lock_path)
        else {
            continue;
        };
        if file.try_lock().is_err() {
            continue;
        }
        if slot == 0 {
            return InstanceLease {
                slot,
                config_path: base_config,
                _lock: file,
            };
        }
        let dir = instances_dir.join(slot.to_string());
        let path = dir.join("config.json");
        if !path.exists() {
            let _ = std::fs::create_dir_all(&dir);
            let mut cfg = AppConfig::load_or_default(&base_config);
            cfg.log.filename_pattern = instance_log_pattern(&cfg.log.filename_pattern, slot + 1);
            let _ = cfg.save(&path);
        }
        return InstanceLease {
            slot,
            config_path: path,
            _lock: file,
        };
    }
    // 槽位耗尽时退回默认配置（仍可运行，日志由唯一文件名兜底）
    let lock_path = instances_dir.join(format!("slot-fallback-{}.lock", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&lock_path)
        .unwrap_or_else(|_| std::fs::File::create(&lock_path).unwrap());
    let _ = file.try_lock();
    InstanceLease {
        slot: 0,
        config_path: base_config,
        _lock: file,
    }
}

/// 给日志文件名模板插入窗口标识（放在 .log 后缀之前）
pub fn instance_log_pattern(pattern: &str, window_no: usize) -> String {
    let tag = format!("_w{}", window_no);
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        return format!("%PORT_%Y-%m-%d_%H-%M-%S{}.log", tag);
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(".log") && !trimmed.contains(&tag) {
        let stem = &trimmed[..trimmed.len() - 4];
        format!("{}{}.log", stem, tag)
    } else if trimmed.contains(&tag) {
        trimmed.to_string()
    } else {
        format!("{}{}", trimmed, tag)
    }
}

/// 用于增量更新的配置补丁，未传入的字段保持不变
#[derive(Debug, Default, Deserialize)]
pub struct ConfigPatch {
    pub port: Option<PortSettings>,
    pub display: Option<DisplayConfig>,
    pub filter: Option<FilterConfig>,
    pub highlights: Option<Vec<HighlightRule>>,
    pub log: Option<LogConfig>,
    pub send: Option<SendConfig>,
    pub ui: Option<UiConfig>,
    pub auto_send: Option<AutoSendConfig>,
    pub preset_raw: Option<Option<RawDoc>>,
    pub auto_raw: Option<Option<RawDoc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("getlog_cfg_{}_{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn legacy_config_without_save_filtered_enables_tx_logging() {
        let dir = unique_dir("legacy");
        let path = dir.join("config.json");
        let mut old = AppConfig::default();
        old.log.include_tx = false;
        let mut value = serde_json::to_value(&old).unwrap();
        value["log"]
            .as_object_mut()
            .unwrap()
            .remove("save_filtered");
        std::fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();

        let loaded = AppConfig::load_or_default(&path);
        assert!(loaded.log.include_tx, "旧配置升级后默认记录 TX");
        assert!(!loaded.log.save_filtered, "默认不额外保存过滤文件");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_config_is_backed_up_before_fallback() {
        let dir = unique_dir("corrupt");
        let path = dir.join("config.json");
        std::fs::write(&path, "{ this is not valid json").unwrap();

        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.display.max_history_frames, 20_000);
        let backup = path.with_extension("json.bak");
        assert!(backup.exists(), "损坏配置应另存为 .bak");
        assert_eq!(
            std::fs::read_to_string(&backup).unwrap(),
            "{ this is not valid json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn instance_log_pattern_adds_window_tag_once() {
        assert_eq!(
            instance_log_pattern("%PORT_%Y-%m-%d_%H-%M-%S.log", 2),
            "%PORT_%Y-%m-%d_%H-%M-%S_w2.log"
        );
        assert_eq!(
            instance_log_pattern("%PORT_%Y-%m-%d_%H-%M-%S_w2.log", 2),
            "%PORT_%Y-%m-%d_%H-%M-%S_w2.log"
        );
        assert_eq!(
            instance_log_pattern("", 3),
            "%PORT_%Y-%m-%d_%H-%M-%S_w3.log"
        );
        assert_eq!(instance_log_pattern("log_%PORT", 4), "log_%PORT_w4");
    }

    #[test]
    fn gui_instance_slots_use_isolated_config_and_log_names() {
        let dir = unique_dir("instances");
        let first = acquire_gui_instance_in(&dir, false);
        assert_eq!(first.slot, 0);
        assert_eq!(first.config_path, dir.join("config.json"));
        let second = acquire_gui_instance_in(&dir, false);
        assert_eq!(second.slot, 1, "第二个窗口应分配独立槽位");
        assert_ne!(first.config_path, second.config_path);
        assert_eq!(second.config_path, dir.join("instances/1/config.json"));
        let cfg = AppConfig::load_or_default(&second.config_path);
        assert!(
            cfg.log.filename_pattern.contains("_w2"),
            "独立窗口日志名应带窗口标识: {}",
            cfg.log.filename_pattern
        );
        // 强制新建窗口跳过槽位 0
        let forced = acquire_gui_instance_in(&dir, true);
        assert!(forced.slot >= 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_log_dir_is_relative_log_folder_and_legacy_d_migrates() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.log.dir, PathBuf::from("log"));
        assert!(migrate_log_dir(Path::new(r"D:\LOG")));
        assert!(migrate_log_dir(Path::new("")));
        assert!(!migrate_log_dir(Path::new("log")));
        assert!(!migrate_log_dir(Path::new(r"E:\custom-logs")));
    }

    #[test]
    fn legacy_d_log_config_is_migrated_on_load() {
        let dir = unique_dir("dlog");
        let path = dir.join("config.json");
        let mut cfg = AppConfig::default();
        cfg.log.dir = PathBuf::from(r"D:\LOG");
        cfg.save(&path).unwrap();

        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.log.dir, PathBuf::from("log"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_config_roundtrips_through_config_file() {
        let dir = unique_dir("ui");
        let path = dir.join("config.json");
        let mut cfg = AppConfig::default();
        cfg.ui.card_weights = [1.0, 2.0, 3.0];
        cfg.ui.preset_name_w = 123.0;
        cfg.ui.window_width = 1280.0;
        cfg.ui.ana_dock = AnaDock::Left;
        cfg.save(&path).unwrap();

        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.ui, cfg.ui);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_config_without_ui_gets_defaults() {
        let dir = unique_dir("noui");
        let path = dir.join("config.json");
        let mut value = serde_json::to_value(AppConfig::default()).unwrap();
        value.as_object_mut().unwrap().remove("ui");
        std::fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();

        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.ui, UiConfig::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn explicit_tx_choice_is_preserved_after_upgrade() {
        let dir = unique_dir("explicit");
        let path = dir.join("config.json");
        let mut cfg = AppConfig::default();
        cfg.log.include_tx = false;
        cfg.save(&path).unwrap();

        let loaded = AppConfig::load_or_default(&path);
        assert!(!loaded.log.include_tx, "新配置里显式关闭 TX 应保持关闭");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

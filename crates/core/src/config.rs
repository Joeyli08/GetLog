use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::models::{
    DisplayMode, FilterMode, FrameMode, LineEnding, LogFormat, LogSplitMode, NewlineMode,
    PortSettings, SendFormat, TextEncoding, TimestampFormat,
};
use crate::autosend::AutoSendConfig;
use crate::preset::PresetCommand;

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
    /// 保存目录（留空则使用默认目录：Windows 为 `D:\LOG`，其他平台为 exe 同目录 `logs/`，
    /// 不可写时自动回退到 exe 同目录 `temp/`）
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
            dir: PathBuf::new(),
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub port: PortSettings,
    pub display: DisplayConfig,
    pub filter: FilterConfig,
    pub highlights: Vec<HighlightRule>,
    pub log: LogConfig,
    pub send: SendConfig,
    /// 边栏常用命令（pinned=true 的项固定显示在边栏）
    pub presets: Vec<PresetCommand>,
    /// 自动发送列表（支持 send_list.json 导入导出）
    #[serde(default)]
    pub auto_send: AutoSendConfig,
    /// 最近发送历史（去重，最新在前）
    pub send_history: Vec<String>,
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
            presets: Vec::new(),
            auto_send: AutoSendConfig::default(),
            send_history: Vec::new(),
        }
    }
}

/// 常见波特率列表（UI 下拉框可直接调用）
pub fn standard_baud_rates() -> Vec<u32> {
    vec![
        300, 600, 1200, 2400, 4800, 9600, 14_400, 19_200, 38_400, 57_600, 76_800, 115_200,
        128_000, 230_400, 256_000, 460_800, 512_000, 921_600, 1_000_000, 1_500_000, 2_000_000,
        3_000_000, 4_000_000,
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

/// 默认日志目录：
/// - Windows：`D:\LOG`，不可写时回退到 software 目录 `temp/`
/// - macOS / Linux：可执行文件同目录 `logs/`，不可写时回退到 `temp/`
pub fn portable_log_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let preferred = PathBuf::from(r"D:\LOG");
        if is_writable_dir(&preferred) {
            return preferred;
        }
        portable_temp_dir()
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                let candidate = parent.join("logs");
                if is_writable_dir(&candidate) {
                    return candidate;
                }
            }
        }
        portable_temp_dir()
    }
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
                        if cfg.port.timeout_ms == 0 {
                            cfg.port.timeout_ms = def.port.timeout_ms;
                        }
                        if cfg.log.dir.as_os_str().is_empty() {
                            cfg.log.dir = portable_log_dir();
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
        cfg.log.dir = portable_log_dir();
        cfg
    }

    pub fn save(&self, path: &Path) -> crate::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).map_err(|e| crate::CoreError::Config(e.to_string()))?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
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
    pub auto_send: Option<AutoSendConfig>,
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
        value["log"].as_object_mut().unwrap().remove("save_filtered");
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

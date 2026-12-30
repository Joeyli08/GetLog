//! GetLog 原生桌面应用：状态、事件循环与整体布局

mod left;
mod modals;
mod right;
mod session;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use chrono::Local;
use egui::{Align, Color32, Layout, RichText, Stroke};
use getlog_core::autosend::{AutoSendItem, AutoSendStatus};
use getlog_core::config::HighlightRule;
use getlog_core::config::{AppConfig, ConfigPatch};
use getlog_core::engine::SerialEngine;
use getlog_core::models::{
    ConnectionStatus, Direction, EngineEvent, LogFrame, LogSplitMode, LogStatus, PortInfo,
};
use getlog_core::preset::PresetCommand;
use tokio::sync::broadcast::error::TryRecvError;

use crate::theme;

/// 三栏卡片与顶部栏之间的间距（间隙露出窗口背景）
pub(crate) const PANEL_GAP: f32 = 12.0;
/// 窗口四周留白
pub(crate) const WINDOW_PAD: f32 = 10.0;
/// 左右栏宽度（可拖动两侧分割线调整，含窗口留白与卡片间隙）
pub(crate) const LEFT_DEFAULT_WIDTH: f32 = 274.0;
pub(crate) const LEFT_MIN_WIDTH: f32 = 182.0;
pub(crate) const RIGHT_DEFAULT_WIDTH: f32 = 416.0;
pub(crate) const RIGHT_MIN_WIDTH: f32 = 252.0;
/// 中栏最小宽度：保证「当前会话」四个字完整可见（含中栏左右内边距与左右停靠时的分割条）
pub(crate) const MIN_CENTER_WIDTH: f32 = 104.0;
/// 当前会话标题栏统一行高：左右所有控件都占满这一高度，保证中心线严格对齐
pub(crate) const HEADER_ROW_H: f32 = 28.0;
/// 标题栏内圆角框/按钮的视觉高度（在行高内垂直居中）
pub(crate) const HEADER_BOX_H: f32 = 24.0;

/// 日志分析框的停靠位置
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnaDock {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

/// 导入内容类型（设置 / 过滤规则 / 自动发送列表 / 固定指令）
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ImportKind {
    Settings,
    Filter,
    SendList,
    Preset,
}

impl ImportKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Settings => "设置",
            Self::Filter => "过滤器",
            Self::SendList => "自动发送",
            Self::Preset => "固定指令",
        }
    }

    pub fn file_filter(self) -> (&'static str, &'static str) {
        match self {
            Self::Settings => ("设置文件", "config.json"),
            Self::Filter => ("过滤文件", "filter.json"),
            Self::SendList => ("发送列表", "send_list.json"),
            Self::Preset => ("固定指令", "preset.json"),
        }
    }
}

/// 导入弹窗状态：可选择文件导入，也可直接粘贴 JSON 文本导入
pub struct ImportDialog {
    pub kind: ImportKind,
    pub text: String,
    pub error: Option<String>,
    /// 请求将焦点放到文本框（点击「粘贴文本」后）
    pub focus_text: bool,
}

/// 标题栏统计数字缓存：状态未变化时复用已布局的文本，不再每帧重复排版
pub struct CachedStatCard {
    pub label: Option<Arc<egui::Galley>>,
    pub value: Arc<egui::Galley>,
    pub unit: Option<Arc<egui::Galley>>,
    pub color: Color32,
}

impl CachedStatCard {
    pub fn width(&self) -> f32 {
        let gap_lv = if self.label.is_some() { 5.0 } else { 0.0 };
        let gap_vu = if self.unit.is_some() { 2.0 } else { 0.0 };
        self.label.as_ref().map_or(0.0, |g| g.size().x)
            + gap_lv
            + self.value.size().x
            + gap_vu
            + self.unit.as_ref().map_or(0.0, |g| g.size().x)
    }
}

#[derive(Default)]
pub struct StatsCache {
    key: Option<(u64, u64, u64, u64)>,
    cards: Option<[CachedStatCard; 4]>,
}

/// 连接状态药丸文案与布局缓存：连接状态未变化时复用标题文本布局
pub struct PillCache {
    connected: bool,
    reconnecting: bool,
    reconnect_attempt: u32,
    port: Option<String>,
    settings: Option<getlog_core::models::PortSettings>,
    title_galley: Arc<egui::Galley>,
    title_w: f32,
    hover: String,
}

/// 右栏三个折叠区块标题栏的文本布局缓存
#[derive(Default)]
pub struct AccHeaderCache {
    title: Option<(String, Arc<egui::Galley>)>,
    badge: Option<(usize, Arc<egui::Galley>, f32)>,
    sub: Option<(String, Arc<egui::Galley>)>,
}

/// 后台线程回传给界面线程的消息
enum BgMsg {
    Toast(String),
    ReloadDone {
        gen: u64,
        frames: Vec<LogFrame>,
        last_id: u64,
    },
    RecordSaveFailed {
        from: PathBuf,
        name: String,
        dir: String,
        error: String,
    },
}

pub struct GetLogApp {
    pub engine: Arc<SerialEngine>,
    pub rx: tokio::sync::broadcast::Receiver<EngineEvent>,

    pub config: AppConfig,
    pub status: ConnectionStatus,
    pub log: LogStatus,
    /// 手动录制状态（独立于串口自动日志）
    pub record: Option<LogStatus>,
    pub ports: Vec<PortInfo>,
    pub baud_rates: Vec<u32>,
    pub frames: VecDeque<Arc<LogFrame>>,
    pub ana_frames: VecDeque<Arc<LogFrame>>,
    pub auto_status: AutoSendStatus,
    stats_cache: StatsCache,
    pill_cache: Option<PillCache>,
    acc_cache: [AccHeaderCache; 3],
    /// 后台任务消息通道（导出 / 历史帧重渲染 / 录制保存 / 固定指令发送结果）
    bg_tx: Sender<BgMsg>,
    bg_rx: Receiver<BgMsg>,
    /// 界面上下文句柄，后台任务完成后用于唤醒重绘
    repaint: Option<egui::Context>,
    /// 历史帧后台重渲染：代数用于丢弃过期结果
    reload_gen: u64,
    reloading: bool,
    reload_buffer: VecDeque<Arc<LogFrame>>,

    // 界面状态
    pub left_collapsed: bool,
    pub right_collapsed: bool,
    /// 左栏（串口参数）宽度，可拖动分割线调整
    pub left_width: f32,
    /// 右栏（发送接收）宽度，可拖动分割线调整
    pub right_width: f32,
    /// 当前帧左栏是否实际显示（窗口过窄时自动让位给中栏）
    pub show_left_panel: bool,
    /// 当前帧右栏是否实际显示（窗口过窄时自动让位给中栏）
    pub show_right_panel: bool,
    /// 日志分析是否收起（收起后完全隐藏，当前会话占满中栏）
    pub ana_collapsed: bool,
    /// 日志分析停靠位置：上 / 下 / 左 / 右
    pub ana_dock: AnaDock,
    /// 上下停靠时，当前会话在「当前会话 + 日志分析」中占的比例，可拖动分割线调整
    pub session_split: f32,
    /// 左右停靠时，当前会话所占的宽度比例，可拖动分割线调整
    pub session_split_x: f32,
    /// 右侧三个区块是否展开：固定指令 / 自动发送 / 过滤器
    pub acc_preset: bool,
    pub acc_auto: bool,
    pub acc_filter: bool,

    pub send_text: String,
    pub clear_before_send: bool,
    /// 最近发送历史（最新在前，最多 20 条）
    pub send_history: Vec<String>,
    /// 方向键浏览发送历史时的当前位置（None 表示未在浏览）
    pub history_cursor: Option<usize>,
    /// 开始浏览历史前的输入草稿，按 ↓ 回到最新时可恢复
    pub history_draft: String,
    /// 日志区是否因用户向上滚动而暂停追加新内容
    pub log_paused: bool,
    /// 暂停期间暂存的新帧，滑到底部后合并显示
    pub deferred_frames: VecDeque<Arc<LogFrame>>,
    /// 固定指令分组筛选（空字符串 = 全部）
    pub preset_group_filter: String,
    /// 是否有固定指令快捷键输入框正在编辑（避免输入快捷键时误触发）
    pub shortcut_editing: bool,
    pub selected_port: String,
    /// 波特率输入框草稿（支持直接输入任意 300~4000000 数值）
    pub baud_text: String,

    // 草稿（列表内联编辑，防抖保存）
    pub auto_draft: Vec<AutoSendItem>,
    pub auto_dirty_at: Option<Instant>,
    pub filter_draft: Vec<HighlightRule>,
    pub filter_dirty_at: Option<Instant>,
    pub preset_draft: Vec<PresetCommand>,
    pub preset_dirty_at: Option<Instant>,

    // 弹窗
    pub show_settings: bool,
    pub show_about: bool,
    pub settings: SettingsDraft,
    pub show_auto_add: bool,
    pub auto_add: AutoAddDraft,
    pub show_preset_add: bool,
    pub preset_add: PresetAddDraft,
    pub filter_edit: Option<FilterEdit>,
    pub show_rename: bool,
    pub rename_draft: RenameDraft,
    pub rename_from: PathBuf,
    pub import_dialog: Option<ImportDialog>,

    // 其他
    pub toast: Option<(String, Instant)>,
    pub logo: Option<egui::TextureHandle>,
    pub last_poll: Instant,
    pub scroll_bottom_pending: bool,
}

#[derive(Clone)]
pub struct SettingsDraft {
    pub encoding: getlog_core::models::TextEncoding,
    pub timestamp_format: getlog_core::models::TimestampFormat,
    pub log_dir: String,
    pub log_pattern: String,
    pub filter_keywords: String,
    pub filter_mode: getlog_core::models::FilterMode,
    pub filter_case: bool,
    pub filter_regex: bool,
    pub log_timestamp: bool,
    pub log_tx: bool,
    pub log_save_filtered: bool,
    pub log_split_enabled: bool,
    pub log_split_mode: LogSplitMode,
    pub log_split_size_mb: u32,
    pub log_split_minutes: u32,
}

impl SettingsDraft {
    fn from_config(c: &AppConfig) -> Self {
        Self {
            encoding: c.display.encoding,
            timestamp_format: c.display.timestamp_format,
            log_dir: c.log.dir.display().to_string(),
            log_pattern: c.log.filename_pattern.clone(),
            filter_keywords: c.filter.keywords.join(", "),
            filter_mode: c.filter.mode,
            filter_case: c.filter.case_sensitive,
            filter_regex: c.filter.regex,
            log_timestamp: c.log.timestamp_each_line,
            log_tx: c.log.include_tx,
            log_save_filtered: c.log.save_filtered,
            log_split_enabled: c.log.split_enabled,
            log_split_mode: c.log.split_mode,
            log_split_size_mb: c.log.max_file_size_mb.clamp(1, 4096) as u32,
            log_split_minutes: c.log.split_interval_minutes.clamp(1, 10080) as u32,
        }
    }
}

pub struct AutoAddDraft {
    pub name: String,
    pub content: String,
    pub format: getlog_core::models::SendFormat,
    pub interval: u64,
    pub repeat: u32,
}

impl Default for AutoAddDraft {
    fn default() -> Self {
        Self {
            name: String::new(),
            content: String::new(),
            format: getlog_core::models::SendFormat::Text,
            interval: 1000,
            repeat: 0,
        }
    }
}

pub struct PresetAddDraft {
    pub title: String,
    pub content: String,
    pub format: getlog_core::models::SendFormat,
    pub delay_ms: u64,
    pub group: String,
    pub shortcut: String,
}

impl Default for PresetAddDraft {
    fn default() -> Self {
        Self {
            title: String::new(),
            content: String::new(),
            format: getlog_core::models::SendFormat::Text,
            delay_ms: 0,
            group: String::new(),
            shortcut: String::new(),
        }
    }
}

#[derive(Clone, Default)]
pub struct RenameDraft {
    pub name: String,
    pub dir: String,
}

/// 过滤规则编辑草稿（新增与修改共用）
#[derive(Clone)]
pub struct FilterDraft {
    pub name: String,
    pub keyword: String,
    pub color: String,
    pub background: String,
    pub regex: bool,
    pub case_sensitive: bool,
}

impl Default for FilterDraft {
    fn default() -> Self {
        Self {
            name: String::new(),
            keyword: String::new(),
            color: "#000000".into(),
            background: "#ffff00".into(),
            regex: false,
            case_sensitive: false,
        }
    }
}

impl FilterDraft {
    pub fn from_rule(r: &HighlightRule) -> Self {
        Self {
            name: r.name.clone(),
            keyword: r.keyword.clone(),
            color: if r.color.trim().is_empty() {
                "#000000".into()
            } else {
                r.color.clone()
            },
            background: r.background.clone(),
            regex: r.regex,
            case_sensitive: r.case_sensitive,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ColorTarget {
    Text,
    Fill,
}

/// 自定义颜色面板状态（HSV + 原值，用于取消还原）
#[derive(Clone)]
pub struct CustomColor {
    pub target: ColorTarget,
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub original: String,
}

/// 过滤规则弹窗：index=None 表示新增，Some(i) 表示修改第 i 条
#[derive(Clone)]
pub struct FilterEdit {
    pub index: Option<usize>,
    pub draft: FilterDraft,
    pub custom: Option<CustomColor>,
}

pub fn esc_ctrl(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

pub fn unesc_ctrl(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('r') => out.push('\r'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn is_ana(f: &LogFrame) -> bool {
    f.direction != Direction::System && !f.highlights.is_empty()
}

const MAX_FRAMES: usize = 2000;

/// 只有会影响当前会话帧渲染的配置变化才需要重渲染历史帧
fn render_relevant_changed(a: &AppConfig, b: &AppConfig) -> bool {
    a.filter != b.filter
        || a.highlights != b.highlights
        || a.display.mode != b.display.mode
        || a.display.encoding != b.display.encoding
        || a.display.timestamp_format != b.display.timestamp_format
        || a.display.show_echo != b.display.show_echo
        || a.display.filter_tx != b.display.filter_tx
}

fn escaped_auto_item(item: &AutoSendItem) -> AutoSendItem {
    let mut it = item.clone();
    it.content = esc_ctrl(&item.content);
    it
}

fn escaped_preset(p: &PresetCommand) -> PresetCommand {
    let mut out = p.clone();
    out.content = esc_ctrl(&p.content);
    out
}

impl GetLogApp {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Arc<SerialEngine>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        theme::install_style(&cc.egui_ctx);

        let logo = load_logo_texture(&cc.egui_ctx);
        let config = engine.config();
        let status = engine.status();
        let log = engine.log_status();
        let ports = engine.list_ports();
        let baud_rates = engine.standard_baud_rates();
        let frames: VecDeque<Arc<LogFrame>> = engine
            .frames(MAX_FRAMES, false)
            .into_iter()
            .map(Arc::new)
            .collect();
        let ana_frames = frames.iter().filter(|f| is_ana(f)).cloned().collect();
        let auto_status = engine.auto_send_status();
        let selected_port = config.port.name.clone();
        let settings = SettingsDraft::from_config(&config);
        let auto_draft = config
            .auto_send
            .items
            .iter()
            .map(escaped_auto_item)
            .collect();
        let filter_draft = config.highlights.clone();
        let preset_draft = config.presets.iter().map(escaped_preset).collect();
        let rx = engine.subscribe();
        let baud_text = config.port.baud_rate.to_string();
        let send_history: Vec<String> = config.send_history.iter().take(20).cloned().collect();
        let (bg_tx, bg_rx) = mpsc::channel();

        let app = Self {
            engine: engine.clone(),
            rx,
            config,
            status,
            log,
            record: engine.record_status(),
            ports,
            baud_rates,
            frames,
            ana_frames,
            auto_status,
            stats_cache: StatsCache::default(),
            pill_cache: None,
            acc_cache: Default::default(),
            bg_tx,
            bg_rx,
            repaint: Some(cc.egui_ctx.clone()),
            reload_gen: 0,
            reloading: false,
            reload_buffer: VecDeque::new(),
            left_collapsed: false,
            right_collapsed: false,
            left_width: LEFT_DEFAULT_WIDTH,
            right_width: RIGHT_DEFAULT_WIDTH,
            show_left_panel: true,
            show_right_panel: true,
            ana_collapsed: false,
            ana_dock: AnaDock::Bottom,
            session_split: 0.58,
            session_split_x: 0.58,
            acc_preset: true,
            acc_auto: true,
            acc_filter: true,
            send_text: String::new(),
            clear_before_send: false,
            send_history,
            history_cursor: None,
            history_draft: String::new(),
            log_paused: false,
            deferred_frames: VecDeque::new(),
            preset_group_filter: String::new(),
            shortcut_editing: false,
            selected_port,
            baud_text,
            auto_draft,
            auto_dirty_at: None,
            filter_draft,
            filter_dirty_at: None,
            preset_draft,
            preset_dirty_at: None,
            show_settings: false,
            show_about: false,
            settings,
            show_auto_add: false,
            auto_add: AutoAddDraft::default(),
            show_preset_add: false,
            preset_add: PresetAddDraft::default(),
            filter_edit: None,
            show_rename: false,
            rename_draft: RenameDraft::default(),
            rename_from: PathBuf::new(),
            import_dialog: None,
            toast: None,
            logo,
            last_poll: Instant::now(),
            scroll_bottom_pending: false,
        };
        // 引擎事件到达时立即唤醒界面重绘，空闲时无需固定 80ms 轮询
        let wake_ctx = cc.egui_ctx.clone();
        engine.set_event_wake(move || wake_ctx.request_repaint());
        app
    }

    /// 左栏允许的最大宽度：给右栏与中栏（至少「当前会话」四字）留出空间
    pub(crate) fn max_left_width(&self, screen_w: f32) -> f32 {
        let right = if self.right_collapsed || !self.show_right_panel {
            0.0
        } else {
            self.right_width
        };
        (screen_w - right - MIN_CENTER_WIDTH).max(LEFT_MIN_WIDTH)
    }

    /// 右栏允许的最大宽度：给左栏与中栏（至少「当前会话」四字）留出空间
    pub(crate) fn max_right_width(&self, screen_w: f32) -> f32 {
        let left = if self.left_collapsed || !self.show_left_panel {
            0.0
        } else {
            self.left_width
        };
        (screen_w - left - MIN_CENTER_WIDTH).max(RIGHT_MIN_WIDTH)
    }

    /// 窗口尺寸变化后收敛左右栏宽度；窗口过窄时优先收起右栏、再收起左栏，
    /// 保证中栏始终至少有「当前会话」标题所需的宽度，可以一路拖窄到只显示标题。
    fn clamp_panel_widths(&mut self, screen_w: f32) {
        let (show_left, show_right, l, r) = clamp_layout(
            screen_w,
            self.left_collapsed,
            self.right_collapsed,
            self.left_width,
            self.right_width,
        );
        self.show_left_panel = show_left;
        self.show_right_panel = show_right;
        self.left_width = l;
        self.right_width = r;
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub fn apply_patch(&mut self, patch: ConfigPatch) -> bool {
        match self.engine.update_config(patch) {
            Ok(cfg) => {
                self.set_config(cfg);
                true
            }
            Err(e) => {
                self.toast(format!("保存失败：{}", e));
                false
            }
        }
    }

    pub fn set_config(&mut self, cfg: AppConfig) {
        if self.config == cfg {
            return;
        }
        let reload = render_relevant_changed(&self.config, &cfg);
        self.settings = SettingsDraft::from_config(&cfg);
        if self.send_history
            != cfg
                .send_history
                .iter()
                .take(20)
                .cloned()
                .collect::<Vec<_>>()
        {
            self.send_history = cfg.send_history.iter().take(20).cloned().collect();
        }
        self.config = cfg;
        self.sync_drafts();
        if reload {
            self.reload_frames();
        }
    }

    /// 外部变化后同步草稿（保留正在编辑且尚未保存的草稿）
    pub fn sync_drafts(&mut self) {
        if self.auto_dirty_at.is_none() {
            self.auto_draft = self
                .config
                .auto_send
                .items
                .iter()
                .map(escaped_auto_item)
                .collect();
        }
        if self.filter_dirty_at.is_none() {
            self.filter_draft = self.config.highlights.clone();
        }
        if self.preset_dirty_at.is_none() {
            self.preset_draft = self.config.presets.iter().map(escaped_preset).collect();
        }
    }

    fn repaint_handle(&self) -> Option<egui::Context> {
        self.repaint.clone()
    }

    /// 在后台线程重新渲染历史帧，避免切换编码/过滤/高亮时阻塞界面线程
    pub fn reload_frames(&mut self) {
        self.reload_gen = self.reload_gen.wrapping_add(1);
        let gen = self.reload_gen;
        self.reloading = true;
        self.reload_buffer.clear();
        let engine = self.engine.clone();
        let tx = self.bg_tx.clone();
        let repaint = self.repaint_handle();
        let spawned = thread::Builder::new()
            .name("getlog-render".into())
            .spawn(move || {
                let frames = engine.frames_for_display(MAX_FRAMES, false);
                let last_id = frames.iter().map(|f| f.id).max().unwrap_or(0);
                let _ = tx.send(BgMsg::ReloadDone {
                    gen,
                    frames,
                    last_id,
                });
                if let Some(c) = repaint {
                    c.request_repaint();
                }
            });
        if let Err(e) = spawned {
            self.reloading = false;
            self.toast(format!("启动重渲染线程失败：{}", e));
        }
    }

    fn finish_reload(&mut self, frames: Vec<LogFrame>, last_id: u64) {
        let mut out: VecDeque<Arc<LogFrame>> = frames.into_iter().map(Arc::new).collect();
        let mut ana: VecDeque<Arc<LogFrame>> = out.iter().filter(|f| is_ana(f)).cloned().collect();
        let buffered = std::mem::take(&mut self.reload_buffer);
        for f in buffered {
            if f.id != 0 && f.id <= last_id {
                continue;
            }
            if is_ana(&f) {
                while ana.len() >= MAX_FRAMES {
                    ana.pop_front();
                }
                ana.push_back(f.clone());
            }
            while out.len() >= MAX_FRAMES {
                out.pop_front();
            }
            out.push_back(f);
        }
        self.frames = out;
        self.ana_frames = ana;
        self.reloading = false;
        self.scroll_bottom_pending = true;
    }

    fn append_frame(&mut self, f: Arc<LogFrame>) {
        if self.reloading {
            // 重渲染期间到达的新帧先暂存，完成后按帧 id 去重合并，避免丢失
            while self.reload_buffer.len() >= MAX_FRAMES {
                self.reload_buffer.pop_front();
            }
            self.reload_buffer.push_back(f);
            return;
        }
        if self.log_paused {
            // 用户向上滚动查看历史时暂停追加，新帧先缓存，滑到底部后一次性合并
            while self.deferred_frames.len() >= MAX_FRAMES * 4 {
                self.deferred_frames.pop_front();
            }
            self.deferred_frames.push_back(f);
            return;
        }
        while self.frames.len() >= MAX_FRAMES {
            self.frames.pop_front();
        }
        if is_ana(&f) {
            while self.ana_frames.len() >= MAX_FRAMES {
                self.ana_frames.pop_front();
            }
            self.ana_frames.push_back(f.clone());
        }
        self.frames.push_back(f);
    }

    /// 将暂停期间缓存的新帧合并到当前会话与日志分析
    pub(crate) fn merge_deferred(&mut self) {
        if self.deferred_frames.is_empty() {
            return;
        }
        let buffered = std::mem::take(&mut self.deferred_frames);
        for f in buffered {
            while self.frames.len() >= MAX_FRAMES {
                self.frames.pop_front();
            }
            if is_ana(&f) {
                while self.ana_frames.len() >= MAX_FRAMES {
                    self.ana_frames.pop_front();
                }
                self.ana_frames.push_back(f.clone());
            }
            self.frames.push_back(f);
        }
    }

    pub(crate) fn record_local_history(&mut self, data: &str) {
        if data.trim().is_empty() {
            return;
        }
        self.send_history.retain(|x| x != data);
        self.send_history.insert(0, data.to_string());
        self.send_history.truncate(20);
        self.history_cursor = None;
        self.history_draft.clear();
    }

    /// ↑ / ↓ 浏览最近发送历史：up=true 更早，up=false 更新
    pub(crate) fn history_step(&mut self, up: bool) {
        let len = self.send_history.len().min(20);
        if len == 0 {
            return;
        }
        if up {
            match self.history_cursor {
                None => {
                    self.history_draft = self.send_text.clone();
                    self.history_cursor = Some(0);
                    self.send_text = self.send_history[0].clone();
                }
                Some(i) if i + 1 < len => {
                    self.history_cursor = Some(i + 1);
                    self.send_text = self.send_history[i + 1].clone();
                }
                _ => {}
            }
        } else {
            match self.history_cursor {
                Some(0) | None => {
                    self.history_cursor = None;
                    self.send_text = std::mem::take(&mut self.history_draft);
                }
                Some(i) => {
                    let next = i - 1;
                    self.history_cursor = Some(next);
                    self.send_text = self.send_history[next].clone();
                }
            }
        }
    }

    fn poll_bg(&mut self) {
        while let Ok(msg) = self.bg_rx.try_recv() {
            match msg {
                BgMsg::Toast(message) => self.toast(message),
                BgMsg::ReloadDone {
                    gen,
                    frames,
                    last_id,
                } => {
                    if gen == self.reload_gen {
                        self.finish_reload(frames, last_id);
                    }
                }
                BgMsg::RecordSaveFailed {
                    from,
                    name,
                    dir,
                    error,
                } => {
                    self.rename_from = from;
                    self.rename_draft = RenameDraft { name, dir };
                    self.show_rename = true;
                    self.toast(format!("保存录制失败：{}", error));
                }
            }
        }
    }

    fn process_events(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(ev) => match ev {
                    EngineEvent::Frame { frame } => self.append_frame(frame),
                    EngineEvent::System {
                        id,
                        message,
                        timestamp,
                        ..
                    } => {
                        let text = self.config.display.timestamp_format.format(&timestamp, 0.0);
                        self.append_frame(Arc::new(LogFrame {
                            id,
                            direction: Direction::System,
                            timestamp,
                            delta_ms: 0.0,
                            timestamp_text: text,
                            raw: Arc::new(Vec::new()),
                            text: message,
                            hex: String::new(),
                            filtered_out: false,
                            highlights: Vec::new(),
                        }));
                    }
                    EngineEvent::PortsChanged { ports } => self.ports = ports,
                    EngineEvent::ConnectionChanged { status } => self.status = status,
                    EngineEvent::LogChanged { status } => self.log = status,
                    EngineEvent::RecordChanged { status } => self.record = status,
                    EngineEvent::AutoSendChanged { status } => {
                        self.auto_status = status;
                        if self.auto_dirty_at.is_none() {
                            self.auto_draft = self
                                .auto_status
                                .items
                                .iter()
                                .map(|x| escaped_auto_item(&x.item))
                                .collect();
                        }
                    }
                    EngineEvent::PresetsChanged { presets } => {
                        self.config.presets = presets;
                        if self.preset_dirty_at.is_none() {
                            self.preset_draft =
                                self.config.presets.iter().map(escaped_preset).collect();
                        }
                    }
                    EngineEvent::ConfigChanged { config } => {
                        self.baud_text = config.port.baud_rate.to_string();
                        self.set_config(config);
                    }
                    EngineEvent::Error { message } => self.toast(message),
                },
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Lagged(_)) => {
                    self.reload_frames();
                    self.status = self.engine.status();
                    break;
                }
                Err(TryRecvError::Closed) => break,
            }
        }
    }

    fn poll_engine(&mut self) {
        if self.last_poll.elapsed() < Duration::from_millis(200) {
            return;
        }
        self.last_poll = Instant::now();
        self.status = self.engine.status();
        self.log = self.engine.log_status();
        self.record = self.engine.record_status();
        let st = self.engine.auto_send_status();
        if st != self.auto_status {
            self.auto_status = st;
            if self.auto_dirty_at.is_none() {
                self.auto_draft = self
                    .auto_status
                    .items
                    .iter()
                    .map(|x| escaped_auto_item(&x.item))
                    .collect();
            }
        }
    }

    fn flush_dirty(&mut self) {
        const DELAY: Duration = Duration::from_millis(450);
        if let Some(t) = self.auto_dirty_at {
            if t.elapsed() >= DELAY {
                self.save_auto_draft();
            }
        }
        if let Some(t) = self.filter_dirty_at {
            if t.elapsed() >= DELAY {
                self.save_filter_draft();
            }
        }
        if let Some(t) = self.preset_dirty_at {
            if t.elapsed() >= DELAY {
                self.save_preset_draft(true);
            }
        }
    }

    pub fn save_auto_draft(&mut self) {
        let items: Vec<_> = self
            .auto_draft
            .iter()
            .map(|it| {
                let mut raw = it.clone();
                raw.content = unesc_ctrl(&it.content);
                raw
            })
            .collect();
        match self.engine.set_auto_send_items(items) {
            Ok(st) => {
                self.auto_status = st;
                self.config = self.engine.config();
                self.auto_draft = self
                    .auto_status
                    .items
                    .iter()
                    .map(|x| escaped_auto_item(&x.item))
                    .collect();
                self.auto_dirty_at = None;
            }
            Err(e) => {
                self.auto_dirty_at = None;
                self.toast(format!("自动发送保存失败：{}", e));
            }
        }
    }

    pub fn save_filter_draft(&mut self) {
        let rules = self.filter_draft.clone();
        match self.engine.update_config(ConfigPatch {
            highlights: Some(rules),
            ..Default::default()
        }) {
            Ok(cfg) => {
                self.filter_draft = cfg.highlights.clone();
                self.filter_dirty_at = None;
                self.set_config(cfg);
            }
            Err(e) => {
                self.filter_dirty_at = None;
                self.toast(format!("过滤规则保存失败：{}", e));
            }
        }
    }

    pub fn save_preset_draft(&mut self, announce: bool) {
        let list: Vec<_> = self
            .preset_draft
            .iter()
            .map(|p| {
                let mut raw = p.clone();
                raw.content = unesc_ctrl(&p.content);
                raw
            })
            .collect();
        match self.engine.set_presets(list) {
            Ok(list) => {
                self.config.presets = list.clone();
                self.preset_draft = list.iter().map(escaped_preset).collect();
                self.preset_dirty_at = None;
                if announce {
                    self.toast("固定指令已保存");
                }
            }
            Err(e) => {
                self.preset_dirty_at = None;
                self.toast(format!("快捷指令保存失败：{}", e));
            }
        }
    }

    pub fn connect_or_disconnect(&mut self) {
        if self.status.connected || self.status.reconnecting {
            let was_reconnecting = self.status.reconnecting;
            match self.engine.disconnect() {
                Ok(st) => {
                    self.status = st;
                    self.toast(if was_reconnecting {
                        "已取消自动重连"
                    } else {
                        "已断开连接"
                    });
                }
                Err(e) => self.toast(format!("断开失败：{}", e)),
            }
        } else {
            let name = if !self.selected_port.is_empty() {
                self.selected_port.clone()
            } else {
                self.config.port.name.clone()
            };
            if name.is_empty() {
                self.toast("请选择串口");
                return;
            }
            let mut settings = self.config.port.clone();
            settings.name = name.clone();
            match self.engine.connect(Some(settings)) {
                Ok(st) => {
                    self.status = st;
                    self.config = self.engine.config();
                    self.toast(format!("已连接 {}", name));
                }
                Err(e) => self.toast(format!("连接失败：{}", e)),
            }
        }
    }

    pub fn send_input(&mut self) {
        let data = self.send_text.clone();
        if data.is_empty() {
            return;
        }
        if self.clear_before_send {
            self.engine.clear_frames();
            self.frames.clear();
            self.ana_frames.clear();
            self.deferred_frames.clear();
            self.log_paused = false;
        }
        let req = getlog_core::models::SendRequest {
            data,
            format: Some(self.config.send.format),
            line_ending: Some(self.config.send.line_ending),
        };
        let sent_text = self.send_text.clone();
        match self.engine.send(req) {
            Ok(_) => {
                self.record_local_history(&sent_text);
                self.send_text.clear();
            }
            Err(e) => self.toast(format!("发送失败：{}", e)),
        }
    }

    /// 发送固定指令（带延时则后台发送，避免卡住界面）
    pub(crate) fn send_preset_by_id(&mut self, id: String) {
        let delay = self
            .preset_draft
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.delay_ms)
            .unwrap_or(0);
        if delay > 0 {
            self.toast(format!("{} ms 后发送固定指令…", delay));
        }
        let engine = self.engine.clone();
        let tx = self.bg_tx.clone();
        let repaint = self.repaint_handle();
        let spawned = thread::Builder::new()
            .name("getlog-preset-send".into())
            .spawn(move || {
                if let Err(e) = engine.send_preset(&id) {
                    let _ = tx.send(BgMsg::Toast(format!("发送失败：{}", e)));
                }
                if let Some(c) = repaint {
                    c.request_repaint();
                }
            });
        if let Err(e) = spawned {
            self.toast(format!("发送失败：{}", e));
        }
    }

    fn handle_preset_shortcuts(&mut self, ctx: &egui::Context) {
        if self.shortcut_editing
            || self.show_settings
            || self.show_about
            || self.show_preset_add
            || self.show_auto_add
            || self.filter_edit.is_some()
            || self.show_rename
            || self.import_dialog.is_some()
        {
            return;
        }
        let mut matched: Option<String> = None;
        for p in &self.preset_draft {
            if !p.enabled {
                continue;
            }
            let Some(spec) = p.shortcut.as_deref() else {
                continue;
            };
            if shortcut_pressed(ctx, spec) {
                matched = Some(p.id.clone());
                break;
            }
        }
        if let Some(id) = matched {
            self.send_preset_by_id(id);
        }
    }

    fn update_topbar(&mut self, ctx: &egui::Context) {
        let mut action: Option<TopAction> = None;
        // 顶部：图标 + 文件 / 设置 / 串口 / 分析 / 收发 + 右侧 清屏 / 导出 / 录制
        egui::TopBottomPanel::top("topbar")
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: WINDOW_PAD as i8,
                right: WINDOW_PAD as i8,
                top: WINDOW_PAD as i8,
                bottom: 8,
            }))
            .show(ctx, |ui| {
                theme::panel_frame()
                    .inner_margin(egui::Margin {
                        left: 12,
                        right: 12,
                        top: 6,
                        bottom: 6,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if let Some(tex) = &self.logo {
                                ui.add(
                                    egui::Image::new((tex.id(), egui::vec2(26.0, 26.0)))
                                        .corner_radius(7),
                                );
                            }
                            ui.add_space(4.0);

                            let file_btn = toolbar_button("文件");
                            egui::menu::menu_custom_button(ui, file_btn, |ui| {
                                ui.set_min_width(200.0);
                                if ui.button("导出当前会话日志…").clicked() {
                                    action = Some(TopAction::ExportLog);
                                }
                                if ui.button("打开日志文件夹").clicked() {
                                    action = Some(TopAction::OpenLogDir);
                                }
                                if ui.button("打开临时目录 (temp)").clicked() {
                                    action = Some(TopAction::OpenTempDir);
                                }
                                ui.separator();
                                if ui.button("导入设置 (config.json)…").clicked() {
                                    action = Some(TopAction::ImportSettings);
                                }
                                if ui.button("导出设置 (config.json)…").clicked() {
                                    action = Some(TopAction::ExportSettings);
                                }
                                ui.separator();
                                if ui.button("导入 filter.json…").clicked() {
                                    action = Some(TopAction::ImportFilter);
                                }
                                if ui.button("导出 filter.json…").clicked() {
                                    action = Some(TopAction::ExportFilter);
                                }
                                if ui.button("导入 send_list.json…").clicked() {
                                    action = Some(TopAction::ImportSendList);
                                }
                                if ui.button("导出 send_list.json…").clicked() {
                                    action = Some(TopAction::ExportSendList);
                                }
                                ui.separator();
                                if ui.button("新建窗口（独立配置与日志）").clicked() {
                                    action = Some(TopAction::NewWindow);
                                }
                                if ui.button("清屏").clicked() {
                                    action = Some(TopAction::Clear);
                                }
                            });
                            if toolbar_btn(ui, "设置", "编码、时间戳、日志路径、显示过滤").clicked()
                            {
                                self.settings = SettingsDraft::from_config(&self.config);
                                self.show_settings = true;
                            }
                            ui.add_space(10.0);
                            if toolbar_toggle(
                                ui,
                                "串口",
                                !self.left_collapsed,
                                "显示 / 隐藏「串口参数」栏",
                            )
                            .clicked()
                            {
                                self.left_collapsed = !self.left_collapsed;
                            }
                            if toolbar_toggle(
                                ui,
                                "分析",
                                !self.ana_collapsed,
                                "显示 / 隐藏「日志分析」框",
                            )
                            .clicked()
                            {
                                self.ana_collapsed = !self.ana_collapsed;
                            }
                            if toolbar_toggle(
                                ui,
                                "收发",
                                !self.right_collapsed,
                                "显示 / 隐藏「发送接收」栏",
                            )
                            .clicked()
                            {
                                self.right_collapsed = !self.right_collapsed;
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let recording = self.record.is_some();
                                let rec_text = if recording {
                                    "■ 结束录制"
                                } else {
                                    "● 录制"
                                };
                                let rec_btn = egui::Button::new(
                                    RichText::new(rec_text).size(12.5).strong().color(
                                        if recording {
                                            theme::ERROR_FG
                                        } else {
                                            theme::WARN_FG
                                        },
                                    ),
                                )
                                .fill(if recording {
                                    theme::ERROR_BG
                                } else {
                                    theme::WARN_BG
                                })
                                .corner_radius(8)
                                .min_size(egui::vec2(82.0, 26.0));
                                if ui
                                    .add(rec_btn)
                                    .on_hover_text(
                                        "录制会另外保存一个新文件，结束后可重命名并选择保存文件夹",
                                    )
                                    .clicked()
                                {
                                    if recording {
                                        self.finish_recording_dialog();
                                    } else {
                                        match self.engine.start_recording() {
                                            Ok(st) => {
                                                self.record = Some(st);
                                                self.toast("开始录制（独立新文件）");
                                            }
                                            Err(e) => self.toast(format!("录制开启失败：{}", e)),
                                        }
                                    }
                                }
                                if toolbar_btn(ui, "导出", "导出当前会话日志文本").clicked()
                                {
                                    action = Some(TopAction::ExportLog);
                                }
                                if toolbar_btn(ui, "清屏", "清空当前会话与日志分析").clicked()
                                {
                                    action = Some(TopAction::Clear);
                                }
                            });
                        });
                    });
            });

        if let Some(a) = action {
            self.run_top_action(a);
        }
    }

    /// 连接状态药丸（显示在「当前会话」标题右侧，点击可连接 / 断开）
    pub fn connection_pill(&mut self, ui: &mut egui::Ui) {
        let connected = self.status.connected;
        let reconnecting = self.status.reconnecting && !connected;
        let need_refresh = match &self.pill_cache {
            Some(c) => {
                c.connected != connected
                    || c.reconnecting != reconnecting
                    || c.reconnect_attempt != self.status.reconnect_attempt
                    || c.port != self.status.port
                    || c.settings != self.status.settings
            }
            None => true,
        };
        if need_refresh {
            let title = if connected {
                format!("已连接 {}", self.status.port.clone().unwrap_or_default())
            } else if reconnecting {
                if self.status.reconnect_attempt == 0 {
                    "正在自动重连…".to_string()
                } else {
                    format!("重连中… 第 {} 次", self.status.reconnect_attempt)
                }
            } else {
                "未连接".to_string()
            };
            let hover = if connected {
                match &self.status.settings {
                    Some(s) => s.summary(),
                    None => title.clone(),
                }
            } else if reconnecting {
                "串口已断开，正在自动重连；点击可停止重连".to_string()
            } else {
                "点击连接串口（或按左侧「打开串口」）".to_string()
            };
            let text_color = if connected {
                theme::PRIMARY_DARK
            } else if reconnecting {
                theme::WARN_FG
            } else {
                theme::MUTED
            };
            let galley =
                ui.painter()
                    .layout_no_wrap(title, egui::FontId::proportional(11.5), text_color);
            let title_w = galley.size().x;
            self.pill_cache = Some(PillCache {
                connected,
                reconnecting,
                reconnect_attempt: self.status.reconnect_attempt,
                port: self.status.port.clone(),
                settings: self.status.settings.clone(),
                title_galley: galley,
                title_w,
                hover,
            });
        }
        let clicked = {
            let cache = self.pill_cache.as_ref().unwrap();
            let pill_bg = if connected {
                theme::PRIMARY_SOFT
            } else if reconnecting {
                theme::WARN_BG
            } else {
                theme::SURFACE_HIGH
            };
            let text_color = if connected {
                theme::PRIMARY_DARK
            } else if reconnecting {
                theme::WARN_FG
            } else {
                theme::MUTED
            };
            let dot_w = 8.0;
            let gap = 5.0;
            let pad = 9.0;
            let pill_w = pad + dot_w + gap + cache.title_w + pad;
            let (cell, _) =
                ui.allocate_exact_size(egui::vec2(pill_w, HEADER_ROW_H), egui::Sense::hover());
            let rect =
                egui::Rect::from_center_size(cell.center(), egui::vec2(pill_w, HEADER_BOX_H));
            let painter = ui.painter();
            painter.rect_filled(rect, 9.0, pill_bg);
            painter.rect_stroke(
                rect,
                9.0,
                Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_premultiplied(0xC7, 0xD7, 0xE8, 0x80),
                ),
                egui::StrokeKind::Inside,
            );
            let cy = rect.center().y;
            painter.circle_filled(
                egui::pos2(rect.left() + pad + dot_w / 2.0, cy),
                4.0,
                if connected {
                    theme::PRIMARY
                } else if reconnecting {
                    theme::WARN_FG
                } else {
                    theme::OUTLINE
                },
            );
            painter.galley(
                egui::pos2(
                    rect.left() + pad + dot_w + gap,
                    cy - cache.title_galley.size().y / 2.0,
                ),
                cache.title_galley.clone(),
                text_color,
            );
            let pill_id = ui.make_persistent_id("conn_pill");
            let resp = ui.interact(cell, pill_id, egui::Sense::click());
            let resp = if resp.hovered() {
                resp.on_hover_text(cache.hover.as_str())
            } else {
                resp
            };
            resp.clicked()
        };
        if clicked {
            self.connect_or_disconnect();
        }
    }

    fn run_top_action(&mut self, action: TopAction) {
        match action {
            TopAction::ExportLog => self.export_log(),
            TopAction::OpenLogDir => {
                let dir = self
                    .log
                    .file_path
                    .as_ref()
                    .and_then(|p| std::path::Path::new(p).parent().map(|d| d.to_path_buf()))
                    .filter(|d| !d.as_os_str().is_empty())
                    .unwrap_or_else(|| self.config.log.dir.clone());
                self.open_dir(dir, "日志目录");
            }
            TopAction::OpenTempDir => {
                let dir = getlog_core::config::portable_temp_dir();
                self.open_dir(dir, "临时目录");
            }
            TopAction::ImportSettings => self.import_settings(),
            TopAction::ExportSettings => self.export_settings(),
            TopAction::ImportFilter => self.import_filter_file(),
            TopAction::ExportFilter => self.export_filter_file(),
            TopAction::ImportSendList => self.import_send_list(),
            TopAction::ExportSendList => self.export_send_list(),
            TopAction::Clear => {
                self.engine.clear_frames();
                self.frames.clear();
                self.ana_frames.clear();
                self.deferred_frames.clear();
                self.log_paused = false;
                self.toast("已清屏");
            }
            TopAction::NewWindow => self.spawn_new_window(),
        }
    }

    fn spawn_new_window(&mut self) {
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                self.toast(format!("无法定位程序路径：{}", e));
                return;
            }
        };
        match std::process::Command::new(exe)
            .arg("--new-instance")
            .spawn()
        {
            Ok(_) => self.toast("已打开新窗口（独立配置与日志）"),
            Err(e) => self.toast(format!("打开新窗口失败：{}", e)),
        }
    }

    fn open_dir(&mut self, dir: PathBuf, label: &str) {
        if dir.as_os_str().is_empty() {
            self.toast(format!("尚未设置{}", label));
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.toast(format!("无法创建{}：{}", label, e));
            return;
        }
        #[cfg(target_os = "windows")]
        let cmd = ("explorer", vec![dir.display().to_string()]);
        #[cfg(target_os = "macos")]
        let cmd = ("open", vec![dir.display().to_string()]);
        #[cfg(all(unix, not(target_os = "macos")))]
        let cmd = ("xdg-open", vec![dir.display().to_string()]);
        if let Err(e) = std::process::Command::new(cmd.0).args(&cmd.1).spawn() {
            self.toast(format!("打开{}失败：{}", label, e));
        }
    }

    /// 点击「结束录制」：关闭录制文件并弹出重命名 / 选文件夹窗口
    pub fn finish_recording_dialog(&mut self) {
        let Some(st) = self.engine.stop_recording() else {
            self.record = None;
            return;
        };
        self.record = None;
        let from = PathBuf::from(st.file_path.clone().unwrap_or_default());
        let stem = from
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "recording".into());
        let default_dir = if self.config.log.dir.as_os_str().is_empty() {
            getlog_core::config::portable_log_dir()
        } else {
            self.config.log.dir.clone()
        };
        self.rename_from = from;
        self.rename_draft = RenameDraft {
            name: stem,
            dir: default_dir.display().to_string(),
        };
        self.show_rename = true;
    }

    /// 打开导入弹窗（先选择文件导入，或粘贴 JSON 文本导入）
    pub(crate) fn open_import(&mut self, kind: ImportKind) {
        self.import_dialog = Some(ImportDialog {
            kind,
            text: String::new(),
            error: None,
            focus_text: true,
        });
    }

    pub(crate) fn import_settings(&mut self) {
        self.open_import(ImportKind::Settings);
    }

    /// 将粘贴或读取到的 JSON 文本按类型导入，成功返回提示文案，失败返回错误
    pub(crate) fn apply_import_text(
        &mut self,
        kind: ImportKind,
        text: &str,
    ) -> Result<String, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("内容为空，请粘贴 JSON 文本或选择文件".into());
        }
        match kind {
            ImportKind::Settings => {
                let cfg = serde_json::from_str::<AppConfig>(text)
                    .map_err(|e| format!("设置格式无效：{}", e))?;
                let patch = ConfigPatch {
                    port: Some(cfg.port.clone()),
                    display: Some(cfg.display.clone()),
                    filter: Some(cfg.filter.clone()),
                    highlights: Some(cfg.highlights.clone()),
                    log: Some(cfg.log.clone()),
                    send: Some(cfg.send.clone()),
                    auto_send: Some(cfg.auto_send.clone()),
                };
                if self.apply_patch(patch) {
                    self.selected_port = cfg.port.name.clone();
                    if let Err(e) = self.engine.save_config() {
                        return Ok(format!("已导入，但写入 config/config.json 失败：{}", e));
                    }
                    Ok("已导入设置并保存到 config/config.json".into())
                } else {
                    Err("设置已解析，但应用失败".into())
                }
            }
            ImportKind::Filter => {
                let rules = getlog_core::rulefile::parse_filter_file(text)
                    .map_err(|e| format!("导入失败：{}", e))?;
                let count = rules.len();
                if self.apply_patch(ConfigPatch {
                    highlights: Some(rules),
                    ..Default::default()
                }) {
                    Ok(format!("已导入 {} 条过滤条件", count))
                } else {
                    Err("应用过滤规则失败".into())
                }
            }
            ImportKind::SendList => {
                let (count, st) = self
                    .engine
                    .import_auto_send(text)
                    .map_err(|e| format!("导入失败：{}", e))?;
                self.auto_status = st;
                self.auto_draft = self
                    .auto_status
                    .items
                    .iter()
                    .map(|x| escaped_auto_item(&x.item))
                    .collect();
                self.config.auto_send.items = self
                    .auto_status
                    .items
                    .iter()
                    .map(|x| x.item.clone())
                    .collect();
                self.auto_dirty_at = None;
                Ok(format!("已导入 {} 条自动发送指令", count))
            }
            ImportKind::Preset => {
                let parsed =
                    match serde_json::from_str::<Vec<getlog_core::preset::PresetCommand>>(text) {
                        Ok(list) => Ok(list),
                        Err(_) => match serde_json::from_str::<serde_json::Value>(text) {
                            Ok(v) => match v.get("presets") {
                                Some(arr) => serde_json::from_value::<
                                    Vec<getlog_core::preset::PresetCommand>,
                                >(arr.clone())
                                .map_err(|e| e.to_string()),
                                None => Err("JSON 中缺少 presets 数组".to_string()),
                            },
                            Err(e) => Err(e.to_string()),
                        },
                    };
                let list = parsed.map_err(|e| format!("固定指令格式无效：{}", e))?;
                let count = list.len();
                self.preset_draft = list
                    .into_iter()
                    .map(|mut p| {
                        if p.id.is_empty() {
                            p.id = getlog_core::preset::new_id();
                        }
                        escaped_preset(&p)
                    })
                    .collect();
                self.save_preset_draft(false);
                Ok(format!("已导入 {} 条固定指令", count))
            }
        }
    }

    pub(crate) fn export_settings(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("config.json")
            .add_filter("设置文件", &["json"])
            .save_file()
        else {
            return;
        };
        let text = serde_json::to_string_pretty(&self.engine.config()).unwrap_or_default();
        match std::fs::write(&path, text) {
            Ok(_) => self.toast(format!("已导出设置：{}", path.display())),
            Err(e) => self.toast(format!("导出设置失败：{}", e)),
        }
    }

    fn export_log(&mut self) {
        let default_name = format!("getlog_{}.log", Local::now().format("%Y%m%d_%H%M%S"));
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name(default_name)
            .add_filter("日志文件", &["log", "txt"])
            .save_file()
        {
            // 历史帧渲染与文件写入放到后台线程，避免导出大量帧时卡住界面
            self.toast("正在后台导出…");
            let engine = self.engine.clone();
            let tx = self.bg_tx.clone();
            let repaint = self.repaint_handle();
            let spawned = thread::Builder::new()
                .name("getlog-export".into())
                .spawn(move || {
                    let text = engine.export_frames("text", 20000);
                    let msg = match std::fs::write(&path, text) {
                        Ok(_) => format!("已导出：{}", path.display()),
                        Err(e) => format!("导出失败：{}", e),
                    };
                    let _ = tx.send(BgMsg::Toast(msg));
                    if let Some(c) = repaint {
                        c.request_repaint();
                    }
                });
            if let Err(e) = spawned {
                self.toast(format!("启动导出线程失败：{}", e));
            }
        }
    }
}

/// 根据窗口宽度计算左右栏是否显示以及收敛后的宽度：
/// 窗口过窄时优先收起右栏、再收起左栏，保证中栏至少保留「当前会话」标题。
fn clamp_layout(
    screen_w: f32,
    left_collapsed: bool,
    right_collapsed: bool,
    left_width: f32,
    right_width: f32,
) -> (bool, bool, f32, f32) {
    let center_min = MIN_CENTER_WIDTH;
    let mut show_left = !left_collapsed;
    let mut show_right = !right_collapsed;

    if show_left && show_right && screen_w < LEFT_MIN_WIDTH + RIGHT_MIN_WIDTH + center_min {
        show_right = false;
    }
    if show_left && screen_w < LEFT_MIN_WIDTH + center_min {
        show_left = false;
    }
    if show_right && screen_w < RIGHT_MIN_WIDTH + center_min {
        show_right = false;
    }
    let mut l = left_width;
    let mut r = right_width;
    match (show_left, show_right) {
        (true, true) => {
            let max_total = (screen_w - center_min).max(LEFT_MIN_WIDTH + RIGHT_MIN_WIDTH);
            l = l.clamp(LEFT_MIN_WIDTH, max_total);
            r = r.clamp(RIGHT_MIN_WIDTH, max_total);
            if l + r > max_total {
                let excess = l + r - max_total;
                let cut_r = excess.min(r - RIGHT_MIN_WIDTH);
                r -= cut_r;
                let rest = excess - cut_r;
                l = (l - rest).max(LEFT_MIN_WIDTH);
                if l + r > max_total {
                    r = (max_total - l).max(RIGHT_MIN_WIDTH);
                }
                if l + r > max_total {
                    l = (max_total - r).max(LEFT_MIN_WIDTH);
                }
            }
        }
        (true, false) => {
            let max_w = (screen_w - center_min).max(LEFT_MIN_WIDTH);
            l = l.clamp(LEFT_MIN_WIDTH, max_w);
        }
        (false, true) => {
            let max_w = (screen_w - center_min).max(RIGHT_MIN_WIDTH);
            r = r.clamp(RIGHT_MIN_WIDTH, max_w);
        }
        (false, false) => {}
    }
    (show_left, show_right, l, r)
}

#[derive(Clone, Copy)]
enum TopAction {
    ExportLog,
    OpenLogDir,
    OpenTempDir,
    ImportSettings,
    ExportSettings,
    ImportFilter,
    ExportFilter,
    ImportSendList,
    ExportSendList,
    Clear,
    NewWindow,
}

/// 把字节数格式化为「数值 + 单位」两段，超过 1024 自动进位到 KB / MB / GB
pub fn format_bytes(n: u64) -> (String, &'static str) {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    if n < 1024 {
        return (n.to_string(), UNITS[0]);
    }
    let mut value = n as f64;
    let mut idx = 0usize;
    while idx + 1 < UNITS.len() && value >= 1024.0 {
        value /= 1024.0;
        idx += 1;
    }
    let text = if value < 100.0 {
        let s = format!("{:.1}", value);
        if let Some(stripped) = s.strip_suffix(".0") {
            stripped.to_string()
        } else {
            s
        }
    } else {
        format!("{:.0}", value)
    };
    (text, UNITS[idx])
}

/// 使用缓存好的文本布局绘制统计卡片，避免每帧重复排版
pub fn stat_card(ui: &mut egui::Ui, card: &CachedStatCard) {
    let gap_lv = if card.label.is_some() { 5.0 } else { 0.0 };
    let gap_vu = if card.unit.is_some() { 2.0 } else { 0.0 };
    let card_w = card.width() + 16.0;
    let (cell, _) = ui.allocate_exact_size(egui::vec2(card_w, HEADER_ROW_H), egui::Sense::hover());
    let rect = egui::Rect::from_center_size(cell.center(), egui::vec2(card_w, HEADER_BOX_H));
    let painter = ui.painter();
    painter.rect_filled(rect, 9.0, theme::SURFACE_HIGH);
    painter.rect_stroke(
        rect,
        9.0,
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_premultiplied(0xC7, 0xD7, 0xE8, 0x80),
        ),
        egui::StrokeKind::Inside,
    );
    let cy = rect.center().y;
    let mut x = rect.left() + 8.0;
    if let Some(g) = &card.label {
        let w = g.size().x;
        painter.galley(
            egui::pos2(x, cy - g.size().y / 2.0),
            g.clone(),
            theme::MUTED,
        );
        x += w + gap_lv;
    }
    let vw = card.value.size().x;
    painter.galley(
        egui::pos2(x, cy - card.value.size().y / 2.0),
        card.value.clone(),
        card.color,
    );
    x += vw + gap_vu;
    if let Some(g) = &card.unit {
        painter.galley(egui::pos2(x, cy - g.size().y / 2.0), g.clone(), card.color);
    }
}

fn toolbar_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).size(12.5).strong())
        .fill(theme::SURFACE_HIGH)
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_premultiplied(0xC7, 0xD7, 0xE8, 0x90),
        ))
        .corner_radius(8)
        .min_size(egui::vec2(54.0, 26.0))
}

fn toolbar_btn(ui: &mut egui::Ui, label: &str, hover: &str) -> egui::Response {
    ui.add(toolbar_button(label)).on_hover_text(hover)
}

fn toolbar_toggle(ui: &mut egui::Ui, label: &str, active: bool, hover: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).size(12.5).strong().color(if active {
        theme::PRIMARY_DARK
    } else {
        theme::OUTLINE
    }))
    .fill(if active {
        theme::PRIMARY_SOFT
    } else {
        Color32::TRANSPARENT
    })
    .stroke(Stroke::new(
        1.0_f32,
        if active {
            theme::LINE
        } else {
            Color32::TRANSPARENT
        },
    ))
    .corner_radius(8)
    .min_size(egui::vec2(54.0, 26.0));
    ui.add(btn).on_hover_text(hover)
}

impl eframe::App for GetLogApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::from(theme::BG).to_array()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.repaint.is_none() {
            self.repaint = Some(ctx.clone());
        }
        self.process_events();
        self.poll_bg();
        self.poll_engine();
        self.flush_dirty();

        self.handle_preset_shortcuts(ctx);
        self.update_topbar(ctx);
        self.clamp_panel_widths(ctx.screen_rect().width());
        self.ui_left(ctx);
        self.ui_right(ctx);
        self.ui_session(ctx);
        self.ui_modals(ctx);
        self.ui_toast(ctx);

        // 空闲时不固定高频重绘：事件到达会主动唤醒界面，这里只保留必要的低频刷新
        let mut wait = Duration::from_millis(1000);
        if self.status.connected {
            wait = wait.min(Duration::from_millis(250));
        }
        if self.toast.is_some()
            || self.auto_dirty_at.is_some()
            || self.filter_dirty_at.is_some()
            || self.preset_dirty_at.is_some()
        {
            wait = wait.min(Duration::from_millis(100));
        }
        if self.auto_status.running {
            wait = Duration::from_millis(50);
        }
        ctx.request_repaint_after(wait);
    }
}

/// 中央主框背景光斑（清屏色由 clear_color 提供）
fn load_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/getlog-icon.png"
    ));
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    let options = egui::TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: Some(egui::TextureFilter::Linear),
    };
    Some(ctx.load_texture("getlog_logo", color, options))
}

pub fn app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/getlog-icon.png"
    ));
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(egui::IconData {
        rgba: img.as_raw().clone(),
        width: img.width(),
        height: img.height(),
    })
}

/// 解析快捷键文本（如 "F1"、"Alt+1"、"Ctrl+Shift+A"）并判断当前帧是否按下
pub fn parse_shortcut(spec: &str) -> Option<(egui::Modifiers, egui::Key)> {
    let raw = spec.trim();
    if raw.is_empty() {
        return None;
    }
    let parts: Vec<&str> = raw
        .split('+')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    let key_str = parts[parts.len() - 1];
    let key = egui::Key::from_name(key_str)
        .or_else(|| egui::Key::from_name(&key_str.to_ascii_uppercase()))?;
    let mut mods = egui::Modifiers::NONE;
    for part in &parts[..parts.len() - 1] {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods.ctrl = true,
            "alt" | "option" => mods.alt = true,
            "shift" => mods.shift = true,
            "cmd" | "command" | "meta" | "win" => mods.command = true,
            _ => return None,
        }
    }
    // 普通字母/数字必须配合修饰键，避免输入文字时误触发；F1~F24 可直接使用
    let is_function_key = matches!(
        key,
        egui::Key::F1
            | egui::Key::F2
            | egui::Key::F3
            | egui::Key::F4
            | egui::Key::F5
            | egui::Key::F6
            | egui::Key::F7
            | egui::Key::F8
            | egui::Key::F9
            | egui::Key::F10
            | egui::Key::F11
            | egui::Key::F12
    );
    if !is_function_key && !(mods.ctrl || mods.alt || mods.command) {
        return None;
    }
    Some((mods, key))
}

/// 将用户输入的快捷键规范化为 "Alt+1" / "Ctrl+Shift+A" 形式；无效返回 None
pub fn normalize_shortcut(spec: &str) -> Option<String> {
    let (mods, key) = parse_shortcut(spec)?;
    let mut parts: Vec<String> = Vec::new();
    if mods.ctrl {
        parts.push("Ctrl".into());
    }
    if mods.alt {
        parts.push("Alt".into());
    }
    if mods.shift {
        parts.push("Shift".into());
    }
    if mods.command {
        parts.push("Cmd".into());
    }
    let name = key.name();
    parts.push(if name.len() == 1 {
        name.to_ascii_uppercase()
    } else {
        name.to_string()
    });
    Some(parts.join("+"))
}

fn shortcut_pressed(ctx: &egui::Context, spec: &str) -> bool {
    let Some((mods, key)) = parse_shortcut(spec) else {
        return false;
    };
    ctx.input(|i| {
        if i.modifiers.ctrl != mods.ctrl
            || i.modifiers.alt != mods.alt
            || i.modifiers.shift != mods.shift
        {
            return false;
        }
        if mods.command && !(i.modifiers.command || i.modifiers.mac_cmd) {
            return false;
        }
        i.key_pressed(key)
    })
}

#[cfg(test)]
mod tests {
    use super::{clamp_layout, format_bytes};

    #[test]
    fn bytes_switch_to_kb_mb() {
        assert_eq!(format_bytes(0), ("0".to_string(), "B"));
        assert_eq!(format_bytes(999), ("999".to_string(), "B"));
        assert_eq!(format_bytes(1024), ("1".to_string(), "KB"));
        assert_eq!(format_bytes(1536), ("1.5".to_string(), "KB"));
        assert_eq!(format_bytes(1024 * 1024), ("1".to_string(), "MB"));
        assert_eq!(
            format_bytes(3 * 1024 * 1024 + 512 * 1024),
            ("3.5".to_string(), "MB")
        );
    }

    #[test]
    fn shortcut_parse_and_normalize() {
        use super::{normalize_shortcut, parse_shortcut};
        assert!(parse_shortcut("F1").is_some());
        assert!(parse_shortcut("f2").is_some(), "F 键大小写应兼容");
        assert!(parse_shortcut("Alt+1").is_some());
        assert!(parse_shortcut("Ctrl+Shift+A").is_some());
        assert!(parse_shortcut("A").is_none(), "普通字母必须带修饰键");
        assert!(parse_shortcut("Alt+Unknown").is_none());
        assert_eq!(normalize_shortcut("alt+1").as_deref(), Some("Alt+1"));
        assert_eq!(
            normalize_shortcut("ctrl+shift+a").as_deref(),
            Some("Ctrl+Shift+A")
        );
        assert_eq!(normalize_shortcut("f12").as_deref(), Some("F12"));
    }

    #[test]
    fn narrow_window_hides_right_then_left_and_keeps_center() {
        // 宽窗口：左右栏都显示且保持原宽度
        let (left, right, lw, rw) = clamp_layout(1200.0, false, false, 274.0, 416.0);
        assert!(left && right);
        assert_eq!((lw, rw), (274.0, 416.0));

        // 中等宽度：左右都显示，但总宽需为中间至少留出 104px
        let (left, right, lw, rw) = clamp_layout(700.0, false, false, 274.0, 416.0);
        assert!(left && right);
        assert!(lw + rw <= 700.0 - 104.0 + 0.01, "lw={lw} rw={rw}");
        assert!(lw >= 182.0 && rw >= 252.0);

        // 较窄：优先收起右栏，左栏仍保留
        let (left, right, _, _) = clamp_layout(500.0, false, false, 274.0, 416.0);
        assert!(left && !right);

        // 极窄：左栏也收起，仅保留中栏
        let (left, right, _, _) = clamp_layout(250.0, false, false, 274.0, 416.0);
        assert!(!left && !right);

        // 用户手动收起左栏时尊重状态，右栏不受影响
        let (left, right, _, rw) = clamp_layout(1200.0, true, false, 274.0, 416.0);
        assert!(!left && right);
        assert_eq!(rw, 416.0);
    }
}

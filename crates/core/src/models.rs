use std::sync::Arc;

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

/// 数据方向：接收 / 发送 / 系统提示
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Direction {
    #[default]
    Rx,
    Tx,
    System,
}

/// 串口枚举信息（跨平台统一字段，缺失项为 None）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortInfo {
    pub name: String,
    pub friendly_name: Option<String>,
    pub manufacturer: Option<String>,
    pub serial_number: Option<String>,
    /// 形如 "1a86:7523"，非 USB 设备为 None
    pub vid_pid: Option<String>,
    pub port_type: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DataBits {
    Five,
    Six,
    Seven,
    #[default]
    Eight,
}

impl From<DataBits> for serialport::DataBits {
    fn from(value: DataBits) -> Self {
        match value {
            DataBits::Five => Self::Five,
            DataBits::Six => Self::Six,
            DataBits::Seven => Self::Seven,
            DataBits::Eight => Self::Eight,
        }
    }
}

impl From<DataBits> for u8 {
    fn from(value: DataBits) -> Self {
        match value {
            DataBits::Five => 5,
            DataBits::Six => 6,
            DataBits::Seven => 7,
            DataBits::Eight => 8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StopBits {
    #[default]
    One,
    OnePointFive,
    Two,
}

impl From<StopBits> for serialport::StopBits {
    fn from(value: StopBits) -> Self {
        match value {
            StopBits::One => Self::One,
            // serialport-rs 跨平台仅支持 1 / 2 停止位，1.5 降级为 2
            StopBits::OnePointFive | StopBits::Two => Self::Two,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Parity {
    #[default]
    None,
    Odd,
    Even,
}

impl From<Parity> for serialport::Parity {
    fn from(value: Parity) -> Self {
        match value {
            Parity::None => Self::None,
            Parity::Odd => Self::Odd,
            Parity::Even => Self::Even,
        }
    }
}

/// 软件流控在 serialport-rs 中对应 Software，硬件为 Hardware
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FlowControl {
    #[default]
    None,
    Software,
    Hardware,
}

impl From<FlowControl> for serialport::FlowControl {
    fn from(value: FlowControl) -> Self {
        match value {
            FlowControl::None => Self::None,
            FlowControl::Software => Self::Software,
            FlowControl::Hardware => Self::Hardware,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PortSettings {
    pub name: String,
    pub baud_rate: u32,
    pub data_bits: DataBits,
    pub stop_bits: StopBits,
    pub parity: Parity,
    pub flow_control: FlowControl,
    /// 单次 read 超时（毫秒），同时决定读线程的响应灵敏度
    pub timeout_ms: u64,
    /// 串口意外断开（读取异常 / 设备拔出）后自动重连
    #[serde(default = "default_auto_reconnect")]
    pub auto_reconnect: bool,
}

fn default_auto_reconnect() -> bool {
    true
}

impl PortSettings {
    /// 串口打开参数是否相同（忽略界面开关类字段，如自动重连）
    pub fn same_serial(&self, other: &Self) -> bool {
        self.name == other.name
            && self.baud_rate == other.baud_rate
            && self.data_bits == other.data_bits
            && self.stop_bits == other.stop_bits
            && self.parity == other.parity
            && self.flow_control == other.flow_control
            && self.timeout_ms == other.timeout_ms
    }
}

impl Default for PortSettings {
    fn default() -> Self {
        Self {
            name: String::new(),
            baud_rate: 115_200,
            data_bits: DataBits::Eight,
            stop_bits: StopBits::One,
            parity: Parity::None,
            flow_control: FlowControl::None,
            timeout_ms: 20,
            auto_reconnect: true,
        }
    }
}

impl PortSettings {
    /// 显示用简短参数描述，如 "115200-8N1"
    pub fn summary(&self) -> String {
        let p = match self.parity {
            Parity::None => 'N',
            Parity::Odd => 'O',
            Parity::Even => 'E',
        };
        format!(
            "{}-{}{}{}",
            self.baud_rate,
            u8::from(self.data_bits),
            p,
            match self.stop_bits {
                StopBits::One => "1",
                StopBits::OnePointFive => "1.5",
                StopBits::Two => "2",
            }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TextEncoding {
    #[default]
    Utf8,
    Gbk,
    Latin1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DisplayMode {
    #[default]
    Text,
    Hex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LineEnding {
    #[default]
    None,
    Cr,
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn bytes(self) -> &'static [u8] {
        match self {
            Self::None => &[],
            Self::Cr => b"\r",
            Self::Lf => b"\n",
            Self::CrLf => b"\r\n",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SendFormat {
    #[default]
    Text,
    Hex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FrameMode {
    /// 按换行分帧（sscom 默认逻辑）
    #[default]
    TextLine,
    /// 按固定字节数分帧（HEX 调试）
    HexFixed,
    /// 按底层每次读取的块直接输出
    Stream,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum NewlineMode {
    #[default]
    Auto,
    Lf,
    Cr,
    CrLf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TimestampFormat {
    None,
    /// HH:MM:SS.mmm
    TimeMs,
    /// [YYYY-MM-DD HH:MM:SS.mmm]（默认：带年月日，方括号样式与日志文件一致）
    #[default]
    DateTimeMs,
    /// +123.4ms（距上一帧）
    DeltaMs,
    /// +123456us（距上一帧）
    DeltaUs,
}

impl TimestampFormat {
    pub fn format(&self, dt: &DateTime<Local>, delta_ms: f64) -> String {
        match self {
            Self::None => String::new(),
            Self::TimeMs => dt.format("%H:%M:%S%.3f").to_string(),
            Self::DateTimeMs => format!("[{}]", dt.format("%Y-%m-%d %H:%M:%S%.3f")),
            Self::DeltaMs => format!("+{:.1}ms", delta_ms),
            Self::DeltaUs => format!("+{:.0}us", delta_ms * 1000.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FilterMode {
    /// 只显示命中关键词的行
    Include,
    /// 隐藏命中关键词的行
    #[default]
    Exclude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LogFormat {
    #[default]
    Text,
    Hex,
    /// 原始字节流，不附加任何内容
    Raw,
}

/// 日志文件分包方式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LogSplitMode {
    /// 按文件大小分包（默认）
    #[default]
    Size,
    /// 按时间周期分包
    Time,
}

/// 日志分析框的停靠位置
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AnaDock {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

/// 高亮命中区间，同时给出字符索引与 UTF-16 索引，方便 Rust 与 JS 前端直接使用
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HighlightSpan {
    pub start_char: usize,
    pub end_char: usize,
    pub start_utf16: usize,
    pub end_utf16: usize,
    pub rule_id: String,
    /// 文字颜色
    pub color: String,
    /// 背景高亮色，空字符串表示不填充背景
    #[serde(default)]
    pub background: String,
    /// 预先计算好的原文 UTF-8 字节区间（仅内部渲染使用，不参与序列化）
    #[serde(skip)]
    pub start_byte: usize,
    #[serde(skip)]
    pub end_byte: usize,
    /// 预先解析好的 RGB 颜色（仅内部渲染使用，不参与序列化）
    #[serde(skip)]
    pub color_rgb: Option<[u8; 3]>,
    #[serde(skip)]
    pub background_rgb: Option<[u8; 3]>,
}

/// 渲染后的接收/发送帧，直接可交给前端展示
#[derive(Debug, Clone, Deserialize)]
pub struct LogFrame {
    pub id: u64,
    pub direction: Direction,
    pub timestamp: DateTime<Local>,
    pub delta_ms: f64,
    /// 格式化后的时间戳字符串（按当前 TimestampFormat）
    pub timestamp_text: String,
    /// 原始字节共享引用，避免每帧深拷贝
    pub raw: Arc<Vec<u8>>,
    /// 按当前显示模式与编码渲染的文本
    pub text: String,
    /// 大写 HEX 文本（按需生成：GUI 文本模式不计算，序列化时若为空自动补齐）
    pub hex: String,
    pub filtered_out: bool,
    pub highlights: Vec<HighlightSpan>,
}

impl Serialize for LogFrame {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeStruct;
        let mut st = serializer.serialize_struct("LogFrame", 10)?;
        st.serialize_field("id", &self.id)?;
        st.serialize_field("direction", &self.direction)?;
        st.serialize_field("timestamp", &self.timestamp)?;
        st.serialize_field("delta_ms", &self.delta_ms)?;
        st.serialize_field("timestamp_text", &self.timestamp_text)?;
        st.serialize_field("raw", self.raw.as_ref())?;
        st.serialize_field("text", &self.text)?;
        if self.hex.is_empty() {
            // 延迟生成：只有真正需要输出 JSON / 导出 HEX 时才计算
            let hex = crate::codec::format_hex(self.raw.as_slice(), true);
            st.serialize_field("hex", &hex)?;
        } else {
            st.serialize_field("hex", &self.hex)?;
        }
        st.serialize_field("filtered_out", &self.filtered_out)?;
        st.serialize_field("highlights", &self.highlights)?;
        st.end()
    }
}

/// 内存里只存原始帧，展示时按当前配置重渲染（切换编码/HEX/过滤即时生效）
#[derive(Debug, Clone)]
pub(crate) struct StoredFrame {
    pub id: u64,
    pub direction: Direction,
    pub timestamp: DateTime<Local>,
    pub delta_ms: f64,
    pub raw: Arc<Vec<u8>>,
    /// 系统提示帧的文本（Direction::System 时使用，不参与 HEX 渲染）
    pub system_text: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConnectionStatus {
    pub connected: bool,
    pub port: Option<String>,
    pub settings: Option<PortSettings>,
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    pub frames: u64,
    /// 近 3 秒接收速率（B/s）
    pub rx_rate_bps: f64,
    /// 当前连接已用时长（秒）
    pub duration_secs: u64,
    pub connected_at: Option<DateTime<Local>>,
    pub dtr: bool,
    pub rts: bool,
    /// 断线后是否正在自动重连
    #[serde(default)]
    pub reconnecting: bool,
    /// 自动重连已尝试次数
    #[serde(default)]
    pub reconnect_attempt: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogStatus {
    pub enabled: bool,
    pub active: bool,
    pub file_path: Option<String>,
    pub bytes_written: u64,
    pub frames_written: u64,
    pub dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendRequest {
    pub data: String,
    #[serde(default)]
    pub format: Option<SendFormat>,
    #[serde(default)]
    pub line_ending: Option<LineEnding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineEvent {
    Frame {
        frame: Arc<LogFrame>,
    },
    PortsChanged {
        ports: Vec<PortInfo>,
    },
    ConnectionChanged {
        status: ConnectionStatus,
    },
    LogChanged {
        status: LogStatus,
    },
    /// 手动录制状态变化（独立于串口自动日志）
    RecordChanged {
        status: Option<LogStatus>,
    },
    PresetsChanged {
        presets: Vec<crate::preset::PresetCommand>,
    },
    /// 自动发送运行状态变化（开始 / 停止 / 列表变化）
    AutoSendChanged {
        status: crate::autosend::AutoSendStatus,
    },
    ConfigChanged {
        config: crate::config::AppConfig,
    },
    /// 系统提示行（对应设计稿「系统」徽标：已连接 / 校验失败等）
    System {
        #[serde(default)]
        id: u64,
        message: String,
        level: String,
        timestamp: DateTime<Local>,
    },
    Error {
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_frame() -> LogFrame {
        LogFrame {
            id: 7,
            direction: Direction::Rx,
            timestamp: Local::now(),
            delta_ms: 12.5,
            timestamp_text: "12:00:00.000".into(),
            raw: Arc::new(vec![0xAB, 0x01]),
            text: "ab".into(),
            hex: String::new(),
            filtered_out: false,
            highlights: Vec::new(),
        }
    }

    #[test]
    fn serialize_fills_missing_hex_without_mutating_frame() {
        let frame = sample_frame();
        let value = serde_json::to_value(&frame).unwrap();
        assert_eq!(value["hex"], "AB 01");
        assert_eq!(value["raw"], serde_json::json!([171, 1]));
        // 序列化只做延迟补齐，不修改内存中的帧，避免后续重复判断失效
        assert!(frame.hex.is_empty());
    }

    #[test]
    fn same_serial_ignores_auto_reconnect_toggle() {
        let a = PortSettings::default();
        let mut b = a.clone();
        b.auto_reconnect = !a.auto_reconnect;
        assert!(a.same_serial(&b));
        b.baud_rate = 9600;
        assert!(!a.same_serial(&b));
    }

    #[test]
    fn serialize_keeps_precomputed_hex_and_roundtrips() {
        let mut frame = sample_frame();
        frame.hex = "AB 01".into();
        let value = serde_json::to_value(&frame).unwrap();
        assert_eq!(value["hex"], "AB 01");
        let back: LogFrame = serde_json::from_value(value).unwrap();
        assert_eq!(back.hex, "AB 01");
        assert_eq!(back.raw.as_slice(), &[0xAB, 0x01]);
    }
}

//! 自动发送列表与外部 `send_list.json` 的互转
//!
//! `send_list.json` 是常见串口日志工具的发送列表格式，内容为对象数组，每个元素只需
//! 一个 `text` 字段，例如：
//! ```json
//! [
//!   { "text": "mac\r\n" },
//!   { "text": "AT+BLESCANENABLE=0\r\n" }
//! ]
//! ```
//! 导入时 `text` 原样作为发送内容（其中已含 `\r\n`，发送时不再追加行尾），
//! 名称默认取首行文本，间隔取调用方给定的默认周期。导出时只输出 `text` 字段，
//! 保证与外部工具互相导入导出完全兼容。

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::models::{LineEnding, SendFormat};
use crate::preset::new_id;

pub const DEFAULT_INTERVAL_MS: u64 = 1000;
/// 自动发送允许的最小间隔（毫秒），与定时发送保持一致
pub const MIN_INTERVAL_MS: u64 = 10;
/// 自动发送允许的最大间隔：24 小时（毫秒）
pub const MAX_INTERVAL_MS: u64 = 24 * 60 * 60 * 1000;

fn default_true() -> bool {
    true
}

fn default_interval() -> u64 {
    DEFAULT_INTERVAL_MS
}

/// 自动发送列表中的一条指令
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoSendItem {
    #[serde(default)]
    pub id: String,
    /// 列表里显示的名称，导入时默认取指令首行
    #[serde(default)]
    pub name: String,
    /// 发送内容（文本模式下可包含真实的 \r \n；HEX 模式为十六进制文本）
    pub content: String,
    #[serde(default)]
    pub format: SendFormat,
    /// 行尾：None 表示跟随全局发送配置；导入的 send_list 条目固定为 Some(None) 原样发送
    #[serde(default)]
    pub line_ending: Option<LineEnding>,
    /// 发送周期（毫秒）
    #[serde(default = "default_interval")]
    pub interval_ms: u64,
    /// 发送次数，0 表示不限次数
    #[serde(default)]
    pub repeat: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub order: i32,
}

impl AutoSendItem {
    pub fn new(name: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            name: name.into(),
            content: content.into(),
            format: SendFormat::Text,
            line_ending: None,
            interval_ms: DEFAULT_INTERVAL_MS,
            repeat: 0,
            enabled: true,
            order: 0,
        }
    }

    /// 导出为 send_list.json 使用的文本（真实换行等控制字符由 serde_json 转义）
    pub fn export_text(&self) -> String {
        self.content.clone()
    }
}

/// 自动发送配置（随 getlog.json 持久化）
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AutoSendConfig {
    #[serde(default)]
    pub items: Vec<AutoSendItem>,
}

/// 单条指令的运行状态
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoSendItemStatus {
    #[serde(flatten)]
    pub item: AutoSendItem,
    /// 本次运行已发送次数
    pub sent: u32,
    /// 达到限定次数，已结束
    pub done: bool,
}

/// 自动发送整体状态
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AutoSendStatus {
    pub running: bool,
    pub items: Vec<AutoSendItemStatus>,
}

/// 根据指令内容生成默认名称（首行、去空白，过长截断）
pub(crate) fn default_name(content: &str) -> String {
    let first = content
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("指令");
    let cleaned: String = first.chars().filter(|c| !c.is_control()).take(24).collect();
    if cleaned.is_empty() {
        "指令".to_string()
    } else {
        cleaned
    }
}

/// 解析 send_list.json，返回待导入的自动发送条目（兼容 `delay` / `interval_ms`）
pub fn parse_send_list(data: &str, interval_ms: u64) -> Result<Vec<AutoSendItem>> {
    crate::transfer::parse_auto_send(data, interval_ms)
}

/// 导出为 send_list.json：每条包含 `text` 与 `delay`（毫秒），4 空格缩进
pub fn render_send_list(items: &[AutoSendItem]) -> String {
    crate::transfer::render_auto_send(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn parse_sample_send_list() {
        let raw = r##"[
            { "text": "mac\r\n" },
            { "text": "AT+BLESCANENABLE=0\r\n" },
            { "text": "AT+BLEADVPARAM=7,20,20,0,0,3,1,1\r\n" }
        ]"##;
        let items = parse_send_list(raw, 500).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].content, "mac\r\n");
        assert_eq!(items[0].name, "mac");
        assert_eq!(items[0].interval_ms, 500);
        assert_eq!(items[0].line_ending, Some(LineEnding::None));
        assert!(items[0].enabled);
        assert_eq!(items[1].name, "AT+BLESCANENABLE=0");
    }

    #[test]
    fn render_matches_send_list_format() {
        let mut a = AutoSendItem::new("mac", "mac\r\n");
        a.line_ending = Some(LineEnding::None);
        let mut b = AutoSendItem::new("复位", "AT+RST\r\n");
        b.line_ending = Some(LineEnding::None);
        let (delay_a, delay_b) = (a.interval_ms, b.interval_ms);
        let text = render_send_list(&[a, b]);
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value.as_array().unwrap().len(), 2);
        assert_eq!(value[0]["text"], "mac\r\n");
        assert_eq!(value[1]["text"], "AT+RST\r\n");
        assert_eq!(value[1]["delay"], delay_b);
        assert_eq!(value[0].as_object().unwrap().len(), 2);
        assert_eq!(value[0]["delay"], delay_a);
        // 再导入应完整还原
        let back = parse_send_list(&text, 1000).unwrap();
        assert_eq!(back[0].content, "mac\r\n");
        assert_eq!(back[1].content, "AT+RST\r\n");
    }

    #[test]
    fn reject_bad_send_list() {
        assert!(parse_send_list("{\"a\":1}", 1000).is_err());
        assert!(parse_send_list("[{\"name\":\"x\"}]", 1000).is_err());
        assert!(parse_send_list("not json", 1000).is_err());
    }
}

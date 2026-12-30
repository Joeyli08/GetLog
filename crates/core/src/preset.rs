use serde::{Deserialize, Serialize};

use crate::models::{LineEnding, SendFormat};

fn default_true() -> bool {
    true
}

/// 边栏常用命令：对应 sscom 的「常用命令 / 多条字符串发送」固定项
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetCommand {
    #[serde(default)]
    pub id: String,
    /// 按钮上显示的标题
    pub title: String,
    /// 说明文字（对应设计稿快捷发送卡片副标题）
    #[serde(default)]
    pub description: String,
    /// 命令内容（文本或 HEX）
    pub content: String,
    /// 发送前延时（毫秒，对应设计稿「延时 200 ms」）
    #[serde(default)]
    pub delay_ms: u64,
    #[serde(default)]
    pub format: SendFormat,
    /// 行尾：None 表示跟随全局发送配置
    #[serde(default)]
    pub line_ending: Option<LineEnding>,
    /// 是否固定在边栏
    #[serde(default = "default_true")]
    pub pinned: bool,
    /// 分组名（空字符串表示默认组）
    #[serde(default)]
    pub group: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 可选快捷键提示，如 "Alt+1"
    #[serde(default)]
    pub shortcut: Option<String>,
    /// 排序权重，升序
    #[serde(default)]
    pub order: i32,
}

impl PresetCommand {
    pub fn new(title: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            title: title.into(),
            description: String::new(),
            content: content.into(),
            delay_ms: 0,
            format: SendFormat::Text,
            line_ending: None,
            pinned: true,
            group: String::new(),
            enabled: true,
            shortcut: None,
            order: 0,
        }
    }
}

pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("p{:x}-{:x}", std::process::id(), n)
}

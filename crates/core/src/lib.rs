//! sscom-core —— 串口调试助手后端核心（纯 Rust、零 UI 依赖、跨平台免安装）
//!
//! 架构：
//! - `port`: 串口枚举与打开（serialport-rs，默认不依赖 libudev）
//! - `frame`: 流式分帧（按行 / 固定字节 / 原始块，时间戳锚定首字节）
//! - `codec`: UTF-8 / GBK / Latin1 / HEX 编解码
//! - `filter` / `highlight`: 关键词过滤与高亮区间计算
//! - `rulefile`: 高亮规则与外部 filter.json 过滤文件的导入导出
//! - `logger`: 独立全量日志录制（不受显示过滤影响）
//! - `preset`: 边栏常用命令
//! - `autosend`: 自动发送列表与 send_list.json 导入导出
//! - `engine`: 读写线程、事件总线、环形缓冲、统计、定时发送

pub mod autosend;
pub mod codec;
pub mod config;
pub mod engine;
pub mod error;
pub mod filter;
pub mod frame;
pub mod highlight;
pub mod logger;
pub mod models;
pub mod port;
pub mod preset;
pub mod rulefile;
pub mod transfer;

pub use engine::{PresetPatch, SerialEngine};
pub use error::{CoreError, Result};

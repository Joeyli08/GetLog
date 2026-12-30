use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("串口错误: {0}")]
    Serial(#[from] serialport::Error),
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
    #[error("串口未连接")]
    NotConnected,
    #[error("串口已连接: {0}")]
    AlreadyConnected(String),
    #[error("HEX 格式错误: {0}")]
    InvalidHex(String),
    #[error("找不到常用命令: {0}")]
    PresetNotFound(String),
    #[error("配置错误: {0}")]
    Config(String),
    #[error("日志文件错误: {0}")]
    Log(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;

use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, Duration as ChronoDuration, Local};

use crate::config::{portable_log_dir, LogConfig};
use crate::error::{CoreError, Result};
use crate::models::{LogFormat, LogFrame, LogSplitMode, LogStatus};

/// 日志文件写缓冲大小：与批量刷新阈值配合减少系统调用
const WRITE_BUF: usize = 64 * 1024;

/// 独立的日志文件写入器：始终记录全量原始数据，不受界面过滤影响
pub struct LogWriter {
    file: BufWriter<File>,
    path: PathBuf,
    /// 本次打开串口时的初始文件名（不含序号），分包时在其后加 `(1)`、`(2)`…
    base_path: PathBuf,
    /// 过滤文件（日志分析内容）写入器：`<主日志文件名>(filter).log`
    filter_file: Option<BufWriter<File>>,
    filter_path: Option<PathBuf>,
    dir: PathBuf,
    config: LogConfig,
    bytes_written: u64,
    frames_written: u64,
    /// 当前分包的起始时间，用于按时间分包
    /// 下一次按时间分包的到期时刻（仅按时间分包时使用，避免每帧做日期差计算）
    next_split_at: Option<DateTime<Local>>,
    /// 复用的行输出缓冲，避免每帧重新分配
    out: Vec<u8>,
    /// 复用的时间戳前缀缓冲
    prefix_buf: String,
    /// 自上次 flush 以来写入的字节数
    unflushed_bytes: usize,
    last_flush: Instant,
}

impl LogWriter {
    pub fn open(config: &LogConfig, port_name: &str) -> Result<Self> {
        Self::open_with_prefix(config, port_name, "")
    }

    /// 以指定前缀打开一个全新的日志文件（同名已存在时自动加序号，不覆盖旧文件）。
    /// 录制使用 `REC_` 前缀，确保与串口自动日志完全分开。
    pub fn open_with_prefix(config: &LogConfig, port_name: &str, prefix: &str) -> Result<Self> {
        let dir = if config.dir.as_os_str().is_empty() {
            portable_log_dir()
        } else {
            config.dir.clone()
        };
        std::fs::create_dir_all(&dir)?;

        let now = Local::now();
        let pattern = expand_pattern(&config.filename_pattern, &now, port_name);
        let base_path = dir.join(log_file_name(&format!("{}{}", prefix, pattern)));
        let path = unique_new_path(&base_path)?;

        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let (filter_file, filter_path) = if config.save_filtered {
            let fp = unique_new_path(&filter_path_for(&path))?;
            let ff = OpenOptions::new().create(true).append(true).open(&fp)?;
            (Some(BufWriter::with_capacity(WRITE_BUF, ff)), Some(fp))
        } else {
            (None, None)
        };
        let next_split_at = next_time_split(&config, now);
        Ok(Self {
            file: BufWriter::with_capacity(WRITE_BUF, file),
            path,
            base_path,
            filter_file,
            filter_path,
            dir,
            config: config.clone(),
            bytes_written: 0,
            frames_written: 0,
            next_split_at,
            out: Vec::with_capacity(1024),
            prefix_buf: String::with_capacity(32),
            unflushed_bytes: 0,
            last_flush: Instant::now(),
        })
    }

    pub fn write_frame(&mut self, frame: &LogFrame, now: DateTime<Local>) -> Result<()> {
        self.write_frame_analyzed(frame, now, false)
    }

    /// 写入一帧日志；`analyzed` 为 true 时同时把该行写入过滤文件
    /// `<主日志文件名>(filter).log`（对应界面「日志分析」框中出现的内容）
    pub fn write_frame_analyzed(
        &mut self,
        frame: &LogFrame,
        now: DateTime<Local>,
        analyzed: bool,
    ) -> Result<()> {
        self.out.clear();
        match self.config.format {
            LogFormat::Raw => self.out.extend_from_slice(frame.raw.as_slice()),
            LogFormat::Text | LogFormat::Hex => {
                let content = match self.config.format {
                    LogFormat::Text => frame.text.as_str(),
                    LogFormat::Hex => frame.hex.as_str(),
                    LogFormat::Raw => unreachable!(),
                };
                if content.is_empty() {
                    return Ok(());
                }
                let prefix = if self.config.timestamp_each_line {
                    use std::fmt::Write as _;
                    self.prefix_buf.clear();
                    let _ = write!(
                        self.prefix_buf,
                        "[{}] ",
                        now.format("%Y-%m-%d %H:%M:%S%.3f")
                    );
                    Some(self.prefix_buf.as_str())
                } else {
                    None
                };
                append_log_lines(&mut self.out, content, prefix);
            }
        }
        if !self.out.is_empty() {
            let len = self.out.len();
            self.file.write_all(&self.out)?;
            self.bytes_written = self.bytes_written.saturating_add(len as u64);
            if analyzed {
                if let Some(ff) = self.filter_file.as_mut() {
                    ff.write_all(&self.out)?;
                }
            }
            self.unflushed_bytes = self.unflushed_bytes.saturating_add(len);
        }
        self.frames_written = self.frames_written.saturating_add(1);

        // 批量刷新：累计 4KB 或距上次刷新超过 100ms 才真正落盘，
        // 避免高频串口数据下每帧一次系统调用阻塞接收线程。
        if self.unflushed_bytes >= 4096 || self.last_flush.elapsed() >= Duration::from_millis(100) {
            self.flush()?;
        }
        if self.should_split(now) {
            self.rotate(now)?;
        }
        Ok(())
    }

    /// 是否达到分包条件（按大小 / 按时间，或关闭分包）
    pub fn should_split(&self, now: DateTime<Local>) -> bool {
        if !self.config.split_enabled {
            return false;
        }
        match self.config.split_mode {
            LogSplitMode::Size => {
                let limit = self.config.max_file_size_mb.saturating_mul(1024 * 1024);
                limit > 0 && self.bytes_written >= limit
            }
            LogSplitMode::Time => self.next_split_at.is_some_and(|at| now >= at),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 过滤文件路径（仅开启「同时保存过滤文件」时存在）
    pub fn filter_path(&self) -> Option<&Path> {
        self.filter_path.as_deref()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn flush(&mut self) -> Result<()> {
        self.file.flush().map_err(CoreError::Io)?;
        if let Some(ff) = self.filter_file.as_mut() {
            ff.flush().map_err(CoreError::Io)?;
        }
        self.unflushed_bytes = 0;
        self.last_flush = Instant::now();
        Ok(())
    }

    /// 距上次落盘超过 100ms 时刷新缓冲（由读线程超时轮询调用），
    /// 保证串口空闲后最后一帧也能及时写盘。
    pub fn flush_if_due(&mut self) -> Result<()> {
        if self.unflushed_bytes == 0 {
            return Ok(());
        }
        if self.last_flush.elapsed() >= Duration::from_millis(100) {
            self.flush()?;
        }
        Ok(())
    }

    pub fn status(&self) -> LogStatus {
        LogStatus {
            enabled: self.config.enabled,
            active: true,
            file_path: Some(self.path.to_string_lossy().into_owned()),
            bytes_written: self.bytes_written,
            frames_written: self.frames_written,
            dir: self.dir.to_string_lossy().into_owned(),
        }
    }

    fn rotate(&mut self, now: DateTime<Local>) -> Result<()> {
        self.flush()?;
        let next = next_rotation_path(&self.base_path)?;
        let file = OpenOptions::new().create(true).append(true).open(&next)?;
        self.file = BufWriter::with_capacity(WRITE_BUF, file);
        self.path = next;
        // 过滤文件跟随主日志同步分包：`<新日志文件名>(filter).log`
        if let Some(mut ff) = self.filter_file.take() {
            let _ = ff.flush();
            let fp = unique_new_path(&filter_path_for(&self.path))?;
            let f = OpenOptions::new().create(true).append(true).open(&fp)?;
            self.filter_file = Some(BufWriter::with_capacity(WRITE_BUF, f));
            self.filter_path = Some(fp);
        }
        self.bytes_written = 0;
        self.next_split_at = next_time_split(&self.config, now);
        Ok(())
    }
}

fn next_time_split(config: &LogConfig, now: DateTime<Local>) -> Option<DateTime<Local>> {
    if config.split_enabled && config.split_mode == LogSplitMode::Time {
        let minutes = config.split_interval_minutes.max(1).min(i64::MAX as u64) as i64;
        Some(now + ChronoDuration::minutes(minutes))
    } else {
        None
    }
}

pub fn empty_status(config: &LogConfig) -> LogStatus {
    LogStatus {
        enabled: config.enabled,
        active: false,
        file_path: None,
        bytes_written: 0,
        frames_written: 0,
        dir: if config.dir.as_os_str().is_empty() {
            portable_log_dir().to_string_lossy().into_owned()
        } else {
            config.dir.to_string_lossy().into_owned()
        },
    }
}

/// 与主日志同名的过滤文件路径：`COM7_...log` → `COM7_...(filter).log`
fn filter_path_for(log_path: &Path) -> PathBuf {
    let stem = log_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("GetLog");
    log_path.with_file_name(format!("{}(filter).log", stem))
}

/// 日志文件名统一以 `.log` 结尾：模板里带了 `.txt` 等其他后缀会被替换，没有后缀则自动补上
fn log_file_name(expanded: &str) -> String {
    let name = expanded.trim();
    if name.is_empty() {
        return "GetLog.log".to_string();
    }
    let path = Path::new(name);
    match path.extension() {
        Some(ext) if ext == "log" => name.to_string(),
        _ => path.with_extension("log").to_string_lossy().into_owned(),
    }
}

fn expand_pattern(pattern: &str, now: &DateTime<Local>, port_name: &str) -> String {
    let safe_port = port_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    pattern
        .replace("%Y", &now.format("%Y").to_string())
        .replace("%m", &now.format("%m").to_string())
        .replace("%d", &now.format("%d").to_string())
        .replace("%H", &now.format("%H").to_string())
        .replace("%M", &now.format("%M").to_string())
        .replace("%S", &now.format("%S").to_string())
        .replace("%PORT", &safe_port)
}

/// 每次打开串口 / 开始录制都新建一个文件，绝不覆盖旧日志
fn unique_new_path(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        next_rotation_path(path)
    } else {
        Ok(path.to_path_buf())
    }
}

/// 在原名后直接加 `(1)`、`(2)`… 递增，如 `COM7_2026-12-30_08-36-25(1).log`
fn next_rotation_path(path: &Path) -> Result<PathBuf> {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "GetLog".into());
    let ext = path
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    for i in 1..100_000 {
        let candidate = parent.join(format!("{}({}){}", stem, i, ext));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(CoreError::Log("无法找到可用的轮转文件名".into()))
}

/// 逐行写入日志内容：保留原有换行形式，缺失换行时补 `\n`；
/// 直接在复用缓冲中拼接，不再为每帧分配行切片 Vec。
fn append_log_lines(out: &mut Vec<u8>, content: &str, prefix: Option<&str>) {
    let bytes = content.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            append_one_line(out, &content[start..=i], prefix);
            start = i + 1;
            i += 1;
        } else if bytes[i] == b'\r' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                append_one_line(out, &content[start..=i + 1], prefix);
                i += 2;
            } else {
                append_one_line(out, &content[start..=i], prefix);
                i += 1;
            }
            start = i;
        } else {
            i += 1;
        }
    }
    if start < content.len() {
        append_one_line(out, &content[start..], prefix);
    }
}

fn append_one_line(out: &mut Vec<u8>, line: &str, prefix: Option<&str>) {
    let body = line.trim_end_matches(['\r', '\n']);
    if let Some(p) = prefix {
        out.extend_from_slice(p.as_bytes());
    }
    out.extend_from_slice(body.as_bytes());
    let ending = if line.ends_with("\r\n") {
        "\r\n"
    } else if line.ends_with('\n') {
        "\n"
    } else if line.ends_with('\r') {
        "\r"
    } else {
        "\n"
    };
    out.extend_from_slice(ending.as_bytes());
}

#[cfg(test)]
fn split_lines_preserving_ending(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            out.push(&s[start..=i]);
            start = i + 1;
            i += 1;
        } else if bytes[i] == b'\r' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                out.push(&s[start..=i + 1]);
                i += 2;
            } else {
                out.push(&s[start..=i]);
                i += 1;
            }
            start = i;
        } else {
            i += 1;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Direction;

    fn test_frame(raw: &[u8]) -> LogFrame {
        LogFrame {
            id: 1,
            direction: Direction::Rx,
            timestamp: Local::now(),
            delta_ms: 0.0,
            timestamp_text: String::new(),
            raw: std::sync::Arc::new(raw.to_vec()),
            text: String::from_utf8_lossy(raw).into_owned(),
            hex: String::new(),
            filtered_out: false,
            highlights: Vec::new(),
        }
    }

    #[test]
    fn split_lines_handles_crlf_and_lf() {
        assert_eq!(
            split_lines_preserving_ending("a\r\nb\nc"),
            vec!["a\r\n", "b\n", "c"]
        );
        assert_eq!(split_lines_preserving_ending("x\ry"), vec!["x\r", "y"]);
    }

    #[test]
    fn log_name_always_ends_with_dot_log() {
        assert_eq!(
            log_file_name("GetLog_20261230_080138_ttyA"),
            "GetLog_20261230_080138_ttyA.log"
        );
        assert_eq!(
            log_file_name("GetLog_20261230_080138_ttyA.log"),
            "GetLog_20261230_080138_ttyA.log"
        );
        assert_eq!(
            log_file_name("GetLog_20261230_080138_ttyA.txt"),
            "GetLog_20261230_080138_ttyA.log"
        );
        assert_eq!(
            log_file_name("GetLog_20261230_080138_ttyA.LOG"),
            "GetLog_20261230_080138_ttyA.log"
        );
        assert_eq!(log_file_name("  "), "GetLog.log");
    }

    #[test]
    fn writer_creates_missing_dir_and_forces_log_extension() {
        let dir = std::env::temp_dir().join(format!("getlog_log_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nested = dir.join("not_exist");
        let cfg = LogConfig {
            dir: nested.clone(),
            filename_pattern: "GetLog_%Y%m%d_%PORT.txt".into(),
            ..Default::default()
        };
        let writer = LogWriter::open(&cfg, "/dev/ttyUSB0").expect("open");
        assert!(nested.is_dir(), "目录应自动创建");
        let path = writer.status().file_path.unwrap();
        assert!(path.ends_with(".log"), "{path}");
        assert!(!path.contains(".txt"), "{path}");
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn split_by_size_uses_incrementing_parentheses_names() {
        let dir = std::env::temp_dir().join(format!("getlog_split_size_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = LogConfig {
            dir: dir.clone(),
            filename_pattern: "COM7_%Y-%m-%d.log".into(),
            timestamp_each_line: false,
            split_enabled: true,
            split_mode: LogSplitMode::Size,
            max_file_size_mb: 1,
            ..Default::default()
        };
        let mut writer = LogWriter::open(&cfg, "COM7").expect("open");
        let base = writer.path().to_path_buf();
        assert!(base
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with(".log"));
        assert!(!base.to_string_lossy().contains("(1)"));

        let chunk = vec![b'x'; 700 * 1024];
        writer
            .write_frame(&test_frame(&chunk), Local::now())
            .expect("write 1");
        assert_eq!(writer.path(), base.as_path(), "未到 1MB 不应分包");
        writer
            .write_frame(&test_frame(&chunk), Local::now())
            .expect("write 2");
        let second = writer.path().to_path_buf();
        let expected_first = format!("{}(1).log", base.file_stem().unwrap().to_string_lossy());
        assert_eq!(
            second.file_name().unwrap().to_string_lossy(),
            expected_first
        );

        writer
            .write_frame(&test_frame(&chunk), Local::now())
            .expect("write 3");
        assert_eq!(
            writer.path(),
            second.as_path(),
            "分包后 700KB 未到 1MB 不应再次分包"
        );
        writer
            .write_frame(&test_frame(&chunk), Local::now())
            .expect("write 4");
        let third = writer.path().to_path_buf();
        let expected_second = format!("{}(2).log", base.file_stem().unwrap().to_string_lossy());
        assert_eq!(
            third.file_name().unwrap().to_string_lossy(),
            expected_second
        );
        assert!(base.exists() && second.exists() && third.exists());
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn split_by_time_respects_interval() {
        let dir = std::env::temp_dir().join(format!("getlog_split_time_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = LogConfig {
            dir: dir.clone(),
            filename_pattern: "COM7_time.log".into(),
            timestamp_each_line: false,
            split_enabled: true,
            split_mode: LogSplitMode::Time,
            split_interval_minutes: 1,
            ..Default::default()
        };
        let mut writer = LogWriter::open(&cfg, "COM7").expect("open");
        let base = writer.path().to_path_buf();
        let now = Local::now();
        let frame = test_frame(b"hello\n");

        writer.write_frame(&frame, now).expect("write 1");
        assert_eq!(writer.path(), base.as_path());
        writer
            .write_frame(&frame, now + chrono::Duration::seconds(30))
            .expect("write 2");
        assert_eq!(writer.path(), base.as_path(), "30 秒未到 1 分钟不应分包");
        writer
            .write_frame(&frame, now + chrono::Duration::minutes(2))
            .expect("write 3");
        let second = writer.path().to_path_buf();
        assert_eq!(
            second.file_name().unwrap().to_string_lossy(),
            "COM7_time(1).log"
        );
        writer
            .write_frame(&frame, now + chrono::Duration::minutes(3))
            .expect("write 4");
        assert_eq!(
            writer.path().file_name().unwrap().to_string_lossy(),
            "COM7_time(2).log"
        );
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn filter_file_only_contains_analyzed_lines() {
        let dir = std::env::temp_dir().join(format!("getlog_filter_file_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = LogConfig {
            dir: dir.clone(),
            filename_pattern: "COM7_filter.log".into(),
            timestamp_each_line: false,
            save_filtered: true,
            split_enabled: false,
            ..Default::default()
        };
        let mut writer = LogWriter::open(&cfg, "COM7").expect("open");
        let main = writer.path().to_path_buf();
        let filter = writer
            .filter_path()
            .map(|p| p.to_path_buf())
            .expect("filter file path");
        assert_eq!(
            filter.file_name().unwrap().to_string_lossy(),
            "COM7_filter(filter).log"
        );

        writer
            .write_frame_analyzed(&test_frame(b"ERROR x\n"), Local::now(), true)
            .expect("write analyzed");
        writer
            .write_frame_analyzed(&test_frame(b"info y\n"), Local::now(), false)
            .expect("write plain");
        drop(writer);

        let main_text = std::fs::read_to_string(&main).unwrap();
        let filter_text = std::fs::read_to_string(&filter).unwrap();
        assert!(main_text.contains("ERROR x") && main_text.contains("info y"));
        assert!(filter_text.contains("ERROR x"));
        assert!(!filter_text.contains("info y"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn time_split_short_circuits_until_deadline() {
        let dir = std::env::temp_dir().join(format!("getlog_split_time_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = LogConfig {
            dir: dir.clone(),
            filename_pattern: "COM7_time.log".into(),
            timestamp_each_line: false,
            split_enabled: true,
            split_mode: LogSplitMode::Time,
            split_interval_minutes: 1,
            ..Default::default()
        };
        let mut writer = LogWriter::open(&cfg, "COM7").expect("open");
        let base = writer.path().to_path_buf();
        let t0 = Local::now();
        assert!(!writer.should_split(t0 + ChronoDuration::seconds(30)));
        writer
            .write_frame(&test_frame(b"before\n"), t0 + ChronoDuration::seconds(30))
            .expect("write before");
        assert_eq!(writer.path(), base.as_path());
        assert!(writer.should_split(t0 + ChronoDuration::seconds(61)));
        writer
            .write_frame(&test_frame(b"after\n"), t0 + ChronoDuration::seconds(61))
            .expect("write after");
        assert_ne!(writer.path(), base.as_path());
        assert!(dir.join("COM7_time(1).log").exists());
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn filter_file_is_absent_when_disabled() {
        let dir = std::env::temp_dir().join(format!("getlog_filter_off_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = LogConfig {
            dir: dir.clone(),
            filename_pattern: "COM7_plain.log".into(),
            save_filtered: false,
            split_enabled: false,
            ..Default::default()
        };
        let writer = LogWriter::open(&cfg, "COM7").expect("open");
        assert!(writer.filter_path().is_none());
        let filter = dir.join("COM7_plain(filter).log");
        assert!(!filter.exists());
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn split_disabled_keeps_single_file() {
        let dir = std::env::temp_dir().join(format!("getlog_split_off_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = LogConfig {
            dir: dir.clone(),
            filename_pattern: "COM7_unsplit.log".into(),
            timestamp_each_line: false,
            split_enabled: false,
            max_file_size_mb: 1,
            ..Default::default()
        };
        let mut writer = LogWriter::open(&cfg, "COM7").expect("open");
        let base = writer.path().to_path_buf();
        let chunk = vec![b'x'; 700 * 1024];
        for _ in 0..4 {
            writer
                .write_frame(&test_frame(&chunk), Local::now())
                .expect("write");
        }
        assert_eq!(writer.path(), base.as_path());
        assert!(!dir.join("COM7_unsplit(1).log").exists());
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

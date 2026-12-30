use chrono::{DateTime, Local};

use crate::models::{FrameMode, NewlineMode};

#[derive(Debug, Clone)]
pub struct FramePiece {
    pub raw: Vec<u8>,
    /// 该帧首字节到达时刻（而非帧结束时刻），避免 CRLF 分次到达导致时间戳漂移
    pub started_at: DateTime<Local>,
}

#[derive(Debug, Clone, Copy)]
pub struct FrameConfig {
    pub mode: FrameMode,
    pub newline: NewlineMode,
    pub frame_gap_ms: u64,
    pub hex_bytes_per_line: usize,
    pub max_frame_bytes: usize,
}

/// 流式分帧器：把底层不确定的 read 块整理成 sscom 风格的可显示帧
pub struct Framer {
    cfg: FrameConfig,
    pending: Vec<u8>,
    pending_since: Option<DateTime<Local>>,
    skip_next_lf: bool,
    skip_next_cr: bool,
}

impl Framer {
    pub fn new(cfg: FrameConfig) -> Self {
        Self {
            cfg,
            pending: Vec::with_capacity(256),
            pending_since: None,
            skip_next_lf: false,
            skip_next_cr: false,
        }
    }

    pub fn update_config(&mut self, cfg: FrameConfig) {
        self.cfg = cfg;
    }

    pub fn clear(&mut self) {
        self.pending.clear();
        self.pending_since = None;
        self.skip_next_lf = false;
        self.skip_next_cr = false;
    }

    /// 输入一个 read 块，返回 0~N 个完整帧
    pub fn push(&mut self, data: &[u8], now: DateTime<Local>) -> Vec<FramePiece> {
        if data.is_empty() {
            return Vec::new();
        }
        if self.cfg.mode == FrameMode::Stream {
            return vec![FramePiece {
                raw: data.to_vec(),
                started_at: now,
            }];
        }

        let mut out = Vec::new();
        // 同一批数据共享同一个 now：时间差只需在进入循环前计算一次，
        // 只有进入新帧（pending 为空）时才从 0 重新计时
        let mut elapsed_ms = match self.pending_since {
            Some(since) if !self.pending.is_empty() => {
                (now - since).num_milliseconds().max(0) as u64
            }
            _ => 0,
        };
        let gap_ms = self.cfg.frame_gap_ms;
        let max_bytes = self.cfg.max_frame_bytes.max(64);
        for &b in data {
            if self.skip_next_lf {
                self.skip_next_lf = false;
                if b == b'\n' {
                    continue;
                }
            }
            if self.skip_next_cr {
                self.skip_next_cr = false;
                if b == b'\r' {
                    continue;
                }
            }

            if self.pending.is_empty() {
                self.pending_since = Some(now);
                elapsed_ms = 0;
            }

            match self.cfg.mode {
                FrameMode::TextLine => {
                    if let Some(skip) = self.line_ending_hit(b) {
                        // 结束符本身不保留；记录跳过另一个字节以防 CRLF 拆包产生空行
                        match skip {
                            b'\n' => self.skip_next_lf = true,
                            b'\r' => self.skip_next_cr = true,
                            _ => {}
                        }
                        out.push(self.take_frame());
                        elapsed_ms = 0;
                        continue;
                    }
                    self.pending.push(b);
                }
                FrameMode::HexFixed => {
                    self.pending.push(b);
                    let per_line = self.cfg.hex_bytes_per_line.max(1);
                    if self.pending.len() >= per_line {
                        out.push(self.take_frame());
                        elapsed_ms = 0;
                        continue;
                    }
                }
                FrameMode::Stream => unreachable!(),
            }

            if self.pending.len() >= max_bytes {
                out.push(self.take_frame());
                elapsed_ms = 0;
            } else if gap_ms > 0 && elapsed_ms >= gap_ms {
                out.push(self.take_frame());
                elapsed_ms = 0;
            }
        }
        out
    }

    /// 无新数据时由读线程超时驱动：超过 frame_gap_ms 强制吐出滞留帧
    pub fn tick(&mut self, now: DateTime<Local>) -> Option<FramePiece> {
        if self.cfg.frame_gap_ms == 0 || self.pending.is_empty() {
            return None;
        }
        let since = self.pending_since?;
        let elapsed = (now - since).num_milliseconds().max(0) as u64;
        (elapsed >= self.cfg.frame_gap_ms).then(|| self.take_frame())
    }

    /// 端口关闭或停止时吐出未结束的残余帧
    pub fn flush(&mut self, now: DateTime<Local>) -> Option<FramePiece> {
        if self.pending.is_empty() {
            return None;
        }
        Some(self.take_frame_with(now))
    }

    fn line_ending_hit(&self, b: u8) -> Option<u8> {
        match self.cfg.newline {
            NewlineMode::Auto => {
                if b == b'\r' {
                    Some(b'\n')
                } else if b == b'\n' {
                    Some(b'\r')
                } else {
                    None
                }
            }
            NewlineMode::Lf => (b == b'\n').then_some(0),
            NewlineMode::Cr => (b == b'\r').then_some(0),
            NewlineMode::CrLf => {
                if b == b'\r' {
                    Some(b'\n')
                } else if b == b'\n' {
                    Some(0)
                } else {
                    None
                }
            }
        }
    }

    fn take_frame(&mut self) -> FramePiece {
        let started_at = self.pending_since.unwrap_or_else(Local::now);
        self.take_frame_with(started_at)
    }

    fn take_frame_with(&mut self, started_at: DateTime<Local>) -> FramePiece {
        // 仅按当前帧长度复制一次，pending 保留已分配的缓冲容量供下一帧复用，
        // 避免每帧 take 后从头多次扩容
        let raw = self.pending.clone();
        self.pending.clear();
        if self.pending.capacity() > 128 * 1024 {
            self.pending.shrink_to(4096);
        }
        self.pending_since = None;
        FramePiece { raw, started_at }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(mode: FrameMode, newline: NewlineMode) -> FrameConfig {
        FrameConfig {
            mode,
            newline,
            frame_gap_ms: 0,
            hex_bytes_per_line: 16,
            max_frame_bytes: 4096,
        }
    }

    #[test]
    fn split_crlf_across_reads_without_empty_lines() {
        let mut f = Framer::new(cfg(FrameMode::TextLine, NewlineMode::Auto));
        let t = Local::now();
        let a = f.push(b"hello\r", t);
        let b = f.push(b"\nworld\n", t);
        assert_eq!(a.len(), 1);
        assert_eq!(String::from_utf8(a[0].raw.clone()).unwrap(), "hello");
        assert_eq!(b.len(), 1);
        assert_eq!(String::from_utf8(b[0].raw.clone()).unwrap(), "world");
    }

    #[test]
    fn flush_emits_pending_bytes_on_disconnect() {
        let mut f = Framer::new(cfg(FrameMode::TextLine, NewlineMode::Auto));
        let t = Local::now();
        assert!(f.push(b"tail-without-newline", t).is_empty());
        let piece = f.flush(t).expect("残余数据应被吐出");
        assert_eq!(piece.raw, b"tail-without-newline".to_vec());
        assert!(f.flush(t).is_none());
    }

    #[test]
    fn hex_fixed_chunks_ignore_read_boundaries() {
        let mut config = cfg(FrameMode::HexFixed, NewlineMode::Auto);
        config.hex_bytes_per_line = 4;
        let mut f = Framer::new(config);
        let t = Local::now();
        let mut all = Vec::new();
        all.extend(f.push(&[1, 2, 3], t));
        all.extend(f.push(&[4, 5, 6, 7, 8], t));
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].raw, vec![1, 2, 3, 4]);
        assert_eq!(all[1].raw, vec![5, 6, 7, 8]);
    }
}

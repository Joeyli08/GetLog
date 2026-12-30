use regex::Regex;

use crate::config::FilterConfig;
use crate::models::FilterMode;

/// 预编译的关键词过滤器，避免每帧重复编译正则
pub struct FilterMatcher {
    enabled: bool,
    mode: FilterMode,
    case_sensitive: bool,
    keywords: Vec<String>,
    /// 所有关键词均为 ASCII 时，可用零分配的不区分大小写字节窗口匹配
    ascii_only: bool,
    regex: Option<Regex>,
}

impl FilterMatcher {
    pub fn new(cfg: &FilterConfig) -> Self {
        let keywords: Vec<String> = cfg
            .keywords
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| {
                if cfg.case_sensitive {
                    s.to_string()
                } else {
                    s.to_lowercase()
                }
            })
            .collect();
        let ascii_only = keywords.iter().all(|k| k.is_ascii());

        let regex = if cfg.regex && !keywords.is_empty() {
            let pattern = keywords.join("|");
            let pattern = if cfg.case_sensitive {
                pattern
            } else {
                format!("(?i){}", pattern)
            };
            Regex::new(&pattern).ok()
        } else {
            None
        };

        Self {
            enabled: cfg.enabled && !keywords.is_empty(),
            mode: cfg.mode,
            case_sensitive: cfg.case_sensitive,
            keywords,
            ascii_only,
            regex,
        }
    }

    /// 当前文本是否需要整帧小写副本才能完成匹配（供调用方与高亮共享同一份小写结果）
    pub fn wants_lowercase(&self, text: &str) -> bool {
        if !self.enabled || self.regex.is_some() || self.case_sensitive {
            return false;
        }
        !(self.ascii_only && text.is_ascii())
    }

    /// 返回 true 表示该帧不应显示（过滤掉）。注意：过滤只影响显示，不影响日志录制。
    pub fn is_filtered(&self, text: &str) -> bool {
        self.is_filtered_prepared(text, None)
    }

    /// 与 `is_filtered` 相同，但可复用调用方已计算好的小写文本，避免重复分配
    pub fn is_filtered_prepared(&self, text: &str, lower: Option<&str>) -> bool {
        if !self.enabled {
            return false;
        }
        let hit = match &self.regex {
            Some(re) => re.is_match(text),
            None => {
                if self.case_sensitive {
                    // 区分大小写时直接借用原文，避免无意义的整帧复制
                    self.keywords.iter().any(|k| text.contains(k.as_str()))
                } else if self.ascii_only && text.is_ascii() {
                    // ASCII + ASCII 关键词：直接逐字节比较，全程零分配
                    let haystack = text.as_bytes();
                    self.keywords.iter().any(|k| {
                        let needle = k.as_bytes();
                        !needle.is_empty()
                            && needle.len() <= haystack.len()
                            && haystack
                                .windows(needle.len())
                                .any(|w| w.eq_ignore_ascii_case(needle))
                    })
                } else {
                    let owned;
                    let lower = match lower {
                        Some(l) => l,
                        None => {
                            owned = text.to_lowercase();
                            owned.as_str()
                        }
                    };
                    self.keywords.iter().any(|k| lower.contains(k.as_str()))
                }
            }
        };
        match self.mode {
            FilterMode::Exclude => hit,
            FilterMode::Include => !hit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclude_and_include() {
        let cfg = FilterConfig {
            enabled: true,
            mode: FilterMode::Exclude,
            keywords: vec!["DEBUG".into(), "heartbeat".into()],
            case_sensitive: false,
            regex: false,
        };
        let m = FilterMatcher::new(&cfg);
        assert!(m.is_filtered("debug: something"));
        assert!(!m.is_filtered("ERROR: failed"));

        let cfg2 = FilterConfig {
            mode: FilterMode::Include,
            ..cfg
        };
        let m2 = FilterMatcher::new(&cfg2);
        assert!(!m2.is_filtered("debug: something"));
        assert!(m2.is_filtered("ERROR: failed"));
    }

    #[test]
    fn regex_filter() {
        let cfg = FilterConfig {
            enabled: true,
            mode: FilterMode::Exclude,
            keywords: vec![r"^\d{4}-\d{2}-\d{2}".into()],
            regex: true,
            ..Default::default()
        };
        let m = FilterMatcher::new(&cfg);
        assert!(m.is_filtered("2026-12-30 boot"));
        assert!(!m.is_filtered("boot"));
    }

    #[test]
    fn case_insensitive_ascii_and_unicode_still_match() {
        let cfg = FilterConfig {
            enabled: true,
            mode: FilterMode::Exclude,
            keywords: vec!["error".into(), "错误".into()],
            case_sensitive: false,
            regex: false,
        };
        let m = FilterMatcher::new(&cfg);
        assert!(m.is_filtered("fatal ERROR happened"));
        assert!(m.is_filtered("发生错误"));
        assert!(!m.is_filtered("all good"));

        let cfg_sensitive = FilterConfig {
            case_sensitive: true,
            ..cfg
        };
        let m2 = FilterMatcher::new(&cfg_sensitive);
        assert!(m2.is_filtered("error"));
        assert!(!m2.is_filtered("ERROR"));
    }

    #[test]
    fn prepared_lower_shared_result_matches_direct_call() {
        let cfg = FilterConfig {
            enabled: true,
            mode: FilterMode::Exclude,
            keywords: vec!["错误".into(), "Timeout".into()],
            case_sensitive: false,
            regex: false,
        };
        let m = FilterMatcher::new(&cfg);
        let text = "发生错误 timeout";
        let lower = text.to_lowercase();
        assert!(m.wants_lowercase(text));
        assert_eq!(
            m.is_filtered_prepared(text, Some(&lower)),
            m.is_filtered(text)
        );
        assert!(m.is_filtered_prepared("TIMEOUT", Some("timeout")));
        assert!(m.is_filtered("TIMEOUT"));
        assert!(!m.is_filtered_prepared("ERROR", Some("error")));
    }
}

use regex::Regex;

use crate::config::FilterConfig;
use crate::models::FilterMode;

/// 预编译的关键词过滤器，避免每帧重复编译正则
pub struct FilterMatcher {
    enabled: bool,
    mode: FilterMode,
    case_sensitive: bool,
    keywords: Vec<String>,
    regex: Option<Regex>,
}

impl FilterMatcher {
    pub fn new(cfg: &FilterConfig) -> Self {
        let keywords: Vec<String> = cfg
            .keywords
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| if cfg.case_sensitive { s.to_string() } else { s.to_lowercase() })
            .collect();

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
            regex,
        }
    }

    /// 返回 true 表示该帧不应显示（过滤掉）。注意：过滤只影响显示，不影响日志录制。
    pub fn is_filtered(&self, text: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let hit = match &self.regex {
            Some(re) => re.is_match(text),
            None => {
                let haystack = if self.case_sensitive {
                    text.to_string()
                } else {
                    text.to_lowercase()
                };
                self.keywords.iter().any(|k| haystack.contains(k))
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
}

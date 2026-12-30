//! 高亮规则与外部 `filter.json` 过滤文件的互转
//!
//! 兼容常见串口日志工具的过滤配置格式，数组元素形如：
//! ```json
//! {
//!   "name": "开机",
//!   "is_enable": true,
//!   "text": "power on",
//!   "foreground": "#000000",
//!   "background": "#00ff7f",
//!   "is_case_sensitive": false,
//!   "is_regex": false,
//!   "log_analyze_option": { "title": "开机", "analyze_type": 1, "bytes_regex": "...", "bytes_details": [] }
//! }
//! ```

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::HighlightRule;
use crate::error::{CoreError, Result};

/// 默认文字颜色
const DEFAULT_FOREGROUND: &str = "#000000";
/// 导出时规则没有单独设置背景色，用经典高亮黄兜底，保证导出文件在外部工具中仍是合法颜色
const DEFAULT_BACKGROUND: &str = "#FFFF00";
/// 外部工具默认的字节分析正则，仅用于补全导出字段
const DEFAULT_BYTES_REGEX: &str = r"\[((?:[0-9a-fA-F]{2} )+)\]?";

#[derive(Debug, Deserialize)]
struct FilterRuleIn {
    #[serde(default)]
    name: String,
    #[serde(default = "default_true", alias = "enabled")]
    is_enable: bool,
    #[serde(default, alias = "keyword")]
    text: String,
    #[serde(default)]
    foreground: String,
    #[serde(default)]
    background: String,
    #[serde(default, alias = "case_sensitive")]
    is_case_sensitive: bool,
    #[serde(default, alias = "regex")]
    is_regex: bool,
    #[serde(default)]
    log_analyze_option: Option<Value>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize)]
struct FilterRuleOut {
    name: String,
    is_enable: bool,
    text: String,
    foreground: String,
    background: String,
    is_case_sensitive: bool,
    is_regex: bool,
    log_analyze_option: Value,
}

/// 校验并规范化颜色值；非法或为空时返回 fallback
fn normalize_color(raw: &str, fallback: &str) -> String {
    let color = raw.trim();
    let hex_ok = (color.len() == 7 || color.len() == 4)
        && color.starts_with('#')
        && color[1..].chars().all(|c| c.is_ascii_hexdigit());
    if hex_ok {
        color.to_string()
    } else {
        fallback.to_string()
    }
}

/// 解析过滤文件，返回可直接写入配置的高亮规则列表
pub fn parse_filter_file(text: &str) -> Result<Vec<HighlightRule>> {
    // 兼容 Windows 工具写出的 UTF-8 BOM
    let cleaned = text.trim_start_matches('\u{feff}').trim();
    if cleaned.is_empty() {
        return Err(CoreError::Config("过滤文件为空".into()));
    }
    let items: Vec<FilterRuleIn> = serde_json::from_str(cleaned)
        .map_err(|e| CoreError::Config(format!("过滤文件解析失败：{}", e)))?;

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    let mut rules = Vec::with_capacity(items.len());
    for (idx, item) in items.into_iter().enumerate() {
        let keyword = item.text.trim().to_string();
        if keyword.is_empty() {
            continue; // 跳过没有关键词的规则
        }
        let background = if item.background.trim().is_empty() {
            String::new()
        } else {
            normalize_color(&item.background, "")
        };
        rules.push(HighlightRule {
            id: format!("hl-{}-{}", stamp, idx),
            name: item.name,
            keyword,
            color: normalize_color(&item.foreground, DEFAULT_FOREGROUND),
            background,
            enabled: item.is_enable,
            regex: item.is_regex,
            case_sensitive: item.is_case_sensitive,
            log_analyze_option: item.log_analyze_option,
        });
    }
    Ok(rules)
}

/// 将高亮规则导出为过滤文件内容（JSON 数组，格式与外部工具一致）
pub fn render_filter_file(rules: &[HighlightRule]) -> String {
    let items: Vec<FilterRuleOut> = rules
        .iter()
        .filter(|r| !r.keyword.trim().is_empty())
        .map(|r| {
            let name = if r.name.trim().is_empty() {
                r.keyword.clone()
            } else {
                r.name.clone()
            };
            let foreground = normalize_color(&r.color, DEFAULT_FOREGROUND);
            let background = if r.background.trim().is_empty() {
                DEFAULT_BACKGROUND.to_string()
            } else {
                normalize_color(&r.background, DEFAULT_BACKGROUND)
            };
            let analyze = r.log_analyze_option.clone().unwrap_or_else(|| {
                json!({
                    "title": name,
                    "analyze_type": 1,
                    "bytes_regex": DEFAULT_BYTES_REGEX,
                    "bytes_details": []
                })
            });
            FilterRuleOut {
                name,
                is_enable: r.enabled,
                text: r.keyword.clone(),
                foreground,
                background,
                is_case_sensitive: r.case_sensitive,
                is_regex: r.regex,
                log_analyze_option: analyze,
            }
        })
        .collect();
    serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"[
      {
        "name": "开机",
        "is_enable": true,
        "text": "power on",
        "foreground": "#000000",
        "background": "#00ff7f",
        "is_case_sensitive": false,
        "is_regex": false,
        "log_analyze_option": {
          "title": "开机",
          "analyze_type": 1,
          "bytes_regex": "\\[((?:[0-9a-fA-F]{2} )+)\\]?",
          "bytes_details": []
        }
      },
      {
        "name": "app设置",
        "is_enable": false,
        "text": "APP set",
        "foreground": "#000000",
        "background": "#40e0d0",
        "is_case_sensitive": true,
        "is_regex": true,
        "log_analyze_option": {
          "title": "app设置",
          "analyze_type": 1,
          "bytes_regex": "\\[((?:[0-9a-fA-F]{2} )+)\\]?",
          "bytes_details": []
        }
      }
    ]"##;

    #[test]
    fn parse_sample_filter_file() {
        // 带 BOM 也应能解析
        let with_bom = format!("\u{feff}{}", SAMPLE);
        let rules = parse_filter_file(&with_bom).expect("parse");
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].name, "开机");
        assert_eq!(rules[0].keyword, "power on");
        assert_eq!(rules[0].color, "#000000");
        assert_eq!(rules[0].background, "#00ff7f");
        assert!(rules[0].enabled && !rules[0].regex && !rules[0].case_sensitive);
        assert!(rules[1].regex && rules[1].case_sensitive && !rules[1].enabled);
        assert_eq!(rules[1].background, "#40e0d0");
    }

    #[test]
    fn export_round_trip_keeps_fields() {
        let rules = parse_filter_file(SAMPLE).expect("parse");
        let exported = render_filter_file(&rules);
        let value: Value = serde_json::from_str(&exported).expect("json");
        let first = &value[0];
        assert_eq!(first["name"], "开机");
        assert_eq!(first["text"], "power on");
        assert_eq!(first["foreground"], "#000000");
        assert_eq!(first["background"], "#00ff7f");
        assert_eq!(first["is_enable"], true);
        assert_eq!(first["is_case_sensitive"], false);
        assert_eq!(first["is_regex"], false);
        assert_eq!(first["log_analyze_option"]["title"], "开机");
        assert_eq!(first["log_analyze_option"]["analyze_type"], 1);
        assert_eq!(value[1]["is_regex"], true);
        assert_eq!(value[1]["is_enable"], false);
    }

    #[test]
    fn export_fills_defaults_for_local_rules() {
        let rules = vec![HighlightRule {
            id: "hl-error".into(),
            keyword: "ERROR".into(),
            color: "#BA1A1A".into(),
            ..Default::default()
        }];
        let exported = render_filter_file(&rules);
        let value: Value = serde_json::from_str(&exported).expect("json");
        assert_eq!(value[0]["name"], "ERROR");
        assert_eq!(value[0]["foreground"], "#BA1A1A");
        assert_eq!(value[0]["background"], "#FFFF00");
        assert_eq!(value[0]["log_analyze_option"]["title"], "ERROR");
        assert!(value[0]["log_analyze_option"]["bytes_regex"].is_string());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_filter_file("").is_err());
        assert!(parse_filter_file("not json").is_err());
        assert!(parse_filter_file("{\"text\":\"x\"}").is_err());
    }
}

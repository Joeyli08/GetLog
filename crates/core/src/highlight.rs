use regex::Regex;

use crate::config::HighlightRule;
use crate::models::HighlightSpan;

struct CompiledRule {
    id: String,
    color: String,
    background: String,
    color_rgb: Option<[u8; 3]>,
    background_rgb: Option<[u8; 3]>,
    case_sensitive: bool,
    literal: Option<String>,
    regex: Option<Regex>,
}

/// 解析 `#rgb` / `#rrggbb` 颜色，供前端直接使用，避免每帧重复解析
fn parse_rgb(s: &str) -> Option<[u8; 3]> {
    let t = s.trim();
    let hex = t.strip_prefix('#')?;
    match hex.len() {
        6 => Some([
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
        ]),
        3 => Some([
            u8::from_str_radix(&hex[0..1], 16).ok()? * 17,
            u8::from_str_radix(&hex[1..2], 16).ok()? * 17,
            u8::from_str_radix(&hex[2..3], 16).ok()? * 17,
        ]),
        _ => None,
    }
}

/// 关键词高亮匹配器：在后端计算好区间，前端只需按区间着色
pub struct HighlightMatcher {
    rules: Vec<CompiledRule>,
}

impl HighlightMatcher {
    pub fn new(rules: &[HighlightRule]) -> Self {
        let mut compiled = Vec::new();
        for rule in rules.iter().filter(|r| r.enabled && !r.keyword.trim().is_empty()) {
            let (literal, regex) = if rule.regex {
                let pattern = if rule.case_sensitive {
                    rule.keyword.clone()
                } else {
                    format!("(?i){}", rule.keyword)
                };
                (None, Regex::new(&pattern).ok())
            } else {
                (
                    Some(if rule.case_sensitive {
                        rule.keyword.clone()
                    } else {
                        rule.keyword.to_lowercase()
                    }),
                    None,
                )
            };
            compiled.push(CompiledRule {
                id: rule.id.clone(),
                color: rule.color.clone(),
                background: rule.background.clone(),
                color_rgb: parse_rgb(&rule.color),
                background_rgb: parse_rgb(&rule.background),
                case_sensitive: rule.case_sensitive,
                literal,
                regex,
            });
        }
        Self { rules: compiled }
    }

    pub fn find_spans(&self, text: &str) -> Vec<HighlightSpan> {
        if self.rules.is_empty() || text.is_empty() {
            return Vec::new();
        }

        // 只有存在「大小写不敏感的字面量规则」时才需要整帧小写副本
        let needs_lower = self
            .rules
            .iter()
            .any(|r| r.regex.is_none() && r.literal.is_some() && !r.case_sensitive);
        let lower: Option<String> = if needs_lower {
            Some(text.to_lowercase())
        } else {
            None
        };
        let lower_changed = lower.as_deref().is_some_and(|l| l != text);
        // 小写折叠改变字节长度时才需要映射表，且整帧只计算一次
        let lower_map: Option<Vec<(usize, usize)>> = if lower_changed {
            Some(build_lower_byte_map(text))
        } else {
            None
        };

        // 先在字节区间上完成匹配与重叠判定，未命中时完全不构建字符索引
        let mut byte_spans: Vec<(usize, usize, &CompiledRule)> = Vec::new();
        for rule in &self.rules {
            let matches: Vec<(usize, usize)> = if let Some(re) = &rule.regex {
                re.find_iter(text).map(|m| (m.start(), m.end())).collect()
            } else if let Some(lit) = &rule.literal {
                if lit.is_empty() {
                    continue;
                }
                let haystack = if rule.case_sensitive {
                    text
                } else {
                    lower.as_deref().unwrap_or(text)
                };
                let mut found = Vec::new();
                let mut start = 0;
                while let Some(pos) = haystack[start..].find(lit) {
                    let s = start + pos;
                    let e = s + lit.len();
                    found.push((s, e));
                    start = e;
                }
                found
            } else {
                continue;
            };

            for (s, e) in matches {
                let (bs, be) = if !rule.case_sensitive && rule.regex.is_none() {
                    match &lower_map {
                        Some(map) => map_lower_range(map, s, e, text.len()),
                        None => (s, e),
                    }
                } else {
                    (s, e)
                };
                if bs >= be
                    || be > text.len()
                    || !text.is_char_boundary(bs)
                    || !text.is_char_boundary(be)
                {
                    continue;
                }
                if byte_spans
                    .iter()
                    .any(|&(a, b, _)| !(be <= a || bs >= b))
                {
                    continue; // 先匹配的规则优先，跳过重叠
                }
                byte_spans.push((bs, be, rule));
            }
        }

        if byte_spans.is_empty() {
            return Vec::new();
        }
        byte_spans.sort_by_key(|&(bs, _, _)| bs);

        // 预计算每个字符边界对应的 UTF-16 偏移与字节索引
        let mut char_offsets: Vec<(usize, usize)> = Vec::with_capacity(text.chars().count() + 1);
        let mut utf16 = 0usize;
        for (byte_idx, ch) in text.char_indices() {
            char_offsets.push((byte_idx, utf16));
            utf16 += ch.len_utf16();
        }
        char_offsets.push((text.len(), utf16));
        let char_len = char_offsets.len() - 1;
        let mut byte_to_char = vec![0usize; text.len() + 1];
        for (ci, &(bi, _)) in char_offsets.iter().enumerate() {
            byte_to_char[bi] = ci;
        }
        byte_to_char[text.len()] = char_len;

        let mut spans = Vec::with_capacity(byte_spans.len());
        for (bs, be, rule) in byte_spans {
            let sc = byte_to_char[bs];
            let ec = byte_to_char[be];
            spans.push((sc, ec, bs, be, rule));
        }
        // byte_spans 已按起始字节排序，对应字符顺序也单调递增
        spans
            .into_iter()
            .map(|(sc, ec, bs, be, rule)| HighlightSpan {
                start_char: sc,
                end_char: ec,
                start_utf16: char_offsets[sc].1,
                end_utf16: char_offsets[ec].1,
                rule_id: rule.id.clone(),
                color: rule.color.clone(),
                background: rule.background.clone(),
                start_byte: bs,
                end_byte: be,
                color_rgb: rule.color_rgb,
                background_rgb: rule.background_rgb,
            })
            .collect()
    }
}

/// 记录小写字符串每个字符起点到原文字节偏移的映射
fn build_lower_byte_map(text: &str) -> Vec<(usize, usize)> {
    let mut map = Vec::with_capacity(text.chars().count() + 1);
    let mut lower_len = 0usize;
    for (bi, ch) in text.char_indices() {
        map.push((lower_len, bi));
        lower_len += ch.to_lowercase().map(|c| c.len_utf8()).sum::<usize>();
    }
    map.push((lower_len, text.len()));
    map
}

/// 将 lower 字符串中的字节区间映射回原文字节区间
fn map_lower_range(map: &[(usize, usize)], s: usize, e: usize, text_len: usize) -> (usize, usize) {
    let bs = map
        .iter()
        .rev()
        .find(|&&(l, _)| l <= s)
        .map(|&(_, b)| b)
        .unwrap_or(0);
    let be = map
        .iter()
        .rev()
        .find(|&&(l, _)| l <= e)
        .map(|&(_, b)| b)
        .unwrap_or(text_len);
    (bs, be)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_chinese_and_overlap() {
        let rules = vec![
            HighlightRule {
                id: "e".into(),
                keyword: "ERROR".into(),
                color: "#ff0000".into(),
                ..Default::default()
            },
            HighlightRule {
                id: "r".into(),
                keyword: "OR".into(),
                color: "#00ff00".into(),
                ..Default::default()
            },
        ];
        let m = HighlightMatcher::new(&rules);
        let spans = m.find_spans("连接ERROR失败");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].start_char, 2);
        assert_eq!(spans[0].end_char, 7);
        assert_eq!(spans[0].start_utf16, 2);
        assert_eq!(spans[0].end_utf16, 7);
        assert_eq!(spans[0].color, "#ff0000");
        assert_eq!(spans[0].start_byte, 6);
        assert_eq!(spans[0].end_byte, 11);
        assert_eq!(spans[0].color_rgb, Some([255, 0, 0]));
    }

    #[test]
    fn case_insensitive_match_at_end_and_multiple_hits() {
        let rules = vec![HighlightRule {
            id: "err".into(),
            keyword: "Error".into(),
            color: "#112233".into(),
            background: "#aabbcc".into(),
            ..Default::default()
        }];
        let m = HighlightMatcher::new(&rules);
        let spans = m.find_spans("first ERROR and error");
        assert_eq!(spans.len(), 2);
        let last = spans.last().unwrap();
        assert_eq!(last.end_byte, "first ERROR and error".len());
        assert_eq!(last.end_char, "first ERROR and error".chars().count());
        assert_eq!(last.background_rgb, Some([0xaa, 0xbb, 0xcc]));
        assert!(m.find_spans("nothing here").is_empty());
    }

    #[test]
    fn unicode_case_folding_maps_back_to_original_bytes() {
        let rules = vec![HighlightRule {
            id: "u".into(),
            keyword: "İ".into(),
            color: "#ff0000".into(),
            ..Default::default()
        }];
        let m = HighlightMatcher::new(&rules);
        // 'İ' 小写后为 'i' + 组合点，长度变化，映射应仍落在原字符范围内
        let spans = m.find_spans("xİy");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].start_byte, 1);
        assert_eq!(spans[0].end_byte, 3);
        assert_eq!(spans[0].start_char, 1);
        assert_eq!(spans[0].end_char, 2);
    }
}

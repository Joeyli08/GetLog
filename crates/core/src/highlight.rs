use regex::Regex;

use crate::config::HighlightRule;
use crate::models::HighlightSpan;

struct CompiledRule {
    id: String,
    color: String,
    background: String,
    case_sensitive: bool,
    literal: Option<String>,
    regex: Option<Regex>,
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

        // 预计算每个字符边界对应的 UTF-16 偏移，供 JS 前端直接切片
        let mut char_offsets: Vec<(usize, usize)> = Vec::with_capacity(text.chars().count() + 1);
        let mut utf16 = 0usize;
        for (byte_idx, ch) in text.char_indices() {
            char_offsets.push((byte_idx, utf16));
            utf16 += ch.len_utf16();
        }
        char_offsets.push((text.len(), utf16));

        let byte_to_char: Vec<usize> = {
            let mut v = vec![0usize; text.len() + 1];
            for (ci, &(bi, _)) in char_offsets.iter().enumerate() {
                v[bi] = ci;
            }
            v
        };

        let mut spans: Vec<(usize, usize, String, String, String)> = Vec::new();
        let lower = text.to_lowercase();

        for rule in &self.rules {
            let matches: Vec<(usize, usize)> = if let Some(re) = &rule.regex {
                re.find_iter(text)
                    .map(|m| (m.start(), m.end()))
                    .collect()
            } else if let Some(lit) = &rule.literal {
                if lit.is_empty() {
                    continue;
                }
                let haystack = if rule.case_sensitive {
                    text
                } else {
                    lower.as_str()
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
                // 中文场景下 lower() 可能改变字节长度，仅对字面量大小写不敏感时校正
                let (bs, be) = if !rule.case_sensitive && rule.regex.is_none() && rule.literal.is_some() {
                    map_case_insensitive_range(text, s, e)
                } else {
                    (s, e)
                };
                if bs >= be || be > text.len() || !text.is_char_boundary(bs) || !text.is_char_boundary(be) {
                    continue;
                }
                let sc = byte_to_char[bs];
                let ec = byte_to_char[be];
                if spans.iter().any(|&(a, b, _, _, _)| !(ec <= a || sc >= b)) {
                    continue; // 先匹配的规则优先，跳过重叠
                }
                spans.push((sc, ec, rule.id.clone(), rule.color.clone(), rule.background.clone()));
            }
        }

        spans.sort_by_key(|&(sc, _, _, _, _)| sc);
        spans
            .into_iter()
            .map(|(sc, ec, rule_id, color, background)| HighlightSpan {
                start_char: sc,
                end_char: ec,
                start_utf16: char_offsets[sc].1,
                end_utf16: char_offsets[ec].1,
                rule_id,
                color,
                background,
            })
            .collect()
    }
}

/// 将 lower() 字符串中的偏移映射回原文偏移（仅在大小写折叠改变字节长度时生效）
fn map_case_insensitive_range(text: &str, s: usize, e: usize) -> (usize, usize) {
    if text.to_lowercase() == text {
        return (s, e);
    }
    let mut map: Vec<(usize, usize)> = Vec::new();
    let mut lower_len = 0usize;
    for (bi, ch) in text.char_indices() {
        map.push((lower_len, bi));
        lower_len += ch.to_lowercase().map(|c| c.len_utf8()).sum::<usize>();
    }
    map.push((lower_len, text.len()));
    let bs = map.iter().rev().find(|&&(l, _)| l <= s).map(|&(_, b)| b).unwrap_or(0);
    let be = map.iter().rev().find(|&&(l, _)| l <= e).map(|&(_, b)| b).unwrap_or(text.len());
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
    }
}

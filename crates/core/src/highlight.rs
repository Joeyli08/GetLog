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
    /// 存在「大小写不敏感的字面量规则」时才需要整帧小写副本
    needs_lower: bool,
}

impl HighlightMatcher {
    pub fn new(rules: &[HighlightRule]) -> Self {
        let mut compiled = Vec::new();
        let mut needs_lower = false;
        for rule in rules
            .iter()
            .filter(|r| r.enabled && !r.keyword.trim().is_empty())
        {
            let (literal, regex) = if rule.regex {
                let pattern = if rule.case_sensitive {
                    rule.keyword.clone()
                } else {
                    format!("(?i){}", rule.keyword)
                };
                (None, Regex::new(&pattern).ok())
            } else {
                if !rule.case_sensitive {
                    needs_lower = true;
                }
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
        Self {
            rules: compiled,
            needs_lower,
        }
    }

    /// 当前文本是否需要整帧小写副本（供调用方与过滤器共享同一份结果）
    pub fn wants_lowercase(&self, _text: &str) -> bool {
        self.needs_lower && !self.rules.is_empty()
    }

    pub fn find_spans(&self, text: &str) -> Vec<HighlightSpan> {
        self.find_spans_prepared(text, None)
    }

    /// 与 `find_spans` 相同，但可复用调用方已计算好的小写文本
    pub fn find_spans_prepared(&self, text: &str, lower: Option<&str>) -> Vec<HighlightSpan> {
        if self.rules.is_empty() || text.is_empty() {
            return Vec::new();
        }

        let computed = if self.needs_lower && lower.is_none() {
            Some(text.to_lowercase())
        } else {
            None
        };
        let lower: Option<&str> = if self.needs_lower {
            lower.or(computed.as_deref())
        } else {
            None
        };
        let lower_changed = lower.is_some_and(|l| l != text);
        // 纯 ASCII 文本小写后字节偏移完全不变，无需映射表；
        // 只有非 ASCII 且大小写折叠改变了内容时才构建一次映射
        let lower_map: Option<Vec<(usize, usize)>> = if lower_changed && !text.is_ascii() {
            Some(build_lower_byte_map(text))
        } else {
            None
        };

        // 直接在迭代过程中登记候选区间，未命中时完全不构建字符索引
        let mut byte_spans: Vec<(usize, usize, &CompiledRule)> = Vec::new();
        for rule in &self.rules {
            if let Some(re) = &rule.regex {
                for m in re.find_iter(text) {
                    push_candidate(&mut byte_spans, text, rule, m.start(), m.end(), None);
                }
            } else if let Some(lit) = &rule.literal {
                if lit.is_empty() {
                    continue;
                }
                let (haystack, mapping) = if rule.case_sensitive {
                    (text, None)
                } else {
                    (lower.unwrap_or(text), lower_map.as_deref())
                };
                let mut start = 0usize;
                while let Some(pos) = haystack[start..].find(lit) {
                    let s = start + pos;
                    let e = s + lit.len();
                    push_candidate(&mut byte_spans, text, rule, s, e, mapping);
                    start = e;
                }
            }
        }

        if byte_spans.is_empty() {
            return Vec::new();
        }
        byte_spans.sort_by_key(|&(bs, _, _)| bs);

        // 纯 ASCII：字节偏移、字符偏移与 UTF-16 偏移三者完全一致
        if text.is_ascii() {
            return byte_spans
                .into_iter()
                .map(|(bs, be, rule)| HighlightSpan {
                    start_char: bs,
                    end_char: be,
                    start_utf16: bs,
                    end_utf16: be,
                    rule_id: rule.id.clone(),
                    color: rule.color.clone(),
                    background: rule.background.clone(),
                    start_byte: bs,
                    end_byte: be,
                    color_rgb: rule.color_rgb,
                    background_rgb: rule.background_rgb,
                })
                .collect();
        }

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
            spans.push(HighlightSpan {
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
            });
        }
        spans
    }
}

fn push_candidate<'a>(
    byte_spans: &mut Vec<(usize, usize, &'a CompiledRule)>,
    text: &str,
    rule: &'a CompiledRule,
    s: usize,
    e: usize,
    lower_map: Option<&[(usize, usize)]>,
) {
    let (bs, be) = match lower_map {
        Some(map) => map_lower_range(map, s, e, text.len()),
        None => (s, e),
    };
    if bs >= be || be > text.len() || !text.is_char_boundary(bs) || !text.is_char_boundary(be) {
        return;
    }
    if byte_spans.iter().any(|&(a, b, _)| !(be <= a || bs >= b)) {
        return; // 先匹配的规则优先，跳过重叠
    }
    byte_spans.push((bs, be, rule));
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

    #[test]
    fn ascii_fast_path_and_prepared_lower_match_direct() {
        let rules = vec![HighlightRule {
            id: "e".into(),
            keyword: "ERROR".into(),
            color: "#ff0000".into(),
            ..Default::default()
        }];
        let m = HighlightMatcher::new(&rules);
        let text = "abc error xyz";
        let lower = text.to_lowercase();
        let direct = m.find_spans(text);
        let prepared = m.find_spans_prepared(text, Some(&lower));
        assert_eq!(direct.len(), 1);
        assert_eq!(prepared.len(), 1);
        assert_eq!(prepared[0].start_char, 4);
        assert_eq!(prepared[0].end_char, 9);
        assert_eq!(prepared[0].start_utf16, 4);
        assert_eq!(prepared[0].start_byte, 4);
        assert!(m.wants_lowercase(text));
    }
}

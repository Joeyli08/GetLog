use crate::error::{CoreError, Result};
use crate::models::{LineEnding, TextEncoding};

/// 编码解码：UTF-8 / GBK / Latin1（纯 Rust，无系统 iconv 依赖）
pub fn decode_bytes(bytes: &[u8], encoding: TextEncoding) -> String {
    match encoding {
        TextEncoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        TextEncoding::Gbk => encoding_rs::GBK.decode(bytes).0.into_owned(),
        TextEncoding::Latin1 => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

pub fn encode_text(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Gbk => encoding_rs::GBK.encode(text).0.into_owned(),
        TextEncoding::Latin1 => encoding_rs::WINDOWS_1252.encode(text).0.into_owned(),
    }
}

/// 严格解析 HEX：允许空格/逗号/连字符/冒号分隔及 0x 前缀；非法字符整条拒绝并指明位置
pub fn parse_hex(input: &str) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut current = String::with_capacity(2);
    let mut chars = input.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        if ch.is_whitespace() || matches!(ch, ',' | '-' | ':') {
            continue;
        }
        if ch == '0' {
            if let Some(&(_, next)) = chars.peek() {
                if next == 'x' || next == 'X' {
                    chars.next();
                    continue;
                }
            }
        }
        if !ch.is_ascii_hexdigit() {
            return Err(CoreError::InvalidHex(format!(
                "第 {} 列出现非法字符 '{}'（仅支持 0-9 a-f A-F）",
                idx + 1,
                ch
            )));
        }
        current.push(ch);
        if current.len() == 2 {
            let byte = u8::from_str_radix(&current, 16).map_err(|_| {
                CoreError::InvalidHex(format!("第 {} 列附近不是完整的字节", idx + 1))
            })?;
            out.push(byte);
            current.clear();
        }
    }

    if !current.is_empty() {
        return Err(CoreError::InvalidHex("末尾存在不完整的半字节".into()));
    }
    Ok(out)
}

pub fn format_hex(bytes: &[u8], uppercase: bool) -> String {
    const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
    const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";
    let table = if uppercase { HEX_UPPER } else { HEX_LOWER };
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push(table[(b >> 4) as usize] as char);
        s.push(table[(b & 0x0f) as usize] as char);
    }
    s
}

pub fn append_line_ending(mut bytes: Vec<u8>, ending: LineEnding) -> Vec<u8> {
    bytes.extend_from_slice(ending.bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex_variants() {
        assert_eq!(parse_hex("AA01FF").unwrap(), vec![0xAA, 0x01, 0xFF]);
        assert_eq!(parse_hex("AA 01 FF").unwrap(), vec![0xAA, 0x01, 0xFF]);
        assert_eq!(parse_hex("0xAA,0x01-0xFF").unwrap(), vec![0xAA, 0x01, 0xFF]);
        assert_eq!(parse_hex("").unwrap(), Vec::<u8>::new());
        assert!(parse_hex("AA ZZ").is_err());
        assert!(parse_hex("A").is_err());
    }

    #[test]
    fn gbk_roundtrip() {
        let bytes = encode_text("你好串口", TextEncoding::Gbk);
        assert_eq!(decode_bytes(&bytes, TextEncoding::Gbk), "你好串口");
    }
}

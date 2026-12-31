//! 自动发送 / 固定指令 JSON 的导入导出与原始文件保真
//!
//! 两份列表共用简洁的 `text` / `delay` 数组格式：
//! ```json
//! [
//!     {
//!         "text": "mac\r\n",
//!         "delay": 50
//!     }
//! ]
//! ```
//! 导入时记录每个条目的原始 JSON 对象与快照：若用户未在界面上修改，导出直接返回
//! 原始文件内容；若只修改了部分字段，则仅在原始对象上替换被改动的字段，其它内容
//! （包括未知字段、字段顺序与格式）保持不动。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::autosend::{AutoSendItem, MAX_INTERVAL_MS, MIN_INTERVAL_MS};
use crate::error::{CoreError, Result};
use crate::models::{LineEnding, SendFormat};
use crate::preset::{new_id, PresetCommand};

/// 原始 JSON 中一个条目及其导入时的字段快照
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawEntry {
    /// 与界面条目对应的 id，用于判断条目是否被删除 / 新增
    pub id: String,
    /// 原始 JSON 对象（保留原始字段与字段顺序）
    pub raw: Value,
    /// 导入时界面可编辑字段的快照，用于判断是否被修改
    pub snap: BTreeMap<String, Value>,
}

/// 一份导入文件的原始内容与条目映射
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RawDoc {
    /// 原始文件文本；未修改导出时原样返回
    pub original: String,
    pub entries: Vec<RawEntry>,
    /// 若原文件是 `{ "items": [...] }` 形式，记录外层字段名
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrapper: Option<String>,
}

fn format_name(f: SendFormat) -> &'static str {
    match f {
        SendFormat::Text => "Text",
        SendFormat::Hex => "Hex",
    }
}

fn parse_format(v: Option<&Value>) -> SendFormat {
    match v {
        Some(Value::String(s)) if s.eq_ignore_ascii_case("hex") => SendFormat::Hex,
        _ => SendFormat::Text,
    }
}

fn value_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn value_bool(v: Option<&Value>) -> Option<bool> {
    match v {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::Number(n)) => n.as_i64().map(|x| x != 0),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Some(true),
            "false" | "0" | "no" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn value_string(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Null) | None => None,
        Some(other) => Some(other.to_string()),
    }
}

/// 取条目的发送内容：优先 `text`（自动发送 / 固定指令新格式），兼容旧的 `content`
fn entry_text(obj: &Map<String, Value>) -> Option<String> {
    value_string(obj.get("text")).or_else(|| value_string(obj.get("content")))
}

fn entry_title(obj: &Map<String, Value>) -> Option<String> {
    value_string(obj.get("name"))
        .or_else(|| value_string(obj.get("title")))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn split_root(value: &Value, wrap_keys: &[&str]) -> Result<(Vec<Value>, Option<String>)> {
    match value {
        Value::Array(items) => Ok((items.clone(), None)),
        Value::Object(map) => {
            for key in wrap_keys {
                if let Some(Value::Array(items)) = map.get(*key) {
                    return Ok((items.clone(), Some((*key).to_string())));
                }
            }
            Err(CoreError::Config(format!(
                "JSON 格式错误：应为对象数组，或包含 {} 数组的对象",
                wrap_keys.join(" / ")
            )))
        }
        _ => Err(CoreError::Config(
            "JSON 格式错误：应为对象数组，例如 [{\"text\": \"...\", \"delay\": 50}]".into(),
        )),
    }
}

fn to_pretty(value: &Value) -> String {
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    if value.serialize(&mut ser).is_err() {
        return "[]".into();
    }
    String::from_utf8(buf).unwrap_or_else(|_| "[]".into())
}

fn auto_snap(item: &AutoSendItem) -> BTreeMap<String, Value> {
    let mut m = BTreeMap::new();
    m.insert("name".into(), Value::String(item.name.clone()));
    m.insert("text".into(), Value::String(item.content.clone()));
    m.insert(
        "format".into(),
        Value::String(format_name(item.format).into()),
    );
    m.insert("delay".into(), Value::from(item.interval_ms));
    m.insert("repeat".into(), Value::from(item.repeat));
    m.insert("enabled".into(), Value::Bool(item.enabled));
    m
}

fn preset_snap(item: &PresetCommand) -> BTreeMap<String, Value> {
    let mut m = BTreeMap::new();
    m.insert("name".into(), Value::String(item.title.clone()));
    m.insert("text".into(), Value::String(item.content.clone()));
    m.insert(
        "format".into(),
        Value::String(format_name(item.format).into()),
    );
    m
}

/// 解析自动发送 JSON（支持 `delay` / `interval_ms`），同时返回原始文件映射
pub fn parse_auto_send_with_raw(
    data: &str,
    default_interval_ms: u64,
) -> Result<(Vec<AutoSendItem>, RawDoc)> {
    let cleaned = data.trim_start_matches('\u{feff}').trim();
    if cleaned.is_empty() {
        return Err(CoreError::Config("JSON 内容为空".into()));
    }
    let value: Value = serde_json::from_str(cleaned)
        .map_err(|e| CoreError::Config(format!("send_list.json 解析失败: {}", e)))?;
    let (array, wrapper) = split_root(&value, &["items", "list"])?;
    let fallback = default_interval_ms.clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS);
    let mut items = Vec::new();
    let mut entries = Vec::new();
    for (idx, entry) in array.iter().enumerate() {
        let Some(obj) = entry.as_object() else {
            return Err(CoreError::Config(format!(
                "send_list.json 第 {} 项不是对象",
                idx + 1
            )));
        };
        let Some(text) = entry_text(obj) else {
            return Err(CoreError::Config(format!(
                "send_list.json 第 {} 项缺少 text 字段",
                idx + 1
            )));
        };
        if text.is_empty() {
            continue;
        }
        // 导入数据未提供名称时保持为空，不再用指令内容充当名称
        let name = entry_title(obj).unwrap_or_default();
        let interval = obj
            .get("delay")
            .or_else(|| obj.get("interval_ms"))
            .and_then(value_u64)
            .map(|v| v.clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS))
            .unwrap_or(fallback);
        let repeat = obj.get("repeat").and_then(value_u64).unwrap_or(0) as u32;
        let enabled = value_bool(obj.get("enabled")).unwrap_or(true);
        let id = new_id();
        let item = AutoSendItem {
            id: id.clone(),
            name,
            content: text,
            format: parse_format(obj.get("format")),
            line_ending: Some(LineEnding::None),
            interval_ms: interval,
            repeat,
            enabled,
            order: items.len() as i32,
        };
        let snap = auto_snap(&item);
        items.push(item);
        entries.push(RawEntry {
            id,
            raw: entry.clone(),
            snap,
        });
    }
    Ok((
        items,
        RawDoc {
            original: data.to_string(),
            entries,
            wrapper,
        },
    ))
}

/// 解析固定指令 JSON（兼容自动发送的 `text`/`delay` 格式与旧版 `content` 格式）
pub fn parse_presets_with_raw(data: &str) -> Result<(Vec<PresetCommand>, RawDoc)> {
    let cleaned = data.trim_start_matches('\u{feff}').trim();
    if cleaned.is_empty() {
        return Err(CoreError::Config("JSON 内容为空".into()));
    }
    let value: Value = serde_json::from_str(cleaned)
        .map_err(|e| CoreError::Config(format!("固定指令解析失败：{}", e)))?;
    let (array, wrapper) = split_root(&value, &["presets", "items", "list"])?;
    let mut items = Vec::new();
    let mut entries = Vec::new();
    for (idx, entry) in array.iter().enumerate() {
        let Some(obj) = entry.as_object() else {
            return Err(CoreError::Config(format!(
                "固定指令第 {} 项不是对象",
                idx + 1
            )));
        };
        let Some(text) = entry_text(obj) else {
            return Err(CoreError::Config(format!(
                "固定指令第 {} 项缺少 text 字段",
                idx + 1
            )));
        };
        if text.is_empty() {
            continue;
        }
        // 导入数据未提供名称时保持为空，不再用指令内容充当名称
        let title = entry_title(obj).unwrap_or_default();
        let delay = obj
            .get("delay")
            .or_else(|| obj.get("delay_ms"))
            .and_then(value_u64)
            .unwrap_or(0);
        let id = new_id();
        let item = PresetCommand {
            id: id.clone(),
            title,
            description: value_string(obj.get("description")).unwrap_or_default(),
            content: text,
            delay_ms: delay,
            format: parse_format(obj.get("format")),
            line_ending: Some(LineEnding::None),
            pinned: value_bool(obj.get("pinned")).unwrap_or(true),
            group: String::new(),
            enabled: value_bool(obj.get("enabled")).unwrap_or(true),
            shortcut: value_string(obj.get("shortcut")),
            order: items.len() as i32,
        };
        let snap = preset_snap(&item);
        items.push(item);
        entries.push(RawEntry {
            id,
            raw: entry.clone(),
            snap,
        });
    }
    Ok((
        items,
        RawDoc {
            original: data.to_string(),
            entries,
            wrapper,
        },
    ))
}

fn raw_text_key(obj: &Map<String, Value>) -> &'static str {
    if obj.contains_key("text") || !obj.contains_key("content") {
        "text"
    } else {
        "content"
    }
}

fn raw_name_key(obj: &Map<String, Value>) -> &'static str {
    if obj.contains_key("name") || !obj.contains_key("title") {
        "name"
    } else {
        "title"
    }
}

fn raw_delay_key(obj: &Map<String, Value>) -> &'static str {
    if obj.contains_key("delay") || !obj.contains_key("interval_ms") {
        "delay"
    } else {
        "interval_ms"
    }
}

/// 将当前字段中相对快照发生变化的字段写回原始对象，未变化的字段与未知字段保持原样
fn patch_object(
    obj: &mut Map<String, Value>,
    snap: &BTreeMap<String, Value>,
    cur: &BTreeMap<String, Value>,
    auto: bool,
) {
    for (field, cur_val) in cur {
        if snap.get(field) == Some(cur_val) {
            continue;
        }
        let key = match field.as_str() {
            "text" => raw_text_key(obj),
            "name" => raw_name_key(obj),
            "delay" if auto => raw_delay_key(obj),
            "delay" => "delay",
            other => other,
        };
        obj.insert(key.to_string(), cur_val.clone());
    }
}

fn fresh_auto(item: &AutoSendItem) -> Value {
    let mut obj = Map::new();
    obj.insert("text".into(), Value::String(item.content.clone()));
    obj.insert("delay".into(), Value::from(item.interval_ms));
    if item.format == SendFormat::Hex {
        obj.insert("format".into(), Value::String("Hex".into()));
    }
    Value::Object(obj)
}

fn fresh_preset(item: &PresetCommand) -> Value {
    let mut obj = Map::new();
    if !item.title.is_empty() {
        obj.insert("name".into(), Value::String(item.title.clone()));
    }
    obj.insert("text".into(), Value::String(item.content.clone()));
    obj.insert(
        "format".into(),
        Value::String(format_name(item.format).into()),
    );
    obj.insert("delay".into(), Value::from(0u64));
    Value::Object(obj)
}

fn wrap_array(array: Vec<Value>, wrapper: &Option<String>) -> Value {
    match wrapper {
        Some(key) => {
            let mut map = Map::new();
            map.insert(key.clone(), Value::Array(array));
            Value::Object(map)
        }
        None => Value::Array(array),
    }
}

/// 导出自定义自动发送列表，同时尽量保持导入文件的原始内容
pub fn render_auto_send_preserving(items: &[AutoSendItem], raw: Option<&RawDoc>) -> String {
    if let Some(doc) = raw {
        let clean = doc.entries.len() == items.len()
            && doc
                .entries
                .iter()
                .zip(items.iter())
                .all(|(e, it)| e.id == it.id && e.snap == auto_snap(it));
        if clean {
            return doc.original.clone();
        }
        let mut arr = Vec::with_capacity(items.len());
        for it in items {
            match doc.entries.iter().find(|e| e.id == it.id) {
                Some(entry) => {
                    let cur = auto_snap(it);
                    if cur == entry.snap {
                        arr.push(entry.raw.clone());
                    } else {
                        let mut obj = match &entry.raw {
                            Value::Object(m) => m.clone(),
                            _ => Map::new(),
                        };
                        patch_object(&mut obj, &entry.snap, &cur, true);
                        arr.push(Value::Object(obj));
                    }
                }
                None => arr.push(fresh_auto(it)),
            }
        }
        return to_pretty(&wrap_array(arr, &doc.wrapper));
    }
    let arr: Vec<Value> = items.iter().map(fresh_auto).collect();
    to_pretty(&Value::Array(arr))
}

/// 导出固定指令列表，同时尽量保持导入文件的原始内容
pub fn render_preset_preserving(items: &[PresetCommand], raw: Option<&RawDoc>) -> String {
    if let Some(doc) = raw {
        let clean = doc.entries.len() == items.len()
            && doc
                .entries
                .iter()
                .zip(items.iter())
                .all(|(e, it)| e.id == it.id && e.snap == preset_snap(it));
        if clean {
            return doc.original.clone();
        }
        let mut arr = Vec::with_capacity(items.len());
        for it in items {
            match doc.entries.iter().find(|e| e.id == it.id) {
                Some(entry) => {
                    let cur = preset_snap(it);
                    if cur == entry.snap {
                        arr.push(entry.raw.clone());
                    } else {
                        let mut obj = match &entry.raw {
                            Value::Object(m) => m.clone(),
                            _ => Map::new(),
                        };
                        patch_object(&mut obj, &entry.snap, &cur, false);
                        arr.push(Value::Object(obj));
                    }
                }
                None => arr.push(fresh_preset(it)),
            }
        }
        return to_pretty(&wrap_array(arr, &doc.wrapper));
    }
    let arr: Vec<Value> = items.iter().map(fresh_preset).collect();
    to_pretty(&Value::Array(arr))
}

pub fn parse_auto_send(data: &str, default_interval_ms: u64) -> Result<Vec<AutoSendItem>> {
    parse_auto_send_with_raw(data, default_interval_ms).map(|(items, _)| items)
}

pub fn render_auto_send(items: &[AutoSendItem]) -> String {
    render_auto_send_preserving(items, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTO_SAMPLE: &str = r#"[
    {
        "text": "mac\r\n",
        "delay": 50
    },
    {
        "text": "AT+BLESCANENABLE=0\r\n",
        "delay": 120
    }
]"#;

    #[test]
    fn auto_parse_delay_and_export_same_shape() {
        let (items, raw) = parse_auto_send_with_raw(AUTO_SAMPLE, 1000).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].interval_ms, 50);
        assert_eq!(items[1].interval_ms, 120);
        assert_eq!(items[0].content, "mac\r\n");
        // 未修改导出应逐字节还原原文件
        assert_eq!(render_auto_send_preserving(&items, Some(&raw)), AUTO_SAMPLE);
        // 全新导出为 text + delay 的 4 空格缩进格式
        let fresh = render_auto_send(&items);
        assert!(fresh.contains("\"text\": \"mac\\r\\n\""));
        assert!(fresh.contains("\"delay\": 50"));
        let reparsed = parse_auto_send(&fresh, 1000).unwrap();
        assert_eq!(reparsed[0].interval_ms, 50);
        assert_eq!(reparsed[1].interval_ms, 120);
    }

    #[test]
    fn auto_modify_patches_only_changed_field() {
        let raw_text = r#"[
    {
        "text": "mac\r\n",
        "delay": 50,
        "extra": "keep-me"
    },
    {
        "text": "AT+RST\r\n",
        "delay": 80
    }
]"#;
        let (mut items, raw) = parse_auto_send_with_raw(raw_text, 1000).unwrap();
        items[0].content = "mac2\r\n".into();
        let out = render_auto_send_preserving(&items, Some(&raw));
        let value: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(value[0]["text"], "mac2\r\n");
        assert_eq!(value[0]["delay"], 50);
        assert_eq!(value[0]["extra"], "keep-me");
        assert_eq!(value[1]["text"], "AT+RST\r\n");
        assert_eq!(value[1]["delay"], 80);
    }

    #[test]
    fn preset_imports_auto_format_and_ignores_delay() {
        let (presets, raw) = parse_presets_with_raw(AUTO_SAMPLE).unwrap();
        assert_eq!(presets.len(), 2);
        assert_eq!(presets[0].content, "mac\r\n");
        assert_eq!(presets[0].title, "");
        assert_eq!(render_preset_preserving(&presets, Some(&raw)), AUTO_SAMPLE);
        let fresh = render_preset_preserving(&presets, None);
        let value: Value = serde_json::from_str(&fresh).unwrap();
        assert_eq!(value[0]["text"], "mac\r\n");
        assert!(value[0].get("name").is_none());
        assert!(value[0].get("content").is_none());
        assert!(value[0].get("group").is_none());
        assert_eq!(value[0]["delay"], 0);
    }

    #[test]
    fn preset_modify_keeps_other_raw_entries() {
        let raw_text = r#"[
    {
        "content": "AT\r\n",
        "delay_ms": 30,
        "group": "old",
        "custom": 7
    }
]"#;
        let (mut presets, raw) = parse_presets_with_raw(raw_text).unwrap();
        assert_eq!(presets[0].content, "AT\r\n");
        presets[0].content = "AT+GMR\r\n".into();
        let out = render_preset_preserving(&presets, Some(&raw));
        let value: Value = serde_json::from_str(&out).unwrap();
        // 原始字段是 content，则只更新 content，未知字段和 group 原样保留
        assert_eq!(value[0]["content"], "AT+GMR\r\n");
        assert_eq!(value[0]["delay_ms"], 30);
        assert_eq!(value[0]["group"], "old");
        assert_eq!(value[0]["custom"], 7);
    }
}

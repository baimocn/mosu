//! Multi-format CLI output renderer supporting `json`, `jsonl`, `table`, `csv`, and `markdown`.
//!
//! - `json` / `jsonl`: machine-readable English field names for scripts and AI pipelines.
//! - `table` / `markdown` / `csv`: crisp, CJK-width-aware tabular rendering for humans.

use clap::ValueEnum;
use mosu_model::Result;
use serde::Serialize;
use serde_json::{Map, Value};

/// Supported CLI output formats (`--format`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum OutputFormat {
    /// Pretty-printed JSON with English keys.
    Json,
    /// Newline-delimited compact JSON (one record per line).
    Jsonl,
    /// Aligned Unicode/ASCII table for terminal readability.
    #[default]
    Table,
    /// RFC 4180 CSV with header row.
    Csv,
    /// GitHub-flavored Markdown table.
    Markdown,
}

/// Serializes any [`Serialize`] value and renders it in `format`.
pub fn render_serializable<T: Serialize>(value: &T, format: OutputFormat) -> Result<String> {
    let val = serde_json::to_value(value)?;
    Ok(render_value(&val, format))
}

/// Renders an arbitrary JSON [`Value`] in `format`.
#[must_use]
pub fn render_value(value: &Value, format: OutputFormat) -> String {
    match format {
        OutputFormat::Json => {
            serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
        }
        OutputFormat::Jsonl => render_jsonl_value(value),
        OutputFormat::Table | OutputFormat::Csv | OutputFormat::Markdown => {
            let (columns, rows) = value_to_table(value);
            render_rows(&columns, &rows, format)
        }
    }
}

/// Renders explicit tabular `(columns, rows)` in any of the 5 formats.
#[must_use]
pub fn render_rows(columns: &[String], rows: &[Vec<Value>], format: OutputFormat) -> String {
    match format {
        OutputFormat::Json => {
            let objects = rows_to_objects(columns, rows);
            serde_json::to_string_pretty(&objects).unwrap_or_else(|_| "[]".to_string())
        }
        OutputFormat::Jsonl => {
            let objects = rows_to_objects(columns, rows);
            objects
                .iter()
                .map(|obj| serde_json::to_string(obj).unwrap_or_else(|_| "{}".to_string()))
                .collect::<Vec<_>>()
                .join("\n")
        }
        OutputFormat::Table => render_table(columns, rows),
        OutputFormat::Csv => render_csv(columns, rows),
        OutputFormat::Markdown => render_markdown(columns, rows),
    }
}

fn render_jsonl_value(value: &Value) -> String {
    match value {
        Value::Array(items) => items
            .iter()
            .map(|item| serde_json::to_string(item).unwrap_or_else(|_| item.to_string()))
            .collect::<Vec<_>>()
            .join("\n"),
        other => serde_json::to_string(other).unwrap_or_else(|_| other.to_string()),
    }
}

fn rows_to_objects(columns: &[String], rows: &[Vec<Value>]) -> Vec<Value> {
    rows.iter()
        .map(|row| {
            let mut map = Map::with_capacity(columns.len());
            for (idx, col) in columns.iter().enumerate() {
                let cell = row.get(idx).cloned().unwrap_or(Value::Null);
                map.insert(col.clone(), cell);
            }
            Value::Object(map)
        })
        .collect()
}

fn value_to_table(value: &Value) -> (Vec<String>, Vec<Vec<Value>>) {
    match value {
        Value::Array(items) => {
            if items.is_empty() {
                return (vec!["result".to_string()], Vec::new());
            }
            if items.iter().all(Value::is_object) {
                let mut columns: Vec<String> = Vec::new();
                for item in items {
                    if let Value::Object(map) = item {
                        for key in map.keys() {
                            if !columns.iter().any(|c| c == key) {
                                columns.push(key.clone());
                            }
                        }
                    }
                }
                let rows = items
                    .iter()
                    .map(|item| {
                        let map = item.as_object();
                        columns
                            .iter()
                            .map(|col| {
                                map.and_then(|m| m.get(col))
                                    .cloned()
                                    .unwrap_or(Value::Null)
                            })
                            .collect()
                    })
                    .collect();
                (columns, rows)
            } else {
                let rows = items.iter().map(|item| vec![item.clone()]).collect();
                (vec!["value".to_string()], rows)
            }
        }
        Value::Object(map) => {
            let rows = map
                .iter()
                .map(|(k, v)| vec![Value::String(k.clone()), v.clone()])
                .collect();
            (vec!["key".to_string(), "value".to_string()], rows)
        }
        scalar => (vec!["value".to_string()], vec![vec![scalar.clone()]]),
    }
}

fn cell_to_string(val: &Value) -> String {
    match val {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(val).unwrap_or_else(|_| val.to_string())
        }
    }
}

fn single_line(s: &str) -> String {
    s.replace("\r\n", " ").replace(['\n', '\r'], " ")
}

/// Computes approximate terminal display width (CJK wide characters = 2, ASCII = 1).
fn display_width(s: &str) -> usize {
    s.chars().map(char_display_width).sum()
}

fn char_display_width(c: char) -> usize {
    let cp = c as u32;
    if c.is_control() {
        return 0;
    }
    let is_wide = matches!(
        cp,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    );
    if is_wide { 2 } else { 1 }
}

fn pad_right(s: &str, target_width: usize) -> String {
    let w = display_width(s);
    if w >= target_width {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(target_width - w))
    }
}

fn render_table(columns: &[String], rows: &[Vec<Value>]) -> String {
    if columns.is_empty() {
        return "(empty)".to_string();
    }
    if rows.is_empty() {
        let header = columns.join(" | ");
        return format!("{header}\n(0 rows)");
    }

    let formatted_rows: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            (0..columns.len())
                .map(|i| single_line(&cell_to_string(row.get(i).unwrap_or(&Value::Null))))
                .collect()
        })
        .collect();

    let mut widths: Vec<usize> = columns.iter().map(|c| display_width(c)).collect();
    for row in &formatted_rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(display_width(cell));
        }
    }

    let mut lines = Vec::with_capacity(formatted_rows.len() + 2);
    let header_line = columns
        .iter()
        .enumerate()
        .map(|(i, col)| pad_right(col, widths[i]))
        .collect::<Vec<_>>()
        .join(" | ");
    let sep_line = widths
        .iter()
        .map(|&w| "-".repeat(w.max(1)))
        .collect::<Vec<_>>()
        .join("-+-");
    lines.push(header_line);
    lines.push(sep_line);

    for row in &formatted_rows {
        let line = row
            .iter()
            .enumerate()
            .map(|(i, cell)| pad_right(cell, widths[i]))
            .collect::<Vec<_>>()
            .join(" | ");
        lines.push(line);
    }

    lines.join("\n")
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

fn render_csv(columns: &[String], rows: &[Vec<Value>]) -> String {
    let mut lines = Vec::with_capacity(rows.len() + 1);
    lines.push(
        columns
            .iter()
            .map(|c| csv_escape(c))
            .collect::<Vec<_>>()
            .join(","),
    );
    for row in rows {
        let line = (0..columns.len())
            .map(|i| csv_escape(&cell_to_string(row.get(i).unwrap_or(&Value::Null))))
            .collect::<Vec<_>>()
            .join(",");
        lines.push(line);
    }
    lines.join("\n")
}

fn md_escape(field: &str) -> String {
    single_line(field).replace('|', "\\|")
}

fn render_markdown(columns: &[String], rows: &[Vec<Value>]) -> String {
    if columns.is_empty() {
        return String::new();
    }
    let mut lines = Vec::with_capacity(rows.len() + 2);
    let header = format!(
        "| {} |",
        columns
            .iter()
            .map(|c| md_escape(c))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    let sep = format!(
        "| {} |",
        columns.iter().map(|_| "---").collect::<Vec<_>>().join(" | ")
    );
    lines.push(header);
    lines.push(sep);

    for row in rows {
        let cells = (0..columns.len())
            .map(|i| md_escape(&cell_to_string(row.get(i).unwrap_or(&Value::Null))))
            .collect::<Vec<_>>()
            .join(" | ");
        lines.push(format!("| {cells} |"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sample_records() -> Value {
        json!([
            { "id": "wx_1", "sender": "爱丽丝", "content": "你好, \"Rust\" | 世界" },
            { "id": "qq_2", "sender": "Bob", "content": "cargo test ok" }
        ])
    }

    #[test]
    fn test_render_json_format() {
        let rendered = render_value(&sample_records(), OutputFormat::Json);
        let parsed: Value = serde_json::from_str(&rendered).expect("valid json");
        assert_eq!(parsed.as_array().unwrap().len(), 2);
        assert_eq!(parsed[0]["id"], "wx_1");
        assert_eq!(parsed[1]["sender"], "Bob");
    }

    #[test]
    fn test_render_jsonl_format() {
        let rendered = render_value(&sample_records(), OutputFormat::Jsonl);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 2);
        let first: Value = serde_json::from_str(lines[0]).expect("line 1 json");
        let second: Value = serde_json::from_str(lines[1]).expect("line 2 json");
        assert_eq!(first["id"], "wx_1");
        assert_eq!(second["id"], "qq_2");
    }

    #[test]
    fn test_render_table_format() {
        let rendered = render_value(&sample_records(), OutputFormat::Table);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].contains("id"));
        assert!(lines[0].contains("sender"));
        assert!(lines[0].contains("content"));
        assert!(lines[1].contains("-+-"));
        assert!(lines[2].contains("爱丽丝"));
        assert!(lines[3].contains("cargo test ok"));
    }

    #[test]
    fn test_render_csv_format_with_rfc4180_escaping() {
        let rendered = render_value(&sample_records(), OutputFormat::Csv);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("content"));
        assert!(lines[0].contains("id"));
        assert!(lines[0].contains("sender"));
        assert!(lines[1].contains("\"你好, \"\"Rust\"\" | 世界\""));
        assert!(lines[2].contains("cargo test ok"));
    }

    #[test]
    fn test_render_markdown_format_with_pipe_escaping() {
        let rendered = render_value(&sample_records(), OutputFormat::Markdown);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("| "));
        assert!(lines[1].contains("---"));
        assert!(lines[2].contains("你好, \"Rust\" \\| 世界"));
        assert!(lines[3].contains("cargo test ok"));
    }

    #[test]
    fn test_render_rows_across_all_five_formats() {
        let cols = vec!["source".to_string(), "count".to_string()];
        let rows = vec![
            vec![json!("wechat"), json!(12)],
            vec![json!("qqnt"), json!(5)],
        ];

        let json_out = render_rows(&cols, &rows, OutputFormat::Json);
        let parsed: Value = serde_json::from_str(&json_out).unwrap();
        assert_eq!(parsed[0]["source"], "wechat");
        assert_eq!(parsed[0]["count"], 12);

        let jsonl_out = render_rows(&cols, &rows, OutputFormat::Jsonl);
        assert_eq!(jsonl_out.lines().count(), 2);

        let table_out = render_rows(&cols, &rows, OutputFormat::Table);
        assert!(table_out.contains("source | count"));
        assert!(table_out.contains("wechat | 12"));

        let csv_out = render_rows(&cols, &rows, OutputFormat::Csv);
        assert_eq!(csv_out, "source,count\nwechat,12\nqqnt,5");

        let md_out = render_rows(&cols, &rows, OutputFormat::Markdown);
        assert!(md_out.contains("| source | count |"));
        assert!(md_out.contains("| --- | --- |"));
        assert!(md_out.contains("| wechat | 12 |"));
    }
}

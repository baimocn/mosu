//! A self-contained, scalable journal page. Only the visible editor content
//! is exported. The message timeline, account IDs and media paths stay out.
use std::fmt::Write;

fn xml(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{fffe}' | '\u{ffff}'))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn journal(date: &str, note: &str) -> Result<String, String> {
    if note.trim().is_empty() {
        return Err("请先写下正文再导出图片。".into());
    }
    let mut lines = Vec::new();
    for paragraph in note.trim().lines() {
        let mut width = 0;
        let mut line = String::new();
        for ch in paragraph.chars() {
            let ch = if ch == '\t' { ' ' } else { ch };
            let units = if ch.is_ascii() { 1 } else { 2 };
            if width + units > 48 {
                lines.push(std::mem::take(&mut line));
                width = 0;
            }
            line.push(ch);
            width += units;
        }
        lines.push(line);
    }
    if lines.len() > 250 {
        return Err("正文超过 250 行排版高度，请改用 Markdown 保存全文。".into());
    }
    let bottom = 270 + lines.len().max(4) * 50;
    let height = bottom + 94;
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="960" height="{height}" viewBox="0 0 960 {height}">
<rect width="960" height="{height}" fill="#faf8ef"/>
<path stroke="#183e34" stroke-width="12" d="M0 6H960"/>
<g fill="#183e34" font-family="Noto Serif CJK SC,serif">
<text x="76" y="125" font-size="52">{}</text>
<text x="882" y="122" text-anchor="end" font-size="25">墨溯日记</text>
<path stroke="#acc4b6" d="M76 164H884 M76 {bottom}H884"/>
<g font-size="28" xml:space="preserve">"##,
        xml(date)
    );
    for (i, line) in lines.iter().enumerate() {
        let _ = writeln!(
            out,
            r#"<text x="76" y="{}">{}</text>"#,
            232 + 50 * i,
            xml(line)
        );
    }
    out.push_str("</g></g></svg>");
    Ok(out)
}

#[test]
fn poster_keeps_escaped_text_and_never_embeds_markup() {
    let doc = journal("2026-12-20", "周末\n</text><script>a&b</script>").unwrap();
    assert!(doc.contains("周末") && doc.contains("&lt;script&gt;a&amp;b"));
    assert!(!doc.contains("<script>"));
    assert!(doc.ends_with("</svg>"));
    assert!(journal("2026-12-20", &"哦".repeat(6200)).is_err());
    assert!(journal("2026-12-20", " ").is_err());
}

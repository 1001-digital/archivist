//! Text is inert in the native file inspector. Only an explicit playback action runs HTML.
use crate::{
    kubo::{File, Node},
    viewer,
};
use anyhow::Result;

pub struct TextPreview {
    pub original: String,
    formatted: Option<String>,
    pages: Vec<usize>,
    pub page: usize,
}

impl TextPreview {
    pub fn new(original: String, json: bool) -> Self {
        // Keep the original for copying. Format only small documents, and keep large
        // embedded data URIs from turning a single frame into megabytes of text layout.
        let formatted = if json && original.len() <= 64 * 1024 {
            pretty_json(original.trim_start_matches('\u{feff}'))
        } else {
            None
        };
        let text = formatted.as_ref().unwrap_or(&original);
        let mut pages = vec![0];
        let mut start = 0;
        while text.len() - start > 16 * 1024 {
            let end = text.floor_char_boundary(start + 16 * 1024);
            start = text[start..end]
                .rfind('\n')
                .filter(|&n| n >= 8192)
                .map_or(end, |n| start + n + 1);
            pages.push(start);
        }
        Self {
            original,
            formatted,
            pages,
            page: 0,
        }
    }
    pub fn count(&self) -> usize {
        self.pages.len()
    }
    pub fn visible(&self) -> &str {
        let text = self.formatted.as_ref().unwrap_or(&self.original);
        let end = self.pages.get(self.page + 1).copied().unwrap_or(text.len());
        &text[self.pages[self.page]..end]
    }
}

// Change whitespace only. Parsing into Value would reorder keys and round large token IDs.
fn pretty_json(text: &str) -> Option<String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;
    let mut formatted = String::new();
    let mut depth = 0usize;
    let (mut string, mut escaped) = (false, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if string {
            formatted.push(c);
            if !escaped && c == '"' {
                string = false;
            }
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '"' => {
                string = true;
                formatted.push(c);
            }
            '{' | '[' => {
                formatted.push(c);
                while chars.peek().is_some_and(char::is_ascii_whitespace) {
                    chars.next();
                }
                if matches!(chars.peek(), Some('}' | ']')) {
                    formatted.push(chars.next()?);
                    continue;
                }
                depth += 1;
                if depth > 64 {
                    return None;
                }
                formatted.push('\n');
                formatted.extend(std::iter::repeat_n(' ', depth * 2));
            }
            '}' | ']' => {
                depth = depth.checked_sub(1)?;
                formatted.push('\n');
                formatted.extend(std::iter::repeat_n(' ', depth * 2));
                formatted.push(c);
            }
            ',' => {
                formatted.push_str(",\n");
                formatted.extend(std::iter::repeat_n(' ', depth * 2));
            }
            ':' => formatted.push_str(": "),
            c if c.is_ascii_whitespace() => {}
            _ => formatted.push(c),
        }
    }
    Some(formatted)
}

pub fn inspect(node: &Node, file: &mut File) -> Result<Option<TextPreview>> {
    let kind = node.file_type(file)?;
    file.mime = Some(kind.to_owned());
    if !matches!(kind, "application/json" | "text/html") || file.size > 8 << 20 {
        return Ok(None);
    }
    let bytes = node.read(
        "cat",
        &[("arg", &file.cid), ("offline", "true")],
        8 << 20,
        12,
    )?;
    Ok(Some(TextPreview::new(
        String::from_utf8(bytes)?,
        kind == "application/json",
    )))
}

#[derive(Default)]
pub struct Playback {
    pub viewer: Option<viewer::Viewer>,
    pub error: String,
    /// Permission for this medium, independent of observed activity.
    pub network: bool,
    /// Whether this animation has attempted an external HTTPS request.
    pub requested_https: bool,
    pub request: std::sync::Arc<()>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_stays_text_and_preserves_numbers_escapes_and_original_bytes() {
        let raw = r#"{"tokenId":123456789012345678901234567890,"description":"<script>alert(1)</script>,\"{}","attributes":[{},[ ]],"thumb":"<svg/>"}"#;
        assert_eq!(
            viewer::mime("index.html", raw.as_bytes()),
            "application/json"
        );
        let p = TextPreview::new(raw.into(), true);
        assert!(
            p.visible()
                .starts_with("{\n  \"tokenId\": 123456789012345678901234567890,")
        );
        assert!(p.visible().contains(r#"<script>alert(1)</script>,\"{}"#));
        assert_eq!(p.original, raw);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(p.visible()).unwrap(),
            serde_json::from_str::<serde_json::Value>(raw).unwrap()
        );
    }
    #[test]
    fn source_pages_preserve_unicode_and_html() {
        let raw = format!("<html>\n{}\n</html>", "🟠xy".repeat(9000));
        let mut p = TextPreview::new(raw.clone(), false);
        assert!(p.count() > 1);
        let mut all = String::new();
        for n in 0..p.count() {
            p.page = n;
            all.push_str(p.visible());
        }
        assert_eq!(all, raw);
    }
}

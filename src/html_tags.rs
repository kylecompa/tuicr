//! Minimal HTML tag reading for markdown bodies: tag names, attribute
//! values and `<img>` sources. Not an HTML parser: it reads tags one at a
//! time and never builds a tree.

/// Lower-cased tag name with a leading `/` for closing tags (`</b>` → `/b`).
pub(crate) fn tag_name(tag: &str) -> String {
    let inner = tag.trim_start_matches('<').trim_end_matches('>');
    let (slash, inner) = match inner.strip_prefix('/') {
        Some(rest) => ("/", rest),
        None => ("", inner),
    };
    let name: String = inner
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    let self_closing = if name.eq_ignore_ascii_case("br") && inner.trim_end().ends_with('/') {
        "/"
    } else {
        ""
    };
    format!("{slash}{}{self_closing}", name.to_ascii_lowercase())
}

/// Value of attribute `name` in an HTML start tag (quoted with `"` or `'`).
pub(crate) fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let before = lower[..at].chars().next_back();
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = tag[at + name.len()..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let quote = rest.chars().next()?;
        if quote == '"' || quote == '\'' {
            let value = &rest[1..];
            return value.find(quote).map(|end| value[..end].to_string());
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(rest.len());
        return Some(rest[..end].trim_end_matches('/').to_string());
    }
    None
}

/// The `src` of every `<img>` in `html`, in document order, with `&amp;`
/// decoded. Images whose `class` contains `emoji` are skipped: GitHub renders
/// some emoji as images that the markdown source never had.
pub(crate) fn img_srcs(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        let tail = &rest[open..];
        if let Some(after) = tail.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |end| &after[end + 3..]);
            continue;
        }
        let Some(close) = tail.find('>') else {
            break;
        };
        let tag = &tail[..=close];
        if tag_name(tag) == "img"
            && !attribute(tag, "class").is_some_and(|class| class.contains("emoji"))
            && let Some(src) = attribute(tag, "src")
        {
            out.push(src.replace("&amp;", "&"));
        }
        rest = &tail[close + 1..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_tag_names_and_attributes() {
        assert_eq!(tag_name("<IMG src=x>"), "img");
        assert_eq!(tag_name("</details>"), "/details");
        assert_eq!(tag_name("<br/>"), "br/");
        let tag = r#"<img width=300 alt='Diff view' src="https://x/s.png">"#;
        assert_eq!(attribute(tag, "alt").as_deref(), Some("Diff view"));
        assert_eq!(attribute(tag, "src").as_deref(), Some("https://x/s.png"));
        assert_eq!(attribute(tag, "width").as_deref(), Some("300"));
        assert_eq!(
            attribute(r#"<img data-src="a" src="b">"#, "src").as_deref(),
            Some("b")
        );
    }

    #[test]
    fn should_list_img_sources_without_emoji() {
        let html = r#"<p><a href="x"><img src="https://p/a.png?jwt=1&amp;v=2" alt="a"></a></p>
<img class="emoji" src="https://e/tada.png"><!-- <img src="https://hidden"> --><img alt=b src='https://p/b.png'>"#;
        assert_eq!(
            img_srcs(html),
            vec!["https://p/a.png?jwt=1&v=2", "https://p/b.png"]
        );
    }
}

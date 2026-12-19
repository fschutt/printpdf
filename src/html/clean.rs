//! Removes the elements that cannot be drawn from HTML text, before it is parsed.
//!
//! The parse that follows is strict XML, so the content of a `<script>` (which may hold `<` and
//! `&`) has to go before it. The scan reads tags as tags:
//!
//! - Element names are compared without regard to case, and only as whole names (`<scripts>`
//!   stays).
//! - A `>` inside a quoted attribute value does not end the tag.
//! - Comments and CDATA sections are copied as they are.
//! - `script` and the other elements with content are removed up to their end tag, nested ones
//!   included. Void elements (`source`, `track`, `embed`, `param`) are removed as one tag.

/// Elements removed with their content.
const WITH_CONTENT: &[&str] = &[
    "script", "noscript", "iframe", "canvas", "audio", "video", "object", "picture",
];
/// Elements that have no content: only the tag is removed.
const VOID: &[&str] = &["source", "track", "embed", "param"];
/// Elements whose content is text up to the end tag, not markup.
const RAW_TEXT: &[&str] = &["script", "noscript", "iframe"];

/// A tag at the start of `text` (which starts with `<`): whether it is an end tag, its name in
/// lower case, and its length, or `None` if `text` starts no tag.
fn tag_at(text: &str) -> Option<(bool, String, usize)> {
    let after = text.get(1..)?;
    let (end, after) = match after.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, after),
    };
    let name_len = after
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')))
        .unwrap_or(after.len());
    let name = after.get(..name_len)?;
    let ends_name = |c: char| c.is_ascii_whitespace() || c == '/' || c == '>';
    let rest = after.get(name_len..).unwrap_or("");
    if !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || !(rest.is_empty() || rest.starts_with(ends_name))
    {
        return None;
    }
    // The tag ends at the first `>` outside of a quoted value. A `<` outside of a quoted value
    // ends the scan: no tag can contain it, so the scans stay short.
    let mut quote: Option<char> = None;
    for (i, c) in text.char_indices().skip(1) {
        match (quote, c) {
            (None, '<') => return None,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some((end, name.to_ascii_lowercase(), i.saturating_add(1))),
            _ => {}
        }
    }
    None
}

/// The position after the end tag that closes the element `name`, opened just before `text`.
fn end_of_element(text: &str, name: &str) -> Option<usize> {
    let raw = RAW_TEXT.contains(&name);
    let mut depth = 1usize;
    let mut pos = 0usize;
    while let Some(lt) = text.get(pos..).and_then(|r| r.find('<')) {
        let at = pos.saturating_add(lt);
        let rest = text.get(at..).unwrap_or("");
        if !raw && rest.starts_with("<!--") {
            pos = rest
                .find("-->")
                .map_or(text.len(), |e| at.saturating_add(e).saturating_add(3));
            continue;
        }
        match tag_at(rest) {
            Some((is_end, tag, len)) if tag == name => {
                let self_closing = rest.get(..len).is_some_and(|t| t.ends_with("/>"));
                if is_end {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(at.saturating_add(len));
                    }
                } else if !raw && !self_closing {
                    depth = depth.saturating_add(1);
                }
                pos = at.saturating_add(len);
            }
            Some((_, _, len)) if !raw => pos = at.saturating_add(len),
            _ => pos = at.saturating_add(1),
        }
    }
    None
}

/// `html` without the elements that cannot be drawn. A start tag without an end tag is removed
/// alone, and so is an end tag without a start tag.
///
/// Once an element has no end tag, later elements of that name are removed as single tags
/// without a search, so the time stays linear in the length of `html`.
pub(crate) fn clean_html_elements(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut pos = 0usize;
    let mut unclosed: Vec<String> = Vec::new();
    while let Some(lt) = html.get(pos..).and_then(|r| r.find('<')) {
        let at = pos.saturating_add(lt);
        out.push_str(html.get(pos..at).unwrap_or(""));
        let rest = html.get(at..).unwrap_or("");

        let copied = [("<!--", "-->"), ("<![CDATA[", "]]>")]
            .iter()
            .find(|(open, _)| rest.starts_with(open))
            .map(|(_, close)| {
                rest.find(close)
                    .map_or(rest.len(), |e| e.saturating_add(close.len()))
            });
        if let Some(len) = copied {
            out.push_str(rest.get(..len).unwrap_or(""));
            pos = at.saturating_add(len);
            continue;
        }

        let Some((is_end, name, len)) = tag_at(rest) else {
            out.push('<');
            pos = at.saturating_add(1);
            continue;
        };
        let tag_end = at.saturating_add(len);
        let removed = WITH_CONTENT.contains(&name.as_str());
        if VOID.contains(&name.as_str()) || (removed && is_end) {
            pos = tag_end;
        } else if removed {
            let self_closing = rest.get(..len).is_some_and(|t| t.ends_with("/>"));
            let end = if self_closing || unclosed.contains(&name) {
                None
            } else {
                html.get(tag_end..).and_then(|r| end_of_element(r, &name))
            };
            pos = match end {
                Some(e) => tag_end.saturating_add(e),
                None => {
                    if !self_closing && !unclosed.contains(&name) {
                        unclosed.push(name);
                    }
                    tag_end
                }
            };
        } else {
            out.push_str(rest.get(..len).unwrap_or(""));
            pos = tag_end;
        }
    }
    out.push_str(html.get(pos..).unwrap_or(""));
    out
}

#[cfg(test)]
mod tests {
    use super::clean_html_elements as clean;

    #[test]
    fn removes_what_cannot_be_drawn() {
        let html = "<div>\n<script>alert('test');</script>\n<p>Content</p>\n\
                    <iframe src=\"test.html\"></iframe>\n</div>";
        assert_eq!(clean(html), "<div>\n\n<p>Content</p>\n\n</div>");
        assert_eq!(clean("<a><video/><video /></a>"), "<a></a>");
    }

    #[test]
    fn reads_tags_as_tags() {
        // Case, line breaks in the tag, and a `>` in a quoted value.
        assert_eq!(
            clean("<p>a<SCRIPT\ntype=\"x>y\">if (a<b) {}</Script >b</p>"),
            "<p>ab</p>"
        );
        // The end tag in a script string ends the script, as in a browser.
        assert_eq!(clean("<script>x</script>y"), "y");
        // Whole names only.
        assert_eq!(clean("<scripts>x</scripts>"), "<scripts>x</scripts>");
        assert_eq!(clean("<script\u{e9}>x"), "<script\u{e9}>x");
        // A `<` in a quoted value is part of the value.
        assert_eq!(clean("<script data-x=\"a<b\">if (a && b) {}</script>y"), "y");
        assert_eq!(
            clean("<p title=\"<script>\">x</p><p>y</p><script>z</script>"),
            "<p title=\"<script>\">x</p><p>y</p>"
        );
        // Comments and CDATA are copied.
        assert_eq!(
            clean("<p><!-- <script> --></p>"),
            "<p><!-- <script> --></p>"
        );
        assert_eq!(
            clean("<p><![CDATA[<video>]]></p>"),
            "<p><![CDATA[<video>]]></p>"
        );
        // Text that is no tag.
        assert_eq!(clean("<p>1 < 2</p>"), "<p>1 < 2</p>");
    }

    #[test]
    fn unclosed_elements_take_linear_time() {
        let html = "<canvas>".repeat(50_000) + &"<p title=\"a".repeat(50_000);
        let start = std::time::Instant::now();
        let out = clean(&html);
        assert!(
            out.starts_with("<p title"),
            "{}",
            out.get(..20).unwrap_or("")
        );
        assert!(start.elapsed().as_secs() < 2);
    }

    #[test]
    fn nesting_and_void_elements() {
        assert_eq!(clean("<object><object>a</object>b</object>c"), "c");
        assert_eq!(clean("<p><source src=a>x</p><p>y</p>"), "<p>x</p><p>y</p>");
        assert_eq!(
            clean("<video><source src=\"a.mp4\"><track src=t></video><img src=\"i.png\"/>"),
            "<img src=\"i.png\"/>"
        );
        // A start tag without an end tag, and an end tag without a start tag.
        assert_eq!(clean("<p>a<canvas id=c>b</p>"), "<p>ab</p>");
        assert_eq!(clean("<p>a</audio>b</p>"), "<p>ab</p>");
    }
}

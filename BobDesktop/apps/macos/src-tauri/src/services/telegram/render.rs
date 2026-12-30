use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

pub(super) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn parser(markdown: &str) -> Parser<'_> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    Parser::new_ext(markdown, options)
}
/// Telegram accepts a small HTML subset. Untrusted/raw HTML is escaped and
/// links only use HTTP(S); wide tables become readable records on small screens.
pub(super) fn rich_chunks(markdown: &str) -> Vec<String> {
    let native = tables(markdown);
    let markdown = native.as_str();
    let mut blocks = Vec::new();
    let mut current = String::new();
    let mut stack = Vec::<&str>::new();
    let mut lists = Vec::<Option<u64>>::new();
    for event in parser(markdown) {
        match event {
            Event::Start(tag) => {
                let open = match tag {
                    Tag::Strong => Some(("<b>", "</b>")),
                    Tag::Emphasis => Some(("<i>", "</i>")),
                    Tag::Strikethrough => Some(("<s>", "</s>")),
                    Tag::BlockQuote(_) => Some(("<blockquote>", "</blockquote>")),
                    Tag::CodeBlock(CodeBlockKind::Fenced(lang)) => {
                        let class = lang.trim();
                        if class.is_empty() {
                            Some(("<pre>", "</pre>"))
                        } else {
                            current.push_str(&format!(
                                "<pre><code class=\"language-{}\">",
                                escape(class)
                            ));
                            stack.push("</code></pre>");
                            None
                        }
                    }
                    Tag::CodeBlock(CodeBlockKind::Indented) => Some(("<pre>", "</pre>")),
                    Tag::Heading { .. } => Some(("<b>", "</b>")),
                    Tag::Link { dest_url, .. } => {
                        if dest_url.starts_with("https://") || dest_url.starts_with("http://") {
                            current.push_str(&format!("<a href=\"{}\">", escape(&dest_url)));
                            stack.push("</a>");
                        } else {
                            stack.push("");
                        }
                        None
                    }
                    Tag::List(start) => {
                        lists.push(start);
                        None
                    }
                    Tag::Item => {
                        match lists.last_mut() {
                            Some(Some(n)) => {
                                current.push_str(&format!("{n}. "));
                                *n += 1;
                            }
                            _ => current.push_str("• "),
                        }
                        None
                    }
                    _ => None,
                };
                if let Some((o, c)) = open {
                    current.push_str(o);
                    stack.push(c);
                }
            }
            Event::End(tag) => {
                if matches!(
                    tag,
                    TagEnd::Strong
                        | TagEnd::Emphasis
                        | TagEnd::Strikethrough
                        | TagEnd::BlockQuote(_)
                        | TagEnd::CodeBlock
                        | TagEnd::Heading(_)
                        | TagEnd::Link
                ) {
                    if let Some(close) = stack.pop() {
                        current.push_str(close);
                    }
                }
                if matches!(tag, TagEnd::List(_)) {
                    lists.pop();
                }
                if matches!(
                    tag,
                    TagEnd::Paragraph
                        | TagEnd::Heading(_)
                        | TagEnd::CodeBlock
                        | TagEnd::Item
                        | TagEnd::BlockQuote(_)
                ) {
                    current.push('\n');
                }
                if stack.is_empty()
                    && matches!(tag, TagEnd::Paragraph | TagEnd::CodeBlock | TagEnd::List(_))
                {
                    if !current.trim().is_empty() {
                        blocks.push(std::mem::take(&mut current));
                    }
                }
            }
            Event::TaskListMarker(done) => {
                current.push_str(if done { "✅ " } else { "☐ " });
            }
            Event::Code(text) => current.push_str(&format!("<code>{}</code>", escape(&text))),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                current.push_str(&escape(&text))
            }
            Event::SoftBreak | Event::HardBreak => current.push('\n'),
            Event::Rule => current.push_str("────────\n"),
            _ => {}
        }
    }
    if !current.is_empty() {
        blocks.push(current);
    }
    let mut out = Vec::new();
    let mut chunk = String::new();
    for b in blocks {
        // Bound encoded characters as well as Telegram's decoded UTF-16 limit.
        if b.encode_utf16().count() > 3500 {
            if !chunk.is_empty() {
                out.push(std::mem::take(&mut chunk));
            }
            // One huge paragraph/code block: escape independent slices so no
            // chunk can split an entity, UTF-8 scalar or an open HTML tag.
            let plain = parser(markdown)
                .map(|e| match e {
                    Event::Text(t) | Event::Code(t) | Event::Html(t) | Event::InlineHtml(t) => {
                        t.to_string()
                    }
                    Event::SoftBreak | Event::HardBreak => "\n".into(),
                    Event::End(TagEnd::Paragraph | TagEnd::CodeBlock) => "\n".into(),
                    _ => String::new(),
                })
                .collect::<String>();
            return plain
                .chars()
                .collect::<Vec<_>>()
                .chunks(500)
                .map(|chars| escape(&chars.iter().collect::<String>()))
                .collect();
        } else {
            if chunk.encode_utf16().count() + b.encode_utf16().count() > 3500 {
                out.push(std::mem::take(&mut chunk));
            }
            chunk.push_str(&b);
        }
    }
    if !chunk.trim().is_empty() {
        out.push(chunk);
    }
    if out.is_empty() {
        out.push("(Réponse vide)".into());
    }
    out
}

fn tables(markdown: &str) -> String {
    let lines = markdown.lines().collect::<Vec<_>>();
    let mut out = Vec::new();
    let mut i = 0;
    let mut fenced = false;
    while i < lines.len() {
        let line = lines[i];
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
        }
        let separator = lines.get(i + 1).is_some_and(|s| {
            s.contains('|')
                && s.trim().trim_matches('|').split('|').all(|cell| {
                    let c = cell.trim();
                    c.chars().filter(|c| *c == '-').count() >= 3
                        && c.chars().all(|c| c == '-' || c == ':')
                })
        });
        if !fenced && line.contains('|') && separator {
            let mut rows = vec![line
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect::<Vec<_>>()];
            i += 2;
            while i < lines.len() && lines[i].contains('|') && !lines[i].trim().is_empty() {
                rows.push(
                    lines[i]
                        .trim()
                        .trim_matches('|')
                        .split('|')
                        .map(str::trim)
                        .collect(),
                );
                i += 1;
            }
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            let widths = (0..columns)
                .map(|c| {
                    rows.iter()
                        .filter_map(|r| r.get(c))
                        .map(|c| c.chars().count())
                        .max()
                        .unwrap_or(0)
                        .min(40)
                })
                .collect::<Vec<_>>();
            // Telegram wraps preformatted text at the chat width. Wide tables
            // otherwise turn every row into several unlabelled, misaligned
            // lines. Keep the source values and inline formatting in records.
            if columns > 3 || widths.iter().sum::<usize>() + columns.saturating_sub(1) * 3 > 44 {
                let headers = &rows[0];
                out.push(String::new());
                for row in rows.iter().skip(1) {
                    out.push(format!("**{}**", row.first().unwrap_or(&"").trim_matches('*')));
                    for c in 1..columns {
                        out.push(format!("- {} : {}", headers.get(c).unwrap_or(&"Valeur"), row.get(c).unwrap_or(&"—")));
                    }
                    out.push(String::new());
                }
                continue;
            }
            out.push("~~~text".into());
            for row in rows {
                out.push(
                    (0..columns)
                        .map(|c| {
                            let text = parser(row.get(c).unwrap_or(&""))
                                .filter_map(|e| match e { Event::Text(t) | Event::Code(t) => Some(t.to_string()), _ => None }).collect::<String>();
                            let pad = widths[c].saturating_sub(text.chars().count());
                            format!("{}{}", text, " ".repeat(pad))
                        })
                        .collect::<Vec<_>>()
                        .join(" | "),
                );
            }
            out.push("~~~".into());
        } else {
            out.push(line.into());
            i += 1;
        }
    }
    out.join("\n")
}

//! Render replies as one selectable, wrapping label. Keep the source for copy and export.
use super::*;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

pub(super) fn reply(source: &str) -> Label {
    Label::new(layout(source)).wrap().selectable(true)
}

fn layout(source: &str) -> text::LayoutJob {
    let mut job = text::LayoutJob::default();
    let mut style = TextFormat {
        font_id: FontId::proportional(14.),
        line_height: Some(21.),
        color: FG,
        ..Default::default()
    };
    let mut stack = Vec::new();
    let mut lists = Vec::new();
    let mut links = Vec::new();
    let mut gap = 0;
    let code = |mut fmt: TextFormat| {
        fmt.font_id = FontId::monospace(13.);
        fmt.background = RAISED;
        fmt
    };
    for event in Parser::new_ext(source, Options::ENABLE_STRIKETHROUGH) {
        let mut span = style.clone();
        let value = match event {
            Event::Start(tag) => {
                stack.push(style.clone());
                match tag {
                    Tag::Link { dest_url, .. } => {
                        links.push((job.text.len(), dest_url));
                        style.color = MINT;
                    }
                    Tag::Heading { .. } => {
                        style.font_id = bold(16.);
                        gap = 2;
                    }
                    Tag::Strong => style.font_id = bold(style.font_id.size),
                    Tag::Emphasis => style.italics = true,
                    Tag::Strikethrough => style.strikethrough = Stroke::new(1_f32, DIM),
                    Tag::CodeBlock(_) => style = code(style),
                    Tag::BlockQuote(_) => style.color = DIM,
                    Tag::List(start) => lists.push(start),
                    Tag::Item => {
                        if !job.text.is_empty() {
                            job.append("\n", 0., style.clone());
                        }
                        gap = 0;
                        let marker = match lists.last_mut() {
                            Some(Some(n)) => {
                                let s = format!("{n}. ");
                                *n += 1;
                                s
                            }
                            _ => "• ".into(),
                        };
                        job.append(
                            &marker,
                            12. * lists.len().saturating_sub(1).min(5) as f32,
                            style.clone(),
                        );
                    }
                    _ => {}
                }
                continue;
            }
            Event::End(tag) => {
                style = stack.pop().unwrap();
                match tag {
                    TagEnd::Link => {
                        if let Some((from, url)) = links.pop()
                            && (url.starts_with("https://") || url.starts_with("http://"))
                            && job.text[from..].trim() != url.as_ref()
                        {
                            let mut link = style.clone();
                            link.color = DIM;
                            job.append(&format!(" ({url})"), 0., link);
                        }
                    }
                    TagEnd::List(_) => {
                        lists.pop();
                        gap = 2;
                    }
                    TagEnd::Paragraph | TagEnd::CodeBlock => gap = 2,
                    TagEnd::Heading(_) => gap = 1,
                    _ => {}
                }
                continue;
            }
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => t,
            Event::Code(t) => {
                span = code(span);
                t
            }
            Event::SoftBreak | Event::HardBreak => "\n".into(),
            Event::Rule => "────────".into(),
            _ => continue,
        };
        if gap > 0 && !job.text.is_empty() {
            job.append(
                if gap == 2 && !job.text.ends_with('\n') {
                    "\n\n"
                } else {
                    "\n"
                },
                0.,
                style.clone(),
            );
        }
        gap = 0;
        job.append(&value, 0., span);
    }
    job
}

#[cfg(test)]
#[test]
fn formats_nested_markdown_without_changing_code() {
    let job = layout("## Mix\n\n1. **Bass** at `-3 dB`\n2. *Keys*\n\n```\n**raw**\n```");
    assert_eq!(job.text.trim(), "Mix\n1. Bass at -3 dB\n2. Keys\n\n**raw**");
    assert!(job.sections.iter().any(|s| s.format.italics));
}

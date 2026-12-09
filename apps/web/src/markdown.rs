//! Safe Markdown shared by the question and plan screens.
use dogsled_core::app::review::Note;
use pulldown_cmark::{CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd, html};
use std::sync::LazyLock;
use std::{collections::BTreeMap, ops::Range};

use syntect::html::{ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// Unknown languages and parse errors leave escaping to the Markdown renderer.
fn fenced(info: &str, code: &str) -> Option<String> {
    let language = info.split_whitespace().next()?.to_ascii_lowercase();
    let token = match language.as_str() {
        "rs" | "rust" => "rs",
        "bash" | "sh" | "shell" => "sh",
        "js" | "javascript" => "js",
        "ts" | "typescript" => "ts",
        "yml" | "yaml" => "yaml",
        "md" | "markdown" => "md",
        "py" | "python" => "py",
        other => other,
    };
    let syntax = SYNTAXES.find_syntax_by_token(token)?;
    let mut generator = ClassedHTMLGenerator::new_with_class_style(
        syntax,
        &SYNTAXES,
        ClassStyle::SpacedPrefixed { prefix: "syn-" },
    );
    for line in LinesWithEndings::from(code) {
        generator
            .parse_html_for_line_which_includes_newline(line)
            .ok()?;
    }
    Some(generator.finalize())
}

/// A source range counts its last content line, not the next line after a newline.
fn lines(source: &str, breaks: &[usize], range: Range<usize>, offset: usize) -> (usize, usize) {
    let end = source[..range.end]
        .trim_end_matches(['\n', '\r'])
        .len()
        .max(range.start);
    (
        breaks.partition_point(|at| *at < range.start) + 1 + offset,
        breaks.partition_point(|at| *at < end) + 1 + offset,
    )
}

fn block(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::Paragraph
            | Tag::Heading { .. }
            | Tag::BlockQuote(_)
            | Tag::CodeBlock(_)
            | Tag::List(_)
            | Tag::Item
            | Tag::HtmlBlock
            | Tag::Table(_)
    )
}

/// Whether a link or an image source may stay: a relative address, or `https:`,
/// `http:` or `mailto:`. Control characters and white space cannot hide a scheme.
pub fn safe_url(url: &str) -> bool {
    let normalized: String = url
        .chars()
        .filter(|ch| !ch.is_control() && !ch.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    !normalized.contains(':')
        || normalized.starts_with("https:")
        || normalized.starts_with("http:")
        || normalized.starts_with("mailto:")
}

pub fn render(source: &str) -> String {
    render_plan(source, &[])
}

/// Keep the original escaped events until an entire fence can be highlighted safely.
struct Fence<'a> {
    info: String,
    text: String,
    escaped: Vec<Event<'a>>,
    marked: bool,
}

pub(crate) fn render_plan(source: &str, annotations: &[&Note]) -> String {
    render_plan_from(source, annotations, 0)
}

pub(crate) fn render_plan_from(source: &str, annotations: &[&Note], offset: usize) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let parsed: Vec<_> = Parser::new_ext(source, options)
        .into_offset_iter()
        .collect();
    let breaks: Vec<_> = source.match_indices('\n').map(|(i, _)| i).collect();
    let mut marks = quoted_ranges(source, &breaks, &parsed, annotations, offset);
    let mut fence: Option<Fence<'_>> = None;
    let events = parsed
        .into_iter()
        .enumerate()
        .flat_map(|(index, (event, range))| {
            let ranges = marks.remove(&index).unwrap_or_default();
            match event {
                Event::Start(tag) if block(&tag) => {
                    if let Tag::CodeBlock(CodeBlockKind::Fenced(info)) = &tag {
                        fence = Some(Fence {
                            info: info.to_string(),
                            text: String::new(),
                            escaped: Vec::new(),
                            marked: false,
                        });
                    }
                    let (start, end) = lines(source, &breaks, range, offset);
                    if matches!(tag, Tag::Table(_)) {
                        return vec![
                            Event::Html(
                                format!(
                                    "<div data-start-line=\"{start}\" data-end-line=\"{end}\">"
                                )
                                .into(),
                            ),
                            Event::Start(tag),
                        ];
                    }
                    let mut opening = String::new();
                    if matches!(tag, Tag::HtmlBlock) {
                        opening.push_str("<pre>");
                    } else {
                        html::push_html(&mut opening, std::iter::once(Event::Start(tag)));
                    }
                    if let Some(position) = opening.find('>') {
                        opening.insert_str(
                            position,
                            &format!(" data-start-line=\"{start}\" data-end-line=\"{end}\""),
                        );
                    }
                    vec![Event::Html(opening.into())]
                }
                Event::Text(text) if fence.is_some() => {
                    if let Some(fence) = &mut fence {
                        fence.text.push_str(&text);
                        fence.marked |= !ranges.is_empty();
                        fence.escaped.extend(marked(text, &ranges));
                    }
                    Vec::new()
                }
                Event::End(TagEnd::CodeBlock) => {
                    let mut pieces = match fence.take() {
                        Some(fence) => {
                            let highlighted = (!fence.marked)
                                .then(|| fenced(&fence.info, &fence.text))
                                .flatten();
                            highlighted.map_or(fence.escaped, |html| vec![Event::Html(html.into())])
                        }
                        None => Vec::new(),
                    };
                    pieces.push(Event::End(TagEnd::CodeBlock));
                    pieces
                }
                Event::End(TagEnd::Table) => {
                    vec![Event::End(TagEnd::Table), Event::Html("</div>".into())]
                }
                Event::End(TagEnd::HtmlBlock) => vec![Event::Html("</pre>".into())],
                Event::Rule => {
                    let (start, end) = lines(source, &breaks, range, offset);
                    vec![Event::Html(
                        format!("<hr data-start-line=\"{start}\" data-end-line=\"{end}\" />")
                            .into(),
                    )]
                }
                Event::Html(text) | Event::InlineHtml(text) | Event::Text(text) => {
                    marked(text, &ranges)
                }
                Event::Code(text) if !ranges.is_empty() => {
                    let mut pieces = vec![Event::Html("<code>".into())];
                    pieces.extend(marked(text, &ranges));
                    pieces.push(Event::Html("</code>".into()));
                    pieces
                }
                Event::Start(Tag::Link {
                    link_type,
                    dest_url,
                    title,
                    id,
                }) => vec![Event::Start(Tag::Link {
                    link_type,
                    dest_url: if safe_url(&dest_url) {
                        dest_url
                    } else {
                        "#".into()
                    },
                    title,
                    id,
                })],
                Event::Start(Tag::Image {
                    link_type,
                    dest_url,
                    title,
                    id,
                }) => vec![Event::Start(Tag::Image {
                    link_type,
                    dest_url: if safe_url(&dest_url) {
                        dest_url
                    } else {
                        "".into()
                    },
                    title,
                    id,
                })],
                other => vec![other],
            }
        });
    let mut output = String::new();
    html::push_html(&mut output, events);
    output
}

/// A run of rendered text that a note's quote can match.
struct Run<'a> {
    /// The event that holds the text, or none for a line break.
    event: Option<usize>,
    /// The event that opened the enclosing block.
    block: usize,
    /// The source lines of that block.
    lines: (usize, usize),
    text: &'a str,
}

/// Whether a block closes with this tag.
fn block_end(tag: &TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::BlockQuote(_)
            | TagEnd::CodeBlock
            | TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::HtmlBlock
            | TagEnd::Table
    )
}

/// The original event and UTF-8 bytes behind one normalized selection character.
type SourceSpan = (usize, Range<usize>);

/// The byte ranges of each text event that a note's quote covers. The quote
/// matches across inline nodes and across runs of white space, and only in
/// the blocks that touch the note's lines.
fn quoted_ranges(
    source: &str,
    breaks: &[usize],
    parsed: &[(Event<'_>, Range<usize>)],
    annotations: &[&Note],
    offset: usize,
) -> BTreeMap<usize, Vec<Range<usize>>> {
    if annotations.is_empty() {
        return BTreeMap::new();
    }
    let mut runs = Vec::new();
    let mut blocks: Vec<(usize, (usize, usize))> = Vec::new();
    let mut images = 0_usize;
    for (index, (event, range)) in parsed.iter().enumerate() {
        match event {
            Event::Start(tag) => {
                if block(tag) {
                    blocks.push((index, lines(source, breaks, range.clone(), offset)));
                }
                if matches!(tag, Tag::Image { .. }) {
                    images += 1;
                }
            }
            Event::End(tag) => {
                if block_end(tag) {
                    blocks.pop();
                }
                if matches!(tag, TagEnd::Image) {
                    images = images.saturating_sub(1);
                }
            }
            // The text of an image becomes its alt attribute and cannot hold markup.
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text)
                if images == 0 =>
            {
                if let Some(&(block, lines)) = blocks.last() {
                    runs.push(Run {
                        event: Some(index),
                        block,
                        lines,
                        text,
                    });
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(&(block, lines)) = blocks.last() {
                    runs.push(Run {
                        event: None,
                        block,
                        lines,
                        text: " ",
                    });
                }
            }
            _ => {}
        }
    }
    let mut found: BTreeMap<usize, Vec<Range<usize>>> = BTreeMap::new();
    for note in annotations {
        let quote = note.quote.split_whitespace().collect::<Vec<_>>().join(" ");
        if quote.is_empty() {
            continue;
        }
        let mut chars: Vec<(char, Option<SourceSpan>)> = Vec::new();
        let mut previous = None;
        for run in &runs {
            if (run.lines.1 as u64) < note.start_line || run.lines.0 as u64 > note.end_line {
                continue;
            }
            if previous.is_some_and(|block| block != run.block)
                && !chars.last().is_some_and(|(ch, _)| *ch == ' ')
            {
                chars.push((' ', None));
            }
            previous = Some(run.block);
            for (offset, ch) in run.text.char_indices() {
                let end = offset + ch.len_utf8();
                let ch = if ch.is_whitespace() { ' ' } else { ch };
                if ch == ' ' && chars.last().is_some_and(|(last, _)| *last == ' ') {
                    continue;
                }
                chars.push((ch, run.event.map(|event| (event, offset..end))));
            }
        }
        let text: String = chars.iter().map(|(ch, _)| *ch).collect();
        let Some(at) = text.find(&quote) else {
            continue;
        };
        let first = text[..at].chars().count();
        let covered = &chars[first..first + quote.chars().count()];
        let mut spans: BTreeMap<usize, Range<usize>> = BTreeMap::new();
        for (_, position) in covered {
            if let Some((event, range)) = position {
                spans
                    .entry(*event)
                    .and_modify(|span| span.end = range.end)
                    .or_insert_with(|| range.clone());
            }
        }
        for (event, span) in spans {
            found.entry(event).or_default().push(span);
        }
    }
    for ranges in found.values_mut() {
        ranges.sort_by_key(|range| range.start);
        let mut merged: Vec<Range<usize>> = Vec::new();
        for range in ranges.drain(..) {
            match merged.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => merged.push(range),
            }
        }
        *ranges = merged;
    }
    found
}

/// The text as events, with each of the ranges wrapped in a mark.
fn marked<'a>(text: CowStr<'a>, ranges: &[Range<usize>]) -> Vec<Event<'a>> {
    let owned = |piece: &str| Event::Text(CowStr::from(piece.to_owned()));
    if ranges.is_empty() {
        return vec![Event::Text(text)];
    }
    let mut pieces = Vec::new();
    let mut done = 0;
    for range in ranges {
        if range.start > done {
            pieces.push(owned(&text[done..range.start]));
        }
        pieces.push(Event::Html("<mark>".into()));
        pieces.push(owned(&text[range.clone()]));
        pieces.push(Event::Html("</mark>".into()));
        done = range.end;
    }
    if done < text.len() {
        pieces.push(owned(&text[done..]));
    }
    pieces
}

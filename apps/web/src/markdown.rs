//! Safe Markdown, as the old console renders question content and plans
//! (`web/src/review_view.rs`): raw HTML stays text, and a link or an image that could
//! run a script or load active data is refused. Question forms use it now; the plan
//! review screen can reuse it.
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html};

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

/// Markdown as safe HTML. Raw HTML is escaped text; an HTML block keeps its lines in a
/// `pre`. An unsafe link leads nowhere (`#`), and an unsafe image has no source.
pub fn render(source: &str) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let events = Parser::new_ext(source, options).map(|event| match event {
        Event::Start(Tag::HtmlBlock) => Event::Html(CowStr::Borrowed("<pre>")),
        Event::End(TagEnd::HtmlBlock) => Event::Html(CowStr::Borrowed("</pre>")),
        // `push_html` escapes text, so raw HTML becomes visible text.
        Event::Html(text) | Event::InlineHtml(text) => Event::Text(text),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Link {
            link_type,
            dest_url: if safe_url(&dest_url) {
                dest_url
            } else {
                CowStr::Borrowed("#")
            },
            title,
            id,
        }),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Image {
            link_type,
            dest_url: if safe_url(&dest_url) {
                dest_url
            } else {
                CowStr::Borrowed("")
            },
            title,
            id,
        }),
        other => other,
    });
    let mut output = String::new();
    html::push_html(&mut output, events);
    output
}

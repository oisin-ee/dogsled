use crate::markdown::{render, render_plan};
use crate::{inbox::selection, routes::Route};
use dogsled_core::app::AgentKey;

#[test]
fn a_pane_less_review_link_never_selects_the_previous_document_or_form() {
    let review = |host: &str, id: &str, pane: &str| Route::Review {
        host: host.into(),
        id: id.into(),
        pane: pane.into(),
    };
    let link = review("east", "1", "");
    let loaded = review("east", "1", "p");
    assert_eq!(
        selection(&link, Some(&loaded)),
        Some(AgentKey {
            host: "east".into(),
            pane: "p".into()
        })
    );
    for different in [
        review("west", "1", "p"),
        review("east", "2", "p"),
        Route::Question {
            host: "east".into(),
            id: "1".into(),
            pane: "p".into(),
        },
    ] {
        assert_eq!(selection(&link, Some(&different)), None);
    }
    assert_eq!(
        selection(
            &Route::RecordedReview {
                host: "east".into(),
                id: "1".into()
            },
            Some(&loaded)
        ),
        None
    );
}
use dogsled_core::app::review::Note;

#[test]
fn a_saved_selection_marks_only_its_passage_across_blocks_and_inline_nodes() {
    let source =
        "Repeated αβ\r\n\r\nFirst **αβ**\r\n\r\nnext\u{2003}line `終`.\r\n\r\n![αβ](image.png)\r\n";
    let note = Note {
        id: "1".into(),
        start_line: 3,
        end_line: 5,
        quote: "αβ\nnext line 終".into(),
        comment: String::new(),
        images: vec![],
    };
    let html = render_plan(source, &[&note, &note]);
    assert!(html.contains("data-start-line=\"3\" data-end-line=\"3\""));
    assert!(html.contains("<strong><mark>αβ</mark></strong>"));
    assert!(html.contains("<mark>next\u{2003}line </mark><code><mark>終</mark></code>"));
    assert!(html.contains("Repeated αβ") && html.contains("alt=\"αβ\""));
}

#[test]
fn highlighted_and_plain_fences_remain_separate_and_do_not_admit_active_html() {
    let source = "<script>unsafe()</script>\n\n[x](javascript:unsafe)\n\n```rs\nfn main() {}\n```\n```unknown\n<script>\n";
    let plain = render(source);
    assert!(plain.contains("syn-") && plain.contains("href=\"#\""));
    assert!(!plain.contains("<script>") && plain.contains("&lt;script&gt;"));
    assert_eq!(plain.matches("</code></pre>").count(), 2);
    let note = Note {
        id: String::new(),
        start_line: 5,
        end_line: 7,
        quote: "main".into(),
        comment: String::new(),
        images: vec![],
    };
    let marked = render_plan(source, &[&note]);
    assert!(marked.contains("fn <mark>main</mark>()") && !marked.contains("syn-"));
}

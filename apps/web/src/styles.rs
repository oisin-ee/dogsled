//! The stylesheets and font faces of the Dogsled console.
use dioxus::prelude::*;

/// Tailwind with the generated brand tokens (`tailwind.css`).
const TOKENS_CSS: Asset = asset!("/assets/tailwind.css");
const COMPONENTS_CSS: Asset = asset!("/assets/dx-components-theme.css");
const CONSOLE_CSS: Asset = asset!("/assets/console.css");
const MARKDOWN_CSS: Asset = asset!("/assets/markdown.css");
const METRICS_CSS: Asset = asset!("/assets/metrics.css");
const REVIEW_CSS: Asset = asset!("/assets/review.css");
const ASK_CSS: Asset = asset!("/assets/ask.css");
const SLED_CSS: Asset = asset!("/assets/sled.css");
// The faces ship with the app (OFL 1.1, licences beside them), so it never waits on a
// font service. Bundled assets get hashed names, so the faces are declared here.
const PLEX_SANS: Asset = asset!("/assets/fonts/ibm-plex-sans-latin.woff2");
const PLEX_SANS_ITALIC: Asset = asset!("/assets/fonts/ibm-plex-sans-italic-latin.woff2");
const JETBRAINS_MONO: Asset = asset!("/assets/fonts/jetbrains-mono-latin.woff2");
const JETBRAINS_MONO_ITALIC: Asset = asset!("/assets/fonts/jetbrains-mono-italic-latin.woff2");

fn font_faces() -> String {
    [
        ("IBM Plex Sans", "normal", "100 700", PLEX_SANS),
        ("IBM Plex Sans", "italic", "100 700", PLEX_SANS_ITALIC),
        ("JetBrains Mono", "normal", "100 800", JETBRAINS_MONO),
        ("JetBrains Mono", "italic", "100 800", JETBRAINS_MONO_ITALIC),
    ]
    .into_iter()
    .map(|(family, style, weight, source)| {
        format!(
            "@font-face{{font-family:\"{family}\";font-style:{style};font-weight:{weight};font-display:swap;src:url(\"{source}\") format(\"woff2\")}}"
        )
    })
    .collect()
}

/// Links the console stylesheets in cascade order: the tokens first, then the
/// component theme, the console, and the stylesheets that build on it.
#[component]
pub fn Styles() -> Element {
    rsx! {
        document::Style { "{font_faces()}" }
        document::Stylesheet { href: TOKENS_CSS }
        document::Stylesheet { href: COMPONENTS_CSS }
        document::Stylesheet { href: CONSOLE_CSS }
        document::Stylesheet { href: MARKDOWN_CSS }
        document::Stylesheet { href: METRICS_CSS }
        document::Stylesheet { href: REVIEW_CSS }
        document::Stylesheet { href: ASK_CSS }
        document::Stylesheet { href: SLED_CSS }
    }
}

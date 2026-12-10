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
// font service. Bundled assets get hashed names, so the faces are declared here. Each
// file is a latin subset of a variable face from `@oisin-ee/momokaya-brand`
// (`assets/fonts/README.md`).
const NUNITO: Asset = asset!("/assets/fonts/nunito-latin.woff2");
const INTER: Asset = asset!("/assets/fonts/inter-latin.woff2");
const GEIST_MONO: Asset = asset!("/assets/fonts/geist-mono-latin.woff2");

fn font_faces() -> String {
    [
        ("Nunito", "normal", "200 1000", NUNITO),
        ("Inter", "normal", "100 900", INTER),
        ("Geist Mono", "normal", "100 900", GEIST_MONO),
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

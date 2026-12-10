//! Root-owned links for the stylesheets of the copied components.
use dioxus::prelude::*;

// The same CSS-module assets that the components declare. Dioxus marks a module
// stylesheet as inserted the first time a class is read, but queues its `<link>` as an
// effect of the reading scope. If that scope unmounts before effects run, the link is
// never added, and later reads skip it. So the root links every module instead. The
// aspect ratio and scroll area wrappers load no stylesheet.
const COMPONENT_CSS: [Asset; 29] = [
    asset!(
        "/src/components/accordion/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/alert_dialog/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/avatar/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/badge/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/button/style.css",
        AssetOptions::css_module()
    ),
    asset!("/src/components/card/style.css", AssetOptions::css_module()),
    asset!(
        "/src/components/checkbox/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/collapsible/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/combobox/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/dialog/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/dropdown_menu/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/input/style.css",
        AssetOptions::css_module()
    ),
    asset!("/src/components/item/style.css", AssetOptions::css_module()),
    asset!(
        "/src/components/label/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/popover/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/progress/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/radio_group/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/select/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/separator/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/sheet/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/sidebar/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/skeleton/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/switch/style.css",
        AssetOptions::css_module()
    ),
    asset!("/src/components/tabs/style.css", AssetOptions::css_module()),
    asset!(
        "/src/components/textarea/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/toast/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/toggle_group/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/toolbar/style.css",
        AssetOptions::css_module()
    ),
    asset!(
        "/src/components/tooltip/style.css",
        AssetOptions::css_module()
    ),
];

/// Links every component stylesheet. Mount it once, after the console's `Styles`.
#[component]
pub fn ComponentStyles() -> Element {
    rsx! {
        for href in COMPONENT_CSS {
            document::Stylesheet { href }
        }
    }
}

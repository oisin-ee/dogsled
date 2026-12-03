//! The shell's side of `assets/unread.js`. The script keeps this browser profile's
//! receipts in its storage and watches the read edge's focus, visibility and
//! intersection. The core decides what is unread; this module reads and writes the
//! receipts through the script and posts the script's events to the shell's mailbox.
use std::rc::Rc;

use dogsled_core::app::AgentKey;
use web_sys::wasm_bindgen::{JsCast, JsValue, closure::Closure};

use crate::shell::{Job, Mailbox};

/// The script's object on `window`.
const ADAPTER: &str = "dogsledReceipts";
/// The stored receipts changed, in this window or in another tab.
const CHANGED: &str = "dogsled:reply-seen";
/// A read edge became visible in a focused, visible document.
const READ_EDGE: &str = "dogsled:read-edge";

fn adapter() -> Option<JsValue> {
    let window = web_sys::window()?;
    let adapter = js_sys::Reflect::get(&window, &JsValue::from_str(ADAPTER)).ok()?;
    adapter.is_object().then_some(adapter)
}

fn method(adapter: &JsValue, name: &str) -> Option<js_sys::Function> {
    js_sys::Reflect::get(adapter, &JsValue::from_str(name))
        .ok()?
        .dyn_into()
        .ok()
}

/// Every stored receipt key, or `None` while the script has not loaded.
pub fn keys() -> Option<Vec<String>> {
    let adapter = adapter()?;
    let keys = method(&adapter, "keys")?.call0(&adapter).ok()?;
    let keys: js_sys::Array = keys.dyn_into().ok()?;
    Some(keys.iter().filter_map(|key| key.as_string()).collect())
}

/// Stores a receipt key with the value `1`. The script announces the change.
pub fn store(key: &str) -> bool {
    adapter()
        .and_then(|adapter| {
            method(&adapter, "store")?
                .call1(&adapter, &JsValue::from_str(key))
                .ok()
        })
        .is_some()
}

/// The reply that a visible read edge shows.
pub struct Edge {
    pub target: AgentKey,
    pub session: String,
    pub id: String,
}

fn edge(event: &web_sys::Event) -> Option<Edge> {
    let detail = js_sys::Reflect::get(event.as_ref(), &JsValue::from_str("detail")).ok()?;
    let field = |name: &str| {
        js_sys::Reflect::get(&detail, &JsValue::from_str(name))
            .ok()?
            .as_string()
    };
    Some(Edge {
        target: AgentKey {
            host: field("host")?,
            pane: field("pane")?,
        },
        session: field("session")?,
        id: field("id")?,
    })
}

/// The script's event listeners, alive with the page.
pub struct Listeners {
    _changed: Closure<dyn FnMut(web_sys::Event)>,
    _edge: Closure<dyn FnMut(web_sys::Event)>,
}

/// Posts [`Job::Receipts`] for each change of the stored receipts and [`Job::ReadEdge`]
/// for each visible read edge.
pub fn listen(jobs: &Rc<Mailbox<Job>>) -> Option<Listeners> {
    let window = web_sys::window()?;
    let changed = {
        let jobs = jobs.clone();
        Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
            jobs.push(Job::Receipts);
        })
    };
    window
        .add_event_listener_with_callback(CHANGED, changed.as_ref().unchecked_ref())
        .ok()?;
    let read = {
        let jobs = jobs.clone();
        Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            if let Some(edge) = edge(&event) {
                jobs.push(Job::ReadEdge(edge));
            }
        })
    };
    window
        .add_event_listener_with_callback(READ_EDGE, read.as_ref().unchecked_ref())
        .ok()?;
    Some(Listeners {
        _changed: changed,
        _edge: read,
    })
}

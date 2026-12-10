//! Report a focused, intersecting browser read edge. The core owns receipts.
use std::rc::Rc;

use dogsled_core::app::AgentKey;
use web_sys::wasm_bindgen::{JsCast, JsValue, closure::Closure};

use crate::shell::{Job, Mailbox};

/// A read edge became visible in a focused, visible document.
const READ_EDGE: &str = "dogsled:read-edge";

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
    _edge: Closure<dyn FnMut(web_sys::Event)>,
}

/// Post visible read edges to the shell mailbox.
pub fn listen(jobs: &Rc<Mailbox<Job>>) -> Option<Listeners> {
    let window = web_sys::window()?;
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
    Some(Listeners { _edge: read })
}

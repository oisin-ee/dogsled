use super::{Message, Outbox, peers};
use crate::observation::VERSION;
use std::collections::BTreeMap;

fn export(local_revision: u64) -> peers::Export {
    peers::Export {
        version: VERSION,
        epoch: "epoch".into(),
        local_revision,
        measured: BTreeMap::new(),
        local: BTreeMap::new(),
        gaps: Vec::new(),
    }
}

fn reply(id: u64) -> Message {
    Message::Reply {
        id,
        status: 200,
        body: serde_json::Value::Null,
    }
}

fn taken(outbox: &Outbox) -> String {
    match outbox.next() {
        Some(Message::Export { value }) => format!("export {}", value.local_revision),
        Some(Message::Reply { id, .. }) => format!("reply {id}"),
        other => panic!("unexpected {:?}", other.is_some()),
    }
}

#[test]
fn queued_replies_get_a_turn_between_back_to_back_exports() {
    let outbox = Outbox::default();
    let source = outbox.export_source(false);
    let read = outbox.open(1).unwrap();
    outbox.export(&source, export(1));
    outbox.send(1, &read, reply(1), true);
    assert_eq!(taken(&outbox), "export 1");
    // The next export is ready while the first is still being written.
    outbox.export(&source, export(2));
    assert_eq!(
        taken(&outbox),
        "reply 1",
        "the read waits for one export only"
    );

    let follow = outbox.open(2).unwrap();
    for _ in 0..3 {
        outbox.send(2, &follow, reply(2), false);
    }
    assert_eq!(taken(&outbox), "export 2");
    outbox.export(&source, export(3));
    assert_eq!(taken(&outbox), "reply 2");
    assert_eq!(
        taken(&outbox),
        "export 3",
        "a busy follow does not hold exports back"
    );
    assert_eq!(taken(&outbox), "reply 2");
}

//! Bounded, host-owned history reads. A page is consistent within one store transaction.

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Result as StoreResult;
use crate::ledger::Ledger;
use crate::{host_store, job_store, lead_history, lead_receipts, store, tables};

pub(crate) const PAGE_LIMIT_BYTES: usize = 512 * 1024;
// Keep the exact-read content ceiling below the shared wire limit. Leave room
// for the history and channel envelopes and the operations that frame the reply.
const EXACT_CONTENT_CEILING: usize = 8 * 1024 * 1024;
pub(super) const EXACT_LIMIT_BYTES: usize = {
    let transport = super::peer_channel::MESSAGE_LIMIT - super::ipc::MAX_FRAME_BYTES;
    if transport < EXACT_CONTENT_CEILING {
        transport
    } else {
        EXACT_CONTENT_CEILING
    }
};
const CURSOR_VERSION: u8 = 1;
// Even the smallest JSON row takes more than one byte. Leave room for one lookahead.
const ROW_LIMIT: i64 = 512 * 1024 + 1;

type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Item,
    Ticket,
    Job,
    Mark,
    Member,
    Receipt,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Key {
    Id(String),
    Request(String),
    Mark {
        pane: String,
        item: Option<String>,
        session: Option<String>,
    },
    Member {
        item_id: String,
        kind: String,
    },
    Receipt {
        lead_id: String,
        repository: String,
        number: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Scope {
    All,
    Lead(String),
    Unattributed,
    Pane(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Cursor {
    version: u8,
    kind: Kind,
    scope: Scope,
    key: Key,
    // The team index orders by creation time before the member's primary key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Query {
    Page {
        kind: Kind,
        scope: Scope,
        after: Option<Cursor>,
        max_bytes: usize,
    },
    Exact {
        kind: Kind,
        key: Key,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Row {
    pub key: Key,
    pub value: Option<Value>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reply {
    Page {
        rows: Vec<Row>,
        next: Option<Cursor>,
    },
    Found(Row),
    NotFound,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Failure {
    Unavailable(String),
    InvalidCursor,
    InvalidQuery,
    TooLarge,
}

pub(crate) fn read(ledger: &Ledger, query: &Query) -> Result<Reply> {
    store::history(ledger, |tx| match query {
        Query::Page {
            kind,
            scope,
            after,
            max_bytes,
        } => page(tx, *kind, scope, after.as_ref(), *max_bytes),
        Query::Exact { kind, key } => exact(tx, *kind, key),
    })
    .map_err(|error| Failure::Unavailable(error.to_string()))?
}

fn exact(tx: &Transaction<'_>, kind: Kind, key: &Key) -> StoreResult<Result<Reply>> {
    let found = match (kind, key) {
        (Kind::Item, Key::Id(id)) => tables::item(tx, id)?.map(|value| row(key.clone(), value)),
        (Kind::Ticket, Key::Id(id)) => tables::ticket(tx, id)?.map(|value| row(key.clone(), value)),
        (Kind::Ticket, Key::Request(id)) => {
            tables::ticket_by_request(tx, id)?.map(|value| row(Key::Id(value.id.clone()), value))
        }
        (Kind::Job, Key::Id(id)) => job_store::load(tx, id)?.map(|value| row(key.clone(), value)),
        (
            Kind::Mark,
            Key::Mark {
                pane,
                item,
                session,
            },
        ) => host_store::history_mark(tx, (pane, item.as_deref(), session.as_deref()))?
            .map(|value| row(key.clone(), value)),
        (Kind::Member, Key::Member { item_id, kind }) => {
            lead_history::member(tx, item_id, kind)?.map(|value| row(key.clone(), value))
        }
        (
            Kind::Receipt,
            Key::Receipt {
                lead_id,
                repository,
                number,
            },
        ) if valid_number(*number) => {
            lead_receipts::history_receipt(tx, lead_id, repository, *number)?
                .map(|value| row(key.clone(), value))
        }
        _ => return Ok(Err(Failure::InvalidQuery)),
    };
    let Some(found) = found.transpose()? else {
        return Ok(Ok(Reply::NotFound));
    };
    let reply = Reply::Found(found);
    if serde_json::to_vec(&reply)?.len() > EXACT_LIMIT_BYTES {
        return Ok(Err(Failure::TooLarge));
    }
    Ok(Ok(reply))
}

fn row(key: Key, value: impl Serialize) -> StoreResult<Row> {
    Ok(Row {
        key,
        value: Some(serde_json::to_value(value)?),
    })
}

fn valid_number(number: u64) -> bool {
    number > 0 && i64::try_from(number).is_ok()
}

fn page(
    tx: &Transaction<'_>,
    kind: Kind,
    scope: &Scope,
    after: Option<&Cursor>,
    max_bytes: usize,
) -> StoreResult<Result<Reply>> {
    if after.is_some_and(|cursor| !cursor.matches(kind, scope)) {
        return Ok(Err(Failure::InvalidCursor));
    }
    let mut page = Page::new(kind, scope, max_bytes)?;
    let key = after.map(|cursor| &cursor.key);
    match (kind, scope, key) {
        (Kind::Item, Scope::All, None | Some(Key::Id(_))) => {
            tables::history_items(tx, id_after(key), ROW_LIMIT, |value, more| {
                page.push(Key::Id(value.id.clone()), value, None, more)
            })?;
        }
        (Kind::Ticket, Scope::All, None | Some(Key::Id(_))) => {
            tables::history_tickets(tx, id_after(key), ROW_LIMIT, |value, more| {
                page.push(Key::Id(value.id.clone()), value, None, more)
            })?;
        }
        (Kind::Job, Scope::All, None | Some(Key::Id(_))) => {
            job_store::history_jobs(tx, id_after(key), ROW_LIMIT, |value, more| {
                page.push(Key::Id(value.id.clone()), value, None, more)
            })?;
        }
        (Kind::Mark, Scope::All | Scope::Pane(_), None | Some(Key::Mark { .. })) => {
            let pane_filter = if let Scope::Pane(pane) = scope {
                Some(pane.as_str())
            } else {
                None
            };
            let after = if let Some(Key::Mark {
                pane,
                item,
                session,
            }) = key
            {
                Some((pane.as_str(), item.as_deref(), session.as_deref()))
            } else {
                None
            };
            host_store::history_marks(tx, pane_filter, after, ROW_LIMIT, |value, more| {
                let key = Key::Mark {
                    pane: value.pane.clone(),
                    item: value.item.clone(),
                    session: value.session.clone(),
                };
                page.push(key, value, None, more)
            })?;
        }
        (Kind::Member, Scope::All, None | Some(Key::Member { .. })) => {
            page_members(tx, lead_history::HistoryScope::All, after, &mut page)?;
        }
        (Kind::Member, Scope::Lead(lead), None | Some(Key::Member { .. })) => {
            page_members(
                tx,
                lead_history::HistoryScope::Team(Some(lead)),
                after,
                &mut page,
            )?;
        }
        (Kind::Member, Scope::Unattributed, None | Some(Key::Member { .. })) => {
            page_members(tx, lead_history::HistoryScope::Team(None), after, &mut page)?;
        }
        (Kind::Receipt, Scope::All | Scope::Lead(_), None | Some(Key::Receipt { .. })) => {
            let lead_filter = if let Scope::Lead(lead) = scope {
                Some(lead.as_str())
            } else {
                None
            };
            page_receipts(tx, lead_filter, key, &mut page)?;
        }
        _ => return Ok(Err(Failure::InvalidQuery)),
    }
    Ok(page.finish())
}

fn id_after(key: Option<&Key>) -> Option<&str> {
    if let Some(Key::Id(id)) = key {
        Some(id)
    } else {
        None
    }
}

fn page_members(
    tx: &Transaction<'_>,
    scope: lead_history::HistoryScope<'_>,
    after: Option<&Cursor>,
    page: &mut Page<'_>,
) -> StoreResult<()> {
    let after = after.and_then(|cursor| {
        if let Key::Member { item_id, kind } = &cursor.key {
            Some((
                cursor.created_ms.unwrap_or_default(),
                item_id.as_str(),
                kind.as_str(),
            ))
        } else {
            None
        }
    });
    lead_history::history_members(tx, scope, after, ROW_LIMIT, |value, more| {
        let key = Key::Member {
            item_id: value.item_id.clone(),
            kind: value.kind.clone(),
        };
        let created_ms =
            matches!(scope, lead_history::HistoryScope::Team(_)).then_some(value.created_ms);
        page.push(key, value, created_ms, more)
    })
}

fn page_receipts(
    tx: &Transaction<'_>,
    lead: Option<&str>,
    key: Option<&Key>,
    page: &mut Page<'_>,
) -> StoreResult<()> {
    let after = if let Some(Key::Receipt {
        lead_id,
        repository,
        number,
    }) = key
    {
        Some((lead_id.as_str(), repository.as_str(), *number))
    } else {
        None
    };
    lead_receipts::history_receipts(tx, lead, after, ROW_LIMIT, |lead_id, value, more| {
        let key = Key::Receipt {
            lead_id,
            repository: value.repository.clone(),
            number: value.number,
        };
        page.push(key, value, None, more)
    })
}

impl Cursor {
    fn matches(&self, kind: Kind, scope: &Scope) -> bool {
        if self.version != CURSOR_VERSION || self.kind != kind || &self.scope != scope {
            return false;
        }
        match (scope, &self.key) {
            (Scope::Lead(_) | Scope::Unattributed, Key::Member { .. }) => self
                .created_ms
                .is_some_and(|created| i64::try_from(created).is_ok()),
            (Scope::Pane(expected), Key::Mark { pane, .. }) => {
                expected == pane && self.created_ms.is_none()
            }
            (
                Scope::Lead(expected),
                Key::Receipt {
                    lead_id, number, ..
                },
            ) => expected == lead_id && valid_number(*number) && self.created_ms.is_none(),
            (Scope::All, Key::Receipt { number, .. }) => {
                valid_number(*number) && self.created_ms.is_none()
            }
            _ => self.created_ms.is_none(),
        }
    }
}

struct Page<'a> {
    kind: Kind,
    scope: &'a Scope,
    max_bytes: usize,
    envelope_bytes: usize,
    rows_bytes: usize,
    rows: Vec<Row>,
    next: Option<Cursor>,
    too_large: bool,
}

impl<'a> Page<'a> {
    fn new(kind: Kind, scope: &'a Scope, max_bytes: usize) -> StoreResult<Self> {
        let empty = Reply::Page {
            rows: Vec::new(),
            next: None,
        };
        let envelope_bytes = serde_json::to_vec(&empty)?.len();
        let max_bytes = max_bytes.min(PAGE_LIMIT_BYTES);
        Ok(Self {
            kind,
            scope,
            max_bytes,
            envelope_bytes,
            rows_bytes: 0,
            rows: Vec::new(),
            next: None,
            too_large: envelope_bytes > max_bytes,
        })
    }

    fn push(
        &mut self,
        key: Key,
        value: impl Serialize,
        created_ms: Option<u64>,
        more: bool,
    ) -> StoreResult<bool> {
        let mut row = row(key, value)?;
        let next = more.then(|| Cursor {
            version: CURSOR_VERSION,
            kind: self.kind,
            scope: self.scope.clone(),
            key: row.key.clone(),
            created_ms,
        });
        // Measure the whole reply, replacing the empty array and its `null` cursor.
        let mut page_bytes = self.envelope_bytes;
        if let Some(cursor) = &next {
            page_bytes = page_bytes - "null".len() + serde_json::to_vec(cursor)?.len();
        }
        let mut row_bytes = serde_json::to_vec(&row)?.len();
        if page_bytes + row_bytes > self.max_bytes {
            row.value = None;
            row_bytes = serde_json::to_vec(&row)?.len();
        }
        let separator = usize::from(!self.rows.is_empty());
        if page_bytes + self.rows_bytes + separator + row_bytes > self.max_bytes {
            self.too_large = self.rows.is_empty();
            return Ok(false);
        }
        self.rows_bytes += separator + row_bytes;
        self.rows.push(row);
        self.next = next;
        Ok(more)
    }

    fn finish(self) -> Result<Reply> {
        if self.too_large {
            Err(Failure::TooLarge)
        } else {
            Ok(Reply::Page {
                rows: self.rows,
                next: self.next,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{done::Mark, items::Item, jobs::Job, work::Ticket};
    use rusqlite::params;
    use serde_json::json;

    const BUDGET: usize = 1200;

    fn seed_items(ledger: &Ledger, large: Option<&str>) -> StoreResult<()> {
        store::write(ledger, |tx| {
            let items = ["c", "b", "a"].map(|id| Item {
                id: id.into(),
                kind: "agent".into(),
                host: "local".into(),
                pane: id.into(),
                created_ms: 10,
                closed_ms: (id != "a").then_some(20),
                name: Some(if id == "a" {
                    large.map_or_else(padding, str::to_owned)
                } else {
                    padding()
                }),
                ..Item::default()
            });
            tables::sync_items(tx, &items)
        })
    }

    fn seed_tickets(ledger: &Ledger) -> StoreResult<()> {
        store::write(ledger, |tx| {
            for id in ["c", "a", "b"] {
                let closed = id != "a";
                let ticket: Ticket = serde_json::from_value(json!({
                    "id": id, "finished_ms": closed.then_some(20), "created_ms": 10,
                    "request": {"id": format!("request-{id}"), "cwd": "/", "owner": "owner",
                                "action": {"type": "job", "cmd": ["echo", padding()]}},
                    "state": if closed { "admitted" } else { "pending" },
                    "waiting": false, "notified": false
                }))?;
                tables::put_ticket(tx, &ticket)?;
            }
            Ok(())
        })
    }

    fn seed_jobs(ledger: &Ledger) -> StoreResult<()> {
        store::write(ledger, |tx| {
            for id in ["c", "a", "b"] {
                let closed = id != "a";
                let job: Job = serde_json::from_value(json!({
                    "id": id, "cmd": ["echo", padding()], "cwd": "/", "host": "local",
                    "owner": "owner", "pane": id, "started_ms": 10,
                    "ended_ms": closed.then_some(20), "state": if closed { "idle" } else { "working" }
                }))?;
                job_store::save(tx, &job)?;
            }
            Ok(())
        })
    }

    fn seed_marks(ledger: &Ledger) -> StoreResult<()> {
        let mut marks = std::collections::BTreeMap::new();
        for (pane, item, session) in [
            ("a", None, None),
            ("a", Some("item"), None),
            ("a", Some("item"), Some("session")),
            ("b", None, Some("session")),
        ] {
            let mark: Mark = serde_json::from_value(json!({
                "pane": pane, "item": item, "session": session, "marked_ms": 10,
                "closed_ms": item.map(|_| 20), "name": padding()
            }))?;
            marks.insert(crate::done::key(&mark), mark);
        }
        host_store::put_marks(ledger, &marks)?;
        // Rows under another owner must never appear in this host's history.
        store::write(ledger, |tx| {
            tx.execute("INSERT INTO host_marks (row_key) VALUES ('other')", [])?;
            tx.execute(
                "INSERT INTO host_marks_entries (owner, position, row_key, pane, marked_ms,
                     done_turn_present, signal_present, signal_delivered, branch_present,
                     detached, reply_present, native_done)
                 VALUES ('other', 0, 'other/0', 'z', 10, 0, 0, 0, 0, 0, 0, 0)",
                [],
            )?;
            Ok(())
        })
    }

    fn seed_members(ledger: &Ledger) -> StoreResult<()> {
        store::write(ledger, |tx| {
            for (id, kind, lead, created, closed) in [
                ("a", "agent", Some("lead"), 20, Some(40)),
                ("b", "job", Some("lead"), 10, None),
                ("a", "job", Some("lead"), 10, Some(40)),
                ("c", "agent", Some("other"), 10, Some(40)),
                ("d", "agent", None, 10, None),
                ("e", "job", None, 10, Some(40)),
            ] {
                tx.execute(
                    "INSERT INTO lead_members (item_id, kind, host, pane, owner_pane,
                         lead_id, repository, created_ms, closed_ms, recorded_ms)
                     VALUES (?1, ?2, 'local', ?1, 'owner', ?3, ?4, ?5, ?6, 40)",
                    params![id, kind, lead, padding(), created, closed],
                )?;
            }
            Ok(())
        })
    }

    fn seed_receipts(ledger: &Ledger) -> StoreResult<()> {
        store::write(ledger, |tx| {
            for (lead, repository, number, merged) in [
                ("b", "org/a", 1, None),
                ("a", "org/b", 1, Some(20)),
                ("a", "org/a", 2, Some(20)),
                ("a", "org/a", 1, None),
            ] {
                tx.execute(
                    "INSERT INTO lead_receipts (lead_id, repository, number, member_id,
                         head_ref, merged_ms, workers_closed, jobs_closed, recorded_ms)
                     VALUES (?1, ?2, ?3, 'member', ?4, ?5, 0, 0, 20)",
                    params![lead, repository, number, padding(), merged],
                )?;
            }
            Ok(())
        })
    }

    fn padding() -> String {
        "x".repeat(540)
    }

    fn id(value: &str) -> Key {
        Key::Id(value.into())
    }

    fn mark(pane: &str, item: Option<&str>, session: Option<&str>) -> Key {
        Key::Mark {
            pane: pane.into(),
            item: item.map(str::to_owned),
            session: session.map(str::to_owned),
        }
    }

    fn member(item_id: &str, kind: &str) -> Key {
        Key::Member {
            item_id: item_id.into(),
            kind: kind.into(),
        }
    }

    fn receipt(lead_id: &str, repository: &str, number: u64) -> Key {
        Key::Receipt {
            lead_id: lead_id.into(),
            repository: repository.into(),
            number,
        }
    }

    fn query(kind: Kind, scope: Scope, after: Option<Cursor>) -> Query {
        Query::Page {
            kind,
            scope,
            after,
            max_bytes: BUDGET,
        }
    }

    fn walk(ledger: &Ledger, kind: Kind, scope: &Scope, expected: &[Key]) {
        let mut after = None;
        let mut keys = Vec::new();
        // At least one row per nonfinal page, so more calls than rows indicate a bad cursor.
        for _ in expected {
            let reply = read(ledger, &query(kind, scope.clone(), after)).unwrap();
            assert!(serde_json::to_vec(&reply).unwrap().len() <= BUDGET);
            let Reply::Page { rows, next } = reply else {
                panic!("expected a page")
            };
            assert!(rows.iter().all(|row| row.value.is_some()));
            keys.extend(rows.into_iter().map(|row| row.key));
            after = next;
            if after.is_none() {
                break;
            }
        }
        assert_eq!(keys, expected);
        assert!(after.is_none());
    }

    #[test]
    fn history_items_page_by_id() {
        let ledger = Ledger::temporary();
        seed_items(&ledger, None).unwrap();
        walk(
            &ledger,
            Kind::Item,
            &Scope::All,
            &[id("a"), id("b"), id("c")],
        );
    }

    #[test]
    fn history_tickets_page_by_id() {
        let ledger = Ledger::temporary();
        seed_tickets(&ledger).unwrap();
        walk(
            &ledger,
            Kind::Ticket,
            &Scope::All,
            &[id("a"), id("b"), id("c")],
        );
    }

    #[test]
    fn history_jobs_page_by_id() {
        let ledger = Ledger::temporary();
        seed_jobs(&ledger).unwrap();
        walk(
            &ledger,
            Kind::Job,
            &Scope::All,
            &[id("a"), id("b"), id("c")],
        );
    }

    #[test]
    fn history_marks_page_by_local_identity() {
        let ledger = Ledger::temporary();
        seed_marks(&ledger).unwrap();
        let scoped = [
            mark("a", None, None),
            mark("a", Some("item"), None),
            mark("a", Some("item"), Some("session")),
        ];
        let expected = [scoped.as_slice(), &[mark("b", None, Some("session"))]].concat();
        walk(&ledger, Kind::Mark, &Scope::All, &expected);
        walk(&ledger, Kind::Mark, &Scope::Pane("a".into()), &scoped);
    }

    #[test]
    fn history_members_page_by_primary_key_and_team_order() {
        let ledger = Ledger::temporary();
        seed_members(&ledger).unwrap();
        walk(
            &ledger,
            Kind::Member,
            &Scope::All,
            &[
                member("a", "agent"),
                member("a", "job"),
                member("b", "job"),
                member("c", "agent"),
                member("d", "agent"),
                member("e", "job"),
            ],
        );
        walk(
            &ledger,
            Kind::Member,
            &Scope::Lead("lead".into()),
            &[member("a", "job"), member("b", "job"), member("a", "agent")],
        );
        walk(
            &ledger,
            Kind::Member,
            &Scope::Unattributed,
            &[member("d", "agent"), member("e", "job")],
        );
    }

    #[test]
    fn history_receipts_page_by_primary_key() {
        let ledger = Ledger::temporary();
        seed_receipts(&ledger).unwrap();
        walk(
            &ledger,
            Kind::Receipt,
            &Scope::All,
            &[
                receipt("a", "org/a", 1),
                receipt("a", "org/a", 2),
                receipt("a", "org/b", 1),
                receipt("b", "org/a", 1),
            ],
        );
    }

    #[test]
    fn history_receipts_page_within_one_lead() {
        let ledger = Ledger::temporary();
        seed_receipts(&ledger).unwrap();
        walk(
            &ledger,
            Kind::Receipt,
            &Scope::Lead("a".into()),
            &[
                receipt("a", "org/a", 1),
                receipt("a", "org/a", 2),
                receipt("a", "org/b", 1),
            ],
        );
    }

    #[test]
    fn history_oversized_row_emits_a_key_and_advances() {
        let ledger = Ledger::temporary();
        seed_items(&ledger, Some(&"\"".repeat(PAGE_LIMIT_BYTES))).unwrap();
        let reply = read(
            &ledger,
            &Query::Page {
                kind: Kind::Item,
                scope: Scope::All,
                after: None,
                max_bytes: usize::MAX,
            },
        )
        .unwrap();
        assert!(serde_json::to_vec(&reply).unwrap().len() <= PAGE_LIMIT_BYTES);
        let Reply::Page { rows, next: None } = reply else {
            panic!("expected the complete page")
        };
        let [large, first, last] = rows.as_slice() else {
            panic!("expected three rows")
        };
        assert_eq!(
            large,
            &Row {
                key: id("a"),
                value: None
            }
        );
        assert_eq!(first.key, id("b"));
        assert_eq!(last.key, id("c"));
        assert!(first.value.is_some() && last.value.is_some());
    }

    #[test]
    fn history_exact_and_ticket_by_request() {
        let ledger = Ledger::temporary();
        seed_items(&ledger, None).unwrap();
        seed_tickets(&ledger).unwrap();
        seed_jobs(&ledger).unwrap();
        seed_receipts(&ledger).unwrap();
        for (kind, key) in [
            (Kind::Item, id("a")),
            (Kind::Ticket, id("a")),
            (Kind::Job, id("a")),
            (Kind::Receipt, receipt("b", "org/a", 1)),
        ] {
            let reply = read(
                &ledger,
                &Query::Exact {
                    kind,
                    key: key.clone(),
                },
            )
            .unwrap();
            assert!(
                matches!(reply, Reply::Found(Row { key: found, value: Some(_) }) if key == found)
            );
        }
        let by_request = read(
            &ledger,
            &Query::Exact {
                kind: Kind::Ticket,
                key: Key::Request("request-b".into()),
            },
        );
        assert_eq!(
            by_request,
            read(
                &ledger,
                &Query::Exact {
                    kind: Kind::Ticket,
                    key: id("b")
                }
            )
        );
        assert!(matches!(by_request, Ok(Reply::Found(_))));
        assert_eq!(
            read(
                &ledger,
                &Query::Exact {
                    kind: Kind::Item,
                    key: id("missing")
                }
            ),
            Ok(Reply::NotFound)
        );
    }

    #[test]
    fn history_exact_marks_distinguish_null_and_members_distinguish_kind() {
        let ledger = Ledger::temporary();
        seed_marks(&ledger).unwrap();
        seed_members(&ledger).unwrap();
        let key = mark("a", None, None);
        let reply = read(
            &ledger,
            &Query::Exact {
                kind: Kind::Mark,
                key: key.clone(),
            },
        )
        .unwrap();
        assert!(matches!(reply, Reply::Found(Row { key: found, value: Some(_) }) if key == found));
        let empty = Query::Exact {
            kind: Kind::Mark,
            key: mark("a", Some(""), None),
        };
        assert_eq!(read(&ledger, &empty), Ok(Reply::NotFound));
        for kind in ["agent", "job"] {
            let key = member("a", kind);
            let reply = read(
                &ledger,
                &Query::Exact {
                    kind: Kind::Member,
                    key: key.clone(),
                },
            )
            .unwrap();
            let Reply::Found(Row {
                key: found,
                value: Some(value),
            }) = reply
            else {
                panic!("expected a member")
            };
            assert_eq!(found, key);
            assert_eq!(value.get("kind"), Some(&json!(kind)));
        }
    }

    #[test]
    fn history_exact_rejects_a_value_over_the_limit() {
        let ledger = Ledger::temporary();
        seed_items(&ledger, Some(&"x".repeat(EXACT_LIMIT_BYTES))).unwrap();
        let query = Query::Exact {
            kind: Kind::Item,
            key: id("a"),
        };
        assert_eq!(read(&ledger, &query), Err(Failure::TooLarge));
    }

    #[test]
    fn history_cursor_is_bound_to_kind_and_scope() {
        let ledger = Ledger::temporary();
        seed_members(&ledger).unwrap();
        let scope = Scope::Lead("lead".into());
        let reply = read(&ledger, &query(Kind::Member, scope, None)).unwrap();
        let Reply::Page {
            next: Some(after), ..
        } = reply
        else {
            panic!("expected a cursor")
        };
        assert_eq!(
            read(
                &ledger,
                &query(Kind::Member, Scope::All, Some(after.clone()))
            ),
            Err(Failure::InvalidCursor)
        );
        assert_eq!(
            read(
                &ledger,
                &query(Kind::Mark, Scope::Lead("lead".into()), Some(after))
            ),
            Err(Failure::InvalidCursor)
        );
    }

    #[test]
    fn history_unsupported_combinations_are_invalid_queries() {
        let ledger = Ledger::temporary();
        seed_items(&ledger, None).unwrap();
        let wrong_key = Query::Exact {
            kind: Kind::Item,
            key: Key::Request("a".into()),
        };
        let scope = Scope::Lead("lead".into());
        for query in [
            wrong_key,
            query(Kind::Item, scope, None),
            query(
                Kind::Item,
                Scope::All,
                Some(Cursor {
                    version: CURSOR_VERSION,
                    kind: Kind::Item,
                    scope: Scope::All,
                    key: mark("pane", None, None),
                    created_ms: None,
                }),
            ),
        ] {
            assert_eq!(read(&ledger, &query), Err(Failure::InvalidQuery));
        }
    }

    #[test]
    fn history_missing_store_is_unavailable_without_creation() {
        let ledger = Ledger::temporary();
        assert!(!ledger.dir.exists());
        assert!(matches!(
            read(&ledger, &query(Kind::Item, Scope::All, None)),
            Err(Failure::Unavailable(_))
        ));
        assert!(!ledger.dir.join("state.db").exists());
        assert!(!ledger.dir.exists());
    }

    #[test]
    fn history_page_does_not_change_rows_or_revision() {
        let ledger = Ledger::temporary();
        seed_items(&ledger, None).unwrap();
        let inspect = |tx: &Transaction<'_>| -> StoreResult<_> {
            let revision: i64 = tx.query_row(
                "SELECT revision FROM store_revision WHERE id = 1",
                [],
                |row| row.get(0),
            )?;
            Ok((
                tx.total_changes(),
                revision,
                serde_json::to_value(tables::items(tx)?)?,
            ))
        };
        let before = store::history(&ledger, inspect).unwrap();
        assert_eq!(before.0, 0);
        let result = read(&ledger, &query(Kind::Item, Scope::All, None)).unwrap();
        assert!(matches!(result, Reply::Page { next: Some(_), .. }));
        assert_eq!(store::history(&ledger, inspect).unwrap(), before);
        assert!(store::history(&ledger, |tx| Ok(tx.execute("DELETE FROM items", [])?)).is_err());
        assert_eq!(store::history(&ledger, inspect).unwrap(), before);
    }
}

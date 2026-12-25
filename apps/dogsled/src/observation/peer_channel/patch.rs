//! A peer export as a change to the export sent before it on the same channel. Settled
//! history does not change between revisions, so after the first export a revision costs
//! about what changed in it. The receiver rebuilds the exact export, so no reader of a
//! peer's handoffs, jobs or holds sees anything different.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};

/// The change from one JSON value to the next.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Patch {
    /// The next value in full.
    Set(Value),
    /// An object: the members that changed or are new, and the names of those removed.
    Fields {
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        changed: BTreeMap<String, Patch>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        removed: Vec<String>,
    },
    /// An array, built in order from runs of the previous elements and new ones.
    Items(Vec<Run>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Run {
    /// This many previous elements, from this index.
    Keep(usize, usize),
    /// The previous element at this index, changed.
    Edit(usize, Box<Patch>),
    /// Elements that the previous array does not have.
    New(Vec<Value>),
}

/// The change from `base` to `next`: applied to `base`, it gives `next` exactly.
pub(super) fn between(base: &Value, next: &Value) -> Patch {
    diff(base, next).unwrap_or_else(|| Patch::Fields {
        changed: BTreeMap::new(),
        removed: Vec::new(),
    })
}

/// `base` changed by `patch`. A patch that does not fit `base` is refused. Each previous
/// element is used at most once, so the result is never larger than both together.
pub(super) fn apply(base: Value, patch: Patch) -> Result<Value> {
    match patch {
        Patch::Set(value) => Ok(value),
        Patch::Fields { changed, removed } => {
            let Value::Object(mut members) = base else {
                return Err(mismatch());
            };
            for key in removed {
                members.remove(&key).ok_or_else(mismatch)?;
            }
            for (key, patch) in changed {
                let value = match patch {
                    Patch::Set(value) => value,
                    patch => apply(members.remove(&key).ok_or_else(mismatch)?, patch)?,
                };
                members.insert(key, value);
            }
            Ok(Value::Object(members))
        }
        Patch::Items(runs) => {
            let Value::Array(previous) = base else {
                return Err(mismatch());
            };
            let mut previous: Vec<Option<Value>> = previous.into_iter().map(Some).collect();
            let mut take = |index: usize| {
                previous
                    .get_mut(index)
                    .and_then(Option::take)
                    .ok_or_else(mismatch)
            };
            let mut items = Vec::new();
            for run in runs {
                match run {
                    Run::Keep(from, len) => {
                        for index in from..from.checked_add(len).ok_or_else(mismatch)? {
                            items.push(take(index)?);
                        }
                    }
                    Run::Edit(index, patch) => items.push(apply(take(index)?, *patch)?),
                    Run::New(values) => items.extend(values),
                }
            }
            Ok(Value::Array(items))
        }
    }
}

/// The serialized length of `value`, without keeping the bytes.
pub(super) fn size(value: &impl Serialize) -> usize {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    // Writing JSON to a counter cannot fail for a `Value` or a `Patch`.
    let _ = serde_json::to_writer(&mut count, value);
    count.0
}

fn mismatch() -> Error {
    Error::Invalid("peer export patch does not fit the previous export".into())
}

fn diff(base: &Value, next: &Value) -> Option<Patch> {
    match (base, next) {
        (Value::Object(base), Value::Object(next)) => fields(base, next),
        (Value::Array(base), Value::Array(next)) => items(base, next),
        _ if base == next => None,
        _ => Some(Patch::Set(next.clone())),
    }
}

/// Whether a patch keeps any part of the previous value.
fn reuses(patch: &Patch) -> bool {
    !matches!(patch, Patch::Set(_))
}

fn fields(base: &Map<String, Value>, next: &Map<String, Value>) -> Option<Patch> {
    let mut changed = BTreeMap::new();
    let mut reused = false;
    for (key, value) in next {
        let patch = match base.get(key) {
            Some(old) => {
                let Some(patch) = diff(old, value) else {
                    reused = true;
                    continue;
                };
                patch
            }
            None => Patch::Set(value.clone()),
        };
        reused |= reuses(&patch);
        changed.insert(key.clone(), patch);
    }
    let removed: Vec<String> = base
        .keys()
        .filter(|key| !next.contains_key(*key))
        .cloned()
        .collect();
    if changed.is_empty() && removed.is_empty() {
        None
    } else if reused {
        Some(Patch::Fields { changed, removed })
    } else {
        Some(Patch::Set(Value::Object(next.clone())))
    }
}

fn items(base: &[Value], next: &[Value]) -> Option<Patch> {
    if base == next {
        return None;
    }
    // First claim, for each element, an equal previous element that nothing else uses.
    let mut free: HashMap<&Value, VecDeque<usize>> = HashMap::new();
    for (index, value) in base.iter().enumerate() {
        free.entry(value).or_default().push_back(index);
    }
    let mut used = vec![false; base.len()];
    let found: Vec<Option<usize>> = next
        .iter()
        .map(|value| {
            let index = free.get_mut(value)?.pop_front()?;
            used[index] = true;
            Some(index)
        })
        .collect();
    let mut runs: Vec<Run> = Vec::new();
    // The previous element after the last one used. A changed element usually sits there.
    let mut after = 0;
    for (value, found) in next.iter().zip(found) {
        if let Some(index) = found {
            match runs.last_mut() {
                Some(Run::Keep(from, len)) if *from + *len == index => *len += 1,
                _ => runs.push(Run::Keep(index, 1)),
            }
            after = index + 1;
            continue;
        }
        let edit = base
            .get(after)
            .filter(|_| !used[after])
            .and_then(|old| diff(old, value))
            .filter(|patch| reuses(patch) && size(patch) < size(value));
        if let Some(patch) = edit {
            used[after] = true;
            runs.push(Run::Edit(after, Box::new(patch)));
            after += 1;
        } else if let Some(Run::New(values)) = runs.last_mut() {
            values.push(value.clone());
        } else {
            runs.push(Run::New(vec![value.clone()]));
        }
    }
    if runs.iter().all(|run| matches!(run, Run::New(_))) {
        return Some(Patch::Set(Value::Array(next.to_vec())));
    }
    Some(Patch::Items(runs))
}

#[cfg(test)]
mod tests {
    use super::{Patch, apply, between, size};
    use serde_json::{Value, json};

    fn job(id: u64, state: &str) -> Value {
        json!({"id": format!("job-{id}"), "state": state, "cmd": ["cargo", "test", "x".repeat(400)],
               "ended_ms": (state == "ended").then_some(id)})
    }

    fn rebuilt(base: &Value, next: &Value) -> (Value, usize) {
        let patch = between(base, next);
        let wire: Patch = serde_json::from_value(serde_json::to_value(&patch).unwrap()).unwrap();
        (apply(base.clone(), wire).unwrap(), size(&patch))
    }

    #[test]
    fn a_patch_rebuilds_the_next_export_and_costs_what_changed() {
        let history: Vec<Value> = (0..1000).map(|id| job(id, "ended")).collect();
        let base =
            json!({"local_revision": 1, "local": {"host": {"sampled_ms": 10, "jobs": history}}});
        let mut next = base.clone();
        next["local_revision"] = json!(2);
        let host = &mut next["local"]["host"];
        host["sampled_ms"] = json!(20);
        let jobs = host["jobs"].as_array_mut().unwrap();
        jobs.remove(0);
        jobs[500]["state"] = json!("blocked");
        jobs.insert(0, job(1000, "running"));
        jobs.push(job(1001, "running"));
        let (value, bytes) = rebuilt(&base, &next);
        assert_eq!(value, next);
        let full = size(&next);
        assert!(bytes * 100 < full, "patch {bytes} of {full} bytes");

        let (value, bytes) = rebuilt(&next, &next);
        assert_eq!(
            value, next,
            "an unchanged export is sent again as an empty patch"
        );
        assert!(bytes < 32);
    }

    #[test]
    fn a_patch_keeps_duplicates_types_and_removals_exact() {
        let base = json!({"a": [1, 1, {"x": 1}, [2, 3]], "b": "gone", "c": {"d": null}});
        let next = json!({"a": [1, {"x": 2, "y": [1]}, 1, 1, [3]], "c": {"d": 0}, "e": []});
        assert_eq!(rebuilt(&base, &next).0, next);
        assert_eq!(rebuilt(&json!([1, 2]), &json!({"a": 1})).0, json!({"a": 1}));
        let reused = serde_json::from_value(json!({"items": [{"keep": [0, 1]}, {"keep": [0, 1]}]}));
        assert!(
            apply(json!([1, 2]), reused.unwrap()).is_err(),
            "an element is used once"
        );
        let missing = serde_json::from_value(json!({"fields": {"removed": ["z"]}}));
        assert!(apply(json!({"a": 1}), missing.unwrap()).is_err());
    }
}

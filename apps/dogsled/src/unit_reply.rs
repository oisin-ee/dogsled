//! Execution evidence, not task policy. Read exactly the acknowledged Pi branch and
//! retain its final reply atomically with the host acknowledgement.

use crate::error::Result;
use crate::ledger::Ledger;
use crate::unit_transport::{Seed, TerminalAck, conflict};
use crate::work::Launch;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead as _, BufReader, Read as _};
use std::path::Path;

const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;
const MAX_LINE: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Receipt {
    pub ack: TerminalAck,
    pub session_id: String,
    pub reply_entry_id: String,
    pub text: String,
}

/// Additive host evidence: the existing returned JSON object remains unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HostEvidence {
    Refused(Box<Refusal>),
    Stopped(Box<Stopped>),
    Returned(Box<Receipt>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refusal {
    pub kind: RefusalKind,
    pub launch: Launch,
    pub failed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalKind {
    Refused,
}

/// The host's proof that a confirmed launch ended without a sealed reply: its worker pane is
/// gone or another terminal replaced it, and no terminal receipt exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stopped {
    pub kind: StoppedKind,
    pub launch: Launch,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoppedKind {
    Stopped,
}

pub fn capture(
    ledger: &Ledger,
    launch: &Launch,
    seed: &Seed,
    ack: &TerminalAck,
    path: &str,
) -> Result<Receipt> {
    crate::unit_transport::validate_seed(seed, &launch.id, &launch.owner)?;
    if ack.execution != seed.execution
        || ack.unit_ref != seed.binding.contract
        || ack.digest != seed.exported.digest
        || ack.seal_entry_id.is_empty()
        || ack.session_leaf_id.is_empty()
    {
        return Err(conflict("terminal acknowledgement does not match seed"));
    }
    let session_directory = ledger
        .child("launches")
        .dir
        .join(format!("{}.sessions", launch.id));
    if std::fs::symlink_metadata(&session_directory)?
        .file_type()
        .is_symlink()
        || !std::fs::symlink_metadata(path)?.file_type().is_file()
    {
        return Err(conflict(
            "transcript and session directory must not be symbolic links",
        ));
    }
    let directory = session_directory.canonicalize()?;
    let path = Path::new(path).canonicalize()?;
    if path.parent() != Some(directory.as_path()) || path.extension().is_none_or(|e| e != "jsonl") {
        return Err(conflict(
            "transcript is outside this execution's session directory",
        ));
    }
    let file = std::fs::File::open(&path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > MAX_BYTES {
        return Err(conflict("transcript is not a bounded regular file"));
    }
    let entries = read_entries(file, launch)?;
    let (reply_entry_id, text) = correlated_reply(&entries, ack)?;
    Ok(Receipt {
        ack: ack.clone(),
        session_id: launch.id.clone(),
        reply_entry_id,
        text,
    })
}

fn read_entries(file: std::fs::File, launch: &Launch) -> Result<BTreeMap<String, Value>> {
    let mut reader = BufReader::new(file.take(MAX_BYTES + 1));
    let mut entries = BTreeMap::new();
    let mut header = None;
    let mut total = 0;
    loop {
        let mut line = String::new();
        let n = reader.by_ref().take(MAX_LINE + 1).read_line(&mut line)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if n as u64 > MAX_LINE || total > MAX_BYTES || !line.ends_with('\n') {
            return Err(conflict("transcript is partial or exceeds evidence bounds"));
        }
        let value: Value =
            serde_json::from_str(&line).map_err(|_| conflict("malformed transcript entry"))?;
        if header.is_none() {
            if value["type"] != "session"
                || value["version"] != 3
                || value["id"] != launch.id
                || value.get("parentSession").is_some()
                || value["cwd"]
                    .as_str()
                    .and_then(|p| Path::new(p).canonicalize().ok())
                    != Some(Path::new(&launch.cwd).canonicalize()?)
            {
                return Err(conflict("transcript header does not match fresh launch"));
            }
            header = Some(value);
            continue;
        }
        let id = value["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| conflict("transcript entry lacks identity"))?
            .to_owned();
        match value.get("parentId") {
            Some(Value::Null) => (),
            Some(Value::String(parent)) if entries.contains_key(parent) => (),
            _ => {
                return Err(conflict(
                    "transcript parent is missing, cyclic, or not append ordered",
                ));
            }
        }
        if entries.len() >= MAX_ENTRIES || entries.insert(id, value).is_some() {
            return Err(conflict(
                "transcript has duplicate identities or too many entries",
            ));
        }
    }
    if header.is_none() {
        return Err(conflict("transcript header is missing"));
    }
    Ok(entries)
}

fn correlated_reply(
    entries: &BTreeMap<String, Value>,
    ack: &TerminalAck,
) -> Result<(String, String)> {
    let mut current = ack.session_leaf_id.as_str();
    let mut seen = BTreeSet::new();
    let mut reply = None;
    // A successful `end_turn` result at the tail waits for the call it answers.
    let mut ended: Option<&str> = None;
    loop {
        if !seen.insert(current) {
            return Err(conflict("cyclic transcript ancestry"));
        }
        let entry = entries
            .get(current)
            .ok_or_else(|| conflict("acknowledged ancestry is not durable"))?;
        if current == ack.seal_entry_id {
            // Seal meaning belongs to the provider; only its acknowledged immutable entry
            // and ordering are checked here. Never infer a seal from transcript contents.
            if entry["type"] != "custom" {
                return Err(conflict("seal is not a persisted extension entry"));
            }
            break;
        }
        if reply.is_none()
            && !matches!(
                entry["type"].as_str(),
                Some(
                    "message"
                        | "custom"
                        | "usage"
                        | "label"
                        | "session_info"
                        | "model_change"
                        | "thinking_level_change"
                )
            )
        {
            return Err(conflict(
                "substantive boundary entry follows the final reply",
            ));
        }
        if reply.is_none() && entry["type"] == "message" {
            let message = &entry["message"];
            if let Some(call) = ended {
                reply = Some((current.to_owned(), end_turn_reply(message, call)?));
            } else if message["role"] == "toolResult"
                && message["toolName"]
                    .as_str()
                    .is_some_and(dogsled_contract::agents::is_end_turn_tool)
            {
                if message["isError"] == true {
                    return Err(conflict("the final end_turn call was refused"));
                }
                ended = Some(
                    message["toolCallId"]
                        .as_str()
                        .ok_or_else(|| conflict("end_turn result has no call identity"))?,
                );
            } else {
                reply = Some((current.to_owned(), text_reply(message)?));
            }
        }
        current = entry["parentId"]
            .as_str()
            .ok_or_else(|| conflict("seal is not an ancestor of the final reply"))?;
    }
    reply.ok_or_else(|| conflict("no reply after seal on acknowledged branch"))
}

/// The text of a final assistant message that makes no tool call.
fn text_reply(message: &Value) -> Result<String> {
    if message["role"] != "assistant" || message["stopReason"] != "stop" {
        return Err(conflict(
            "acknowledged boundary has no final assistant reply",
        ));
    }
    let blocks = message["content"]
        .as_array()
        .ok_or_else(|| conflict("final reply has no content"))?;
    if blocks.iter().any(|b| b["type"] == "toolCall") {
        return Err(conflict("tool-call message is not a final reply"));
    }
    let text = blocks
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    if text.trim().is_empty() {
        return Err(conflict("final reply is empty"));
    }
    Ok(text)
}

/// The message of the `end_turn(done)` call that `message` makes as its only tool call.
fn end_turn_reply(message: &Value, call: &str) -> Result<String> {
    if message["role"] != "assistant" {
        return Err(conflict("end_turn result does not follow its call"));
    }
    let calls: Vec<&Value> = message["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "toolCall")
        .collect();
    let [block] = calls.as_slice() else {
        return Err(conflict(
            "the final end_turn call is not the only tool call",
        ));
    };
    if block["id"] != call
        || !block["name"]
            .as_str()
            .is_some_and(dogsled_contract::agents::is_end_turn_tool)
    {
        return Err(conflict("end_turn result does not follow its call"));
    }
    if block["arguments"]["kind"] != "done" {
        return Err(conflict("the final end_turn is not done"));
    }
    block["arguments"]["message"]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| conflict("final reply is empty"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit_transport::{ExecutionRef, UnitRef};

    fn launch() -> Launch {
        Launch {
            validity: None,
            preparation_protocol: None,
            preparation: None,
            id: "r-1".into(),
            unit: None,
            action: crate::work::Action::Place,
            host: "local".into(),
            cwd: "/repo".into(),
            pane: Some("w2:p1".into()),
            terminal: Some("term_child".into()),
            workspace: None,
            workspace_name: None,
            owner: "w1:p1".into(),
            owner_host: None,
        }
    }

    fn receipt() -> Receipt {
        Receipt {
            ack: TerminalAck {
                execution: ExecutionRef {
                    executor: "dogsled".into(),
                    owner_id: "w1:p1".into(),
                    request_id: "r-1".into(),
                },
                unit_ref: UnitRef {
                    session_id: "s".into(),
                    unit_id: "u".into(),
                    revision: 1,
                    contract_entry_id: "e".into(),
                },
                digest: "d".into(),
                seal_entry_id: "seal".into(),
                session_leaf_id: "leaf".into(),
            },
            session_id: "r-1".into(),
            reply_entry_id: "reply".into(),
            text: "FINAL".into(),
        }
    }

    #[test]
    fn a_final_end_turn_done_is_the_reply_and_other_tails_are_refused() {
        let entries = |kind: &str, error: bool, calls: usize| {
            let call = serde_json::json!({"type":"toolCall","id":"c","name":"end_turn",
                "arguments":{"kind":kind,"message":" FINAL "}});
            [
                serde_json::json!({"type":"custom","id":"seal","parentId":null}),
                serde_json::json!({"type":"message","id":"reply","parentId":"seal","message":{"role":"assistant","stopReason":"toolUse","content":vec![call; calls]}}),
                serde_json::json!({"type":"message","id":"result","parentId":"reply","message":{"role":"toolResult","toolCallId":"c","toolName":"end_turn","isError":error,"content":[]}}),
                serde_json::json!({"type":"custom","id":"leaf","parentId":"result"}),
            ]
            .into_iter()
            .map(|entry| (entry["id"].as_str().unwrap().to_owned(), entry))
            .collect::<BTreeMap<_, _>>()
        };
        let ack = receipt().ack;
        assert_eq!(
            correlated_reply(&entries("done", false, 1), &ack).unwrap(),
            ("reply".to_owned(), "FINAL".to_owned())
        );
        for (kind, error, calls) in [("reply", false, 1), ("done", true, 1), ("done", false, 2)] {
            assert!(correlated_reply(&entries(kind, error, calls), &ack).is_err());
        }
    }

    #[test]
    fn host_evidence_variants_decode_only_as_themselves() {
        let variants = [
            HostEvidence::Refused(Box::new(Refusal {
                kind: RefusalKind::Refused,
                launch: launch(),
                failed: "native refusal".into(),
            })),
            HostEvidence::Stopped(Box::new(Stopped {
                kind: StoppedKind::Stopped,
                launch: launch(),
                reason: "worker pane closed without a final reply".into(),
            })),
            HostEvidence::Returned(Box::new(receipt())),
        ];
        for variant in &variants {
            let wire = serde_json::to_value(variant).unwrap();
            assert_eq!(
                &serde_json::from_value::<HostEvidence>(wire.clone()).unwrap(),
                variant
            );
        }
        let stopped = serde_json::to_value(&variants[1]).unwrap();
        assert_eq!(stopped["kind"], "stopped");
        assert!(serde_json::from_value::<Refusal>(stopped.clone()).is_err());
        assert!(serde_json::from_value::<Receipt>(stopped).is_err());
        let refused = serde_json::to_value(&variants[0]).unwrap();
        assert!(serde_json::from_value::<Stopped>(refused.clone()).is_err());
        assert!(serde_json::from_value::<Receipt>(refused).is_err());
        let returned = serde_json::to_value(&variants[2]).unwrap();
        assert!(serde_json::from_value::<Stopped>(returned.clone()).is_err());
        assert!(serde_json::from_value::<Refusal>(returned).is_err());
        // A refusal relabelled as stopped is not a stop: its fields differ.
        let mut relabelled = serde_json::to_value(&variants[0]).unwrap();
        relabelled["kind"] = serde_json::json!("stopped");
        assert!(serde_json::from_value::<HostEvidence>(relabelled).is_err());
    }
}

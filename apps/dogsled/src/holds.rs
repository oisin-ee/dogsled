//! Read-only resource ownership reports. Release decisions stay with each store.

use crate::error::Result;
use crate::ledger::Ledger;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub host: String,
    pub resource: String,
    pub owner: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_pane: Option<String>,
    pub code: String,
    pub reason: String,
    /// Run this command on `command_host`, as the recorded owner where required.
    pub next_command: String,
    pub command_host: String,
    pub command_argv: Vec<String>,
    #[serde(default)]
    pub request_id: Option<String>,
}

struct Rule {
    code: &'static str,
    reason: &'static str,
    command: &'static [&'static str],
    evidence: &'static [&'static str],
}

// Reporting policy only. A new reason is one entry; none changes release authority.
const RULES: &[Rule] = &[
    Rule {
        code: "preparation_claim",
        evidence: &[],
        reason: "matching preparation disposition missing; retirement releases ownership, not the task",
        command: &[
            "dogsled",
            "retire-preparation",
            "{id}",
            "--host",
            "{host}",
            "--reason",
            "release reported historical preparation claim",
        ],
    },
    Rule {
        code: "preparation_fenced",
        evidence: &[],
        reason: "preparation disposition is fenced; matching claim release remains pending",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "admission",
        evidence: &[],
        reason: "admission progress retained; execution outcome is not settled by inspection",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "queued_admission",
        evidence: &[],
        reason: "pending admission retains its request",
        command: &["dogsled", "cancel", "{id}"],
    },
    Rule {
        code: "placement",
        evidence: &[],
        reason: "placement journal awaits same-request replay",
        command: &["dogsled", "place", "--resume", "{id}"],
    },
    Rule {
        code: "placement_grant",
        evidence: &[],
        reason: "host-owned placement grant retained for same-request replay",
        command: &["dogsled", "place", "--resume", "{id}"],
    },
    Rule {
        code: "capacity",
        evidence: &[],
        reason: "admission reservation holds capacity until release or expiry",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "cancellation",
        evidence: &[],
        reason: "cancel intent retained; matching release acknowledgement pending",
        command: &["dogsled", "cancel", "{id}"],
    },
    Rule {
        code: "cancellation_held",
        evidence: &[],
        reason: "cancellation release cannot progress on its own; release stays held until its preparation is retired",
        command: &[
            "dogsled",
            "retire-preparation",
            "{id}",
            // A request cancelled before launch has no owner item, so only explicit
            // operator authority can retire it.
            "--cleanup",
            "--reason",
            "release held cancellation preparation",
        ],
    },
    Rule {
        code: "validity",
        evidence: &[],
        reason: "immutable request validity evidence retained; age alone does not release ownership",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "lead_validity",
        evidence: &[],
        reason: "ownerless lead validity retained; a lead has no parent pane",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "ordinary_reference_release",
        evidence: &[],
        reason: "awaiting origin reference release; ordinary result is retained at the origin",
        command: &["dogsled", "serve", "--once"],
    },
    Rule {
        code: "reference_release",
        evidence: &[],
        reason: "awaiting origin reference release acknowledgement",
        command: &["dogsled", "unit", "retry-reference-releases"],
    },
    Rule {
        code: "launch_reference",
        evidence: &[],
        reason: "awaiting origin reference release; provider must release the exact execution binding",
        command: &["dogsled", "unit", "settlements"],
    },
    Rule {
        code: "release_certificate",
        evidence: &[],
        reason: "origin release certificate retained as release evidence",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "checkout",
        evidence: &[],
        reason: "open child retains its resources",
        command: &["dogsled", "close", "{pane}", "--host", "{host}"],
    },
    Rule {
        code: "registered_checkout",
        evidence: &[],
        reason: "managed checkout registration retained; cleanup must revalidate ownership and content",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "job_checkout",
        evidence: &[],
        reason: "nonterminal job owns its checkout",
        command: &["dogsled", "stop", "{id}"],
    },
    Rule {
        code: "retained_branch",
        evidence: &[],
        reason: "closed child branch retained for integration or explicit drop",
        // The command runs on the owner's host, which knows the child's host by its own
        // Herdr machine ID. The item records that ID, so the command names no host.
        command: &["dogsled", "drop", "{id}"],
    },
    Rule {
        code: "preservation",
        evidence: &[],
        reason: "checkout retained by preservation or closure refusal",
        command: &["dogsled", "close", "{pane}", "--host", "{host}"],
    },
    Rule {
        code: "landed_dirty",
        evidence: &[],
        reason: "commits are landed; uncommitted changes remain in the checkout",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "unlinked",
        evidence: &[],
        reason: "checkout registration cannot prove safe removal",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "validity_unprovable",
        evidence: &[
            "job request validity is unprovable",
            "request validity changed",
        ],
        reason: "request validity is missing or changed; new execution refused",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "validity_expired",
        evidence: &["job request is older than 30 days"],
        reason: "request is older than 30 days; new execution refused",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "validity_future",
        evidence: &["job request creation time is ahead"],
        reason: "request creation time is ahead of the host clock; new execution refused",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "validity_clock",
        evidence: &["job validity clock is unavailable"],
        reason: "request validity clock is unavailable; new execution refused",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "validity_unsupported",
        evidence: &[
            "does not support job request validity",
            "unsupported non-job request validity protocol",
            "unsupported preparation validity envelope",
        ],
        reason: "request validity protocol is unsupported; new execution refused",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "completion_missing",
        evidence: &[],
        reason: "completion timestamp missing; retention is unproven",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "completion_invalid",
        evidence: &[
            "completion timestamp contradicts",
            "completion provenance changed",
            "completion identity changed",
        ],
        reason: "completion evidence is inconsistent; retention refused",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "teardown_failed",
        evidence: &[
            "failed teardown:",
            "teardown failed or unknown, checkout kept",
        ],
        reason: "teardown failed or unknown, checkout kept",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "teardown_unknown",
        evidence: &[
            "unknown teardown outcome",
            "close interrupted after teardown",
        ],
        reason: "teardown outcome is unknown; checkout kept; hook will not be rerun automatically",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "unsaved_work",
        evidence: &["unsaved work", "unique content", "local-only commits"],
        reason: "unsaved work keeps the checkout, lock, and panes",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "owner_close_pending",
        evidence: &[],
        reason: "an unfinished owner close holds this checkout; after inspecting its recovery, `dogsled close` on its pane resumes it; once that pane is gone, the next sweep withdraws it unless the checkout holds unsaved work",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "preservation_pending",
        evidence: &[
            "unfinished preservation operation",
            "normalization was interrupted",
            "preservation close expectation changed",
        ],
        reason: "preservation is incomplete; once its pane is gone, the next sweep withdraws it unless the checkout holds unsaved work",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "child_event_undelivered",
        evidence: &["child notification undelivered:"],
        reason: "child event is undelivered; its subject is missing or expired",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "child_event_superseded",
        evidence: &["child notification superseded:"],
        reason: "child event is undelivered; its subject or custody changed",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
    Rule {
        code: "unreadable",
        evidence: &[],
        reason: "resource ownership record is unreadable; no release is proven",
        command: &["dogsled", "doctor", "--host", "{host}"],
    },
];

pub fn render(holds: &[Hold]) -> Vec<String> {
    if holds.is_empty() {
        return Vec::new();
    }
    std::iter::once("Resource holds:".into())
        .chain(holds.iter().map(|hold| format!("  {}", hold.display())))
        .collect()
}

/// One line per kind of hold: the same resource kind, host, reason and next step.
/// A kind with one hold keeps its full line; `dogsled status --all` lists each hold.
pub fn render_grouped(holds: &[Hold]) -> Vec<String> {
    if holds.is_empty() {
        return Vec::new();
    }
    let mut groups: Vec<(HoldKind, Vec<&Hold>)> = Vec::new();
    for hold in holds {
        let kind = hold.kind();
        match groups.iter_mut().find(|(seen, _)| *seen == kind) {
            Some((_, members)) => members.push(hold),
            None => groups.push((kind, vec![hold])),
        }
    }
    groups.sort_by_key(|(_, members)| std::cmp::Reverse(members.len()));
    let mut lines = vec![if groups.len() == holds.len() {
        "Resource holds:".to_owned()
    } else {
        format!(
            "Resource holds: {} in {} kinds; `dogsled status --all` lists each",
            holds.len(),
            groups.len()
        )
    }];
    for (kind, members) in groups {
        lines.push(if let [hold] = members.as_slice() {
            format!("  {}", hold.display())
        } else {
            let mut owners: Vec<_> = members.iter().map(|hold| hold.owner.as_str()).collect();
            owners.sort_unstable();
            owners.dedup();
            let owners = match owners.as_slice() {
                [owner] => format!("owner: {owner}"),
                owners => format!("{} owners", owners.len()),
            };
            format!(
                "  {} × {} on {} — {owners}; {}; next (on {}): {}",
                members.len(),
                kind.resource,
                kind.host,
                kind.reason,
                kind.command_host,
                kind.command
            )
        });
    }
    lines
}

/// A hold with its request id elided.
#[derive(PartialEq, Eq)]
struct HoldKind {
    resource: String,
    host: String,
    reason: String,
    command_host: String,
    command: String,
}

fn command_line(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| crate::shell::quote(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

fn report(code: &str, host: &str, resource: String, owner: &str, id: &str, pane: &str) -> Hold {
    let rule = RULES
        .iter()
        .find(|rule| rule.code == code)
        .unwrap_or(&RULES[RULES.len() - 1]);
    let command_argv: Vec<String> = rule
        .command
        .iter()
        .map(|arg| {
            match *arg {
                "{id}" => id,
                "{host}" => host,
                "{pane}" => pane,
                arg => arg,
            }
            .to_owned()
        })
        .collect();
    Hold {
        host: host.into(),
        resource,
        owner: owner.into(),
        owner_pane: None,
        request_id: (!id.is_empty()).then(|| id.to_owned()),
        code: code.into(),
        reason: rule.reason.into(),
        next_command: command_line(&command_argv),
        command_host: host.into(),
        command_argv,
    }
}

impl Hold {
    fn with_reason(mut self, reason: &str) -> Self {
        if self.code == "unreadable" && self.owner_pane.is_none() && self.owner == "unrecorded" {
            self.reason.push_str("; ");
            self.reason.push_str(reason);
            return self;
        }
        if let Some(rule) = RULES.iter().find(|rule| {
            rule.evidence
                .iter()
                .any(|evidence| reason.contains(evidence))
        }) {
            let mapped = report(rule.code, &self.host, String::new(), &self.owner, "", "");
            self.code = mapped.code;
            self.command_host = mapped.command_host;
            self.command_argv = mapped.command_argv;
            self.next_command = mapped.next_command;
        }
        self.reason = reason.into();
        self
    }

    pub fn display(&self) -> String {
        format!(
            "{} on {} — owner: {}; {}; next (on {}): {}",
            self.resource, self.host, self.owner, self.reason, self.command_host, self.next_command
        )
    }

    fn kind(&self) -> HoldKind {
        let elide = |text: &str| match self.request_id.as_deref() {
            Some(id) if !id.is_empty() => text.replace(id, "<id>"),
            _ => text.to_owned(),
        };
        HoldKind {
            resource: elide(&self.resource),
            host: self.host.clone(),
            reason: elide(&self.reason),
            command_host: self.command_host.clone(),
            command: elide(&self.next_command),
        }
    }

    pub fn unavailable(mut self) -> Self {
        let suffix = "; last observed ownership; host unavailable, release unproven";
        if !self.reason.ends_with(suffix) {
            self.reason.push_str(suffix);
        }
        self
    }

    pub fn on_host(mut self, host: &str) -> Self {
        if self.command_host == self.host {
            self.command_host = host.into();
        }
        self.host = host.into();
        if let Some(index) = self.command_argv.iter().position(|arg| arg == "--host")
            && let Some(argument) = self.command_argv.get_mut(index + 1)
        {
            *argument = host.into();
            self.next_command = command_line(&self.command_argv);
        }
        self
    }
}

/// Read atomic records only: no execution locks, clock refresh or reconciliation.
fn records(ledger: &Ledger, directory: &str) -> Result<Vec<(String, Option<Value>)>> {
    macro_rules! records {
        ($module:ident, $suffix:literal) => {{
            crate::preparation_store::$module::keyed(ledger)?
                .into_iter()
                .map(|(id, record)| {
                    Ok((
                        format!("{id}{}", $suffix),
                        Some(serde_json::to_value(record?)?),
                    ))
                })
                .collect::<Result<Vec<_>>>()?
        }};
    }
    if directory == "placement-grants" {
        let mut records = records!(grants, ".json");
        records.extend(records!(lifecycles, ".lifecycle.json"));
        return Ok(records);
    }
    if directory == "preparation-receipts" {
        let mut records = records!(receipts, ".json");
        records.extend(records!(dispositions, ".disposition.json"));
        return Ok(records);
    }
    if directory == "cancellations" {
        return crate::job_store::cancellations(ledger)?
            .into_iter()
            .map(|saved| {
                Ok((
                    format!("{}.json", saved.ticket.request.id),
                    Some(serde_json::to_value(saved)?),
                ))
            })
            .collect();
    }
    Err(crate::error::Error::Invalid(format!(
        "state.db has no {directory} records"
    )))
}

fn text<'a>(value: &'a Value, path: &str) -> &'a str {
    value
        .pointer(path)
        .and_then(Value::as_str)
        .unwrap_or("unrecorded")
}

type Owners = BTreeMap<String, (String, String)>;

/// An item belongs to its owner pane. A lead has no owner: its request validity belongs to
/// the lead's own pane, on whichever host started it. A lead still allocating has no pane
/// yet, so its validity stays unattributed.
fn item_and_lead_owners(ledger: &Ledger, host: &str, owners: &mut Owners) -> Result<()> {
    let delivered = crate::store::read(ledger, crate::leads::requests::delivered_elsewhere)?;
    for (id, (pane, lead_host)) in delivered {
        if let Some(pane) = pane {
            owners.entry(id).or_insert((pane, lead_host));
        }
    }
    for item in crate::items::list(ledger)? {
        owners
            .entry(item.id)
            .or_insert_with(|| (item.owner_pane, host.into()));
    }
    for lead in crate::lead_store::list(ledger)? {
        if let Some(pane) = lead.pane {
            owners.entry(lead.id).or_insert((pane, host.into()));
        }
    }
    Ok(())
}

fn owner_panes<'a>(
    ledger: &Ledger,
    host: &str,
    validities: &[crate::job_store::OwnedValidity],
    launches: Vec<(&str, std::borrow::Cow<'_, crate::work::Launch>)>,
    requests: impl Iterator<Item = (&'a str, &'a Value)>,
    tickets: &[crate::work::Ticket],
    jobs: &[crate::jobs::Job],
) -> Result<Owners> {
    let mut owners = BTreeMap::new();
    for saved in validities {
        if let Some(owner) = &saved.owner {
            owners.insert(
                saved.id.clone(),
                (
                    owner.clone(),
                    saved.owner_host.clone().unwrap_or_else(|| host.into()),
                ),
            );
        }
    }
    for (id, launch) in launches {
        owners.insert(
            id.to_owned(),
            (
                launch.owner.clone(),
                launch.owner_host.clone().unwrap_or_else(|| host.into()),
            ),
        );
    }
    item_and_lead_owners(ledger, host, &mut owners)?;
    let landing = crate::host_store::landing(ledger)?;
    if !landing.is_empty() {
        for custody in crate::custody::list(ledger)? {
            if landing.contains_key(&custody.item) {
                owners
                    .entry(custody.item)
                    .or_insert((custody.custodian_pane, custody.host));
            }
        }
    }
    for saved in crate::job_store::cancellations(ledger)? {
        let request = saved.ticket.request;
        owners.entry(request.id).or_insert((
            request.owner,
            request.owner_host.unwrap_or_else(|| host.into()),
        ));
    }
    for (name, request) in requests {
        if request.get("owner").and_then(Value::as_str).is_some() {
            let id = name
                .trim_end_matches(".json")
                .trim_end_matches(".progress")
                .trim_end_matches(".lifecycle");
            owners.insert(
                id.to_owned(),
                (
                    text(request, "/owner").to_owned(),
                    request
                        .get("owner_host")
                        .and_then(Value::as_str)
                        .unwrap_or(host)
                        .to_owned(),
                ),
            );
        }
    }
    for ticket in tickets {
        owners.insert(
            ticket.request.id.clone(),
            (
                ticket.request.owner.clone(),
                ticket
                    .request
                    .owner_host
                    .clone()
                    .unwrap_or_else(|| host.into()),
            ),
        );
    }
    for job in jobs {
        owners
            .entry(job.id.clone())
            .or_insert_with(|| (job.owner.clone(), host.into()));
    }
    Ok(owners)
}

/// The saved request of each record, by record name.
fn saved_requests(records: &[(String, Option<Value>)]) -> impl Iterator<Item = (&str, &Value)> {
    records.iter().filter_map(|(name, value)| {
        let value = value.as_ref()?;
        let request = value
            .get("request")
            .or_else(|| value.pointer("/envelope/request"))?;
        Some((name.as_str(), request))
    })
}

fn job_requests(
    jobs: &[crate::jobs::Job],
    tickets: &[crate::work::Ticket],
    admissions: &[(&str, &crate::work::Attempt)],
    launches: &[(String, Option<Value>)],
) -> BTreeSet<String> {
    jobs.iter()
        .map(|job| job.id.clone())
        .chain(
            tickets
                .iter()
                .filter(|ticket| matches!(ticket.request.action, crate::work::Action::Job { .. }))
                .map(|ticket| ticket.request.id.clone()),
        )
        .chain(
            admissions
                .iter()
                .filter(|(_, attempt)| {
                    attempt
                        .request
                        .pointer("/action/type")
                        .and_then(Value::as_str)
                        == Some("job")
                })
                .map(|(id, _)| (*id).to_owned()),
        )
        .chain(
            launches
                .iter()
                .filter(|(_, value)| {
                    value
                        .as_ref()
                        .and_then(|value| value.pointer("/request/action/type"))
                        .and_then(Value::as_str)
                        == Some("job")
                })
                .map(|(id, _)| id.clone()),
        )
        .collect()
}

fn job_commands(
    holds: &mut [Hold],
    owners: &Owners,
    jobs: &[crate::jobs::Job],
    job_requests: &BTreeSet<String>,
) {
    for hold in holds {
        if hold
            .command_argv
            .get(1)
            .is_some_and(|command| command == "doctor")
            && !matches!(hold.code.as_str(), "completion_invalid" | "unreadable")
            && let Some(id) = &hold.request_id
            && let Some((_, origin)) = owners.get(id)
        {
            if jobs
                .iter()
                .any(|job| job.id == *id && !crate::jobs::terminal(job))
            {
                hold.command_argv = vec!["dogsled".into(), "stop".into(), id.clone()];
                hold.command_host = origin.clone();
                hold.next_command = command_line(&hold.command_argv);
            } else if job_requests.contains(id)
                && matches!(
                    hold.code.as_str(),
                    "validity" | "admission" | "completion_missing" | "release_certificate"
                )
            {
                hold.command_argv = vec!["dogsled".into(), "serve".into(), "--once".into()];
                hold.command_host = origin.clone();
                hold.next_command = command_line(&hold.command_argv);
            }
        }
    }
}

fn owner_hold(
    owners: &Owners,
    leads: &BTreeMap<String, String>,
    host: &str,
    code: &str,
    resource: String,
    id: &str,
) -> Hold {
    if code == "validity"
        && !owners.contains_key(id)
        && let Some(lead) = leads.get(id)
    {
        return report("lead_validity", host, resource, lead, id, "");
    }
    let Some((owner, origin)) = owners
        .get(id)
        .filter(|(owner, _)| !owner.is_empty() && owner != "unrecorded" && owner != id)
    else {
        let reason =
            format!("resource {resource} has no recorded owner pane; no release is proven");
        return report("unreadable", host, resource, "unrecorded", id, "").with_reason(&reason);
    };
    let mut hold = report(code, host, resource, owner, id, "");
    hold.owner_pane = Some(owner.clone());
    // These commands need the owner's records. A child's item lives on its owner's host, so
    // `dogsled drop` of a branch that this host retains runs there.
    if matches!(
        code,
        "placement"
            | "placement_grant"
            | "reference_release"
            | "launch_reference"
            | "ordinary_reference_release"
            | "retained_branch"
    ) {
        hold.command_host = origin.into();
    }
    hold
}

/// Leads deliberately have no parent. Match their immutable validity before reporting
/// that distinction; an absent or changed record remains unproved ownership.
///
/// Lead routing is the only writer of an unowned validity together with a placement
/// selection, in one transaction. When the selection names another host, the lead and
/// its pane live there and this origin keeps no lead record, so the selection is the
/// provenance.
fn lead_validity_owners(
    ledger: &Ledger,
    validities: &[crate::job_store::OwnedValidity],
) -> Result<BTreeMap<String, String>> {
    let leads: BTreeMap<_, _> = crate::lead_store::list(ledger)?
        .into_iter()
        .map(|lead| (lead.id.clone(), lead))
        .collect();
    let selections = crate::job_store::selections(ledger)?;
    Ok(validities
        .iter()
        .filter(|saved| saved.owner.is_none())
        .filter_map(|saved| match leads.get(&saved.id) {
            Some(lead) => (lead.validity == saved.validity)
                .then(|| (saved.id.clone(), format!("ownerless lead {}", lead.name))),
            None => selections
                .get(&saved.id)
                .filter(|host| host.as_str() != crate::hosts::LOCAL)
                .map(|host| (saved.id.clone(), format!("lead routed to {host}"))),
        })
        .collect())
}

#[derive(Default)]
struct SettlementReports<'a> {
    settled: BTreeSet<String>,
    pending: BTreeMap<&'a str, &'static str>,
    invalid: Vec<(&'a str, String)>,
    backfilled: BTreeMap<String, Option<u64>>,
}

impl<'a> SettlementReports<'a> {
    fn read(
        ledger: &Ledger,
        snapshot: &crate::work::SettlementSnapshot,
        owners: &'a Owners,
        validities: &'a [crate::job_store::OwnedValidity],
        now: u64,
    ) -> Self {
        let mut reports = Self::default();
        // A validity without an owner has no owner pane, but a finished unstarted release
        // still settles it. So does the answer of the host that a lead was routed to.
        let released = validities
            .iter()
            .filter(|saved| {
                saved.owner.is_none()
                    && (saved.unstarted_finished.is_some() || snapshot.delivered_lead(&saved.id))
            })
            .map(|saved| saved.id.as_str());
        let ids = owners.keys().map(String::as_str).chain(released);
        let decisions = snapshot.decide(ledger, ids, now);
        reports.backfilled = decisions.backfilled;
        for (id, decision) in decisions.decisions {
            match decision {
                Ok(crate::work::Settlement::Settled) => {
                    reports.settled.insert(id.into());
                }
                Ok(crate::work::Settlement::Pending(reason)) => {
                    reports.pending.insert(id, reason);
                }
                Err(error) => reports.invalid.push((id, error.to_string())),
            }
        }
        reports
    }

    fn explain(&self, mut hold: Hold, id: &str) -> Hold {
        if let Some(reason) = self.pending.get(id)
            && (matches!(
                hold.code.as_str(),
                "launch_reference" | "reference_release" | "release_certificate"
            ) || (hold.code == "validity" && *reason == crate::work::PROVIDER_RELEASE_MISSING))
        {
            hold.reason.push_str("; ");
            hold.reason.push_str(reason);
        }
        hold
    }
}

#[cfg(test)]
thread_local! {
    static PHASE_TIMINGS: std::cell::RefCell<Option<crate::observation::timing::Phases>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn time_local(
    ledger: &Ledger,
    host: &str,
    now: u64,
    ttl_ms: u64,
) -> (Result<Vec<Hold>>, crate::observation::timing::Phases) {
    PHASE_TIMINGS.replace(Some(Vec::new()));
    let holds = local(ledger, host, now, ttl_ms);
    (holds, PHASE_TIMINGS.take().unwrap_or_default())
}

macro_rules! phase {
    ($phase:literal, $operation:expr) => {{
        #[cfg(test)]
        let start = std::time::Instant::now();
        let result = $operation;
        #[cfg(test)]
        PHASE_TIMINGS.with_borrow_mut(|phases| {
            if let Some(phases) = phases {
                phases.push(($phase, start.elapsed()));
            }
        });
        result
    }};
}

/// The host reports existing claims; it never decides whether to release them.
/// The snapshot's launch progress records in the serialized form the holds read.
fn launch_records(
    snapshot: &crate::work::SettlementSnapshot,
) -> Result<Vec<(String, Option<Value>)>> {
    snapshot
        .launch_progress()?
        .into_iter()
        .map(|(id, progress)| Ok((id.to_owned(), Some(serde_json::to_value(progress)?))))
        .collect()
}

/// Apply the completion times settlement backfilled to the launch records the holds read.
fn backfill(
    launches: &mut [(String, Option<Value>)],
    backfilled: &BTreeMap<String, Option<u64>>,
) -> Result<()> {
    for (id, progress) in launches {
        if let Some(finished) = backfilled.get(id)
            && let Some(progress) = progress
        {
            progress["finished_ms"] = serde_json::to_value(finished)?;
        }
    }
    Ok(())
}

pub fn local(ledger: &Ledger, host: &str, now: u64, ttl_ms: u64) -> Result<Vec<Hold>> {
    let mut holds = Vec::new();
    // A host saves a request's owned validity before its capacity reservation, preparation
    // claim, or preparation receipt, and keeps that validity while any of them remains. Read
    // these records before the owners, so a dispatch between the reads never shows its
    // records without an owner.
    let reservations = ledger.reservations(now, ttl_ms)?;
    let claims = crate::preparation_store::pending(ledger)?;
    let receipts = records(ledger, "preparation-receipts")?;
    // Validity holds and their owners come from this one read.
    let validities = crate::job_store::owned_validities(ledger)?;
    // The admissions come from the settlement snapshot, so they are decoded only once.
    let snapshot = crate::work::SettlementSnapshot::capture(ledger)?;
    let attempts = snapshot.admissions()?;
    let mut launches = launch_records(&snapshot)?;
    let grants = records(ledger, "placement-grants")?;
    let tickets = crate::work::queue(ledger)?;
    let jobs = crate::jobs::list(ledger)?;
    let owners = owner_panes(
        ledger,
        host,
        &validities,
        snapshot.owner_launches()?,
        attempts
            .iter()
            .map(|&(id, attempt)| (id, &attempt.request))
            .chain(saved_requests(&launches))
            .chain(saved_requests(&grants)),
        &tickets,
        &jobs,
    )?;
    let job_requests = job_requests(&jobs, &tickets, &attempts, &launches);
    let decisions = SettlementReports::read(ledger, &snapshot, &owners, &validities, now);
    // Only an unsettled admission can be held; serialize just those.
    let admissions = attempts
        .iter()
        .filter(|(id, _)| !decisions.settled.contains(*id))
        .map(|&(id, attempt)| Ok((id.to_owned(), Some(serde_json::to_value(attempt)?))))
        .collect::<Result<Vec<_>>>()?;
    backfill(&mut launches, &decisions.backfilled)?;
    let settled = &decisions.settled;
    let leads = lead_validity_owners(ledger, &validities)?;
    let owned = |code: &str, resource: String, id: &str| {
        Ok(decisions.explain(owner_hold(&owners, &leads, host, code, resource, id), id))
    };
    for (id, reason) in &decisions.invalid {
        holds.push(
            owned(
                "completion_invalid",
                format!("completion evidence {id}"),
                id,
            )?
            .with_reason(reason),
        );
    }
    holds.extend(preparations(ledger, claims, &owned)?);
    holds.extend(capacity(host, reservations, &tickets, &owned)?);
    holds.extend(authority_holds(&validities, &grants, settled, &owned)?);
    for ticket in &tickets {
        if let Some(reason) = &ticket.error
            && !settled.contains(&ticket.request.id)
        {
            holds.push(
                owned(
                    "admission",
                    format!("ticket {}", ticket.id),
                    &ticket.request.id,
                )?
                .with_reason(reason),
            );
        }
    }
    holds.extend(phase!(
        "completion_holds",
        completion_holds(
            ledger,
            now,
            settled,
            &owned,
            [&admissions, &receipts, &launches, &grants]
        )
    )?);
    let operations = crate::preservation::operations(ledger)?;
    holds.extend(phase!(
        "preservation_holds",
        preservation_holds(&operations, host)
    ));
    holds.extend(notification_holds(ledger, host)?);
    holds.extend(self::admissions(admissions, &tickets, settled, &owned)?);
    holds.extend(phase!(
        "releases",
        releases(ledger, &launches, settled, &owned)
    )?);
    holds.extend(phase!(
        "checkouts",
        checkouts(ledger, host, &launches, settled, &operations)
    )?);
    holds.extend(branches(ledger, host, &owned)?);
    holds.extend(phase!(
        "jobs_and_closures",
        jobs_and_closures(ledger, host, &jobs, &owned)
    )?);
    job_commands(&mut holds, &owners, &jobs, &job_requests);
    Ok(holds)
}

fn authority_holds(
    validities: &[crate::job_store::OwnedValidity],
    grants: &[(String, Option<Value>)],
    settled: &BTreeSet<String>,
    owned: &impl Fn(&str, String, &str) -> Result<Hold>,
) -> Result<Vec<Hold>> {
    let mut holds = Vec::new();
    let validity_records = validities
        .iter()
        .map(|saved| {
            Ok((
                format!("{}.json", saved.id),
                Some(serde_json::to_value(saved.validity)?),
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    for (directory, code, saved) in [
        ("placement-grants", "placement_grant", grants),
        ("job-validity", "validity", validity_records.as_slice()),
    ] {
        for (name, value) in saved {
            if directory == "placement-grants" && name.ends_with(".lifecycle.json") {
                continue;
            }
            let id = name.trim_end_matches(".json");
            if settled.contains(id) {
                continue;
            }
            holds.push(owned(
                if value.is_some() { code } else { "unreadable" },
                format!("{directory}/{id}"),
                id,
            )?);
        }
    }
    Ok(holds)
}

/// A notification failure names a child event, not a request, so its owner comes from the
/// failure itself. The request owners stay requests only: settlement decides each of them.
fn notification_holds(ledger: &Ledger, host: &str) -> Result<Vec<Hold>> {
    let leads = BTreeMap::new();
    let failures = crate::inbox::notification_failures(ledger)?;
    Ok(failures
        .into_iter()
        .map(|(id, failure)| {
            let owner = Owners::from([(id.clone(), (failure.owner, failure.owner_host))]);
            let resource = format!("child event {id}");
            owner_hold(
                &owner,
                &leads,
                host,
                "child_event_undelivered",
                resource,
                &id,
            )
            .with_reason(&failure.reason)
        })
        .collect())
}

fn completion_holds(
    ledger: &Ledger,
    now: u64,
    settled: &BTreeSet<String>,
    owned: &impl Fn(&str, String, &str) -> Result<Hold>,
    [admissions, preparations, launches, grants]: [&[(String, Option<Value>)]; 4],
) -> Result<Vec<Hold>> {
    let mut holds = Vec::new();
    // Do not call the owners' retention predicates: those can initialize the clock.
    let clock = crate::jobs::recorded_clock(ledger).and_then(|clock| {
        clock
            .map(serde_json::to_value)
            .transpose()
            .map_err(Into::into)
    });
    let effective = clock
        .as_ref()
        .ok()
        .and_then(|value| value.as_ref())
        .and_then(|value| value["high_water_ms"].as_u64())
        .map(|time| time.max(now));
    for (directory, saved) in [
        ("admissions", admissions),
        ("preparation-receipts", preparations),
        ("launches", launches),
        ("placement-grants", grants),
    ] {
        for (name, value) in saved {
            if directory == "placement-grants" && !name.ends_with(".lifecycle.json") {
                continue;
            }
            let Some(value) = value else { continue };
            let id = name
                .trim_end_matches(".json")
                .trim_end_matches(".progress")
                .trim_end_matches(".disposition")
                .trim_end_matches(".lifecycle");
            if settled.contains(id) {
                continue;
            }
            let finished = &value["finished_ms"];
            let created = value
                .pointer("/request/validity/created_ms")
                .or_else(|| value.pointer("/validity/created_ms"))
                .and_then(Value::as_u64);
            let code = if finished.is_null() {
                "completion_missing"
            } else if finished.as_u64().is_none_or(|time| {
                effective.is_some_and(|effective| time > effective)
                    || created.is_some_and(|created| {
                        time.saturating_add(crate::jobs::VALIDITY_SKEW_MS) < created
                    })
            }) {
                "completion_invalid"
            } else {
                // A plausible timestamp alone never proves terminal provenance or release.
                continue;
            };
            holds.push(owned(
                code,
                format!("completion evidence {directory}/{name}"),
                id,
            )?);
        }
    }
    Ok(holds)
}

fn preservation_holds(operations: &[crate::preservation::Operation], host: &str) -> Vec<Hold> {
    use crate::preservation::{CloseMode, Stage};
    use std::fmt::Write as _;
    let mut holds = Vec::new();
    for op in operations {
        if op.stage == Stage::Finished {
            continue;
        }
        let expected = &op.expectation;
        let request = expected.request.as_ref();
        let item = request
            .map(|r| r.item.as_str())
            .or(expected.launch.as_deref());
        // A remote caller has no local pane. The operation, not that caller, holds the checkout.
        let owner = request
            .map(|r| r.owner_pane.as_str())
            .filter(|p| !p.is_empty());
        let code = if op.stage == Stage::TeardownEntered {
            "teardown_unknown"
        } else if expected.mode == CloseMode::Owner {
            "owner_close_pending"
        } else {
            "preservation_pending"
        };
        let mut hold = report(
            code,
            host,
            format!("checkout {} (operation {})", expected.tree.path, op.id),
            owner.unwrap_or("preservation operation"),
            item.unwrap_or(""),
            &expected.pane,
        );
        hold.owner_pane = owner.map(str::to_owned);
        if let Some(reason) = &op.blocker {
            hold = hold.with_reason(reason);
        }
        let _ = write!(
            hold.reason,
            " (pane {}, stage {:?})",
            expected.pane, op.stage
        );
        if let Some(snapshot) = op.latest.as_ref().or(op.initial.as_ref()) {
            hold.command_argv = vec![
                "dogsled".into(),
                "recovery".into(),
                "show".into(),
                snapshot.id.clone(),
                "--repo".into(),
                expected.tree.repo.clone(),
            ];
            hold.next_command = command_line(&hold.command_argv);
        }
        holds.push(hold);
    }
    holds
}

fn preparations(
    ledger: &Ledger,
    claims: Vec<crate::prepare::Pending>,
    owned: &impl Fn(&str, String, &str) -> Result<Hold>,
) -> Result<Vec<Hold>> {
    let mut holds = Vec::new();
    let preparations: Vec<Value> = claims
        .into_iter()
        .map(serde_json::to_value)
        .collect::<std::result::Result<_, _>>()?;
    let dispositions = crate::preparation_store::dispositions::keyed(ledger)
        .map(|records| records.into_iter().collect::<BTreeMap<_, _>>());
    // Retirement accepts an owner only through the request's agent item or its custody
    // record, so a claim without either can only be retired with cleanup authority.
    let agents: BTreeSet<String> = crate::items::list(ledger)?
        .into_iter()
        .filter(|item| item.kind == "agent")
        .map(|item| item.id)
        .collect();
    for claim in preparations {
        let resource = format!("preparation claim for {}", text(&claim, "/path"));
        // Every claim names its request. One without it is a damaged record.
        let Some(id) = claim["request_id"].as_str() else {
            holds.push(owned("unreadable", resource, "unrecorded")?);
            continue;
        };
        let disposition = crate::jobs::validate_id(id)
            .and_then(|()| crate::work::retained_row(&dispositions, id));
        let code = match &disposition {
            Err(_) => "unreadable",
            Ok(Some(_)) => "preparation_fenced",
            Ok(None) => "preparation_claim",
        };
        let mut hold = owned(
            code,
            format!("preparation claim {id} for {}", text(&claim, "/path")),
            id,
        )?;
        if hold.code == "preparation_claim"
            && hold.command_argv.get(1).map(String::as_str) == Some("retire-preparation")
            && !agents.contains(id)
            && crate::custody::get(ledger, id)?.is_none()
        {
            hold.reason
                .push_str("; no owner item or custody records this request");
            hold.command_argv.push("--cleanup".into());
            hold.next_command = command_line(&hold.command_argv);
        }
        if let Ok(Some(disposition)) = disposition {
            hold.reason = format!(
                "{} (progress: {:?}; outcome: {:?})",
                hold.reason, disposition.progress, disposition.request.outcome
            );
            if let crate::prepare::disposition::Policy::Prohibit {
                basis: crate::prepare::disposition::Basis::Retired { audit, .. },
            } = &disposition.request.policy
            {
                hold.reason
                    .push_str("; retirement releases ownership only; task unresolved");
                hold.command_argv = vec![
                    "dogsled".into(),
                    "retire-preparation".into(),
                    audit.request_id.clone(),
                    "--host".into(),
                    audit.host.id.clone(),
                    "--reason".into(),
                    audit.reason.clone(),
                ];
                if matches!(
                    audit.authority,
                    crate::preparation_retirement::Authority::Cleanup
                ) {
                    hold.command_argv.push("--cleanup".into());
                }
                hold.command_host.clone_from(&audit.actor.host);
                hold.next_command = command_line(&hold.command_argv);
            }
        }
        holds.push(hold);
    }
    Ok(holds)
}

fn capacity(
    host: &str,
    reservations: Vec<crate::ledger::Reservation>,
    tickets: &[crate::work::Ticket],
    owned: &impl Fn(&str, String, &str) -> Result<Hold>,
) -> Result<Vec<Hold>> {
    let mut holds = Vec::new();
    for reservation in reservations {
        let mut hold = owned(
            "capacity",
            format!("admission capacity {}", reservation.id),
            &reservation.id,
        )?;
        if let Some(ticket) = tickets.iter().find(|t| {
            t.request.id == reservation.id && matches!(t.state.as_str(), "pending" | "admitting")
        }) {
            hold.next_command =
                command_line(&["dogsled".into(), "cancel".into(), ticket.id.clone()]);
            hold.command_argv = vec!["dogsled".into(), "cancel".into(), ticket.id.clone()];
            hold.command_host = ticket
                .request
                .owner_host
                .clone()
                .unwrap_or_else(|| host.into());
        }
        holds.push(hold);
    }
    Ok(holds)
}

fn admissions(
    admissions: Vec<(String, Option<Value>)>,
    tickets: &[crate::work::Ticket],
    settled: &BTreeSet<String>,
    owned: &impl Fn(&str, String, &str) -> Result<Hold>,
) -> Result<Vec<Hold>> {
    let mut holds = Vec::new();
    for (name, value) in admissions {
        let id = name.trim_end_matches(".json");
        if settled.contains(id) {
            continue;
        }
        let Some(value) = value else {
            holds.push(owned("unreadable", format!("admission {id}"), id)?);
            continue;
        };
        if let Some(reason) = value["error"].as_str() {
            holds.push(
                owned("admission", format!("admission refusal {id}"), id)?.with_reason(reason),
            );
        }
        if let Some(phase) = value.pointer("/placement/phase").and_then(Value::as_str) {
            if phase != "completed" {
                let mut hold = owned("placement", format!("placement {id}"), id)?;
                hold.reason = format!("{} ({phase})", hold.reason);
                holds.push(hold);
            }
        } else if value.get("result").is_none_or(Value::is_null) {
            let mut hold = owned("admission", format!("admission {id}"), id)?;
            if let Some(ticket) = tickets
                .iter()
                .find(|t| t.request.id == id && matches!(t.state.as_str(), "pending" | "admitting"))
            {
                hold = owned("queued_admission", format!("admission {id}"), id)?;
                hold.command_argv = vec!["dogsled".into(), "cancel".into(), ticket.id.clone()];
                hold.next_command = command_line(&hold.command_argv);
            }
            if let Some(diagnostic) = value.get("diagnostic").filter(|d| !d.is_null()).cloned()
                && let Ok(diagnostic) =
                    serde_json::from_value::<crate::diagnostic::Diagnostic>(diagnostic)
            {
                hold.reason = diagnostic.to_string();
            }
            holds.push(hold);
        }
        if let Some(release) = value
            .get("ordinary_release")
            .filter(|release| !release.is_null())
        {
            holds.push(owned(
                if release["acknowledgement"].is_null() {
                    "ordinary_reference_release"
                } else {
                    "release_certificate"
                },
                format!("ordinary release certificate {id}"),
                id,
            )?);
        }
        if let Some(release) = value
            .pointer("/unit/reference_release")
            .filter(|r| !r.is_null())
        {
            holds.push(owned(
                if release["acknowledgement"].is_null() {
                    "reference_release"
                } else {
                    "release_certificate"
                },
                format!("release certificate {id}"),
                id,
            )?);
        }
    }
    Ok(holds)
}

fn releases(
    ledger: &Ledger,
    launches: &[(String, Option<Value>)],
    settled: &BTreeSet<String>,
    owned: &impl Fn(&str, String, &str) -> Result<Hold>,
) -> Result<Vec<Hold>> {
    let mut holds = Vec::new();
    for (name, value) in records(ledger, "cancellations")? {
        let id = name.trim_end_matches(".json");
        match value {
            Some(value) if value["release"] == "pending" && value["held"].is_object() => {
                let mut hold = owned("cancellation_held", format!("cancellation {id}"), id)?;
                hold.reason = format!("{} ({})", hold.reason, text(&value, "/held/reason"));
                holds.push(hold);
            }
            Some(value) if value["release"] == "pending" => {
                let mut hold = owned("cancellation", format!("cancellation {id}"), id)?;
                hold.command_argv = vec![
                    "dogsled".into(),
                    "cancel".into(),
                    text(&value, "/ticket/id").into(),
                ];
                hold.next_command = command_line(&hold.command_argv);
                holds.push(hold);
            }
            None => holds.push(owned("unreadable", format!("cancellation {id}"), id)?),
            _ => (),
        }
    }
    for id in crate::launch_store::release_ids(ledger)? {
        if settled.contains(&id) {
            continue;
        }
        holds.push(owned(
            "release_certificate",
            format!("ordinary launch references {id}"),
            &id,
        )?);
    }
    for (id, value) in launches {
        if settled.contains(id) {
            continue;
        }
        if let Some(reason) = value.as_ref().and_then(|v| v["error"].as_str()) {
            holds.push(owned("admission", format!("launch refusal {id}"), id)?.with_reason(reason));
        }
        match value {
            Some(value)
                if value
                    .pointer("/request/unit")
                    .is_some_and(|unit| !unit.is_null()) =>
            {
                holds.push(owned(
                    if value["origin_release"].is_null() {
                        "launch_reference"
                    } else {
                        "release_certificate"
                    },
                    format!("launch references {id}"),
                    id,
                )?);
            }
            None => holds.push(owned("unreadable", format!("launch {id}"), id)?),
            Some(value) if value.get("request").is_some() => holds.push(owned(
                "ordinary_reference_release",
                format!("ordinary launch references {id}"),
                id,
            )?),
            _ => (),
        }
    }
    Ok(holds)
}

/// `operations` is the one read the preservation holds use too.
fn checkouts(
    ledger: &Ledger,
    host: &str,
    launches: &[(String, Option<Value>)],
    settled: &BTreeSet<String>,
    operations: &[crate::preservation::Operation],
) -> Result<Vec<Hold>> {
    let mut holds = Vec::new();
    let trees = crate::host_store::trees(ledger)?;
    if trees.is_empty() {
        return Ok(holds);
    }
    let requests = launches
        .iter()
        .filter_map(|(_, value)| {
            serde_json::from_value(value.as_ref()?.get("request")?.clone()).ok()
        })
        .filter(|request: &crate::work::Launch| !settled.contains(&request.id));
    let mut by_path = BTreeMap::new();
    for request in requests {
        by_path.entry(request.cwd.clone()).or_insert(request);
    }
    for tree in trees {
        // A registry entry locates a cleanup candidate; it is not ownership evidence.
        // Only a still-owned execution can retain this checkout.
        let Some(request) = by_path.get(&tree.path) else {
            continue;
        };
        let mut hold = report(
            "registered_checkout",
            host,
            format!("checkout {}", tree.path),
            &request.owner,
            &request.id,
            "",
        );
        hold.owner_pane = Some(request.owner.clone());
        if let Some(pane) = request.pane.as_deref()
            && !operations
                .iter()
                .any(|operation| crate::preservation::pending_at(operation, &tree))
        {
            hold.command_argv = if crate::launch::holds_pane(ledger, pane, &request.id)? {
                vec![
                    "dogsled".into(),
                    "close".into(),
                    pane.into(),
                    "--host".into(),
                    host.into(),
                ]
            } else {
                // A later launch in another terminal took the pane, so a close of the pane
                // reaches that launch. Prune revalidates this checkout by its own path.
                vec![
                    "dogsled".into(),
                    "prune".into(),
                    "worktrees".into(),
                    "--path".into(),
                    tree.path.clone(),
                    "--host".into(),
                    host.into(),
                    "--yes".into(),
                ]
            };
            hold.next_command = command_line(&hold.command_argv);
        }
        holds.push(hold);
    }
    Ok(holds)
}

fn branches(
    ledger: &Ledger,
    host: &str,
    owned: &impl Fn(&str, String, &str) -> Result<Hold>,
) -> Result<Vec<Hold>> {
    let mut holds = Vec::new();
    for mark in crate::done::list(ledger)? {
        if mark.closed_ms.is_some()
            && mark.dropped_ms.is_none()
            && let Some(branch) = mark.branch.filter(crate::done::Branch::open)
        {
            let mut hold = owned(
                "retained_branch",
                format!("branch {}", branch.name),
                mark.item.as_deref().unwrap_or("unrecorded"),
            )?;
            if mark.item.is_none() {
                hold.command_argv = vec![
                    "dogsled".into(),
                    "doctor".into(),
                    "--host".into(),
                    host.into(),
                ];
                hold.next_command = command_line(&hold.command_argv);
            }
            holds.push(hold);
        }
    }
    Ok(holds)
}

fn jobs_and_closures(
    ledger: &Ledger,
    host: &str,
    jobs: &[crate::jobs::Job],
    owned: &impl Fn(&str, String, &str) -> Result<Hold>,
) -> Result<Vec<Hold>> {
    let mut holds = Vec::new();
    for job in jobs {
        if !crate::jobs::terminal(job) {
            let mut hold = report(
                "job_checkout",
                host,
                format!("checkout {}", job.cwd),
                &job.owner,
                &job.id,
                "",
            );
            hold.owner_pane = Some(job.owner.clone());
            hold.reason = format!("{} ({})", hold.reason, job.state);
            holds.push(hold);
        }
    }
    let landing: BTreeMap<String, String> = crate::host_store::landing(ledger)?;
    for (id, reason) in landing {
        let mut hold = owned("preservation", format!("closure {id}"), &id)?.with_reason(&reason);
        // The origin item supplies the child pane and exact close command below.
        hold.command_argv = vec![
            "dogsled".into(),
            "doctor".into(),
            "--host".into(),
            host.into(),
        ];
        hold.next_command = command_line(&hold.command_argv);
        holds.push(hold);
    }
    Ok(holds)
}

/// Owner-host facts remain independent of task completion and resource closure.
pub fn owner(status: &crate::commands::Status) -> Vec<Hold> {
    let mut holds = Vec::new();
    for item in &status.items {
        if item.kind != "agent" {
            continue;
        }
        if item.closed_ms.is_none() && item.resource_closed_ms.is_none() {
            let mut hold = report(
                "checkout",
                &item.host,
                format!("child resources {}", item.pane),
                &item.owner_pane,
                &item.id,
                &item.pane,
            );
            hold.owner_pane = Some(item.owner_pane.clone());
            if let Some(reason) = &item.resource_close_reason {
                hold.code = "preservation".into();
                hold = hold.with_reason(reason);
            }
            if let Some(orphan) = status.orphans.iter().find(|o| o.item == item.id) {
                hold = hold.with_reason(&orphan.reason);
            }
            if let Some(path) = status
                .hosts
                .iter()
                .find(|host| host.host.id == item.host)
                .and_then(|host| host.agent(&item.pane))
                .and_then(|agent| agent.worktree.as_ref())
                .map(|tree| &tree.path)
            {
                hold.resource = format!("checkout {path}");
            }
            holds.push(hold);
        }
        if (item.closed_ms.is_some() || item.resource_closed_ms.is_some())
            && item.dropped_ms.is_none()
            && let Some(branch) = item.branch.as_ref().filter(|branch| branch.open())
        {
            let mut hold = report(
                "retained_branch",
                &item.host,
                format!("branch {}", branch.name),
                &item.owner_pane,
                &item.id,
                &item.pane,
            );
            hold.owner_pane = Some(item.owner_pane.clone());
            holds.push(hold);
        }
    }
    if let Some(sweep) = &status.sweep {
        for entry in sweep
            .applied
            .unlinked
            .iter()
            .chain(&sweep.applied.landed_dirty)
        {
            let mut hold = report(
                entry.kind.as_deref().unwrap_or("unlinked"),
                "local",
                format!("checkout {}", entry.id),
                "unrecorded",
                "",
                "",
            );
            hold.reason.clone_from(&entry.detail);
            holds.push(hold);
        }
        for failure in &sweep.applied.failure_entries {
            let mut hold = report(
                "unlinked",
                "local",
                format!("{} {}", failure.entry.class, failure.entry.id),
                "unrecorded",
                &failure.entry.id,
                "",
            );
            hold.reason.clone_from(&failure.detail);
            holds.push(hold);
        }
    }
    holds
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser as _;

    #[test]
    fn every_hold_command_is_an_existing_cli_command() {
        for rule in RULES {
            let hold = report(
                rule.code,
                "local",
                "resource".into(),
                "owner",
                "request-held",
                "w2:p1",
            );
            crate::cli::Cli::try_parse_from(&hold.command_argv)
                .unwrap_or_else(|error| panic!("{}: {error}", rule.code));
        }
    }

    /// Herdr reuses pane IDs. Once a later launch in another terminal took the pane, a close
    /// of that pane reaches the later launch, so the earlier launch's checkout names a prune
    /// of its own path. local-mac `w1KC:p1` named a close that answered for another checkout.
    #[test]
    fn a_replaced_launchs_registered_checkout_names_a_prune_of_its_path() {
        let ledger = Ledger::temporary();
        let pane = "w2:p2";
        let mut launches = Vec::new();
        for (id, confirmed) in [("earlier", 10), ("later", 20)] {
            let path = format!("/repo/.worktrees/{id}");
            let value = serde_json::json!({"request":{"id":id,
                "action":{"type":"agent","kind":"pi","name":id,"message":"go"},
                "host":"local","cwd":path,"pane":pane,"owner":"w1:p1"},
                "pane":pane,"terminal":format!("term_{id}"),"attempted":true,"confirmed":true,
                "closed_ms":null,"result":{"launch_confirmed_ms":confirmed},"error":null});
            crate::launch_store::put_progress_value(&ledger, id, &value).unwrap();
            crate::cleanup::remember(
                &ledger,
                crate::cleanup::Tree {
                    repo: "/repo".into(),
                    path,
                    branch: id.into(),
                    head: String::new(),
                    identity: None,
                },
            )
            .unwrap();
            launches.push((id.to_owned(), Some(value)));
        }
        let holds = checkouts(&ledger, "local", &launches, &BTreeSet::new(), &[]).unwrap();
        let command = |id: &str| {
            holds
                .iter()
                .find(|hold| hold.request_id.as_deref() == Some(id))
                .unwrap()
                .next_command
                .clone()
        };
        assert_eq!(command("later"), "dogsled close w2:p2 --host local");
        assert_eq!(
            command("earlier"),
            "dogsled prune worktrees --path /repo/.worktrees/earlier --host local --yes"
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn status_groups_holds_of_one_kind_and_keeps_a_lone_hold_whole() {
        let grant = |id: &str, owner: &str| {
            report(
                "placement_grant",
                "local",
                format!("placement-grants/{id}"),
                owner,
                id,
                "",
            )
        };
        let lone = report(
            "validity",
            "netcup",
            "job-validity/r-3".into(),
            "w3:p1",
            "r-3",
            "",
        );
        let holds = [grant("r-1", "w1:p1"), lone.clone(), grant("r-2", "w2:p1")];
        assert_eq!(
            render_grouped(&holds),
            [
                "Resource holds: 3 in 2 kinds; `dogsled status --all` lists each".to_owned(),
                "  2 × placement-grants/<id> on local — 2 owners; host-owned placement grant retained for same-request replay; next (on local): dogsled place --resume <id>".to_owned(),
                format!("  {}", lone.display()),
            ]
        );
        assert_eq!(render(&holds).len(), 4, "--all lists each hold");
        assert_eq!(
            render_grouped(std::slice::from_ref(&lone)),
            render(std::slice::from_ref(&lone))
        );
    }

    fn fixture() -> Ledger {
        Ledger::temporary()
    }

    /// The bytes of every file under `path`, after this thread closes its cached store
    /// connections, so SQLite checkpoints and removes its WAL files as a closed process does.
    fn saved_files(path: &std::path::Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
        crate::store::release();
        files_under(path)
    }

    fn files_under(path: &std::path::Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(files_under(&path));
            } else {
                files.insert(path.clone(), std::fs::read(path).unwrap());
            }
        }
        files
    }

    fn assert_reported_reason(reason: &str, code: &str) {
        use crate::admissions::fixtures;
        let ledger = fixture();
        let attempt = crate::work::Attempt {
            error: Some(reason.into()),
            ..fixtures::attempt(&fixtures::request("held", "w1:p1", Some("origin")))
        };
        crate::admissions::put(&ledger, "held", &attempt).unwrap();
        let before = saved_files(&ledger.dir);
        let holds = local(&ledger, "worker", 100, 90).unwrap();
        let hold = holds.iter().find(|hold| hold.code == code).unwrap();
        assert_eq!(hold.reason, reason);
        assert_eq!(hold.owner, "w1:p1");
        assert_eq!(hold.request_id.as_deref(), Some("held"));
        assert_eq!(hold.command_argv, ["dogsled", "doctor", "--host", "worker"]);
        assert_eq!(hold.command_host, "worker");
        assert_eq!(
            before,
            saved_files(&ledger.dir),
            "reports must not initialize clocks, acquire locks, or alter decisions"
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn validity_unprovable_has_an_exact_inspection_command() {
        for reason in [
            "job request validity is unprovable",
            "request validity changed",
        ] {
            assert_reported_reason(reason, "validity_unprovable");
        }
    }

    #[test]
    fn validity_expired_has_an_exact_inspection_command() {
        assert_reported_reason("job request is older than 30 days", "validity_expired");
    }

    #[test]
    fn validity_future_has_an_exact_inspection_command() {
        assert_reported_reason("job request creation time is ahead", "validity_future");
    }

    #[test]
    fn validity_clock_has_an_exact_inspection_command() {
        assert_reported_reason("job validity clock is unavailable", "validity_clock");
    }

    #[test]
    fn validity_unsupported_has_an_exact_inspection_command() {
        for reason in [
            "does not support job request validity",
            "unsupported non-job request validity protocol",
            "unsupported preparation validity envelope",
        ] {
            assert_reported_reason(reason, "validity_unsupported");
        }
    }

    #[test]
    fn completion_invalid_has_an_exact_inspection_command() {
        for reason in [
            "completion timestamp contradicts",
            "completion provenance changed",
            "completion identity changed",
        ] {
            assert_reported_reason(reason, "completion_invalid");
        }
    }

    #[test]
    fn teardown_failed_has_an_exact_inspection_command() {
        for reason in [
            "failed teardown:",
            "teardown failed or unknown, checkout kept",
        ] {
            assert_reported_reason(reason, "teardown_failed");
        }
    }

    #[test]
    fn teardown_unknown_has_an_exact_inspection_command() {
        for reason in [
            "unknown teardown outcome",
            "close interrupted after teardown",
        ] {
            assert_reported_reason(reason, "teardown_unknown");
        }
    }

    #[test]
    fn unsaved_work_has_an_exact_inspection_command() {
        for reason in ["unsaved work", "unique content", "local-only commits"] {
            assert_reported_reason(reason, "unsaved_work");
        }
    }

    #[test]
    fn preservation_pending_has_an_exact_inspection_command() {
        for reason in [
            "unfinished preservation operation",
            "normalization was interrupted",
            "preservation close expectation changed",
        ] {
            assert_reported_reason(reason, "preservation_pending");
        }
    }

    #[test]
    fn child_event_undelivered_has_an_exact_inspection_command() {
        assert_reported_reason("child notification undelivered:", "child_event_undelivered");
    }

    #[test]
    fn child_event_superseded_has_an_exact_inspection_command() {
        assert_reported_reason("child notification superseded:", "child_event_superseded");
    }

    #[test]
    fn finished_time_gaps_and_contradictions_remain_read_only_holds() {
        let ledger = fixture();
        crate::store::write(&ledger, |tx| {
            crate::job_store::put_clock(
                tx,
                &crate::jobs::Clock {
                    version: 1,
                    high_water_ms: 100,
                },
            )
        })
        .unwrap();
        for (id, evidence) in [
            ("missing", serde_json::json!({})),
            ("future", serde_json::json!({"finished_ms":101})),
            ("malformed", serde_json::json!({"finished_ms":"100"})),
            (
                "before-creation",
                serde_json::json!({"finished_ms":1,"validity":{"created_ms":300_002}}),
            ),
            ("plausible", serde_json::json!({"finished_ms":100})),
        ] {
            crate::store::write(&ledger, |tx| {
                crate::job_store::put_validity(tx, id, crate::jobs::Validity::new(100))
            })
            .unwrap();
            crate::job_store::remember_owner(&ledger, id, "w1:p1", Some("worker")).unwrap();
            let mut record = serde_json::json!({"request":["/repo","branch",null],"prepared":null});
            for (name, value) in evidence.as_object().unwrap() {
                record[name] = value.clone();
            }
            if id == "malformed" {
                assert!(
                    serde_json::from_value::<crate::prepare::PreparationReceipt>(record).is_err()
                );
                assert!(
                    crate::preparation_store::receipts::get(&ledger, id)
                        .unwrap()
                        .is_none()
                );
            } else {
                if id == "before-creation" {
                    record["validity"]["version"] = serde_json::json!(1);
                }
                crate::preparation_store::receipts::put(
                    &ledger,
                    id,
                    &serde_json::from_value(record).unwrap(),
                )
                .unwrap();
            }
        }
        let before = saved_files(&ledger.dir);
        let holds = local(&ledger, "worker", 100, 90).unwrap();
        for (id, code) in [
            ("missing", "completion_missing"),
            ("future", "completion_invalid"),
            ("before-creation", "completion_invalid"),
        ] {
            let hold = holds
                .iter()
                .find(|hold| {
                    hold.request_id.as_deref() == Some(id)
                        && hold.resource.starts_with("completion evidence")
                })
                .unwrap();
            assert_eq!(hold.code, code);
            assert_eq!(hold.command_argv, ["dogsled", "doctor", "--host", "worker"]);
        }
        assert!(
            !holds
                .iter()
                .any(|hold| hold.request_id.as_deref() == Some("plausible")
                    && hold.resource.starts_with("completion evidence"))
        );
        assert_eq!(before, saved_files(&ledger.dir));
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn teardown_and_incomplete_preservation_inspect_the_pinned_snapshot() {
        for (stage, blocker, code) in [
            (
                "teardown_entered",
                Some("failed teardown: exit 1; hook will not be rerun automatically"),
                "teardown_failed",
            ),
            ("teardown_entered", None, "teardown_unknown"),
            ("normalizing", None, "owner_close_pending"),
        ] {
            let ledger = fixture();
            let operation = serde_json::from_value(serde_json::json!({
                "id":"operation", "initial_id":"snapshot", "stage":stage, "blocker":blocker,
                "expectation":{"pane":"w2:p1","request":{"item":"child","owner_pane":"w1:p1","host":"worker","created_ms":1},"owners":[],"mode":{"kind":"owner"},"caller":{},"tree":{"path":"/tmp/checkout","repo":"/tmp/repo","branch":"feature"}},
                "initial":{"id":"snapshot","ref_name":"refs/dogsled/recovery/snapshot","commit":"commit","head":{"kind":"detached","commit":"head"},"index_tree":"index","worktree_tree":"working","raw_worktree_bytes":true,"created_ms":1,"ignored_files_captured":false}
            })).unwrap();
            crate::host_store::put_operations(
                &ledger,
                &BTreeMap::from([("operation".into(), operation)]),
            )
            .unwrap();
            let before = saved_files(&ledger.dir);
            let holds = local(&ledger, "worker", 100, 90).unwrap();
            let hold = holds.iter().find(|hold| hold.code == code).unwrap();
            assert_eq!(
                hold.command_argv,
                [
                    "dogsled",
                    "recovery",
                    "show",
                    "snapshot",
                    "--repo",
                    "/tmp/repo"
                ]
            );
            assert_eq!(hold.command_host, "worker");
            assert!(hold.resource.contains("/tmp/checkout"));
            assert_eq!(hold.request_id.as_deref(), Some("child"));
            assert_eq!(hold.owner_pane.as_deref(), Some("w1:p1"));
            crate::cli::Cli::try_parse_from(&hold.command_argv).unwrap();
            assert_eq!(before, saved_files(&ledger.dir));
            std::fs::remove_dir_all(ledger.dir).unwrap();
        }
    }

    #[test]
    fn unsaved_work_and_child_event_failures_are_not_hidden_in_generic_holds() {
        let ledger = fixture();
        crate::items::record(
            &ledger,
            crate::items::Item {
                id: "child".into(),
                owner_pane: "w1:p1".into(),
                ..Default::default()
            },
        )
        .unwrap();
        crate::host_store::put_landing(
            &ledger,
            &serde_json::from_value(
                serde_json::json!({"child":"the teardown left unsaved work; checkout kept"}),
            )
            .unwrap(),
        )
        .unwrap();
        // A child signal's id is no request id: it names the owner's pane.
        let signal = "signal-r-1-sig-w1:p1-digest-1-unknown-r-2";
        crate::store::write(&ledger, |tx| {
            crate::web_store::inbox::put_failure(
                tx,
                "reply-child-1",
                &crate::inbox::NotificationFailure {
                    reason: "child notification undelivered: subject expired or missing".into(),
                    owner: "w1:p1".into(),
                    owner_host: "worker".into(),
                    failed_ms: Some(1),
                },
            )?;
            crate::web_store::inbox::put_failure(
                tx,
                signal,
                &crate::inbox::NotificationFailure {
                    reason: "child notification superseded: subject or custody changed".into(),
                    owner: "w1:p1".into(),
                    owner_host: "worker".into(),
                    failed_ms: Some(1),
                },
            )
        })
        .unwrap();
        let before = saved_files(&ledger.dir);
        let holds = local(&ledger, "worker", 100, 90).unwrap();
        for code in [
            "unsaved_work",
            "child_event_undelivered",
            "child_event_superseded",
        ] {
            let hold = holds.iter().find(|hold| hold.code == code).unwrap();
            assert_eq!(hold.command_argv, ["dogsled", "doctor", "--host", "worker"]);
            assert_eq!(hold.owner_pane.as_deref(), Some("w1:p1"));
        }
        // The failure is one hold. It is never read as a request's completion evidence.
        let signal_holds: Vec<_> = holds
            .iter()
            .filter(|hold| hold.request_id.as_deref() == Some(signal))
            .map(|hold| hold.code.as_str())
            .collect();
        assert_eq!(signal_holds, ["child_event_superseded"], "{holds:?}");
        assert_eq!(before, saved_files(&ledger.dir));
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    /// The item of a remote owner's child lives on the owner's host: `dogsled drop` on this
    /// host answers "unknown item".
    #[test]
    fn a_retained_branch_of_a_remote_owners_child_is_dropped_on_the_owners_host() {
        let ledger = fixture();
        let request = serde_json::json!({"id":"child","action":{"type":"agent","kind":"pi","name":"worker","message":"go"},"host":"worker","cwd":"/","owner":"w1:p1","owner_host":"origin"});
        crate::launch_store::put_progress_value(
            &ledger,
            "child",
            &serde_json::json!({
                "request":request,"pane":"w2:p2","terminal":"terminal",
                "attempted":true,"confirmed":true,"result":{},"error":null
            }),
        )
        .unwrap();
        crate::host_store::put_marks(
            &ledger,
            &BTreeMap::from([(
                "child".into(),
                serde_json::from_value(serde_json::json!({
                    "pane":"w2:p2","item":"child","marked_ms":1,"closed_ms":2,
                    "branch":{"repo":"/repo","name":"feat/x","ahead":1,"landed":false}
                }))
                .unwrap(),
            )]),
        )
        .unwrap();
        let holds = local(&ledger, "worker", 100, 90).unwrap();
        let hold = holds
            .iter()
            .find(|hold| hold.code == "retained_branch")
            .unwrap();
        assert_eq!(hold.command_argv, ["dogsled", "drop", "child"]);
        assert_eq!(hold.command_host, "origin");
        // An observer names the worker by its own machine ID, which the origin cannot resolve.
        let observed = hold.clone().on_host("observer-id-of-worker");
        assert_eq!(observed.command_argv, ["dogsled", "drop", "child"]);
        assert_eq!(observed.next_command, "dogsled drop child");
        assert_eq!(observed.command_host, "origin");
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn origin_reference_holds_name_the_existing_commands_on_the_origin() {
        let ledger = fixture();
        let fixtures: Value = serde_json::from_str(include_str!(
            "../../../crates/todo-core/tests/fixtures/unit-exports.json"
        ))
        .unwrap();
        let mut exported: Value =
            serde_json::from_str(fixtures[0]["canonical"].as_str().unwrap()).unwrap();
        exported["digest"] = fixtures[0]["digest"].clone();
        let execution =
            serde_json::json!({"executor":"dogsled","ownerId":"w1:p1","requestId":"held"});
        let unit = serde_json::json!({"version":1,"execution":execution,"binding":{"contract":exported["contract"]["ref"],"execution":execution,"exportDigest":exported["digest"]},"exported":exported});
        let request = serde_json::json!({"id":"held","action":{"type":"agent","kind":"pi","name":"worker","message":"go"},"host":"worker","cwd":"/","owner":"w1:p1","owner_host":"origin","unit":unit});
        let attempt = crate::admissions::fixtures::released("held", "w1:p1", "origin");
        crate::admissions::put(&ledger, "held", &attempt).unwrap();
        crate::launch_store::put_progress_value(
            &ledger,
            "held",
            &serde_json::json!({
                "request":request,"origin_release":null,"pane":null,"terminal":null,
                "attempted":false,"confirmed":false,"result":{},"error":null
            }),
        )
        .unwrap();
        let before = saved_files(&ledger.dir);
        let holds = local(&ledger, "worker", 100, 90).unwrap();
        for (code, command) in [
            ("reference_release", "retry-reference-releases"),
            ("launch_reference", "settlements"),
        ] {
            let hold = holds.iter().find(|hold| hold.code == code).unwrap();
            assert_eq!(hold.command_argv, ["dogsled", "unit", command]);
            assert_eq!(hold.command_host, "origin");
            assert!(hold.reason.contains("awaiting origin reference release"));
            crate::cli::Cli::try_parse_from(&hold.command_argv).unwrap();
        }
        assert_eq!(before, saved_files(&ledger.dir));
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn host_retargeting_and_argument_quoting_never_reinterpret_recorded_values() {
        let id = "request-{host}'; echo secret";
        let hold = report(
            "preparation_claim",
            "local",
            "resource".into(),
            "owner",
            id,
            "",
        )
        .on_host("peer host");
        assert_eq!(hold.command_argv[2], id);
        assert_eq!(hold.command_argv[4], "peer host");
        assert_eq!(hold.next_command, command_line(&hold.command_argv));
        assert_eq!(hold.command_host, "peer host");
    }
}

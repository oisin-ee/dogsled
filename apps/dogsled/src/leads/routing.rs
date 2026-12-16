//! Published host selection and single-delivery lead transport.

use super::{CreateContext, Failure, FailureKind, LaunchContext, Phase, Started};
use crate::error::{Error, Result};
use dogsled_contract::agents::CreateLeadBody;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Delivery {
    version: u32,
    pub id: String,
    pub repo: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<dogsled_contract::models::ModelRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<dogsled_contract::models::ThinkingLevel>,
    pub validity: crate::jobs::Validity,
    pub host: String,
    // Origin-only request intent for idempotent replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_host: Option<String>,
    // Origin-only transport settings. Never sent to the peer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    route: Option<Route>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Route {
    target: String,
    command: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
enum Reply {
    Started {
        lead: Started,
    },
    Failed {
        kind: FailureKind,
        id: Option<String>,
        pane: Option<String>,
        phase: Option<Phase>,
    },
}

pub(super) fn create(
    context: &CreateContext<'_>,
    slug: &str,
    prompt: &str,
    model: Option<dogsled_contract::models::ModelRef>,
    thinking: Option<dogsled_contract::models::ThinkingLevel>,
) -> std::result::Result<Started, Failure> {
    let placed = place(
        context,
        &CreateLeadBody {
            repo: slug.into(),
            prompt: prompt.into(),
            attachments: Vec::new(),
            model,
            thinking,
            host: None,
        },
    )?;
    // The status pass of the children sweep must not ask the host while this delivery runs.
    let _delivering = super::deliveries::hold(context.ledger, &placed.id)
        .map_err(|error| correlated(&placed.id, error))?;
    let delivery = crate::store::write(context.ledger, |tx| placed.record_in(tx))
        .map_err(|error| correlated(&placed.id, error))?;
    let started = deliver(&context.launch_context(), &delivery)?;
    if delivery.route.is_some()
        && let Err(error) = super::deliveries::put(
            context.ledger,
            &delivery.id,
            &delivery.host,
            super::deliveries::State::Held,
        )
    {
        // The lead runs on its host. The status pass asks the host for this answer again.
        eprintln!("lead {}: save its host's answer: {error}", delivery.id);
    }
    Ok(started)
}

/// A host choice is read-only until its authority is committed.
pub(super) struct Placement {
    pub(super) id: String,
    intent: CreateLeadBody,
    floor: u64,
    host: String,
    route: Option<Route>,
}

pub(super) fn place(
    context: &CreateContext<'_>,
    intent: &CreateLeadBody,
) -> std::result::Result<Placement, Failure> {
    let invalid = |error| super::failure(FailureKind::Invalid, error);
    let unavailable = |error| super::failure(FailureKind::Unavailable, error);
    super::checkout::validate(&intent.repo, &intent.prompt, !intent.attachments.is_empty())
        .map_err(invalid)?;
    let requested_host = intent.host.as_deref();
    let policy = crate::config::load(context.config_path).map_err(unavailable)?;
    let fleet = crate::hosts::ActionFleet::current(
        context.shell,
        context.ledger,
        &policy,
        context.home.into(),
    )
    .map_err(unavailable)?;
    let reports = fleet.reports().map_err(unavailable)?;
    if let Some(label) = requested_host
        && !reports.iter().any(|report| report.host.label == label)
    {
        return Err(invalid(Error::UnknownMachine(label.to_owned())));
    }
    let evaluations: Vec<_> = reports
        .iter()
        .filter(|report| {
            report.reachable && requested_host.is_none_or(|label| label == report.host.label)
        })
        .filter_map(|report| {
            report.headroom.clone().map(|mut score| {
                // Leads consume no reservation or capacity. Keep placement's exact score
                // and tie breakers, but do not filter hosts at their admission limits.
                score.host.clone_from(&report.host.id);
                score.eligible = true;
                score
            })
        })
        .collect();
    let selected = crate::plan::choose(&evaluations).ok_or_else(|| {
        unavailable(Error::Invalid(requested_host.map_or_else(
            || "no reachable fleet host has published headroom".into(),
            |label| format!("host {label} is unreachable or has no published headroom"),
        )))
    })?;
    let host = fleet.find(&selected.host).map_err(unavailable)?;
    let id = super::new_id();
    let floor = crate::jobs::clock_floor(context.ledger).map_err(|error| correlated(&id, error))?;
    let host_label = host.label.clone();
    let route = host.target.as_ref().map(|target| Route {
        target: target.clone(),
        command: policy.remote_command.clone(),
    });
    Ok(Placement {
        id,
        intent: intent.clone(),
        floor,
        host: host_label,
        route,
    })
}

impl Placement {
    /// Save the choice before transport. A lost reply never causes another selection.
    pub(super) fn record_in(&self, tx: &rusqlite::Transaction<'_>) -> Result<Delivery> {
        let validity = crate::jobs::issue_unowned_validity_in(tx, &self.id, self.floor)?;
        crate::job_store::put_selection_in(tx, &self.id, Some(&self.host))?;
        Ok(Delivery {
            version: 1,
            id: self.id.clone(),
            repo: self.intent.repo.clone(),
            prompt: self.intent.prompt.clone(),
            attachments: self.intent.attachments.clone(),
            model: self.intent.model.clone(),
            thinking: self.intent.thinking,
            validity,
            host: self.host.clone(),
            requested_host: self.intent.host.clone(),
            route: self.route.clone(),
        })
    }
}

pub(super) fn deliver(
    context: &LaunchContext<'_>,
    delivery: &Delivery,
) -> std::result::Result<Started, Failure> {
    let Some(route) = &delivery.route else {
        let prompt = opening(context.ledger, delivery)?;
        return start(context, delivery, prompt);
    };
    let policy = crate::config::Policy {
        remote_command: route.command.clone(),
        ..crate::config::Policy::default()
    };
    let host = crate::hosts::Host {
        id: delivery.host.clone(),
        label: delivery.host.clone(),
        target: Some(route.target.clone()),
    };
    let fleet = crate::hosts::Fleet::cold(
        context.shell,
        context.ledger,
        &policy,
        context.home.into(),
        Vec::new(),
    );
    send(&fleet, &host, delivery)
}

fn send(
    fleet: &crate::hosts::Fleet<'_>,
    host: &crate::hosts::Host,
    delivery: &Delivery,
) -> std::result::Result<Started, Failure> {
    if !delivery.attachments.is_empty() {
        crate::launch_files::push_lead_images(fleet, host, &delivery.id)
            .map_err(|error| correlated(&delivery.id, error))?;
    }
    let args = ["lead".into(), "--input".into(), "-".into()];
    let wire = Delivery {
        requested_host: None,
        route: None,
        ..delivery.clone()
    };
    let input =
        serde_json::to_vec(&wire).map_err(|error| correlated(&delivery.id, error.into()))?;
    let uncertain = |message: &str| Failure {
        uncertain: true,
        ..correlated(&delivery.id, Error::Invalid(message.into()))
    };
    let timeout = fleet
        .shell
        .budget()
        .with_limit("ssh", crate::budget::SETUP_LIMIT)
        .map_err(|error| correlated(&delivery.id, error))?;
    let output = crate::hosts::ssh::run(
        fleet.shell,
        &fleet.remote_argv(host, &args),
        Some(&input),
        timeout,
    )
    .map_err(|_| uncertain("lead peer delivery failed; start may be uncertain; not retried"))?;
    if !output.ok() {
        return Err(uncertain(
            "lead peer delivery failed; start may be uncertain; not retried",
        ));
    }
    let reply: Reply = serde_json::from_str(&output.stdout).map_err(|_| {
        uncertain("invalid lead peer response; start may be uncertain; not retried")
    })?;
    match reply {
        Reply::Started { lead }
            if lead.id == delivery.id
                && lead.host == delivery.host
                && super::valid_name(&lead.name)
                && !lead.pane.is_empty() =>
        {
            Ok(lead)
        }
        Reply::Started { .. } => Err(uncertain(
            "lead peer response identity does not match; not retried",
        )),
        Reply::Failed {
            kind,
            id,
            pane,
            phase,
        } if id.as_deref() == Some(&delivery.id) => Err(Failure {
            kind,
            id,
            pane,
            phase,
            error: Box::new(Error::Invalid(
                "lead creation failed on the selected host; not retried".into(),
            )),
            uncertain: false,
        }),
        Reply::Failed { .. } => Err(uncertain(
            "lead peer failure identity does not match; not retried",
        )),
    }
}

fn correlated(id: &str, error: Error) -> Failure {
    Failure {
        kind: FailureKind::Launch,
        id: Some(id.into()),
        pane: None,
        phase: None,
        error: Box::new(error),
        uncertain: false,
    }
}

fn opening(
    ledger: &crate::ledger::Ledger,
    delivery: &Delivery,
) -> std::result::Result<String, Failure> {
    super::images::prompt(
        ledger,
        &delivery.id,
        &delivery.prompt,
        &delivery.attachments,
    )
    .map_err(|error| correlated(&delivery.id, error))
}

fn start(
    context: &LaunchContext<'_>,
    delivery: &Delivery,
    prompt: String,
) -> std::result::Result<Started, Failure> {
    super::start(context, delivery, prompt).map_err(|mut failure| {
        failure.id = Some(delivery.id.clone());
        failure
    })
}

/// A peer receives immutable validity once, before checkout or pane effects. Replaying
/// a finished record is read-only; any other saved ingress remains uncertain.
pub(super) fn peer(context: &CreateContext<'_>, input: &str) -> Result<serde_json::Value> {
    let delivery: Delivery = serde_json::from_str(input)?;
    super::checkout::validate(
        &delivery.repo,
        &delivery.prompt,
        !delivery.attachments.is_empty(),
    )?;
    crate::jobs::validate_id(&delivery.id)?;
    if delivery.version != 1
        || delivery.host.is_empty()
        || delivery.route.is_some()
        || delivery.requested_host.is_some()
    {
        return Err(Error::Invalid("unsupported lead delivery".into()));
    }
    let locks = context.ledger.child(super::deliveries::INGRESS);
    let _lock = locks.try_lock(&delivery.id)?.ok_or_else(|| {
        Error::Invalid("lead delivery is already in progress; not retried".into())
    })?;
    let outcome = receive(&context.launch_context(), &delivery);
    let reply = match outcome {
        Ok(lead) => Reply::Started { lead },
        Err(failure) => Reply::Failed {
            kind: failure.kind,
            id: failure.id,
            pane: failure.pane,
            phase: failure.phase,
        },
    };
    Ok(serde_json::to_value(reply)?)
}

fn receive(
    context: &LaunchContext<'_>,
    delivery: &Delivery,
) -> std::result::Result<Started, Failure> {
    let fail = |error| correlated(&delivery.id, error);
    if let Some(record) = crate::lead_store::get(context.ledger, &delivery.id).map_err(fail)? {
        crate::jobs::match_request_validity(
            crate::jobs::request_validity(context.ledger, &delivery.id).map_err(fail)?,
            Some(delivery.validity),
        )
        .map_err(fail)?;
        if crate::job_store::selection(context.ledger, &delivery.id)
            .map_err(fail)?
            .as_deref()
            != Some(delivery.host.as_str())
            || record.prompt
                != super::images::recorded_prompt(
                    context.ledger,
                    &delivery.id,
                    &delivery.prompt,
                    &delivery.attachments,
                )
                .map_err(fail)?
            || record.validity != delivery.validity
            || !crate::repos::same_origin(
                &record.repository.origin,
                &format!("git@github.com:{}.git", delivery.repo),
            )
        {
            return Err(fail(Error::Invalid("lead delivery intent changed".into())));
        }
        if record.phase == Phase::Ready {
            return Ok(Started {
                host: delivery.host.clone(),
                id: record.id,
                name: record.name,
                pane: record.pane.unwrap_or_default(),
                workspace: record.workspace,
            });
        }
        return Err(Failure {
            kind: FailureKind::Launch,
            id: Some(record.id),
            pane: record.pane,
            phase: Some(record.phase),
            error: Box::new(Error::Invalid(
                "lead start is uncertain; not retried".into(),
            )),
            uncertain: false,
        });
    }
    let prompt = opening(context.ledger, delivery)?;
    if crate::jobs::request_validity(context.ledger, &delivery.id)
        .map_err(fail)?
        .is_some()
    {
        return Err(fail(Error::Invalid(
            "lead ingress is uncertain; not retried".into(),
        )));
    }
    crate::jobs::receive_request_validity(context.ledger, &delivery.id, Some(delivery.validity))
        .map_err(fail)?;
    crate::job_store::put_selection(context.ledger, &delivery.id, Some(&delivery.host))
        .map_err(fail)?;
    start(context, delivery, prompt)
}

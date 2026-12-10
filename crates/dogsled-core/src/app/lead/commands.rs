//! New lead command discovery borrows one live Pi catalogue, not its draft or settings.
use super::*;
use crate::app::command_menu::{CommandMenu, CommandNotice, choices, query};
use dogsled_contract::{endpoints::GetAgentSettings, models::SessionCommand};

#[derive(Default)]
pub(super) struct State {
    source: Option<Source>,
    pending: Option<Stamp>,
    commands: Vec<SessionCommand>,
    unavailable: bool,
}

#[derive(PartialEq, Eq)]
struct Source {
    target: AgentKey,
    repository: String,
    location: Option<String>,
}

fn source(m: &Model) -> Option<Source> {
    let p = &m.live.publications;
    if p.lanes.agents != Freshness::Current || p.lanes.board != Freshness::Current {
        return None;
    }
    let draft = &m.lead.draft;
    let repository = format!("github.com/{}", draft.repo.as_ref()?).to_lowercase();
    let a = p.agents.as_ref()?.iter().find(|a| {
        a.agent.as_deref() == Some("pi")
            && !matches!(a.state.as_str(), "unknown" | "done" | "closed" | "stopped")
            && draft.host.as_ref().is_none_or(|host| a.host == *host)
            && a.repository
                .as_deref()
                .is_some_and(|r| launch::normalized(r) == repository)
            && super::super::reachable(m, &a.host)
    })?;
    Some(Source {
        target: AgentKey {
            host: a.host.clone(),
            pane: a.pane.clone(),
        },
        repository,
        location: draft.host.clone(),
    })
}

pub(super) fn sync(m: &mut Model) -> Cmd {
    let next = (m.lead.demand.composer && query(&m.lead.draft.text).is_some())
        .then(|| source(m))
        .flatten();
    if next == m.lead.commands.source {
        return Cmd::done();
    }
    m.lead.commands = State {
        source: next,
        ..State::default()
    };
    let Some(source) = m.lead.commands.source.as_ref() else {
        return render();
    };
    let path = path(&source.target);
    let stamp = stamp(m);
    m.lead.commands.pending = Some(stamp);
    api_request::portal_write::<GetAgentSettings, _, _>(
        m.session.api_url(),
        m.session.token(),
        &path,
        &(),
        move |result| completed(stamp, Completion::DraftCommands(result)),
    )
    .and(render())
}

pub(super) fn received(
    m: &mut Model,
    stamp: Stamp,
    result: Reply<AgentSettings, SettingsRefusal>,
) -> Cmd {
    if m.lead.commands.pending != Some(stamp) || source(m) != m.lead.commands.source {
        return Cmd::done();
    }
    if let Some(command) = refusal(m, stamp, &result) {
        return command;
    }
    let state = &mut m.lead.commands;
    state.pending = None;
    match result {
        Ok(reply) => state.commands = reply.commands,
        Err(_) => state.unavailable = true,
    }
    render()
}

pub(super) fn menu(m: &Model) -> Option<CommandMenu> {
    let query = query(&m.lead.draft.text)?;
    let state = &m.lead.commands;
    let choice_source = source(m);
    let current = choice_source.is_some() && choice_source == state.source;
    Some(CommandMenu {
        query: query.to_owned(),
        choices: if current {
            choices(&state.commands, query)
        } else {
            Vec::new()
        },
        loading: choice_source.is_some() && (!current || state.pending.is_some()),
        notice: if choice_source.is_none() {
            Some(CommandNotice::NoLiveSession(
                "Commands appear after a lead runs in this repository.".into(),
            ))
        } else if current && state.unavailable {
            Some(CommandNotice::Unavailable(
                "Could not read the Pi commands.".into(),
            ))
        } else {
            None
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slash_without_a_live_repository_session_explains_why() {
        let mut model = Model::default();
        model.lead.draft.text = "/rev".into();
        let menu = menu(&model).expect("command menu");
        assert!(menu.choices.is_empty());
        assert!(!menu.loading);
        assert!(matches!(menu.notice, Some(CommandNotice::NoLiveSession(_))));
    }
}

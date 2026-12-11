//! Restart a Pi session in its own pane, on its own session file.
//!
//! A restart is a durable operation on the host of the pane. The request asks the Dogsled Pi
//! extension, through serve's settings stream, to quit when its turn ends. Serve's restart
//! worker waits until the shell of the same terminal is back at its prompt, then starts Pi
//! again with `--session <file>` and the launch flags that the session does not keep. While
//! the operation is open, custody and the inbox treat the pane as still running its session,
//! so its children stay owned and its inbox keeps its records.

mod argv;
pub(crate) mod driver;
pub(crate) mod marks;
mod store;
mod watch;

pub(crate) use store::SCHEMA;
pub(crate) use watch::SCHEMA as WATCH_SCHEMA;

use crate::error::{Error, Result};
use crate::hosts::Fleet;
use crate::inbox::Sender;
use crate::ledger::{Ledger, new_id, now_ms};
use crate::shell::Shell;
use serde::{Deserialize, Serialize};

/// Where an operation is. `requested`, `quitting`, and `starting` are open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Recorded; Pi was not yet asked to quit, or its answer is not recorded yet.
    Requested,
    /// Pi agreed to quit when its turn ends. The operation waits for the shell prompt.
    Quitting,
    /// Pi is being started again in the pane.
    Starting,
    /// Pi runs the session again in the same terminal.
    Done,
    /// Pi did not agree to quit, or it did not start again. The cause is kept.
    Failed,
    /// The pane closed, its terminal changed, or another session runs in it.
    Abandoned,
}

/// One restart of one Pi session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Operation {
    pub id: String,
    pub pane: String,
    pub terminal: String,
    /// The Herdr agent name that the restarted Pi gets again.
    pub name: String,
    pub session_file: String,
    pub session_id: String,
    /// Pi's arguments after `--` in `herdr agent start`.
    pub argv: Vec<String>,
    pub requester: Sender,
    /// Put in the restarted agent's inbox when Pi starts again.
    pub message: Option<String>,
    pub phase: Phase,
    pub error: Option<String>,
    /// Pi's last output in the pane after a failed start.
    pub output: Option<String>,
    /// Starts asked for: a retry after a failure adds one.
    pub attempts: u64,
    /// When Pi was last asked to quit.
    pub quit_ms: Option<u64>,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub finished_ms: Option<u64>,
    /// When the requester heard the result, or when that stopped being tried.
    pub reported_ms: Option<u64>,
    pub report_error: Option<String>,
}

impl Operation {
    /// The command that starts the session again by hand, in the shell of its pane.
    pub fn resume_command(&self) -> String {
        std::iter::once("pi".to_owned())
            .chain(self.argv.iter().map(|word| crate::shell::quote(word)))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The inbox record id of this attempt's message.
    fn message_id(&self) -> String {
        format!("restart-{}-{}", self.id, self.attempts)
    }

    fn view(&self) -> View {
        View {
            id: self.id.clone(),
            host: crate::inbox::hostname(),
            pane: self.pane.clone(),
            name: self.name.clone(),
            session: self.session_file.clone(),
            phase: self.phase,
            error: self.error.clone(),
            output: self.output.clone(),
            resume: self.resume_command(),
            attempts: self.attempts,
            created_ms: self.created_ms,
            updated_ms: self.updated_ms,
            finished_ms: self.finished_ms,
        }
    }

    /// Finish with `phase` and its cause.
    fn finish(&mut self, phase: Phase, error: Option<String>, now: u64) {
        self.phase = phase;
        self.error = error;
        self.updated_ms = now;
        self.finished_ms = Some(now);
    }
}

/// What a restart request carries to the host of the pane.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub pane: String,
    /// The terminal the requester saw. A pane that now runs another terminal is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
    pub requester: Sender,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// One restart operation, as its requester sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub id: String,
    /// The host of the pane.
    pub host: String,
    pub pane: String,
    pub name: String,
    /// The session file that Pi resumes.
    pub session: String,
    pub phase: Phase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The command that resumes the session by hand in the pane's shell.
    pub resume: String,
    pub attempts: u64,
    pub created_ms: u64,
    pub updated_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_ms: Option<u64>,
}

impl View {
    pub fn line(&self) -> String {
        let subject = format!("{} ({} on {})", self.name, self.pane, self.host);
        match self.phase {
            Phase::Requested => format!("restart {}: {subject} is being asked to quit", self.id),
            // A retry runs only after Pi quit.
            Phase::Quitting if self.attempts > 1 => {
                format!("restart {}: {subject} starts again on its session", self.id)
            }
            Phase::Quitting => format!(
                "restart {}: {subject} restarts on its session when its current turn ends",
                self.id
            ),
            Phase::Starting => format!("restart {}: {subject} is starting again", self.id),
            Phase::Done => format!("restart {}: {subject} runs its session again", self.id),
            Phase::Failed => format!(
                "restart {}: {subject} failed: {}\nresume by hand in the pane: {}\nrun the restart again to retry{}",
                self.id,
                self.error.as_deref().unwrap_or("no cause was recorded"),
                self.resume,
                self.output
                    .as_deref()
                    .map_or_else(String::new, |output| format!("\nPi's output:\n{output}"))
            ),
            Phase::Abandoned => format!(
                "restart {}: {subject} was abandoned: {}",
                self.id,
                self.error.as_deref().unwrap_or("no cause was recorded")
            ),
        }
    }

    /// The text that tells a requesting agent how the restart ended.
    fn report(&self) -> String {
        let subject = format!("{} ({} on {})", self.name, self.pane, self.host);
        match self.phase {
            Phase::Done => format!("The restart of {subject} finished: Pi runs its session again."),
            Phase::Failed => format!(
                "The restart of {subject} failed: {}. Resume it by hand in its pane with `{}`, or run `dogsled restart {} --host {}` again to retry.",
                self.error.as_deref().unwrap_or("no cause was recorded"),
                self.resume,
                self.pane,
                self.host
            ),
            _ => format!(
                "The restart of {subject} was abandoned: {}.",
                self.error.as_deref().unwrap_or("no cause was recorded")
            ),
        }
    }
}

/// The answer of a pane's host to a forwarded request. A refusal is Dogsled's own text.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Operation(Box<View>),
    Refused(String),
}

/// `dogsled restart`: restart `target`, or the calling agent when no target is given.
///
/// The owner may restart any Pi session. An agent may restart itself and a child in its
/// custody. Another host's pane is restarted by that host.
pub fn command(
    fleet: &Fleet<'_>,
    target: Option<&str>,
    host: Option<&str>,
    message: Option<String>,
) -> Result<View> {
    let message = message.filter(|text| !text.trim().is_empty());
    if message
        .as_ref()
        .is_some_and(|text| text.len() > crate::inbox::MAX_TEXT)
    {
        return Err(Error::Invalid(format!(
            "the message is longer than {} bytes",
            crate::inbox::MAX_TEXT
        )));
    }
    let requester = crate::inbox::caller(fleet.shell);
    let Some(target) = target else {
        let Some(pane) = requester.pane.clone() else {
            return Err(Error::Invalid(
                "name the agent to restart; only an agent restarts itself without a name".into(),
            ));
        };
        if host.is_some_and(|host| !fleet.find(host).is_ok_and(crate::hosts::Host::is_local)) {
            return Err(Error::Invalid(
                "an agent restarts itself on its own host; name the agent to restart".into(),
            ));
        }
        let ask = Ask {
            pane,
            terminal: requester.terminal.clone(),
            requester,
            message,
        };
        return request(fleet.ledger, fleet.shell, &ask, now_ms());
    };
    let (route, pane, terminal) = match crate::inbox::target(fleet, target, host) {
        Ok(found) => (found.host, found.agent.pane, found.agent.terminal_id),
        // A failed restart leaves no agent in its pane. A local one is found by its record,
        // and a child on another host by its item; that host finds the record.
        Err(error) => {
            let wanted = host
                .map(|host| crate::hosts::command_host(fleet, host))
                .transpose()?;
            let failed = match &wanted {
                Some(route) if !route.is_local() => None,
                _ => store::read_failed(fleet.ledger, target)?,
            };
            if let Some(failed) = failed {
                (
                    crate::hosts::Host::local(),
                    failed.pane,
                    Some(failed.terminal),
                )
            } else if let Some(item) = crate::items::list(fleet.ledger)?.into_iter().find(|item| {
                item.kind == "agent"
                    && item.closed_ms.is_none()
                    && wanted.as_ref().is_none_or(|route| route.id == item.host)
                    && (item.pane == target || item.name.as_deref() == Some(target))
            }) {
                let route = crate::hosts::request_host(fleet, &item.id, &item.host)?;
                (route, item.pane, None)
            } else {
                return Err(error);
            }
        }
    };
    authorize(fleet, &requester, &route, &pane)?;
    let ask = Ask {
        pane,
        terminal,
        requester,
        message,
    };
    if route.is_local() {
        return request(fleet.ledger, fleet.shell, &ask, now_ms());
    }
    let answer: Answer = fleet.remote_setup(
        &route,
        &[
            "restart".into(),
            "--input".into(),
            serde_json::to_string(&ask)?,
        ],
    )?;
    let mut view = match answer {
        Answer::Operation(view) => *view,
        Answer::Refused(reason) => return Err(Error::Invalid(reason)),
    };
    view.host.clone_from(&route.label);
    if !view_finished(&view) && ask.requester.pane.is_some() {
        watch::record(fleet.ledger, &route.id, &view, &ask.requester, now_ms())?;
        wake(fleet.ledger);
    }
    Ok(view)
}

fn view_finished(view: &View) -> bool {
    !matches!(
        view.phase,
        Phase::Requested | Phase::Quitting | Phase::Starting
    )
}

/// The owner restarts any session. An agent restarts itself and its children only.
fn authorize(
    fleet: &Fleet<'_>,
    requester: &Sender,
    route: &crate::hosts::Host,
    pane: &str,
) -> Result<()> {
    let Some(own) = requester.pane.as_deref() else {
        return Ok(());
    };
    let caller = crate::close::Caller {
        pane: Some(own.to_owned()),
        ..crate::close::Caller::default()
    };
    if caller.is_owner(&crate::cleanup::current_panes(fleet.shell)?) {
        return Ok(());
    }
    if route.is_local() && own == pane {
        return Ok(());
    }
    // The custody of a child is held by a pane and, when it names one, by its session.
    let session = crate::inbox::local_agent(fleet.shell, own)
        .ok()
        .and_then(|agent| agent.agent_session);
    let custodies = crate::custody::list(fleet.ledger)?;
    let owned = crate::items::list(fleet.ledger)?.iter().any(|item| {
        item.kind == "agent"
            && item.closed_ms.is_none()
            && item.host == route.id
            && item.pane == pane
            && crate::inbox::holds(
                &crate::inbox::custodian_of(&custodies, item),
                own,
                session.as_deref(),
            )
    });
    if owned {
        return Ok(());
    }
    Err(Error::Invalid(format!(
        "{pane} on {} is not you or a child in your custody; an agent restarts only itself and its own children",
        route.label
    )))
}

/// `dogsled restart`.
pub fn cli(
    fleet: &Fleet<'_>,
    cmd: crate::cli::Command,
    json: bool,
) -> Result<std::process::ExitCode> {
    let crate::cli::Command::Restart {
        agent,
        host,
        message,
    } = cmd
    else {
        return Err(Error::Invalid("not a restart command".into()));
    };
    let view = command(fleet, agent.as_deref(), host.as_deref(), message)?;
    crate::print(json, &view, || format!("{}\n", view.line()))?;
    Ok(std::process::ExitCode::SUCCESS)
}

/// `dogsled host restart` runs a request that another host forwarded, and
/// `dogsled host restart-state` reads one operation on this host.
pub fn host(ledger: &Ledger, shell: &dyn Shell, cmd: crate::cli::HostCommand) -> Result<()> {
    match cmd {
        crate::cli::HostCommand::Restart { input } => {
            let ask: Ask = serde_json::from_str(&input)?;
            let answer = match request(ledger, shell, &ask, now_ms()) {
                Ok(view) => Answer::Operation(Box::new(view)),
                Err(Error::Invalid(reason)) => Answer::Refused(reason),
                Err(error) => return Err(error),
            };
            crate::print(true, &answer, String::new)
        }
        crate::cli::HostCommand::RestartState { id } => {
            let view = crate::store::read(ledger, |tx| store::get(tx, &id))?.map(|op| op.view());
            crate::print(true, &view, String::new)
        }
        _ => Err(Error::Invalid("not a restart host command".into())),
    }
}

/// Restart the Pi in `ask.pane` on this host. A pane with an open operation answers with it.
/// A pane whose last restart failed and that runs no agent retries that restart.
pub fn request(ledger: &Ledger, shell: &dyn Shell, ask: &Ask, now: u64) -> Result<View> {
    let (_, terminals) = crate::cleanup::pane_snapshot(shell)?;
    let terminal = terminals
        .get(&ask.pane)
        .cloned()
        .ok_or_else(|| Error::Invalid(format!("{} is not a pane on this host", ask.pane)))?;
    if ask.terminal.as_ref().is_some_and(|seen| *seen != terminal) {
        return Err(Error::Invalid(format!(
            "{} now runs another terminal; nothing was restarted",
            ask.pane
        )));
    }
    // Herdr lists a pane whose agent just exited with no agent for a moment.
    let agent = crate::probe::agent_list(shell)?
        .into_iter()
        .find(|agent| agent.pane == ask.pane && agent.agent.is_some());
    let op = match agent {
        Some(agent) => {
            if let Some(open) = crate::store::read(ledger, |tx| store::open_on(tx, &ask.pane))? {
                return Ok(open.view());
            }
            let op = operation(ledger, shell, &agent, &terminal, ask, now)?;
            let inserted = crate::store::write(ledger, |tx| {
                if let Some(open) = store::open_on(tx, &op.pane)? {
                    return Ok(Err(open));
                }
                store::insert(tx, &op)?;
                Ok(Ok(()))
            })?;
            if let Err(open) = inserted {
                return Ok(open.view());
            }
            quit(ledger, op)?
        }
        None => retry(ledger, ask, &terminal, now)?,
    };
    wake(ledger);
    Ok(op.view())
}

/// Wake serve, so its restart worker looks at the operations now.
fn wake(ledger: &Ledger) {
    if let Err(error) = crate::sweep::wake(ledger) {
        eprintln!("dogsled restart: the request is saved, but serve could not be woken: {error}");
    }
}

/// A new operation for the Pi in `agent`'s pane.
fn operation(
    ledger: &Ledger,
    shell: &dyn Shell,
    agent: &crate::probe::Agent,
    terminal: &str,
    ask: &Ask,
    now: u64,
) -> Result<Operation> {
    let pane = &ask.pane;
    let harness = agent.agent.as_deref().unwrap_or("an unknown agent");
    if harness != "pi" {
        return Err(Error::Invalid(format!(
            "{pane} runs {harness}; restart supports only Pi"
        )));
    }
    let session_file = agent
        .transcript
        .clone()
        .or_else(|| agent.agent_session.clone())
        .filter(|session| std::path::Path::new(session).is_absolute())
        .ok_or_else(|| {
            Error::Invalid(format!(
                "Pi in {pane} reports no session file; a session that is not saved cannot be resumed"
            ))
        })?;
    // Pi writes its session file with its first message.
    if !std::path::Path::new(&session_file).is_file() {
        return Err(Error::Invalid(format!(
            "Pi in {pane} has not saved its session yet, so there is nothing to resume; it saves it with its first message. Nothing was restarted"
        )));
    }
    let session_id = crate::transcript::pi_session_id(&session_file)?;
    let argv = resume_argv(ledger, shell, pane, terminal, (&session_file, &session_id))?;
    let name = agent
        .name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| {
            let tail = session_id.len().saturating_sub(12);
            format!("pi-{}", session_id.get(tail..).unwrap_or(&session_id))
        });
    Ok(Operation {
        id: new_id(),
        pane: pane.clone(),
        terminal: terminal.to_owned(),
        name,
        session_file,
        session_id,
        argv,
        requester: ask.requester.clone(),
        message: ask.message.clone(),
        phase: Phase::Requested,
        error: None,
        output: None,
        attempts: 1,
        quit_ms: None,
        created_ms: now,
        updated_ms: now,
        finished_ms: None,
        reported_ms: None,
        report_error: None,
    })
}

/// Pi's arguments for the resumed session. A child that Dogsled launched gets its launch
/// flags again from its launch record. Any other Pi is resumed only when its start command
/// has no flag that the session does not keep.
fn resume_argv(
    ledger: &Ledger,
    shell: &dyn Shell,
    pane: &str,
    terminal: &str,
    session: (&str, &str),
) -> Result<Vec<String>> {
    if let Some(argv) = launch_argv(ledger, pane, terminal, session)? {
        return Ok(argv);
    }
    let info = crate::probe::process_info(shell, pane)?
        .ok_or_else(|| Error::Invalid(format!("{pane} is not a pane on this host")))?;
    let args = argv::pi_arguments(&info).ok_or_else(|| {
        Error::Invalid(format!("the start command of Pi in {pane} cannot be read"))
    })?;
    let foreign = argv::foreign(&args);
    if !foreign.is_empty() {
        let them = if foreign.len() == 1 { "it" } else { "them" };
        return Err(Error::Invalid(format!(
            "Pi in {pane} was started with {}, which its session does not keep, so a restart would drop {them}; quit it and start it again yourself",
            foreign.join(", ")
        )));
    }
    Ok(vec!["--session".into(), session.0.into()])
}

/// The start flags of the launched child in `pane`: its launch's profile, contract, and
/// unit, as they are now. `None` when no open launch started the agent in that pane.
fn launch_argv(
    ledger: &Ledger,
    pane: &str,
    terminal: &str,
    (session_file, session_id): (&str, &str),
) -> Result<Option<Vec<String>>> {
    let Some(launch) = crate::launch_store::running_on(ledger, pane, terminal)? else {
        return Ok(None);
    };
    // A unit child's session is its launch: Pi binds the unit only to that session.
    if launch.unit.is_some() && launch.id != session_id {
        return Err(Error::Invalid(format!(
            "Pi in {pane} runs session {session_id}, not the session of launch {}",
            launch.id
        )));
    }
    let crate::work::Action::Agent { kind, profile, .. } = &launch.action else {
        return Err(Error::Invalid(format!("{pane} runs no agent launch")));
    };
    if kind != "pi" {
        return Err(Error::Invalid(format!(
            "{pane} runs {kind}; restart supports only Pi"
        )));
    }
    let profile = profile.as_deref().map(crate::profiles::load).transpose()?;
    let receipts = ledger.child("launches");
    let files = crate::work::Files::at(&receipts.dir, &launch.id);
    if !std::path::Path::new(&files.contract).is_file() {
        return Err(Error::Invalid(format!(
            "the child contract {} of {pane} is missing, so a restart would lose it",
            files.contract
        )));
    }
    let unit = launch.unit.is_some().then(|| {
        receipts
            .dir
            .join(format!("{}.unit.json", launch.id))
            .display()
            .to_string()
    });
    Ok(Some(crate::work::resume_argv(
        session_file,
        unit.as_deref(),
        &files,
        profile.as_ref(),
    )))
}

/// Ask Pi to quit when its turn ends. A Pi that does not agree keeps running, and a new
/// operation fails with the cause.
fn quit(ledger: &Ledger, mut op: Operation) -> Result<Operation> {
    let evidence = dogsled_contract::agents::ProducerEvidence {
        session_file: op.session_file.clone(),
        session_id: op.session_id.clone(),
    };
    let answer = crate::observation::ipc::Client::at(&ledger.dir).settings(
        &op.pane,
        crate::observation::settings::Command::Quit(evidence),
    );
    let now = now_ms();
    let from = op.phase;
    match answer {
        Ok(_) => op.phase = Phase::Quitting,
        Err(failure) => op.finish(Phase::Failed, Some(quit_failure(&failure)), now),
    }
    op.quit_ms = Some(now);
    op.updated_ms = now;
    let moved = crate::store::write(ledger, |tx| store::transition(tx, &op, from))?;
    if moved {
        return Ok(op);
    }
    // Serve's worker moved the operation on meanwhile: Pi had already quit.
    crate::store::read(ledger, |tx| store::get(tx, &op.id))?
        .ok_or_else(|| Error::Invalid(format!("restart {} disappeared", op.id)))
}

fn quit_failure(failure: &crate::observation::settings::Failure) -> String {
    match failure.code.as_str() {
        "settings_unavailable" | "settings_timeout" => format!(
            "Pi did not answer the quit request ({}); its pi-dogsled extension is not loaded or is older than restart support. Pi keeps running",
            failure.error
        ),
        "session_changed" => "Pi now runs another session; Pi keeps running".into(),
        _ => format!("Pi refused to quit: {}. Pi keeps running", failure.error),
    }
}

/// Retry the failed restart of a pane that runs no agent.
fn retry(ledger: &Ledger, ask: &Ask, terminal: &str, now: u64) -> Result<Operation> {
    // A retry starts a child with its launch flags as they are now, so a fixed profile counts.
    let fresh = match crate::store::read(ledger, |tx| store::latest_on(tx, &ask.pane))? {
        Some(op) if op.phase == Phase::Failed && op.terminal == terminal => launch_argv(
            ledger,
            &ask.pane,
            terminal,
            (&op.session_file, &op.session_id),
        )?
        .map(|argv| (op.id, argv)),
        _ => None,
    };
    crate::store::write(ledger, |tx| {
        if let Some(open) = store::open_on(tx, &ask.pane)? {
            return Ok(open);
        }
        let Some(mut op) = store::latest_on(tx, &ask.pane)?
            .filter(|op| op.phase == Phase::Failed && op.terminal == terminal)
        else {
            return Err(Error::Invalid(format!(
                "{} runs no agent, and no failed restart of it can be retried",
                ask.pane
            )));
        };
        let from = op.phase;
        // Pi already quit, so the worker starts it at once.
        op.phase = Phase::Quitting;
        op.error = None;
        op.output = None;
        op.attempts += 1;
        op.finished_ms = None;
        op.reported_ms = None;
        op.report_error = None;
        op.requester = ask.requester.clone();
        if let Some((id, argv)) = &fresh
            && *id == op.id
        {
            op.argv.clone_from(argv);
        }
        if ask.message.is_some() {
            op.message.clone_from(&ask.message);
        }
        op.updated_ms = now;
        store::transition(tx, &op, from)?;
        Ok(op)
    })
}

/// A pane whose restart is open, and the session it holds. Custody reads the session of
/// such a pane as running, and the inbox reads its terminal as live, while Pi is away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hold {
    pub pane: String,
    pub terminal: String,
    pub session_file: String,
}

/// The open restarts of this host.
pub(crate) fn holds(ledger: &Ledger) -> Result<Vec<Hold>> {
    Ok(crate::store::read(ledger, store::open)?
        .into_iter()
        .map(|op| Hold {
            pane: op.pane,
            terminal: op.terminal,
            session_file: op.session_file,
        })
        .collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::custody::{PaneState, SessionState};
    use crate::shell::Fake;

    const SESSION: &str = "/sessions/a.jsonl";

    fn shell(agents: &str) -> Fake {
        let shell = Fake::new();
        shell.on(
            "herdr pane list",
            r#"{"result":{"panes":[{"pane_id":"w1:p1","terminal_id":"term_1"}]}}"#,
        );
        shell.on("herdr agent list", agents);
        shell
    }

    fn ask() -> Ask {
        Ask {
            pane: "w1:p1".into(),
            terminal: None,
            requester: Sender::dogsled(),
            message: Some("go on".into()),
        }
    }

    pub(crate) fn open(ledger: &Ledger, phase: Phase) -> Operation {
        let op = Operation {
            id: "r-1".into(),
            pane: "w1:p1".into(),
            terminal: "term_1".into(),
            name: "lead".into(),
            session_file: SESSION.into(),
            session_id: "s-1".into(),
            argv: vec!["--session".into(), SESSION.into()],
            requester: Sender::dogsled(),
            message: None,
            phase,
            error: None,
            output: None,
            attempts: 1,
            quit_ms: Some(1),
            created_ms: 1,
            updated_ms: 1,
            finished_ms: None,
            reported_ms: None,
            report_error: None,
        };
        crate::store::write(ledger, |tx| store::insert(tx, &op)).unwrap();
        op
    }

    #[test]
    fn only_pi_restarts_and_the_refusal_names_the_harness() {
        let ledger = Ledger::temporary();
        let shell = shell(
            r#"{"result":{"agents":[{"pane_id":"w1:p1","agent":"claude","terminal_id":"term_1"}]}}"#,
        );
        let error = request(&ledger, &shell, &ask(), 5).unwrap_err().to_string();
        assert!(error.contains("runs claude"), "{error}");
        assert_eq!(holds(&ledger).unwrap(), []);
    }

    #[test]
    fn a_session_pi_has_not_saved_is_not_restarted() {
        let ledger = Ledger::temporary();
        let shell = shell(
            r#"{"result":{"agents":[{"pane_id":"w1:p1","agent":"pi","terminal_id":"term_1",
                "agent_session":{"kind":"path","value":"/nonexistent/s.jsonl"}}]}}"#,
        );
        let error = request(&ledger, &shell, &ask(), 5).unwrap_err().to_string();
        assert!(error.contains("has not saved its session"), "{error}");
    }

    #[test]
    fn an_open_restart_keeps_its_session_running_and_its_terminal_live_until_it_fails() {
        let ledger = Ledger::temporary();
        let mut op = open(&ledger, Phase::Quitting);
        // Pi quit: Herdr lists the pane with no agent, then not at all.
        for agents in [
            r#"{"result":{"agents":[{"pane_id":"w1:p1","terminal_id":"term_1"}]}}"#,
            r#"{"result":{"agents":[]}}"#,
        ] {
            let evidence = crate::custody::evidence(&ledger, &shell(agents), "w1:p1");
            assert_eq!(
                evidence,
                (PaneState::Live, SessionState::Running(SESSION.into()))
            );
        }
        assert_eq!(
            holds(&ledger).unwrap(),
            [Hold {
                pane: "w1:p1".into(),
                terminal: "term_1".into(),
                session_file: SESSION.into(),
            }]
        );
        op.finish(Phase::Failed, Some("no start".into()), 9);
        assert!(
            crate::store::write(&ledger, |tx| store::transition(tx, &op, Phase::Quitting)).unwrap()
        );
        let evidence =
            crate::custody::evidence(&ledger, &shell(r#"{"result":{"agents":[]}}"#), "w1:p1");
        assert_eq!(evidence, (PaneState::Live, SessionState::Ended));
        assert_eq!(holds(&ledger).unwrap(), []);
    }

    #[test]
    fn a_transition_records_the_start_flags_a_retry_computed() {
        let ledger = Ledger::temporary();
        let mut op = open(&ledger, Phase::Failed);
        op.argv = vec!["--session".into(), SESSION.into(), "--fixed".into()];
        op.phase = Phase::Quitting;
        assert!(
            crate::store::write(&ledger, |tx| store::transition(tx, &op, Phase::Failed)).unwrap()
        );
        let stored = crate::store::read(&ledger, |tx| store::get(tx, "r-1"))
            .unwrap()
            .unwrap();
        assert_eq!(stored.argv, op.argv);
    }

    #[test]
    fn a_failed_restart_of_a_pane_without_an_agent_is_retried_once() {
        let ledger = Ledger::temporary();
        let mut op = open(&ledger, Phase::Starting);
        op.finish(Phase::Failed, Some("no start".into()), 9);
        op.output = Some("pi: error".into());
        crate::store::write(&ledger, |tx| store::transition(tx, &op, Phase::Starting)).unwrap();
        let idle = shell(r#"{"result":{"agents":[]}}"#);
        let view = request(&ledger, &idle, &ask(), 20).unwrap();
        assert_eq!(
            (view.id.as_str(), view.phase, view.attempts),
            ("r-1", Phase::Quitting, 2)
        );
        assert_eq!((view.error, view.output), (None, None));
        // A second request while it is open gets the same operation.
        let again = request(&ledger, &idle, &ask(), 21).unwrap();
        assert_eq!((again.id.as_str(), again.attempts), ("r-1", 2));
        let stored = crate::store::read(&ledger, |tx| store::get(tx, "r-1"))
            .unwrap()
            .unwrap();
        assert_eq!(stored.message.as_deref(), Some("go on"));
    }
}

//! Fleet discovery, parallel snapshot reads, and the shared SSH transport.

pub(crate) mod ssh;

use crate::config::{Policy, Thresholds};
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::node::{Node, ReserveOutcome, Snapshot};
use crate::plan::{Headroom, evaluate};
use crate::probe::Probe;
use crate::shell::{Shell, quote};
use serde::{Deserialize, Serialize};

pub const LOCAL: &str = "local";
#[cfg(test)]
const CACHE_MS: u64 = 10_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

impl Host {
    pub fn local() -> Self {
        Self {
            id: LOCAL.into(),
            label: LOCAL.into(),
            target: None,
        }
    }
    pub fn is_local(&self) -> bool {
        self.target.is_none()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostReport {
    #[serde(default)]
    pub service_lanes: Vec<crate::tables::ServiceLane>,
    #[serde(flatten)]
    pub host: Host,
    pub service: String,
    pub reachable: bool,
    pub sampled_ms: Option<u64>,
    pub probe: Option<Probe>,
    pub headroom: Option<Headroom>,
    /// Safe words for why the host is in this state; for an unreachable host, its `failure`.
    pub error: Option<String>,
    /// Why an unreachable host could not be read. Never raw ssh or remote text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// The hosts view publishes the facts only. Jobs, handoffs and holds have their own
    /// views, and `observation::read::hosts` joins them again.
    #[serde(default)]
    pub jobs: Vec<crate::jobs::Job>,
    #[serde(default)]
    pub handoffs: Vec<crate::done::Mark>,
    #[serde(default)]
    pub holds: Vec<crate::holds::Hold>,
    /// When an unreachable peer is read again, after backoff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_ms: Option<u64>,
    /// The job validity protocol this host speaks. A host without it cannot run a job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_validity: Option<u32>,
}

/// Why a host could not be read, as a fixed category.
///
/// SSH and remote error text can carry secrets, such as a token in a failing command or a
/// banner. The transport that sees that text classifies it here, and status shows only the
/// category. Raw text never reaches a status line, a headroom reason, or the peer cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    Timeout,
    ConnectionRefused,
    HostNotResolved,
    AuthenticationFailed,
    /// SSH connected, and the remote dogsled command failed.
    RemoteCommandFailed,
    /// The remote command answered with output dogsled cannot read.
    UnexpectedOutput,
    /// Dogsled's own time budget ran out before the host answered.
    Deadline,
    Other,
}

/// The exit status ssh uses for its own failures; any other status is the remote command's.
const SSH_FAILED: i32 = 255;

impl Failure {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::ConnectionRefused => "connection refused",
            Self::HostNotResolved => "host not resolved",
            Self::AuthenticationFailed => "authentication failed",
            Self::RemoteCommandFailed => "remote command failed",
            Self::UnexpectedOutput => "unexpected output",
            Self::Deadline => "deadline reached",
            Self::Other => "other",
        }
    }

    /// Classify a failed ssh run by its exit status and, for ssh's own failures, its stderr.
    fn of_ssh(status: i32, stderr: &str) -> Self {
        if status != SSH_FAILED {
            return Self::RemoteCommandFailed;
        }
        let stderr = stderr.to_lowercase();
        let says = |needles: &[&str]| needles.iter().any(|n| stderr.contains(n));
        if says(&["timed out", "timeout"]) {
            Self::Timeout
        } else if says(&["connection refused"]) {
            Self::ConnectionRefused
        } else if says(&[
            "could not resolve hostname",
            "name or service not known",
            "nodename nor servname",
            "temporary failure in name resolution",
        ]) {
            Self::HostNotResolved
        } else if says(&[
            "permission denied",
            "host key verification failed",
            "too many authentication failures",
            "no supported authentication methods",
        ]) {
            Self::AuthenticationFailed
        } else {
            Self::Other
        }
    }

    /// The category of an error from reading a host.
    #[must_use]
    pub fn of(error: &Error) -> Self {
        match error.root() {
            Error::Ssh { failure, .. } => *failure,
            Error::Deadline(_) => Self::Deadline,
            Error::Parse { .. } => Self::UnexpectedOutput,
            _ => Self::Other,
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Translate only the legacy Files parse rejection, never arbitrary remote error text.
fn agent_files_refusal(
    args: &[String],
    out: &crate::shell::Output,
) -> Option<crate::error::Refusal> {
    use crate::error::Refusal;
    const LEGACY_REJECTION: &str = "JSON: unknown variant `files`, expected one of `conversation`, `screen`, `event`, `activity`, `register`, `publish` at line 1 column 20";
    if args.first().map(String::as_str) != Some("agent-detail") {
        return None;
    }
    let input = args.windows(2).find(|pair| pair[0] == "--input")?;
    let input: serde_json::Value = serde_json::from_str(&input[1]).ok()?;
    if input != serde_json::json!({"operation":"files"}) {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(&out.stdout).ok()?;
    if value["code"].as_str().and_then(Refusal::from_code) == Some(Refusal::AgentFilesUnsupported) {
        return Some(Refusal::AgentFilesUnsupported);
    }
    (value.get("code").is_none() && value["error"].as_str() == Some(LEGACY_REJECTION))
        .then_some(Refusal::AgentFilesUnsupported)
}

/// Environment variable naming a local file that receives the raw ssh and remote error text.
/// Unset by default, so raw text goes nowhere. This is the only sink for it: it is never put
/// in an `Error`, a ticket, a handoff, a unit record, or a log line.
pub const SSH_DEBUG_FILE: &str = "DOGSLED_SSH_DEBUG_FILE";

/// Classify the old peer's rejection of the requested autonomy variant only.
fn autonomy_refusal(args: &[String], out: &crate::shell::Output) -> Option<crate::error::Refusal> {
    if args.first().map(String::as_str) != Some("agent-detail") {
        return None;
    }
    let input = args.windows(2).find(|pair| pair[0] == "--input")?;
    let input: serde_json::Value = serde_json::from_str(&input[1]).ok()?;
    let operation = input["operation"].as_str()?;
    if !matches!(operation, "set_agent_autonomy" | "set_fleet_autonomy") {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(&out.stdout).ok()?;
    (value.get("code").is_none()
        && value["error"]
            .as_str()?
            .starts_with(&format!("JSON: unknown variant `{operation}`, expected ")))
    .then_some(crate::error::Refusal::AutonomyUnsupported)
}

/// Classify only an old peer's clap rejection of a host command it predates.
fn unsupported_refusal(
    args: &[String],
    out: &crate::shell::Output,
) -> Option<crate::error::Refusal> {
    let command = args.first()?;
    let refusal = match command.as_str() {
        "drop-recorded" => crate::error::Refusal::DropUnsupported,
        "close-lead" => crate::error::Refusal::CloseLeadUnsupported,
        "restart" | "restart-state" => crate::error::Refusal::RestartUnsupported,
        _ => return None,
    };
    let rejection = format!("error: unrecognized subcommand '{command}'");
    (out.status == i32::from(crate::error::EXIT_ERROR)
        && out.stderr.lines().any(|line| line == rejection))
    .then_some(refusal)
}

/// The error for an ssh command that exited with `status`. It holds only the safe category;
/// the raw stderr goes to the debug file.
pub(crate) fn ssh_ended(label: &str, status: i32, stderr: &str) -> Error {
    record_ssh_detail(label, &format!("exit {status}: {}", stderr.trim()));
    Error::Ssh {
        target: label.to_owned(),
        failure: Failure::of_ssh(status, stderr),
        refusal: None,
    }
}

fn record_ssh_detail(target: &str, detail: &str) {
    let Some(path) = std::env::var_os(SSH_DEBUG_FILE) else {
        return;
    };
    // A debug aid: a failed or refused write must not change the failure being reported.
    let _ = write_ssh_detail(
        std::path::Path::new(&path),
        &format!("ssh {target}: {detail}"),
    );
}

fn write_ssh_detail(path: &std::path::Path, line: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
    let mut options = std::fs::OpenOptions::new();
    // O_NOFOLLOW: a symlink is refused. O_NONBLOCK: a FIFO with no reader fails instead of
    // hanging. The mode applies only on creation, so the opened file is checked below.
    options
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    let mut file = options.open(path)?;
    let meta = file.metadata()?;
    let owned = meta.uid() == nix::unistd::geteuid().as_raw();
    if !meta.is_file() || !owned || meta.mode() & 0o077 != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "ssh debug file must be a regular file owned by this user with mode 0600",
        ));
    }
    writeln!(file, "{line}")
}

/// `unreachable: <category>` for a host that could not be read.
/// A host that answered but runs no service is `service: down`, never this.
#[must_use]
pub fn unreachable(failure: Failure) -> String {
    format!("unreachable: {failure}")
}

/// Why a host's facts cannot be used now, with the age of its last snapshot.
fn not_current(
    failure: Option<Failure>,
    running: bool,
    sampled_ms: Option<u64>,
    now: u64,
) -> String {
    let reason = if let Some(failure) = failure {
        unreachable(failure)
    } else if running {
        "snapshot: stale".into()
    } else {
        "service: down".into()
    };
    sampled_ms.map_or_else(
        || reason.clone(),
        |sampled| {
            format!(
                "{reason} (last snapshot {} ago)",
                crate::watchdog::age(now.saturating_sub(sampled))
            )
        },
    )
}

impl HostReport {
    /// The observed agent in `pane`, when this host's snapshot holds one. The lifecycle
    /// owner reads the agent through here, so every consumer sees the same observation.
    #[must_use]
    pub fn agent(&self, pane: &str) -> Option<&crate::probe::Agent> {
        self.probe
            .as_ref()?
            .agent_panes
            .iter()
            .find(|a| a.pane == pane)
    }

    /// Why the host is in this state, for one status line: unreachable, or its service.
    #[must_use]
    pub fn condition(&self) -> String {
        if self.reachable {
            format!("service: {}", self.service)
        } else {
            unreachable(self.failure.unwrap_or(Failure::Other))
        }
    }

    /// Why the host's facts are not current, with the age of its last snapshot at `now`.
    /// A reader that already found them not current asks this, even when the snapshot is
    /// still within the window at `now`: a peer observer judges freshness on its own clock,
    /// which can be later than the reader's.
    #[must_use]
    pub fn not_current_at(&self, now: u64) -> String {
        not_current(
            (!self.reachable).then(|| self.failure.unwrap_or(Failure::Other)),
            self.reachable && self.service == "up",
            self.sampled_ms,
            now,
        )
    }

    /// Readers that need current measurements must not substitute service liveness for age.
    pub fn fresh(&self, now: u64) -> bool {
        self.reachable
            && self.service == "up"
            && self
                .sampled_ms
                .is_some_and(|sampled| now.saturating_sub(sampled) <= crate::node::STALE_MS)
    }
}

#[derive(Deserialize)]
struct MachineRow {
    id: String,
    label: String,
    target: String,
    #[serde(default = "default_true")]
    enabled: bool,
}
fn default_true() -> bool {
    true
}

fn parse_machine_list(text: &str) -> Result<Vec<Host>> {
    let rows: Vec<MachineRow> = serde_json::from_str(text)?;
    Ok(rows
        .into_iter()
        .filter(|m| m.enabled)
        .map(|m| Host {
            id: m.id,
            label: m.label,
            target: Some(m.target),
        })
        .collect())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Cached {
    #[serde(default)]
    pub(crate) service_lanes: Vec<crate::tables::ServiceLane>,
    pub(crate) fetched_ms: u64,
    pub(crate) source: Vec<String>,
    pub(crate) snapshot: Option<Snapshot>,
    pub(crate) reachable: bool,
    pub(crate) available: bool,
    #[serde(default)]
    pub(crate) running: Option<bool>,
    #[serde(default)]
    pub(crate) handoffs: Vec<crate::done::Mark>,
    #[serde(default)]
    pub(crate) holds: Vec<crate::holds::Hold>,
    /// Safe words for a reachable host only; an unreachable one carries its `failure`.
    pub(crate) error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) failure: Option<Failure>,
    /// Consecutive failed reads: an unreachable peer is asked again with backoff, not on
    /// every cache expiry.
    #[serde(default)]
    pub(crate) retry: crate::backoff::Backoff,
    /// The job validity protocol the peer speaks. A peer without it cannot run a job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) job_validity: Option<u32>,
}

#[derive(Debug, Clone)]
enum Resolution {
    Published(std::sync::Arc<crate::observation::Published>),
    Cold,
    Producer,
}

#[derive(Debug, Clone)]
pub struct Fleet<'a> {
    pub shell: &'a dyn Shell,
    pub ledger: &'a Ledger,
    pub policy: &'a Policy,
    pub home: String,
    pub hosts: Vec<Host>,
    resolution: Resolution,
}

impl From<crate::node::SnapshotReport> for Cached {
    fn from(report: crate::node::SnapshotReport) -> Self {
        Self {
            fetched_ms: report
                .snapshot
                .as_ref()
                .map_or(0, |snapshot| snapshot.sampled_ms),
            source: Vec::new(),
            snapshot: report.snapshot,
            reachable: true,
            available: true,
            running: report.running,
            handoffs: report.handoffs,
            holds: report.holds,
            service_lanes: report.service_lanes,
            job_validity: report.job_validity,
            ..Self::default()
        }
    }
}

/// Resolve an explicit command target without observation when it is already known.
pub(crate) fn command_host(fleet: &Fleet<'_>, host: &str) -> Result<Host> {
    if matches!(fleet.resolution, Resolution::Producer) {
        return Err(Error::Invalid(
            "producer fleet cannot resolve command hosts".into(),
        ));
    }
    if matches!(fleet.resolution, Resolution::Published(_)) {
        return ActionFleet::from_fleet(fleet)?.find(host).cloned();
    }
    if let Some(host) = fleet.configured(host) {
        return Ok(host.clone());
    }
    // A published peer may carry the label that is also this machine's hostname, so the
    // hostname means this machine only after the published hosts.
    match ActionFleet::from_fleet(fleet) {
        Ok(published) => published.find(host).cloned(),
        Err(error) => fleet.find(host).cloned().map_err(|_| error),
    }
}

/// A recorded selection carries its immutable transport target through cold recovery.
pub(crate) fn request_host(fleet: &Fleet<'_>, request: &str, host: &str) -> Result<Host> {
    if let Some(selected) =
        crate::admissions::get(fleet.ledger, request)?.and_then(|attempt| attempt.host)
        && selected.id == host
    {
        return Ok(selected);
    }
    command_host(fleet, host)
}

/// Observation capabilities are separate from the effect-only fleet.
#[derive(Debug)]
pub(crate) struct ObserverFleet<'a>(pub(crate) Fleet<'a>);

impl<'a> std::ops::Deref for ObserverFleet<'a> {
    type Target = Fleet<'a>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Action selection always retains one complete publication. Effects cannot observe status.
#[derive(Debug)]
pub(crate) struct ActionFleet<'a> {
    fleet: Fleet<'a>,
    pub(crate) published: std::sync::Arc<crate::observation::Published>,
}

impl<'a> std::ops::Deref for ActionFleet<'a> {
    type Target = Fleet<'a>;

    fn deref(&self) -> &Self::Target {
        &self.fleet
    }
}

impl<'a> ActionFleet<'a> {
    pub(crate) fn new(
        shell: &'a dyn Shell,
        ledger: &'a Ledger,
        policy: &'a Policy,
        home: String,
        published: std::sync::Arc<crate::observation::Published>,
    ) -> Result<Self> {
        let reports: Vec<HostReport> = crate::observation::read::view(&published, "hosts")?;
        Ok(Self {
            fleet: Fleet {
                shell,
                ledger,
                policy,
                home,
                hosts: reports.into_iter().map(|report| report.host).collect(),
                resolution: Resolution::Published(std::sync::Arc::clone(&published)),
            },
            published,
        })
    }

    pub(crate) fn from_fleet(fleet: &Fleet<'a>) -> Result<Self> {
        match &fleet.resolution {
            Resolution::Published(published) => Self::new(
                fleet.shell,
                fleet.ledger,
                fleet.policy,
                fleet.home.clone(),
                std::sync::Arc::clone(published),
            ),
            Resolution::Cold => {
                Self::current(fleet.shell, fleet.ledger, fleet.policy, fleet.home.clone())
            }
            Resolution::Producer => Err(Error::Invalid(
                "producer fleet cannot resolve command hosts".into(),
            )),
        }
    }

    pub(crate) fn current(
        shell: &'a dyn Shell,
        ledger: &'a Ledger,
        policy: &'a Policy,
        home: String,
    ) -> Result<Self> {
        let published = crate::observation::ipc::Client::at(&ledger.dir).current(
            &crate::observation::ipc::Select::views(crate::observation::read::HOSTS),
        )?;
        Self::new(shell, ledger, policy, home, std::sync::Arc::new(published))
    }

    pub(crate) fn reports(&self) -> Result<Vec<HostReport>> {
        crate::observation::read::hosts(&self.published)
    }
}

impl<'a> ObserverFleet<'a> {
    pub fn discover(
        shell: &'a dyn Shell,
        ledger: &'a Ledger,
        policy: &'a Policy,
        home: String,
    ) -> Result<Self> {
        let out = shell.run_ok("herdr", &["machine".into(), "list".into(), "--json".into()])?;
        let mut hosts = vec![Host::local()];
        hosts.extend(parse_machine_list(&out.stdout)?);
        Ok(Self(Fleet::producer(shell, ledger, policy, home, hosts)))
    }
}

/// The longest Unix socket path that both macOS and Linux accept, without its NUL byte.
const SOCKET_PATH_LIMIT: usize = 103;
/// What OpenSSH adds to a `ControlPath`: `%C` becomes 40 hex digits, and the master binds a
/// `.<16 random characters>` temporary name before it renames the socket into place.
const CONTROL_PATH_GROWTH: usize = 40 - 2 + 17;

/// SSH options that share one connection per peer. Every peer call (a snapshot, a portal
/// detail read, a stream) otherwise pays a full SSH handshake, which is most of its latency.
/// The master stays up for a minute after its last session. A state directory whose socket
/// path would be too long, or that cannot hold the sockets, keeps one connection per call.
fn multiplexing(state: &std::path::Path) -> Vec<String> {
    use std::os::unix::fs::DirBuilderExt as _;
    let dir = state.join("ssh");
    // A master keeps the compression it was opened with for every session it serves.
    // The suffix keeps sessions off masters that an older release opened without it.
    let path = dir.join("%C.z");
    // SSH splits an option value at spaces and expands each `%`.
    let Some(path) = path.to_str().filter(|path| {
        state
            .to_str()
            .is_some_and(|state| !state.contains(|c: char| c.is_whitespace() || "%\"'".contains(c)))
            && path.len() + CONTROL_PATH_GROWTH <= SOCKET_PATH_LIMIT
    }) else {
        return Vec::new();
    };
    if std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .is_err()
    {
        return Vec::new();
    }
    vec![
        "-o".into(),
        "ControlMaster=auto".into(),
        "-o".into(),
        format!("ControlPath={path}"),
        "-o".into(),
        "ControlPersist=60".into(),
    ]
}

impl<'a> Fleet<'a> {
    pub(crate) fn cold(
        shell: &'a dyn Shell,
        ledger: &'a Ledger,
        policy: &'a Policy,
        home: String,
        hosts: Vec<Host>,
    ) -> Self {
        Self {
            shell,
            ledger,
            policy,
            home,
            hosts,
            resolution: Resolution::Cold,
        }
    }

    pub(crate) fn producer(
        shell: &'a dyn Shell,
        ledger: &'a Ledger,
        policy: &'a Policy,
        home: String,
        hosts: Vec<Host>,
    ) -> Self {
        Self {
            shell,
            ledger,
            policy,
            home,
            hosts,
            resolution: Resolution::Producer,
        }
    }

    pub fn thresholds(&self) -> Thresholds {
        Thresholds::from(self.policy)
    }

    fn configured(&self, host: &str) -> Option<&Host> {
        self.hosts.iter().find(|h| h.id == host || h.label == host)
    }

    pub fn find(&self, host: &str) -> Result<&Host> {
        self.configured(host)
            .or_else(|| {
                if host == crate::inbox::hostname() {
                    self.hosts.iter().find(|h| h.is_local())
                } else {
                    None
                }
            })
            .ok_or_else(|| Error::UnknownMachine(host.into()))
    }

    pub fn node(&self) -> Node<'_> {
        Node::new(self.shell, self.ledger, self.policy, &self.home)
    }

    pub(crate) fn channel_command(&self, host: &Host) -> std::process::Command {
        let mut command = crate::shell::command("ssh");
        command.args(self.remote_argv(host, &["channel".into()]));
        command
    }

    pub fn remote_argv(&self, host: &Host, args: &[String]) -> Vec<String> {
        let words: Vec<_> = self
            .policy
            .remote_command
            .iter()
            .cloned()
            .chain(["host".into()])
            .chain(args.iter().cloned())
            .chain(["--json".into()])
            .collect();
        // A shared master outlives network changes. Without keepalives it cannot tell that its
        // transport died, and every call through it waits for the whole call budget. Three
        // missed 5 s probes close it, so the next call opens a fresh connection.
        // Exports are JSON of several megabytes. Compression shrinks them about fivefold,
        // which a home uplink needs: a 5.2 MB export took 19 s without it and 3.6 s with it.
        let mut options = vec![
            "-T".into(),
            "-o".into(),
            "BatchMode=yes".into(),
            "-o".into(),
            "Compression=yes".into(),
            "-o".into(),
            "ConnectTimeout=5".into(),
            "-o".into(),
            "ServerAliveInterval=5".into(),
            "-o".into(),
            "ServerAliveCountMax=3".into(),
        ];
        options.extend(multiplexing(&self.ledger.dir));
        options.extend([
            "--".into(),
            host.target.clone().unwrap_or_default(),
            words.iter().map(|w| quote(w)).collect::<Vec<_>>().join(" "),
        ]);
        options
    }

    pub fn remote<T: for<'de> Deserialize<'de>>(&self, host: &Host, args: &[String]) -> Result<T> {
        self.remote_bounded(host, args, crate::budget::CALL_LIMIT)
    }

    pub fn remote_setup<T: for<'de> Deserialize<'de>>(
        &self,
        host: &Host,
        args: &[String],
    ) -> Result<T> {
        self.remote_bounded(host, args, crate::budget::SETUP_LIMIT)
    }

    pub fn remote_bounded<T: for<'de> Deserialize<'de>>(
        &self,
        host: &Host,
        args: &[String],
        timeout: std::time::Duration,
    ) -> Result<T> {
        let report_deadline = |error: Error| {
            if matches!(error.root(), Error::Deadline(_)) {
                error.with_diagnostic(crate::diagnostic::Diagnostic::remote(
                    None,
                    args,
                    None,
                    &host.label,
                ))
            } else {
                error
            }
        };
        let timeout = self
            .shell
            .budget()
            .with_limit("ssh", timeout)
            .map_err(report_deadline)?;
        let mut bounded_args = args.to_vec();
        if self.shell.budget().deadline.is_some() {
            bounded_args.extend(["--budget-ms".into(), timeout.as_millis().to_string()]);
        }
        let out = ssh::run(
            self.shell,
            &self.remote_argv(host, &bounded_args),
            None,
            timeout,
        )
        .map_err(report_deadline)?;
        Self::parse_remote(host, args, &out)
    }

    fn parse_remote<T: for<'de> Deserialize<'de>>(
        host: &Host,
        args: &[String],
        out: &crate::shell::Output,
    ) -> Result<T> {
        let operation = crate::diagnostic::Operation::from_args(args);
        if out.status == SSH_FAILED {
            record_ssh_detail(&host.label, &out.stderr);
            return Err(Error::Ssh {
                target: host.label.clone(),
                failure: Failure::of_ssh(out.status, &out.stderr),
                refusal: None,
            });
        }
        if out.status != 0
            && let Some(refusal) = agent_files_refusal(args, out)
                .or_else(|| autonomy_refusal(args, out))
                .or_else(|| unsupported_refusal(args, out))
        {
            return Err(Error::Ssh {
                target: host.label.clone(),
                failure: Failure::RemoteCommandFailed,
                refusal: Some(refusal),
            });
        }
        if out.status != 0 && out.status != 1 {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&out.stdout)
                && value["deadline"] == true
            {
                record_ssh_detail(
                    &host.label,
                    value["error"].as_str().unwrap_or("remote deadline"),
                );
                let diagnostic = crate::diagnostic::Diagnostic::remote(
                    value.get("diagnostic"),
                    args,
                    Some(out.status),
                    &host.label,
                );
                return Err(
                    Error::Deadline(format!("ssh {}: remote deadline", host.label))
                        .with_diagnostic(diagnostic),
                );
            }
            let value = serde_json::from_str::<serde_json::Value>(&out.stdout).ok();
            let refusal = value
                .as_ref()
                .and_then(|v| v["code"].as_str())
                .and_then(crate::error::Refusal::from_code);
            let detail = value
                .as_ref()
                .and_then(|v| v["error"].as_str().map(str::to_owned))
                .unwrap_or_else(|| out.stderr.trim().to_owned());
            record_ssh_detail(&host.label, &format!("exit {}: {detail}", out.status));
            let error = Error::Ssh {
                target: host.label.clone(),
                failure: Failure::of_ssh(out.status, &out.stderr),
                refusal,
            };
            let diagnostic = crate::diagnostic::Diagnostic::remote(
                value.as_ref().and_then(|v| v.get("diagnostic")),
                args,
                Some(out.status),
                &host.label,
            );
            if operation == crate::diagnostic::Operation::Close {
                return Err(
                    if matches!(
                        refusal,
                        Some(crate::error::Refusal::CloseBusy | crate::error::Refusal::CloseHeld)
                    ) && !diagnostic.context.holders.is_empty()
                    {
                        error.with_diagnostic(diagnostic)
                    } else {
                        error
                    },
                );
            }
            if operation == crate::diagnostic::Operation::Other
                && value.as_ref().is_none_or(|v| v.get("diagnostic").is_none())
            {
                return Err(error);
            }
            return Err(Error::Peer {
                target: host.label.clone(),
            }
            .with_diagnostic(diagnostic));
        }
        serde_json::from_str(&out.stdout).map_err(|error| {
            // Error text can quote peer values. Only structural parser metadata and
            // the compile-time response type may reach ordinary errors and records.
            let expected: String = std::any::type_name::<T>().chars().take(128).collect();
            record_ssh_detail(&host.label, &format!("response decode: {error}"));
            Error::Parse {
                origin: format!("{} host {operation:?}", host.label),
                detail: format!(
                    "JSON {:?} at line {}, column {}; {} bytes; expected {expected}; exit {}; untrusted detail withheld",
                    error.classify(), error.line(), error.column(), out.stdout.len(), out.status,
                ),
            }
            .with_diagnostic(crate::diagnostic::Diagnostic::remote(
                None,
                args,
                Some(out.status),
                &host.label,
            ))
        })
    }

    /// Reference release is its own RPC, never an interpretation of settlement delivery.
    pub fn release_references(
        &self,
        host: &Host,
        certificate: &crate::launch::ReferenceRelease,
    ) -> Result<crate::launch::ReferenceReleaseAck> {
        if host.is_local() {
            self.node().release_references(certificate)
        } else {
            self.remote(
                host,
                &[
                    "release-references".into(),
                    "--input".into(),
                    serde_json::to_string(certificate)?,
                ],
            )
        }
    }

    /// With the origin's saved launch, the host may first record a job receipt that its
    /// stopped dispatch did not save.
    pub fn ordinary_evidence(
        &self,
        host: &Host,
        id: &str,
        launch: Option<&crate::work::Launch>,
    ) -> Result<crate::launch::OrdinaryEvidence> {
        if host.is_local() {
            crate::launch::ordinary_evidence(self.ledger, self.shell, id, launch)
        } else {
            let mut args = vec!["execution-evidence".into(), id.into()];
            if let Some(launch) = launch {
                args.extend(["--launch".into(), serde_json::to_string(launch)?]);
            }
            self.remote(host, &args)
        }
    }

    pub fn release_ordinary(
        &self,
        host: &Host,
        certificate: &crate::launch::OrdinaryRelease,
    ) -> Result<crate::launch::OrdinaryReleaseAck> {
        if host.is_local() {
            crate::launch::release_ordinary(self.ledger, certificate)
        } else {
            self.remote(
                host,
                &[
                    "release-references".into(),
                    "--input".into(),
                    serde_json::to_string(certificate)?,
                ],
            )
        }
    }

    pub(crate) fn release_unstarted(
        &self,
        host: &Host,
        request: &crate::jobs::UnstartedRelease,
    ) -> Result<crate::jobs::UnstartedAck> {
        if host.is_local() {
            crate::jobs::release_unstarted(self.ledger, request)
        } else {
            self.remote(
                host,
                &[
                    "release-unstarted".into(),
                    "--input".into(),
                    serde_json::to_string(request)?,
                ],
            )
        }
    }

    /// An older peer has no `confirm-unstarted` and refuses only this request.
    pub(crate) fn confirm_unstarted(
        &self,
        host: &Host,
        request: &crate::jobs::UnstartedRelease,
    ) -> Result<crate::jobs::UnstartedAck> {
        if host.is_local() {
            crate::jobs::confirm_unstarted(self.ledger, request)
        } else {
            self.remote(
                host,
                &[
                    "confirm-unstarted".into(),
                    "--input".into(),
                    serde_json::to_string(request)?,
                ],
            )
        }
    }

    pub fn reserve(
        &self,
        host: &Host,
        id: &str,
        now: u64,
        validity: Option<crate::jobs::Validity>,
        placement: Option<&crate::node::PlacementReplay>,
        nonjob: bool,
    ) -> Result<ReserveOutcome> {
        let (owner, owner_host) = crate::job_store::owner(self.ledger, id)?;
        if let Some(replay) = placement {
            replay.validate(id)?;
            if replay.envelope.host != *host || validity.is_some() {
                return Err(crate::unit_transport::conflict(
                    "placement reservation target changed",
                ));
            }
        }
        if host.is_local() {
            return if let Some(envelope) = placement {
                self.node().reserve_placement(envelope, now)
            } else {
                self.node().reserve(id, now, validity, &owner, &owner_host)
            };
        }
        if nonjob {
            let capability: crate::node::SnapshotReport =
                self.remote(host, &["snapshot".into()])?;
            if capability.request_validity != Some(crate::jobs::REQUEST_VALIDITY_PROTOCOL_VERSION) {
                return Err(crate::unit_transport::conflict(
                    "peer does not support non-job request validity; no dispatch",
                ));
            }
        }
        if placement.is_some() {
            let capability: crate::node::SnapshotReport =
                self.remote(host, &["snapshot".into()])?;
            if capability.placement_replay != Some(crate::node::PLACEMENT_VERSION) {
                return Err(crate::unit_transport::conflict(
                    "peer does not support placement replay; no capacity or preparation authorized",
                ));
            }
        }
        let t = self.thresholds();
        let mut args = vec![
            "reserve".into(),
            "--preparation-protocol".into(),
            crate::prepare::disposition::VERSION.to_string(),
            "--id".into(),
            id.into(),
            "--owner".into(),
            owner,
            "--owner-host".into(),
            owner_host,
            "--free-core-fraction-min".into(),
            t.free_core_fraction_min.to_string(),
            "--memory-reserve-bytes".into(),
            t.memory_reserve_bytes.to_string(),
            "--disk-free-min-percent".into(),
            t.disk_free_min_percent.to_string(),
            "--reservation-load".into(),
            t.reservation_load.to_string(),
            "--reservation-ttl-ms".into(),
            t.reservation_ttl_ms.to_string(),
        ];
        // The validity protocol rides with a job reservation. A peer that does not
        // speak it refuses the flag, and the caller reports an unsupported protocol.
        if nonjob {
            args.extend([
                "--request-validity".into(),
                crate::jobs::REQUEST_VALIDITY_PROTOCOL_VERSION.to_string(),
            ]);
            if let Some(validity) = validity {
                args.extend([
                    "--request-created-ms".into(),
                    validity.created_ms.to_string(),
                ]);
            }
        }
        if let Some(validity) = validity.filter(|_| !nonjob) {
            args.extend([
                "--job-validity".into(),
                crate::jobs::VALIDITY_PROTOCOL_VERSION.to_string(),
                "--job-created-ms".into(),
                validity.created_ms.to_string(),
            ]);
        }
        if let Some(envelope) = placement {
            args.extend([
                "--placement-replay".into(),
                serde_json::to_string(envelope)?,
            ]);
        }
        let outcome: ReserveOutcome = self.remote(host, &args)?;
        if let Some(transport) = placement {
            let reply = outcome.placement.as_ref().ok_or_else(|| {
                crate::unit_transport::conflict(
                    "peer lacks placement replay evidence; no preparation authorized",
                )
            })?;
            reply.validate(&transport.envelope, outcome.reserved)?;
            if let Some(expected) = &transport.expected_grant
                && reply.grant.as_ref() != Some(expected)
            {
                return Err(crate::unit_transport::conflict(
                    "original placement grant changed",
                ));
            }
        }
        Ok(outcome)
    }
}

pub(crate) fn cached_report(
    host: &Host,
    cached: Cached,
    now: u64,
    limits: &Thresholds,
) -> HostReport {
    // Only the category describes an unreachable host. This also covers a cache written
    // before categories existed, which may still hold raw ssh text.
    let failure = (!cached.reachable).then(|| cached.failure.unwrap_or(Failure::Other));
    let error = failure.map_or_else(|| cached.error.clone(), |f| Some(f.to_string()));
    let fresh = cached.available && cached.snapshot.as_ref().is_some_and(|s| s.fresh(now));
    // Old peers have no liveness field. Only they retain the age-based fallback.
    let running = cached.reachable && cached.running.unwrap_or(fresh);
    let sampled_ms = cached.snapshot.as_ref().map(|s| s.sampled_ms);
    let jobs = cached
        .snapshot
        .as_ref()
        .map_or_else(Vec::new, |s| s.jobs.clone());
    let probe = cached.snapshot.map(|s| {
        let mut probe = s.probe;
        probe.host.clone_from(&host.id);
        probe.label.clone_from(&host.label);
        probe
            .reservations
            .retain(|r| now.saturating_sub(r.created_ms) < limits.reservation_ttl_ms);
        probe
    });
    let headroom = probe.as_ref().map(|probe| {
        let mut headroom = evaluate(probe, limits);
        if !running || !fresh {
            headroom.eligible = false;
            headroom.reason = Some(not_current(failure, running, sampled_ms, now));
        }
        headroom
    });
    HostReport {
        service_lanes: cached.service_lanes,
        host: host.clone(),
        service: if running { "up" } else { "down" }.into(),
        reachable: cached.reachable,
        sampled_ms,
        probe,
        headroom,
        error,
        failure,
        jobs,
        handoffs: cached.handoffs,
        holds: cached
            .holds
            .into_iter()
            .map(|hold| hold.on_host(&host.id))
            .collect(),
        retry_ms: (!cached.reachable && cached.retry.attempts > 0).then_some(cached.retry.next_ms),
        job_validity: cached.job_validity,
    }
}

impl Fleet<'_> {
    pub(crate) fn cached_report(&self, host: &Host, cached: Cached, now: u64) -> HostReport {
        cached_report(host, cached, now, &self.thresholds())
    }

    /// Explicit command: reset backoff, wake the observer, and await its publication.
    /// Neither this command nor the status read starts SSH.
    pub fn retry_now(&self, host: &Host) -> Result<HostReport> {
        if host.is_local() {
            let reports = crate::observation::read::hosts(
                &crate::observation::ipc::Client::at(&self.ledger.dir).current(
                    &crate::observation::ipc::Select::views(crate::observation::read::HOSTS),
                )?,
            )?;
            return reports
                .into_iter()
                .find(|report| report.host.id == host.id)
                .ok_or_else(|| {
                    Error::Invalid("observation unavailable: local host was not published".into())
                });
        }
        self.ledger.with_lock(&Self::peer_lock(host), || {
            crate::store::write(self.ledger, |tx| {
                if let Some(stored) = crate::host_store::peer_row(tx, &host.id)? {
                    let mut cached = stored.clone();
                    cached.retry.reset();
                    cached.fetched_ms = 0;
                    crate::host_store::put_peer_row(tx, &host.id, Some(&stored), &cached)?;
                }
                Ok(())
            })
        })?;
        let client = crate::observation::ipc::Client::at(&self.ledger.dir);
        let subscription = client
            .subscribe(&crate::observation::peers::retry_select())
            .map_err(|_| {
                Error::Invalid(
                    "backoff reset; observation unavailable because serve is not running".into(),
                )
            })?;
        crate::observation::peers::retry_published(&client, subscription, &host.id)
    }

    fn peer_lock(host: &Host) -> String {
        // Hex encoding prevents host ids from becoming path components.
        let key = host
            .id
            .as_bytes()
            .iter()
            .flat_map(|b| {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                [
                    char::from(HEX[usize::from(b >> 4)]),
                    char::from(HEX[usize::from(b & 15)]),
                ]
            })
            .collect::<String>();
        format!("peer-{key}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Refusal;
    use crate::probe::{AgentCounts, Memory};
    use crate::shell::Fake;

    #[test]
    fn disabled_machines_are_not_fleet_hosts() {
        let hosts = parse_machine_list(
            r#"[{"id":"peer","label":"peer","target":"peer.example"},{"id":"off","label":"off","target":"off.example","enabled":false}]"#,
        )
        .unwrap();
        assert_eq!(
            hosts
                .iter()
                .map(|host| host.id.as_str())
                .collect::<Vec<_>>(),
            ["peer"]
        );
    }

    #[test]
    fn local_hostname_is_a_fallback_after_configured_hosts() {
        let shell = crate::shell::System::default();
        let ledger = Ledger::temporary();
        let policy = Policy::default();
        let hostname = crate::inbox::hostname();
        let local = Host::local();
        let mut fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![local.clone()]);
        assert_eq!(fleet.find(&hostname).unwrap(), &local);
        assert!(
            matches!(fleet.find("no-such-host"), Err(Error::UnknownMachine(name)) if name == "no-such-host")
        );

        let peer = Host {
            id: "peer".into(),
            label: hostname.clone(),
            target: Some("peer.example".into()),
        };
        fleet.hosts.insert(0, peer.clone());
        assert_eq!(fleet.find(&hostname).unwrap(), &peer);
    }

    #[test]
    fn peer_calls_share_one_ssh_connection_when_the_socket_path_fits() {
        use std::os::unix::fs::PermissionsExt as _;
        let short = std::path::PathBuf::from("/tmp").join(format!("dg-{}", std::process::id()));
        let options = multiplexing(&short);
        let control = format!("ControlPath={}/ssh/%C.z", short.display());
        assert_eq!(
            options,
            [
                "-o",
                "ControlMaster=auto",
                "-o",
                &control,
                "-o",
                "ControlPersist=60"
            ]
        );
        let mode = std::fs::metadata(short.join("ssh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700, "the sockets are private");
        std::fs::remove_dir_all(&short).unwrap();
        let long = std::path::PathBuf::from("/tmp").join("d".repeat(50));
        let none: [String; 0] = [];
        assert_eq!(multiplexing(&long), none, "a socket path must fit");
        assert!(
            !long.exists(),
            "nothing is created for a path that cannot work"
        );
        assert_eq!(multiplexing(std::path::Path::new("/tmp/a b")), none);
        assert_eq!(multiplexing(std::path::Path::new("/tmp/a%h")), none);
    }

    fn observed_status(fleet: &Fleet<'_>, now: u64) -> Result<Vec<HostReport>> {
        for host in fleet.hosts.iter().filter(|host| !host.is_local()) {
            crate::observation::peers::Ingestion::default().refresh(
                fleet,
                host,
                now,
                Vec::new(),
                false,
            )?;
        }
        fleet
            .hosts
            .iter()
            .map(|host| {
                let cached = crate::host_store::peer(fleet.ledger, &host.id)?.unwrap_or_default();
                Ok(fleet.cached_report(host, cached, now))
            })
            .collect()
    }

    #[test]
    fn transport_deadline_retains_operation_and_request_without_argv() {
        #[derive(Debug)]
        struct DeadlineShell;
        impl Shell for DeadlineShell {
            fn run(&self, _program: &str, _args: &[String]) -> Result<crate::shell::Output> {
                Err(Error::Deadline("ssh".into()))
            }
        }
        let shell = DeadlineShell;
        let ledger = Ledger::temporary();
        let policy = Policy::default();
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/home".into(), vec![host.clone()]);
        let error = fleet
            .remote_setup::<serde_json::Value>(
                &host,
                &[
                    "launch".into(),
                    "--request".into(),
                    serde_json::json!({"id":"r-7","task":"TASK_SECRET"}).to_string(),
                ],
            )
            .unwrap_err();
        assert!(matches!(error.root(), Error::Deadline(_)));
        assert_eq!(Failure::of(&error), Failure::Deadline);
        let diagnostic = error.diagnostic().unwrap();
        assert_eq!(diagnostic.operation, crate::diagnostic::Operation::Launch);
        assert_eq!(diagnostic.request_id.as_deref(), Some("r-7"));
        assert!(diagnostic.status.is_none());
        assert!(!error.to_string().contains("TASK_SECRET"));
        assert!(!format!("{error:?}").contains("TASK_SECRET"));
    }

    #[test]
    fn malformed_peer_response_keeps_safe_decode_context() {
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer".into()),
        };
        for (stdout, category) in [
            ("", "Eof"),
            ("SECRET_BANNER", "Syntax"),
            (r#"{"results":"SECRET_VALUE"}"#, "Data"),
            (
                r#"{"results":[],"failures":[],"SECRET_FIELD":null} trailing"#,
                "Syntax",
            ),
        ] {
            let out = crate::shell::Output {
                status: 0,
                stdout: stdout.into(),
                stderr: "SECRET_STDERR".into(),
            };
            let error =
                Fleet::parse_remote::<crate::cleanup::Applied>(&host, &["prune".into()], &out)
                    .unwrap_err();
            let text = error.to_string();
            assert!(text.contains(&format!("JSON {category}")), "{text}");
            assert!(text.contains("line ") && text.contains("column "), "{text}");
            assert!(text.contains(&format!("{} bytes", stdout.len())), "{text}");
            assert!(
                text.contains("cleanup::Applied") && text.contains("exit 0"),
                "{text}"
            );
            assert!(!text.contains("SECRET"), "{text}");
            assert!(!format!("{error:?}").contains("SECRET"));
            assert!(text.len() < 512, "{text}");
        }
    }

    fn debug_dir() -> crate::temporary::Directory {
        crate::temporary::Directory::new().unwrap()
    }

    #[test]
    fn debug_file_is_created_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let directory = debug_dir();
        let path = directory.join("new.log");
        write_ssh_detail(&path, "ssh peer: boom").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "ssh peer: boom\n");
    }

    #[test]
    fn debug_file_refuses_an_existing_group_or_world_readable_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let directory = debug_dir();
        let path = directory.join("open.log");
        std::fs::write(&path, "").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(write_ssh_detail(&path, "secret").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o644, "refusal must not chmod and continue");
    }

    #[test]
    fn debug_file_refuses_a_symlink_and_leaves_its_target_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = debug_dir();
        // The target passes every fd check, so only O_NOFOLLOW can make the write refuse.
        let target = dir.join("target.log");
        std::fs::write(&target, "sentinel\n").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.join("link.log");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(write_ssh_detail(&link, "ssh peer: secret").is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "sentinel\n");
    }

    #[test]
    fn debug_file_refuses_a_non_regular_path() {
        assert!(write_ssh_detail(std::path::Path::new("/dev/null"), "secret").is_err());
        assert!(write_ssh_detail(&debug_dir(), "secret").is_err());
    }

    #[test]
    fn debug_sink_writes_nothing_when_the_variable_is_unset() {
        // Reads the real environment, so only assert when it is unset for this process.
        if std::env::var_os(SSH_DEBUG_FILE).is_none() {
            record_ssh_detail("peer", "secret");
        }
    }

    #[test]
    fn cache_and_service_boundaries_use_injected_time() {
        let shell = Fake::new();
        let ledger = Ledger::temporary();
        let policy = Policy::default();
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/home".into(), vec![host.clone()]);
        let snapshot = Snapshot {
            sampled_ms: 100,
            jobs: Vec::new(),
            probe: Probe {
                host: "local".into(),
                label: "local".into(),
                load1: 0.0,
                cores: 8,
                cpu_ticks: None,
                busy: Some(0.0),
                memory: Memory::default(),
                disk_free_percent: 50.0,
                agents: AgentCounts::default(),
                agent_panes: Vec::new(),
                reservations: Vec::new(),
                panes: Vec::new(),
            },
        };
        let command = format!(
            "ssh {}",
            fleet.remote_argv(&host, &["snapshot".into()]).join(" ")
        );
        shell.on(&command, &serde_json::to_string(&snapshot).unwrap());
        assert_eq!(observed_status(&fleet, 100).unwrap()[0].service, "up");
        shell.on(&command, "null");
        assert_eq!(observed_status(&fleet, 10_099).unwrap()[0].service, "up");
        let missing = observed_status(&fleet, 10_100).unwrap();
        assert_eq!(missing[0].service, "down");
        assert!(missing[0].reachable);
        assert!(missing[0].probe.is_some());
        shell.on(&command, &serde_json::to_string(&snapshot).unwrap());
        assert_eq!(observed_status(&fleet, 30_100).unwrap()[0].service, "up");
        assert_eq!(observed_status(&fleet, 30_101).unwrap()[0].service, "down");
        let stale = observed_status(&fleet, 44_100).unwrap();
        assert_eq!(stale[0].service, "down");
        assert_eq!(
            stale[0].headroom.as_ref().unwrap().reason.as_deref(),
            Some("service: down (last snapshot 44s ago)")
        );
        // New peers report process liveness independently of their sample timestamp.
        let mut wire = serde_json::to_value(&snapshot).unwrap();
        wire["running"] = serde_json::json!(true);
        shell.on(&command, &wire.to_string());
        let late = observed_status(&fleet, 60_100).unwrap();
        assert_eq!(late[0].service, "up");
        assert_eq!(late[0].sampled_ms, Some(100));
        assert!(!late[0].headroom.as_ref().unwrap().eligible);
        wire["running"] = serde_json::json!(false);
        shell.on(&command, &wire.to_string());
        assert_eq!(observed_status(&fleet, 70_100).unwrap()[0].service, "down");
        shell.on(&command, r#"{"running":true}"#);
        let starting = observed_status(&fleet, 80_100).unwrap();
        assert_eq!(starting[0].service, "up");
        assert!(!starting[0].headroom.as_ref().unwrap().eligible);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn status_words_an_unreachable_peer_apart_from_a_stopped_service() {
        let shell = Fake::new();
        let ledger = Ledger::temporary();
        let policy = Policy::default();
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/home".into(), vec![host.clone()]);
        let command = format!(
            "ssh {}",
            fleet.remote_argv(&host, &["snapshot".into()]).join(" ")
        );
        let snapshot = serde_json::to_string(&Snapshot {
            sampled_ms: 100,
            jobs: Vec::new(),
            probe: Probe {
                host: "local".into(),
                label: "local".into(),
                load1: 0.0,
                cores: 8,
                cpu_ticks: None,
                busy: Some(0.0),
                memory: Memory::default(),
                disk_free_percent: 50.0,
                agents: AgentCounts::default(),
                agent_panes: Vec::new(),
                reservations: Vec::new(),
                panes: Vec::new(),
            },
        })
        .unwrap();
        let snapshot = snapshot.as_str();
        // A reachable host whose service is not running keeps `service: down`.
        shell.on(&command, snapshot);
        observed_status(&fleet, 100).unwrap();
        shell.on(&command, "null");
        let stopped = observed_status(&fleet, 20_100).unwrap().remove(0);
        assert!(stopped.reachable);
        assert_eq!(stopped.condition(), "service: down");
        assert_eq!(
            stopped.headroom.unwrap().reason.as_deref(),
            Some("service: down (last snapshot 20s ago)")
        );
        // A peer that SSH cannot read is unreachable, with the age of its last snapshot.
        let ledger = Ledger::temporary();
        let fleet = Fleet::cold(fleet.shell, &ledger, fleet.policy, fleet.home, fleet.hosts);
        // A state directory has its own shared-connection socket, so its own SSH command.
        let command = format!(
            "ssh {}",
            fleet.remote_argv(&host, &["snapshot".into()]).join(" ")
        );
        shell.on(&command, snapshot);
        observed_status(&fleet, 100).unwrap();
        shell.on_output(
            &command,
            crate::shell::Output {
                status: 255,
                stdout: String::new(),
                stderr: "ssh: connect to host peer port 22: Operation timed out\n".into(),
            },
        );
        let asleep = observed_status(&fleet, 20_100).unwrap().remove(0);
        assert!(!asleep.reachable);
        assert_eq!(asleep.failure, Some(Failure::Timeout));
        assert_eq!(asleep.condition(), "unreachable: timeout");
        assert_eq!(asleep.error.as_deref(), Some("timeout"));
        assert_eq!(
            asleep.headroom.unwrap().reason.as_deref(),
            Some("unreachable: timeout (last snapshot 20s ago)")
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    const SECRET: &str = "token=EXAMPLE_SECRET";

    fn ssh_failure(status: i32, stderr: &str) -> Failure {
        Failure::of_ssh(status, stderr)
    }

    #[test]
    fn ssh_failures_map_to_safe_categories() {
        for (status, stderr, want) in [
            (
                255,
                "ssh: connect to host h port 22: Operation timed out",
                Failure::Timeout,
            ),
            (
                255,
                "ssh: connect to host h port 22: Connection timed out",
                Failure::Timeout,
            ),
            (
                255,
                "ssh: connect to host h port 22: Connection refused",
                Failure::ConnectionRefused,
            ),
            (
                255,
                "ssh: Could not resolve hostname h: Name or service not known",
                Failure::HostNotResolved,
            ),
            (
                255,
                "ssh: Could not resolve hostname h: nodename nor servname provided",
                Failure::HostNotResolved,
            ),
            (
                255,
                "user@h: Permission denied (publickey).",
                Failure::AuthenticationFailed,
            ),
            (
                255,
                "Host key verification failed.",
                Failure::AuthenticationFailed,
            ),
            (255, "something unrecognised", Failure::Other),
            (255, "", Failure::Other),
            (2, "remote said no", Failure::RemoteCommandFailed),
            // A remote command's own output never picks a connection category.
            (2, "Connection refused", Failure::RemoteCommandFailed),
        ] {
            assert_eq!(ssh_failure(status, stderr), want, "{status} {stderr}");
        }
        assert_eq!(Failure::of(&Error::Deadline("x".into())), Failure::Deadline);
        assert_eq!(
            Failure::of(&Error::Parse {
                origin: "o".into(),
                detail: "d".into()
            }),
            Failure::UnexpectedOutput
        );
        assert_eq!(Failure::of(&Error::Full), Failure::Other);
        assert_eq!(
            unreachable(Failure::ConnectionRefused),
            "unreachable: connection refused"
        );
    }

    #[test]
    fn status_never_shows_raw_ssh_or_remote_text() {
        for (status, stdout, stderr, want) in [
            (
                255,
                String::new(),
                format!("ssh: connect to host peer: Connection refused {SECRET}\n"),
                "connection refused",
            ),
            (
                255,
                String::new(),
                format!("{SECRET}\nunrecognised"),
                "other",
            ),
            (
                2,
                String::new(),
                format!("remote failed {SECRET}"),
                "remote command failed",
            ),
            (
                2,
                format!("{{\"error\":\"{SECRET}\"}}"),
                String::new(),
                "remote command failed",
            ),
        ] {
            let shell = Fake::new();
            let ledger = Ledger::temporary();
            let policy = Policy::default();
            let host = Host {
                id: "peer".into(),
                label: "peer".into(),
                target: Some("peer-ssh".into()),
            };
            let fleet = Fleet::cold(&shell, &ledger, &policy, "/home".into(), vec![host.clone()]);
            let command = format!(
                "ssh {}",
                fleet.remote_argv(&host, &["snapshot".into()]).join(" ")
            );
            shell.on_output(
                &command,
                crate::shell::Output {
                    status,
                    stdout,
                    stderr,
                },
            );
            let report = observed_status(&fleet, 100).unwrap().remove(0);
            assert_eq!(report.condition(), format!("unreachable: {want}"));
            let printed = serde_json::to_string(&report).unwrap();
            assert!(!printed.contains("EXAMPLE_SECRET"), "{printed}");
            assert!(!format!("{report:?}").contains("EXAMPLE_SECRET"));
            let cache = serde_json::to_string(&crate::host_store::peer(&ledger, &host.id).unwrap())
                .unwrap();
            assert!(!cache.contains("EXAMPLE_SECRET"), "{cache}");
            std::fs::remove_dir_all(ledger.dir).unwrap();
        }
    }

    #[test]
    fn an_ssh_error_never_carries_raw_text_to_any_sink() {
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        for (status, stdout, stderr, category) in [
            (
                255,
                String::new(),
                format!("Connection refused {SECRET}"),
                "connection refused",
            ),
            (
                255,
                String::new(),
                format!("{SECRET} unrecognised"),
                "other",
            ),
            (
                2,
                String::new(),
                format!("remote failed {SECRET}"),
                "remote command failed",
            ),
            (
                2,
                format!("{{\"error\":\"{SECRET}\"}}"),
                String::new(),
                "remote command failed",
            ),
            (
                3,
                format!("{{\"deadline\":true,\"error\":\"{SECRET}\"}}"),
                String::new(),
                "deadline reached",
            ),
        ] {
            let out = crate::shell::Output {
                status,
                stdout,
                stderr,
            };
            let error =
                Fleet::parse_remote::<serde_json::Value>(&host, &["x".into()], &out).unwrap_err();
            // The sinks: ticket and attempt errors, handoff text, unit evidence log, unit JSON.
            let sinks = [
                error.to_string(),
                format!("{error:?}"),
                format!("attempt 1: {error}"),
                format!("{error} (after 3 attempts)"),
                format!("dogsled unit evidence r: {error}"),
                serde_json::json!({"error":{"code":"LAUNCH_UNRESOLVED","message":error.to_string()}})
                    .to_string(),
            ];
            for sink in sinks {
                assert!(!sink.contains("EXAMPLE_SECRET"), "{sink}");
            }
            assert!(error.to_string().contains("ssh peer"), "{error}");
            assert!(
                error.to_string().contains(category) || matches!(error, Error::Deadline(_)),
                "{error}"
            );
        }
    }

    #[test]
    fn legacy_files_parse_rejection_becomes_a_typed_refusal_only_for_files() {
        #[derive(Deserialize)]
        #[serde(
            tag = "operation",
            content = "body",
            rename_all = "snake_case",
            deny_unknown_fields
        )]
        enum BeforeFiles {
            Conversation,
            Screen,
            Event,
            Activity,
            Register,
            Publish,
        }
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        let input = r#"{"operation":"files"}"#;
        let rejection = serde_json::from_str::<BeforeFiles>(input).err().unwrap();
        let output = crate::shell::Output {
            status: 2,
            stderr: String::new(),
            stdout: serde_json::json!({"error":format!("JSON: {rejection}")}).to_string(),
        };
        let args = vec![
            "agent-detail".into(),
            "pane".into(),
            "--input".into(),
            input.into(),
        ];
        let error = Fleet::parse_remote::<serde_json::Value>(&host, &args, &output).unwrap_err();
        assert!(matches!(
            error.root(),
            Error::Ssh {
                refusal: Some(Refusal::AgentFilesUnsupported),
                ..
            }
        ));
        assert_eq!(error.to_string(), "ssh peer: files unsupported");
        let mut conversation = args.clone();
        conversation[3] = r#"{"operation":"conversation"}"#.into();
        assert!(matches!(
            Fleet::parse_remote::<serde_json::Value>(&host, &conversation, &output)
                .unwrap_err()
                .root(),
            Error::Ssh {
                refusal: None,
                failure: Failure::RemoteCommandFailed,
                ..
            }
        ));
        let mut other = args.clone();
        other[0] = "snapshot".into();
        assert!(agent_files_refusal(&other, &output).is_none());
        let mut different = output.clone();
        different.stdout = serde_json::json!({"error":"ledger missing"}).to_string();
        assert!(agent_files_refusal(&args, &different).is_none());
        different.stdout =
            serde_json::json!({"error":format!("JSON: {rejection}; {SECRET}")}).to_string();
        assert!(agent_files_refusal(&args, &different).is_none());
        different.stdout = String::new();
        different.stderr = format!("JSON: {rejection}");
        assert!(agent_files_refusal(&args, &different).is_none());
    }

    #[test]
    fn legacy_host_command_rejection_is_scoped_to_the_command_and_exit_code() {
        for (command, refusal) in [
            ("drop-recorded", Refusal::DropUnsupported),
            ("close-lead", Refusal::CloseLeadUnsupported),
        ] {
            let mut output = crate::shell::Output {
                status: 2,
                stdout: String::new(),
                stderr: format!(
                    "error: unrecognized subcommand '{command}'\n\nUsage: dogsled host [OPTIONS] <COMMAND>\n"
                ),
            };
            let args = [command.into()];
            assert_eq!(unsupported_refusal(&args, &output), Some(refusal));
            assert_eq!(unsupported_refusal(&["snapshot".into()], &output), None);
            output.status = SSH_FAILED;
            assert_eq!(unsupported_refusal(&args, &output), None);
        }
    }

    #[test]
    fn explicit_files_refusal_keeps_the_fixed_typed_cause() {
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        let args = vec![
            "agent-detail".into(),
            "pane".into(),
            "--input".into(),
            r#"{"operation":"files"}"#.into(),
        ];
        let output = crate::shell::Output {
            status: 2, stderr: SECRET.into(),
            stdout: serde_json::json!({"code":"AGENT_FILES_UNSUPPORTED","error":SECRET,"diagnostic":{"version":1}}).to_string(),
        };
        let error = Fleet::parse_remote::<serde_json::Value>(&host, &args, &output).unwrap_err();
        assert!(matches!(
            error.root(),
            Error::Ssh {
                refusal: Some(Refusal::AgentFilesUnsupported),
                ..
            }
        ));
        assert_eq!(error.to_string(), "ssh peer: files unsupported");
        assert!(!format!("{error:?}").contains(SECRET));
    }

    #[test]
    fn a_peer_refusal_code_maps_to_a_fixed_message_and_unknown_text_stays_hidden() {
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        let read = |stdout: String| {
            let out = crate::shell::Output {
                status: 2,
                stdout,
                stderr: String::new(),
            };
            Fleet::parse_remote::<serde_json::Value>(&host, &["x".into()], &out)
                .unwrap_err()
                .to_string()
        };
        for refusal in [Refusal::NoInboxReader, Refusal::CloneFailed] {
            let shown = read(format!(
                "{{\"error\":\"{SECRET}\",\"code\":\"{}\"}}",
                refusal.code()
            ));
            assert_eq!(shown, format!("ssh peer: {}", refusal.message()));
            assert!(!shown.contains("EXAMPLE_SECRET"), "{shown}");
        }
        for stdout in [
            format!("{{\"error\":\"{SECRET}\",\"code\":\"SOMETHING_NEW\"}}"),
            format!("{{\"error\":\"{SECRET}\",\"code\":7}}"),
            format!("{{\"error\":\"{SECRET}\"}}"),
        ] {
            let shown = read(stdout);
            assert_eq!(shown, "ssh peer: remote command failed");
        }
    }

    #[test]
    fn a_remote_prepare_failure_names_its_cause_and_keeps_the_peers_text_hidden() {
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        let args = vec![
            "prepare".to_owned(),
            "--repo".to_owned(),
            "repo".to_owned(),
            "--branch".to_owned(),
            "worker".to_owned(),
            "--base".to_owned(),
            "origin/x".to_owned(),
        ];
        let read = |stdout: String| {
            let out = crate::shell::Output {
                status: 2,
                stdout,
                stderr: String::new(),
            };
            Fleet::parse_remote::<serde_json::Value>(&host, &args, &out)
                .unwrap_err()
                .to_string()
        };
        // Same-release peers must send an envelope. Never infer a cause from text.
        for message in [
            "unknown base origin/x",
            "branch worker exists; omit --base",
            "workspace already open",
        ] {
            let shown = read(serde_json::json!({"error":message}).to_string());
            assert!(
                shown.contains("peer supplied no diagnostic envelope"),
                "{shown}"
            );
            assert!(!shown.contains("ssh peer"), "{shown}");
        }
        // A peer's own text never reaches the error, and an unknown cause stays hidden.
        for stdout in [
            format!("{{\"error\":\"{SECRET}\"}}"),
            format!("{{\"error\":\"unknown base {SECRET}\",\"diagnostic\":{{\"version\":1}}}}"),
            format!("{{\"error\":\"no Herdr server is reachable: {SECRET}\"}}"),
        ] {
            let shown = read(stdout);
            assert!(!shown.contains("EXAMPLE_SECRET"), "{shown}");
            assert!(!shown.contains("unknown base"), "{shown}");
        }
    }

    #[test]
    fn a_cache_with_raw_text_from_before_categories_is_not_shown() {
        let shell = Fake::new();
        let ledger = Ledger::temporary();
        let policy = Policy::default();
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/home".into(), vec![host.clone()]);
        let old = serde_json::json!({
            "fetched_ms": 100,
            "source": fleet.remote_argv(&host, &["snapshot".into()]),
            "snapshot": null, "reachable": false, "available": false,
            "error": format!("ssh peer: exit 255: {SECRET}")
        });
        crate::host_store::put_peer(&ledger, &host.id, &serde_json::from_value(old).unwrap())
            .unwrap();
        let cached = crate::host_store::peer(&ledger, &host.id).unwrap().unwrap();
        let report = fleet.cached_report(&host, cached, 100);
        assert_eq!(report.condition(), "unreachable: other");
        assert!(
            !serde_json::to_string(&report)
                .unwrap()
                .contains("EXAMPLE_SECRET")
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn an_unreachable_peer_is_asked_again_with_backoff_and_at_once_after_it_answers() {
        let shell = Fake::new();
        let ledger = Ledger::temporary();
        let policy = Policy::default();
        let host = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/home".into(), vec![host.clone()]);
        let reads = || {
            shell
                .calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.starts_with("ssh ") && c.contains("host snapshot"))
                .count()
        };
        // No scripted answer: every read fails.
        assert!(!observed_status(&fleet, 0).unwrap()[0].reachable);
        assert_eq!(reads(), 1);
        // A retry waits for both the cache and the backoff.
        let first = crate::backoff::delay(1, "peer").max(CACHE_MS);
        observed_status(&fleet, first - 1).unwrap();
        assert_eq!(reads(), 1);
        observed_status(&fleet, first).unwrap();
        assert_eq!(reads(), 2);
        let second = first + crate::backoff::delay(2, "peer");
        observed_status(&fleet, second - 1).unwrap();
        assert_eq!(reads(), 2);
        let command = format!(
            "ssh {}",
            fleet.remote_argv(&host, &["snapshot".into()]).join(" ")
        );
        shell.on(&command, "null");
        observed_status(&fleet, second).unwrap();
        assert_eq!(reads(), 3);
        // Reachable again: the next read follows the plain cache.
        observed_status(&fleet, second + CACHE_MS).unwrap();
        assert_eq!(reads(), 4);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}

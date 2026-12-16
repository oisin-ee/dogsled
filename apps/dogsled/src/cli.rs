//! Public commands and local primitives used by the SSH transport.

use crate::config::Thresholds;
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "dogsled",
    version,
    about = "Host status and placement for Herdr agents",
    propagate_version = true
)]
pub struct Cli {
    #[arg(long, global = true)]
    pub json: bool,
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,
    /// Remaining caller budget propagated across SSH.
    #[arg(long, global = true, hide = true)]
    pub budget_ms: Option<u64>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Args)]
pub struct MetricsArgs {
    #[arg(long, default_value = "week", value_parser = ["day", "week", "month"])]
    pub window: String,
    #[arg(long, default_value = "tool", value_parser = ["tool", "repository", "model", "host", "lead", "harness"])]
    pub group: String,
    #[arg(long, default_value = "profile", value_parser = ["profile", "model", "harness"])]
    pub run_group: String,
    #[arg(long)]
    pub tool: Option<String>,
    /// Group masked failures for the selected tool.
    #[arg(long, requires = "tool", conflicts_with = "children")]
    pub errors: bool,
    /// Count child endings, refused done calls, and orphans.
    #[arg(long)]
    pub children: bool,
}

#[derive(Debug, Subcommand)]
pub enum ObservationCommand {
    /// Print the current publication as one JSON line; never reconstruct missing state.
    Current,
    /// Stream complete JSON publications until the publisher disconnects.
    Subscribe,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Inspect and restore local, pinned recovery snapshots.
    Recovery {
        #[command(subcommand)]
        command: RecoveryCommand,
        #[arg(long, global = true)]
        host: Option<String>,
    },
    /// Read quota windows from the collector or the local snapshot.
    Quota(QuotaArgs),
    /// Read host-local tool, owner wait, and agent lifecycle metrics.
    Metrics(MetricsArgs),
    /// Publish local measurements, reconcile owned work, and admit queued actions.
    Serve {
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..))]
        interval: u64,
        #[arg(long)]
        once: bool,
    },
    /// Read or subscribe to the service's immutable observation publication.
    Observation {
        #[command(subcommand)]
        command: ObservationCommand,
    },
    /// Read the published fleet status, or subscribe to replacements.
    Status {
        #[arg(long)]
        watch: bool,
        /// Reserved for CLI compatibility; watch updates follow publications.
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u64).range(1..))]
        interval: u64,
        #[arg(long, conflicts_with_all = ["brief", "json"])]
        line: bool,
        #[arg(long, conflicts_with = "json")]
        brief: bool,
        /// List every ended job and every resource hold, instead of counts and kinds.
        #[arg(long, conflicts_with_all = ["brief", "line", "json"])]
        all: bool,
    },
    /// What an owner started, grouped by what the owner must do next.
    Board {
        /// The owner's Herdr pane. Defaults to the caller's; `--all` shows every owner.
        #[arg(long, conflicts_with = "all")]
        owner: Option<String>,
        #[arg(long)]
        all: bool,
        /// Open or reuse this tab's board, docked on the left.
        #[arg(long, conflicts_with_all = ["all", "toggle"])]
        open: bool,
        /// Close this tab's docked board, or open it when there is none.
        #[arg(long, conflicts_with_all = ["all"])]
        toggle: bool,
        /// Print the board and the owner's job history again for each replacement publication.
        #[arg(long, conflicts_with_all = ["all", "open", "toggle"])]
        watch: bool,
    },
    /// Publish one pane's todo snapshot from stdin, or withdraw it.
    #[command(hide = true)]
    TodoPublish {
        #[arg(long)]
        pane: String,
        #[arg(long)]
        clear: bool,
    },
    /// The dock pane: framed Agents & Jobs and Todos panels. Herdr runs it; it needs a terminal.
    Sidebar {
        /// The owner's Herdr pane. Defaults to the caller's.
        #[arg(long)]
        owner: Option<String>,
    },
    /// Install the newest release and update the harness plugins. Nothing changes when this
    /// binary is the newest release.
    Update {
        /// Print whether a newer release exists, and install nothing.
        #[arg(long)]
        check: bool,
    },
    /// Serve the portal's board API on the loopback address.
    Web {
        /// The port to listen on. Defaults to the configured port.
        #[arg(long)]
        port: Option<u16>,
    },
    /// Manage paired devices on this host.
    ///
    /// Pair a phone: set `[web] direct_port` on the host. Connect the phone to your tailnet.
    /// Run `dogsled pair` in a private terminal and scan the QR code. Keep the link private.
    Pair {
        /// Label for the new device.
        #[arg(long, value_name = "LABEL", default_value = "device", conflicts_with_all = ["list", "revoke"])]
        name: String,
        /// List device IDs, labels, and creation dates.
        #[arg(long, conflicts_with = "revoke")]
        list: bool,
        /// Revoke one device by its public ID.
        #[arg(long, value_name = "ID")]
        revoke: Option<String>,
    },
    /// Retire one historical preparation claim without settling its task.
    RetirePreparation {
        request_id: String,
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        reason: String,
        /// Explicit operator authority for historical claims without owner provenance.
        #[arg(long)]
        cleanup: bool,
    },
    /// List cleanup candidates without changing them.
    Doctor {
        #[arg(long)]
        host: Option<String>,
    },
    /// Show and confirm a safe cleanup plan.
    Prune {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        yes: bool,
        /// Prune only this checkout: one linked worktree, or the build output of one checkout.
        /// On another host, give its absolute path there.
        #[arg(long)]
        path: Option<String>,
        #[arg(value_parser = ["worktrees", "branches", "workspaces", "panes", "jobs", "targets", "disk", "processes", "resources"])]
        classes: Vec<String>,
    },
    /// Reserve capacity on the host with the most headroom.
    Place {
        #[arg(long, conflicts_with_all = ["host", "branch", "base", "repo"])]
        resume: Option<String>,
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        branch: Option<String>,
        #[arg(long, requires = "branch")]
        base: Option<String>,
        /// Repository directory. Defaults to the current directory.
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        wait: bool,
        #[arg(long, default_value = "30m", value_parser = crate::jobs::duration)]
        max: u64,
    },
    /// Place a command in a Herdr tab, or queue it until capacity is available.
    Run {
        #[command(flatten)]
        placement: WorkArgs,
        /// Carry a local file to the execution host. Repeat for more files.
        #[arg(long = "file", value_name = "PATH")]
        files: Vec<PathBuf>,
        #[arg(long, value_parser = crate::jobs::duration)]
        timeout: Option<u64>,
        #[arg(long, value_parser = crate::jobs::duration)]
        idle_timeout: Option<u64>,
        #[arg(last = true, required = true)]
        cmd: Vec<String>,
    },
    /// Execute a job inside its pane.
    Exec {
        id: String,
        /// The job validity protocol the launch used.
        #[arg(long)]
        job_validity: Option<u32>,
        #[arg(long, value_parser = crate::jobs::duration)]
        timeout: Option<u64>,
        #[arg(long, value_parser = crate::jobs::duration)]
        idle_timeout: Option<u64>,
        /// The job's command. It must equal the claim's command. Without it, the claim's
        /// command runs.
        #[arg(last = true)]
        cmd: Vec<String>,
    },
    /// End a started job on this host that has no process record, after you checked that its
    /// pane runs nothing. Jobs started before this host recorded job processes need it.
    /// Refused while any other process names the job in its command line.
    EndLostJob {
        id: String,
    },
    /// List jobs across the fleet.
    Ps {
        #[arg(long)]
        all: bool,
    },
    Logs {
        id: String,
        #[arg(long)]
        follow: bool,
    },
    Stop {
        id: String,
    },
    Wait {
        id: String,
        #[arg(long, default_value = "30m", value_parser = crate::jobs::duration)]
        max: u64,
    },
    /// Start a Pi, Claude, or Codex child with its task. With `--profile`, a Pi child gets the
    /// profile's model, thinking, and system prompt from the host it runs on.
    Agent {
        #[arg(long, default_value = "pi", value_parser = crate::work::KINDS)]
        kind: String,
        #[arg(long)]
        name: String,
        /// The task. Use `--message-file` for a long or multi-line task.
        #[arg(
            long,
            required_unless_present = "message_file",
            conflicts_with = "message_file"
        )]
        message: Option<String>,
        /// A file with the task, or `-` for stdin.
        #[arg(long, value_name = "PATH")]
        message_file: Option<PathBuf>,
        /// A profile in `~/.config/dogsled/profiles`; Pi only.
        #[arg(long)]
        profile: Option<String>,
        #[command(flatten)]
        placement: WorkArgs,
    },
    /// Start a top-level Pi lead in a GitHub repository on the roomiest fleet host. A
    /// lead has no owner, no done/ask/blocked contract, and no capacity cost; it stays open
    /// until `dogsled close <lead-name>`.
    Lead(LeadArgs),
    /// Durable unit request protocol. All operations accept and return JSON.
    #[command(subcommand)]
    Unit(UnitCommand),
    /// List the agent profiles on this host.
    Profiles,
    Track {
        host: String,
        pane: String,
        #[arg(long)]
        name: Option<String>,
    },
    Items {
        #[arg(long)]
        owner: Option<String>,
    },
    /// Close a finished child: run its worktree's `teardown`, close the panes and Herdr workspace
    /// that use it, remove the worktree, and end its item. Refuses busy or dirty work. An agent's
    /// close of a lead, by name or pane, takes only its idle pane. From a terminal that runs no
    /// agent, closing a lead also closes all its children and drops their branches, and closing
    /// a gone owner pane releases the tasks that it dispatched.
    Close {
        /// The child's Herdr pane (the spawn result's `target`), its name or ID, or a lead's name.
        pane: String,
        /// The child's host. Defaults to the host of the open item for this child, else local.
        #[arg(long)]
        host: Option<String>,
        /// Run again a `teardown` whose outcome is unknown because an earlier close was
        /// interrupted. Inspect the checkout first. Close still refuses when the checkout no
        /// longer matches its saved snapshot.
        #[arg(long)]
        rerun_teardown: bool,
    },
    /// Restart a Pi session in its own pane on its own session file. Pi quits when its current
    /// turn ends and starts again with the same name, model, thinking level, and launch flags;
    /// its children stay in its custody. Without an agent, an agent restarts itself. An agent
    /// restarts only itself and its own children; a terminal that runs no agent restarts any
    /// Pi session. Run it again on a failed restart to retry it.
    Restart {
        /// The agent's name or Herdr pane. Defaults to the calling agent.
        agent: Option<String>,
        /// The agent's host. Defaults to the host of its open item, else local.
        #[arg(long)]
        host: Option<String>,
        /// A message that the restarted agent receives in its inbox, which starts a turn.
        #[arg(long)]
        message: Option<String>,
    },
    /// Claim custody of an orphaned child on this host.
    Claim {
        item: String,
        #[arg(long)]
        revision: Option<u64>,
    },
    /// Accept an exact returned result without completing its original task.
    Accept {
        item: String,
        #[arg(long)]
        result: String,
        #[arg(long)]
        evidence: String,
    },
    /// Delete a closed child's retained branch, including its origin branch.
    Drop {
        /// The closed agent item's id.
        id: String,
        #[arg(long)]
        host: Option<String>,
    },
    Cancel {
        ticket: String,
    },
    /// End this agent's turn with its final reply. Agents use the native `end_turn` tool;
    /// the transcript records its message. With `ask`, give a document or a form.
    EndTurn {
        #[arg(long)]
        kind: dogsled_contract::agents::EndTurnKind,
        /// The final reply the owner reads.
        #[arg(long, allow_hyphen_values = true)]
        message: String,
        /// Markdown file in the agent's working directory. Only `ask` takes it.
        #[arg(long, conflicts_with = "questions")]
        document: Option<PathBuf>,
        /// A form as JSON or the path of a JSON file. Only `ask` takes it.
        #[arg(long)]
        questions: Option<String>,
    },
    /// Say that this agent's whole task is complete, for scripts; agents use `end-turn --kind
    /// done`. Dogsled closes the child after that turn ends and keeps its branch. Without
    /// it, an idle child waits for input and stays open. Refused while it owns open children.
    Done,
    /// Print a temporary ask URL to stderr, then print the outcome to stdout.
    Ask {
        /// Legacy signal text. Agents use `end-turn --kind ask` instead.
        #[arg(required_unless_present_any = ["document", "questions"], conflicts_with_all = ["document", "questions"])]
        question: Option<String>,
        /// Markdown file in the agent's working directory, with optional question blocks.
        #[arg(long, conflicts_with = "questions")]
        document: Option<PathBuf>,
        /// A form as JSON or the path of a JSON file.
        #[arg(long)]
        questions: Option<String>,
    },
    /// Report why you cannot continue without completing the task, for scripts; agents use
    /// `end-turn --kind blocked`.
    Blocked {
        reason: String,
    },
    /// Record a decision you made without your owner.
    Decide {
        /// A one-line title.
        #[arg(long)]
        title: String,
        /// What you chose.
        #[arg(long)]
        decision: String,
        /// The reason and the facts you used.
        #[arg(long)]
        why: String,
        /// The open question you settled.
        #[arg(long)]
        question: Option<String>,
        /// The options you did not choose.
        #[arg(long)]
        alternatives: Option<String>,
    },
    /// List the decisions recorded on this host, newest first.
    Decisions {
        /// Show only decisions from this pane.
        #[arg(long)]
        pane: Option<String>,
    },
    /// Show a child's or job's newest output and its captured final reply.
    Read {
        /// A child's name or pane, a job id, or any agent's name or pane.
        target: String,
        #[arg(long)]
        host: Option<String>,
    },
    /// Serve the dogsled tools to a harness over MCP on stdio.
    Mcp {
        #[arg(long, hide = true)]
        worker: bool,
    },
    /// Read an unreachable host again now, without waiting out its backoff.
    Retry {
        host: String,
    },
    /// The saved Herdr machines dogsled uses as hosts.
    #[command(subcommand)]
    Machine(MachineCommand),
    /// Read the published GitHub repository catalogue.
    #[command(subcommand)]
    Repo(RepoCommand),
    /// Send files or changes to another agent, and read what you were sent.
    #[command(subcommand)]
    Transfer(TransferCommand),
    /// Send a message to an agent on any host, through its inbox. Nothing types into its
    /// terminal; an agent without an inbox reader gets nothing, and you hear so at once.
    Send {
        /// The agent's name or Herdr pane.
        target: String,
        #[arg(long)]
        host: Option<String>,
        /// A file with the message, or `-` for stdin.
        #[arg(long, value_name = "PATH", conflicts_with = "message")]
        message_file: Option<PathBuf>,
        /// The message text.
        #[arg(long, required_unless_present = "message_file")]
        message: Option<String>,
        /// `message` for information, `task` for work to do.
        #[arg(long, default_value = "message", value_parser = ["message", "task"])]
        kind: String,
    },
    /// Continue, as its owner, a seeded worker on this host that called `done` before its unit
    /// returned and whose launch record predates the owner host. `send` refuses such a worker.
    /// The original admission must be on this host, and you must run the session that started
    /// the unit.
    LegacyContinue {
        /// The worker's Herdr pane on this host.
        pane: String,
        /// A file with the message, or `-` for stdin.
        #[arg(long, value_name = "PATH", conflicts_with = "message")]
        message_file: Option<PathBuf>,
        /// The message text.
        #[arg(long, required_unless_present = "message_file")]
        message: Option<String>,
        /// `message` for information, `task` for work to do.
        #[arg(long, default_value = "message", value_parser = ["message", "task"])]
        kind: String,
    },
    /// Read and acknowledge this agent's inbox.
    #[command(subcommand)]
    Inbox(InboxCommand),
    /// Add host status to a harness prompt without blocking it on failure.
    #[command(subcommand)]
    Hook(HookCommand),
    /// Internal local operations used by peers over SSH.
    #[command(subcommand, hide = true)]
    Host(HostCommand),
    /// Inspect or repair this host's `state.db` records as JSON.
    #[command(subcommand, hide = true)]
    State(StateCommand),
}

impl Command {
    /// Whether the command ends the caller's turn: `end-turn` and the signals it routes to.
    #[must_use]
    pub fn ends_turn(&self) -> bool {
        matches!(
            self,
            Self::Done
                | Self::EndTurn { .. }
                | Self::Ask {
                    question: Some(_),
                    ..
                }
                | Self::Blocked { .. }
        )
    }
}

#[derive(Debug, Subcommand)]
pub enum StateCommand {
    /// Read one stored ask, or write it from an ask entry on stdin.
    Ask {
        id: String,
        #[arg(long)]
        put: bool,
    },
    /// Project initialized stored fixture rows without observation or mutation.
    #[cfg(debug_assertions)]
    #[command(hide = true)]
    Project,
    Inbox {
        terminal: String,
        #[arg(long)]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    InboxReader {
        terminal: String,
        #[arg(long)]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    Outbox {
        #[arg(long)]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    NotificationFailures {
        #[arg(long)]
        put: bool,
    },
    Todo {
        pane: String,
        #[arg(long, default_value = "published")]
        lane: String,
        #[arg(long)]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    Sidebar {
        owner: String,
        #[arg(long)]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    Dock {
        tab: String,
        #[arg(long)]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    Attachment {
        name: String,
        #[arg(long)]
        put: bool,
        #[arg(long)]
        delete: bool,
    },

    #[command(flatten)]
    HostFiles(crate::host_store::Command),
    DoneIdentity {
        pane: String,
    },
    /// Print the SQL script that creates `state.db`: its schema and version.
    Schema,
    /// Print every admission, oldest first.
    Admissions,
    /// Print the launch request IDs.
    Launches,
    /// Read or replace one typed launch record.
    Launch {
        id: String,
        #[arg(long, value_enum, default_value = "receipt")]
        record: crate::launch_store::Record,
        #[arg(long, conflicts_with = "delete")]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    Jobs,
    JobStop {
        id: String,
    },
    RefuseClockWrites,
    Cancellations,
    Reservations {
        #[arg(long)]
        put: bool,
    },
    Job {
        id: String,
        #[arg(long, conflicts_with = "delete")]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    Validity {
        id: String,
        #[arg(long, conflicts_with = "delete")]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    Ingress {
        id: String,
        #[arg(long, conflicts_with = "delete")]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    Selection {
        id: String,
        #[arg(long, conflicts_with = "delete")]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    Cancellation {
        id: String,
        #[arg(long, conflicts_with = "delete")]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    Clock {
        #[arg(long, conflicts_with = "delete")]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    /// Print every item, oldest first.
    Items {
        /// Replace every item with the JSON list read from stdin.
        #[arg(long)]
        put: bool,
    },
    /// Print every queued ticket, oldest first.
    Tickets {
        /// Replace every ticket with the JSON list read from stdin.
        #[arg(long)]
        put: bool,
    },
    /// Inject or clear a preparation storage failure for integration fixtures.
    Fault {
        store: String,
        #[arg(long)]
        write: bool,
    },
    /// Inspect or update a typed preparation record.
    Preparation {
        kind: String,
        id: Option<String>,
        #[arg(long, conflicts_with = "delete")]
        put: bool,
        #[arg(long)]
        delete: bool,
    },
    /// Print preparation claims, or replace them from stdin.
    Preparations {
        #[arg(long)]
        put: bool,
    },
    /// Print one admission, or null.
    Admission {
        id: String,
        /// Replace the admission with the JSON attempt read from stdin.
        #[arg(long, conflicts_with = "delete")]
        put: bool,
        /// Delete the admission.
        #[arg(long)]
        delete: bool,
    },
}

#[derive(Debug, Args)]
pub struct QuotaArgs {
    /// Never access Keychain or the network.
    #[arg(long, conflicts_with_all = ["refresh", "store"])]
    pub cached: bool,
    /// Refresh even when the snapshot is younger than five minutes.
    #[arg(long, conflicts_with = "store")]
    pub refresh: bool,
    /// Receive a validated snapshot on stdin.
    #[arg(long, hide = true)]
    pub store: bool,
}

#[derive(Debug, Subcommand)]
pub enum UnitCommand {
    /// Uncommitted requests for this owner, for confirmed runtime-boundary recovery.
    Prepared,
    Prepare {
        #[arg(long)]
        input: String,
        /// Originating adapter invocation. Retained with the request, not a lease.
        #[arg(long)]
        tool_call_id: String,
    },
    Commit {
        #[arg(long)]
        input: String,
    },
    Observe {
        #[arg(long)]
        input: String,
    },
    /// The newest attempt of this owner's unit, if any.
    Latest {
        #[arg(long)]
        input: String,
    },
    AbandonPrepared {
        #[arg(long)]
        input: String,
    },
    /// Worker-host acknowledgement of a sealed execution and final reply boundary.
    TerminalAck {
        #[arg(long)]
        input: String,
    },
    /// Pending task settlements for this owner; never consumes transcript delivery.
    Settlements,
    /// Explicit provider release of the exact execution binding and recovery references.
    ReleaseReferences {
        #[arg(long)]
        input: String,
    },
    /// Release the exact binding named by a provider release marker.
    Release {
        #[arg(long)]
        input: String,
    },
    /// Committed bindings of this owner that no provider release certified yet.
    AwaitingRelease,
    /// Retry durable release intents without recapturing or reopening references.
    RetryReferenceReleases,
    /// Record provider success or confirmed duplicate application.
    AckSettlement {
        #[arg(long)]
        input: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum TransferCommand {
    /// Store files or changes and put one notice in the recipient's inbox. Nothing is applied.
    Send {
        /// The agent's name or Herdr pane.
        target: String,
        #[arg(long)]
        host: Option<String>,
        /// Regular files to attach, each at most 10 MiB.
        #[arg(long, num_args = 1.., value_name = "PATH", conflicts_with_all = ["changes", "since", "include_worktree"])]
        files: Vec<PathBuf>,
        /// Send this checkout's commits since `--since`.
        #[arg(long, required_unless_present = "files")]
        changes: bool,
        /// The commit to compare with. Default: where this checkout left the default branch.
        #[arg(long, requires = "changes")]
        since: Option<String>,
        /// Also send staged, unstaged, and untracked files that Git does not ignore.
        #[arg(long, requires = "changes")]
        include_worktree: bool,
    },
    /// The transfers you sent or received on this host.
    List,
    /// One transfer: its summary, its file paths, and its pinned source.
    Show { id: String },
    /// Apply received changes to working files in this checkout. The index and HEAD stay.
    /// A path that differs from the transfer's `since` commit refuses the whole transfer.
    Apply {
        id: String,
        /// Report whether it applies, and write no file.
        #[arg(long)]
        check: bool,
    },
    /// End a transfer you sent or received.
    Drop { id: String },
}

#[derive(Debug, Subcommand)]
pub enum RepoCommand {
    /// Show accessible GitHub repositories, newest first.
    List,
    /// Open the main checkout on the selected host (local by default).
    Open {
        repo: String,
        #[arg(long)]
        host: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum MachineCommand {
    /// Every saved machine, enabled or not.
    List,
    Rename {
        machine: String,
        label: String,
    },
    Enable {
        machine: String,
    },
    /// Stop using a machine as a host. Herdr keeps it saved.
    Disable {
        machine: String,
    },
    /// Authenticate in a new tab, for the user to answer SSH prompts.
    Reconnect {
        machine: String,
    },
    /// Save an SSH machine; runs `herdr machine add` in a new tab.
    Add {
        target: String,
        #[arg(long)]
        label: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum InboxCommand {
    /// Register as this pane's inbox reader and claim its deliverable records. A claimed
    /// record is offered again, with backoff, until it is acknowledged.
    Claim {
        /// The reading harness: pi, claude, or codex.
        #[arg(long)]
        harness: String,
        /// Defaults to `HERDR_PANE_ID`.
        #[arg(long)]
        pane: Option<String>,
    },
    /// Mark claimed records delivered.
    Ack {
        #[arg(required = true)]
        ids: Vec<String>,
        #[arg(long)]
        pane: Option<String>,
    },
    /// Records this pane received and sent, with their states.
    List {
        #[arg(long)]
        pane: Option<String>,
    },
    /// The directory and file name of this pane's inbox, for a reader that watches it.
    Path {
        #[arg(long)]
        pane: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum RecoveryCommand {
    List {
        #[arg(long)]
        repo: String,
    },
    Show {
        id: String,
        #[arg(long)]
        repo: String,
    },
    Restore {
        id: String,
        #[arg(long)]
        repo: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        branch: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub enum HookCommand {
    /// Remind the owner once about finished children with work to land (plain text for Pi).
    Gate,
    Context {
        #[arg(long)]
        harness: crate::context::Harness,
        /// The lifecycle event registered by the plugin; stdin is never read.
        #[arg(long, default_value = "UserPromptSubmit")]
        event: crate::context::Event,
    },
    /// Claim this pane's inbox for a Claude Code or Codex hook, print the records in the
    /// event's output format, and acknowledge them. Stop also reminds about unlanded children.
    Inbox {
        #[arg(long)]
        harness: crate::context::Harness,
        /// `Stop` continues the turn with the records as the next prompt; `UserPromptSubmit`
        /// adds them as context beside the user's own text.
        #[arg(long)]
        event: crate::inbox::HookEvent,
    },
}

#[derive(Debug, Subcommand)]
pub enum HostCommand {
    #[command(hide = true)]
    RepoOpen {
        #[arg(long)]
        repo: String,
    },
    /// Store one transfer envelope read from stdin and announce it to its recipient here.
    #[command(hide = true)]
    TransferPut {
        #[arg(long, value_parser = ["-"])]
        input: String,
        #[arg(long)]
        launch: Option<String>,
    },
    /// Store the input files for a launch, with the envelope read from stdin.
    #[command(hide = true)]
    LaunchFilesPut {
        #[arg(long)]
        request: String,
        #[arg(long, value_parser = ["-"])]
        input: String,
    },
    /// Start a lead on this host only, using a versioned delivery read from stdin.
    #[command(hide = true)]
    Lead {
        #[arg(long, value_parser = ["-"])]
        input: String,
    },
    /// Explicit-host recovery transport; never enters placement.
    Recovery {
        #[command(subcommand)]
        command: RecoveryCommand,
    },
    Snapshot,
    /// Forward one portal detail request to this host's serve publication.
    #[command(hide = true)]
    AgentDetail {
        pane: String,
        #[arg(long)]
        input: String,
        #[arg(long)]
        follow: bool,
    },
    /// Hold one observation exchange with another Dogsled service.
    #[command(hide = true)]
    Channel,
    /// Export host-owned observer facts, optionally waiting for a new local revision.
    Observation {
        #[arg(long)]
        request: String,
    },
    /// Delete an owner-authorized closed item's branch on this host.
    Drop {
        #[arg(long)]
        item: String,
    },
    /// The owner's close of the lead on this pane: close its pane and prune its work.
    #[command(hide = true)]
    CloseLead {
        pane: String,
    },
    /// Drop a branch using this host's recorded item and orphan rule.
    #[command(hide = true)]
    DropRecorded {
        #[arg(long)]
        item: String,
        #[arg(long)]
        branch: String,
    },
    /// Register retained branch interests and return the last published observations.
    RefreshBranches {
        #[arg(long)]
        items: String,
    },
    /// SSH transport for quota --store.
    QuotaStore,
    /// Read the service's rendered todo snapshot; no task state.
    Todos,
    /// Restart a Pi session on this host, for a request from another host.
    Restart {
        #[arg(long)]
        input: String,
    },
    /// The state of one restart operation on this host.
    RestartState {
        id: String,
    },
    /// Put one inbox record, sent from another host.
    InboxPut {
        #[arg(long)]
        record: String,
        #[arg(long)]
        launch: Option<String>,
    },
    /// The states of records in one terminal's inbox.
    InboxState {
        terminal: String,
        ids: Vec<String>,
    },
    Parent {
        pane: String,
    },
    Tail {
        kind: String,
        id: String,
    },
    /// Accept a versioned origin reference-release certificate.
    ReleaseReferences {
        #[arg(long)]
        input: String,
    },
    /// Read exact ordinary execution-host terminal identity for release.
    ExecutionEvidence {
        id: String,
        /// The origin's saved launch. A job that its wrapper started on this host, whose
        /// dispatch saved no receipt, gets the receipt that matches its own record. An agent
        /// that such a dispatch started, whose terminal no pane shows, gets its closure.
        #[arg(long)]
        launch: Option<String>,
    },
    /// Read origin release status without inferring it from host or origin silence.
    ReferenceReleaseStatus {
        #[arg(long)]
        input: String,
    },
    /// Read immutable seeded terminal evidence on its execution host.
    UnitReceipt {
        #[arg(long)]
        input: String,
    },
    /// Read the seeded terminal evidence of many executions on this host in one call.
    UnitReceipts {
        #[arg(long)]
        input: String,
    },
    /// The final reply of the finished agent in a pane.
    Reply {
        pane: String,
    },
    Doctor,
    Prune {
        #[arg(long)]
        plan: String,
    },
    Close {
        pane: String,
        /// Legacy transport spelling for an orphan handoff: require done and keep its branch.
        #[arg(long)]
        pushed: bool,
        /// Correlated stopped-orphan episode; the host verifies its current session and turn.
        #[arg(long, conflicts_with_all = ["pushed", "landed", "writer"])]
        stopped_orphan: Option<String>,
        /// Stable origin item identity for host-owned preservation replay.
        #[arg(long, conflicts_with_all = ["pushed", "landed", "writer"])]
        preservation_request: Option<String>,
        /// Legacy transport spelling for an owned handoff: require done and keep its branch.
        #[arg(long)]
        landed: bool,
        #[arg(long, requires = "landed")]
        writer: bool,
        /// The owner asked to run again a teardown whose outcome is unknown.
        #[arg(long)]
        rerun_teardown: bool,
    },
    Launch {
        #[arg(long)]
        request_validity: Option<u32>,
        #[arg(long)]
        request: String,
        #[arg(long)]
        preparation_protocol: Option<u32>,
        /// The job validity protocol the caller speaks. A job launch carries it.
        #[arg(long)]
        job_validity: Option<u32>,
    },
    Job {
        id: String,
    },
    Jobs,
    Stop {
        id: String,
    },
    Logs {
        id: String,
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
    Checkout {
        #[arg(long)]
        request_validity: Option<u32>,
        #[arg(long)]
        request_id: Option<String>,
        #[arg(long)]
        request_created_ms: Option<u64>,
        #[arg(long)]
        path: String,
        #[arg(long)]
        origin: String,
        #[arg(long)]
        host_label: String,
    },
    PlacementFinished {
        #[arg(long)]
        input: String,
    },
    ReleaseUnstarted {
        #[arg(long)]
        input: String,
    },
    /// Prove that a request never started on this host, and prohibit its future dispatch.
    ConfirmUnstarted {
        #[arg(long)]
        input: String,
    },
    /// Answer an origin for a lead that it routed here: held here, or never started here and
    /// refused from now on.
    #[command(hide = true)]
    LeadStatus {
        #[arg(long)]
        input: String,
    },
    Reserve {
        #[arg(long)]
        id: String,
        #[arg(long)]
        owner: String,
        #[arg(long)]
        owner_host: String,
        /// Versioned placement expectation; never falls back to TTL-only admission.
        #[arg(long, conflicts_with_all = ["job_validity", "job_created_ms"])]
        placement_replay: Option<String>,
        #[arg(long)]
        preparation_protocol: Option<u32>,
        /// Non-job validity capability; required for agent and placement reservations.
        #[arg(long)]
        request_validity: Option<u32>,
        #[arg(long)]
        request_created_ms: Option<u64>,
        /// The job validity protocol the caller speaks. A job reservation carries it.
        #[arg(long)]
        job_validity: Option<u32>,
        /// The recorded creation time of the request this reservation is for.
        #[arg(long)]
        job_created_ms: Option<u64>,
        #[command(flatten)]
        thresholds: ThresholdArgs,
    },
    PreparationLookup {
        #[arg(long)]
        input: String,
        #[arg(long)]
        preparation_protocol: u32,
    },
    Prepared {
        #[arg(long)]
        input: String,
        #[arg(long)]
        preparation_protocol: u32,
    },
    Prepare {
        #[arg(long)]
        request_created_ms: Option<u64>,
        #[arg(long)]
        preparation_envelope_version: Option<u32>,
        #[arg(long)]
        preparation_protocol: Option<u32>,
        #[arg(long)]
        placement_replay: Option<String>,
        #[arg(long)]
        repo: String,
        #[arg(long)]
        branch: String,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct WorkArgs {
    #[arg(long)]
    pub host: Option<String>,
    #[arg(long)]
    pub branch: Option<String>,
    #[arg(long, requires = "branch")]
    pub base: Option<String>,
    #[arg(long)]
    pub cwd: Option<String>,
    #[arg(long)]
    pub wait: bool,
    #[arg(long, default_value = "30m", value_parser = crate::jobs::duration)]
    pub max: u64,
}

#[derive(Debug, Clone, Copy, Args)]
pub struct ThresholdArgs {
    #[arg(long)]
    pub free_core_fraction_min: Option<f64>,
    #[arg(long)]
    pub memory_reserve_bytes: Option<u64>,
    #[arg(long)]
    pub disk_free_min_percent: Option<f64>,
    #[arg(long)]
    pub reservation_load: Option<f64>,
    #[arg(long)]
    pub reservation_ttl_ms: Option<u64>,
}
impl ThresholdArgs {
    pub fn over(self, base: Thresholds) -> Thresholds {
        Thresholds {
            free_core_fraction_min: self
                .free_core_fraction_min
                .unwrap_or(base.free_core_fraction_min),
            memory_reserve_bytes: self
                .memory_reserve_bytes
                .unwrap_or(base.memory_reserve_bytes),
            disk_free_min_percent: self
                .disk_free_min_percent
                .unwrap_or(base.disk_free_min_percent),
            reservation_load: self.reservation_load.unwrap_or(base.reservation_load),
            reservation_ttl_ms: self.reservation_ttl_ms.unwrap_or(base.reservation_ttl_ms),
        }
    }
}

/// `dogsled lead`: the repository and the first prompt.
#[derive(Debug, clap::Args)]
pub struct LeadArgs {
    /// The GitHub repository slug: owner/name.
    pub repo: String,
    /// The first prompt. Use `--message-file` for a long or multi-line prompt.
    #[arg(
        required_unless_present = "message_file",
        conflicts_with = "message_file"
    )]
    pub message: Option<String>,
    /// A file with the first prompt, or `-` for stdin.
    #[arg(long, value_name = "PATH")]
    pub message_file: Option<PathBuf>,
}

//! Recovery for Dogsled's own shared SSH connection. OpenSSH falls back to a new
//! connection itself; never replay a command that the fallback may have executed.

use crate::budget::Budget;
use crate::error::Result;
use crate::shell::{Output, Shell};
use std::time::Duration;

pub(crate) fn refused(stderr: &str) -> bool {
    stderr.lines().any(|line| {
        line == "mux_client_request_session: session request failed: Session open refused by peer"
    })
}

pub(crate) fn run(
    shell: &dyn Shell,
    argv: &[String],
    input: Option<&[u8]>,
    timeout: Duration,
) -> Result<Output> {
    let budget = Budget::until(crate::budget::Moment::now() + timeout);
    let out = match input {
        Some(bytes) => shell.run_input_bounded("ssh", argv, bytes, timeout),
        None => shell.run_bounded("ssh", argv, timeout),
    }?;
    // The warning can accompany a successful fallback. Remote commands also write
    // to stderr, so use it only as a hint to check the master, not as authority.
    if refused(&out.stderr) {
        retire_if_refusing(shell, argv, budget);
    }
    Ok(out)
}

/// Never issue control operations against a socket from the user's SSH config.
pub(crate) fn retire_if_refusing(shell: &dyn Shell, invocation: &[String], budget: Budget) {
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
    let [options @ .., separator, target, _] = invocation else {
        return;
    };
    if separator != "--" || !options.iter().any(|o| o.starts_with("ControlPath=")) {
        return;
    }
    let call = |flags: &[&str], command: Option<&str>| -> Option<Output> {
        let mut args: Vec<_> = flags.iter().map(|s| (*s).to_owned()).collect();
        args.extend_from_slice(options);
        args.extend(["--".into(), target.clone()]);
        args.extend(command.map(str::to_owned));
        let remaining = budget.with_limit("ssh", Duration::from_secs(5)).ok()?;
        shell.run_bounded("ssh", &args, remaining).ok()
    };
    // Let SSH expand %C with the real target config (including ProxyJump).
    let Some(config) = call(&["-G"], None).filter(Output::ok) else {
        return;
    };
    let Some(path) = config
        .stdout
        .lines()
        .find_map(|s| s.strip_prefix("controlpath "))
    else {
        return;
    };
    let socket = || {
        std::fs::symlink_metadata(path)
            .ok()
            .filter(|m| m.file_type().is_socket())
            .map(|m| (m.dev(), m.ino()))
    };
    let Some(identity) = socket() else { return };
    // -O check only proves liveness. Open a harmless session on this exact socket;
    // disable fallback for the probe so it cannot make a new network connection.
    let probe = call(
        &[
            "-S",
            path,
            "-o",
            "ControlMaster=no",
            "-o",
            "ProxyCommand=false",
            "-o",
            "LogLevel=ERROR",
        ],
        Some("true"),
    );
    if probe.is_some_and(|p| p.status == super::SSH_FAILED && refused(&p.stderr))
        && socket() == Some(identity)
    {
        // Stop listening now, but let in-flight commands finish. The next caller
        // can bind the original ControlPath without killing an unrelated write.
        call(&["-S", path, "-O", "stop"], None);
    }
}

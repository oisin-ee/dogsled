use super::*;

fn profile(rig: &Rig, name: &str, json: &Value) {
    let dir = rig.dir.join(format!("profiles/{name}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("profile.json"), json.to_string()).unwrap();
    fs::write(dir.join("prompt.md"), "Review only.\n").unwrap();
}

/// The `herdr agent start` line for child `name`.
fn start_line<'a>(log: &'a str, name: &str) -> &'a str {
    log.lines()
        .find(|l| l.starts_with(&format!("agent start {name} ")))
        .unwrap_or_else(|| panic!("{log}"))
}

#[test]
fn a_profile_sets_the_exact_pi_argv_and_the_task_is_an_argument_or_a_file() {
    let rig = Rig::new("profile-argv");
    rig.snapshot("state", now(), 0.0, 8);
    profile(
        &rig,
        "reviewer",
        &json!({"description":"Read-only review","model":"alias/sol","thinking":"medium",
            "prompt":"prompt.md","accepts":["base"],"pi_args":[],"role":"reader"}),
    );
    let _observer = super::place::placement_observer(&rig);
    let (code, result) = rig.json(&[
        "agent",
        "--profile",
        "reviewer",
        "--name",
        "rev",
        "--message",
        "Review the diff.",
    ]);
    assert_eq!(code, 0, "{result}");
    assert_eq!(result["profile"], "reviewer");
    assert_eq!(result["model"], "alias/sol");
    let prompt = rig.dir.join("profiles/reviewer/prompt.md");
    let log = rig.log("herdr.log");
    // The profile's prompt, then the child contract as a file, then the task as a file.
    let line = start_line(&log, "rev");
    let task = line.rsplit_once(" @").unwrap().1;
    let contract = task.replace(".task.md", ".contract.md");
    assert_eq!(
        line,
        format!(
            "agent start rev --kind pi --pane w2:p1 --timeout 120000 -- --name rev --model alias/sol --thinking medium --append-system-prompt {} --append-system-prompt {contract} @{task}",
            prompt.display()
        )
    );
    assert_eq!(fs::read_to_string(task).unwrap(), "Review the diff.");
    assert_eq!(fs::read_to_string(contract).unwrap(), CONTRACT);
    assert!(!log.contains("agent prompt"), "{log}");
    let item = &rig.items()[0];
    assert_eq!(
        (
            &item["harness"],
            &item["profile"],
            &item["model"],
            &item["role"]
        ),
        (
            &json!("pi"),
            &json!("reviewer"),
            &json!("alias/sol"),
            &json!("reader")
        )
    );
    // Profiles are for Pi; an unknown profile fails before anything starts.
    let (code, refused) = rig.json(&[
        "agent",
        "--kind",
        "claude",
        "--profile",
        "reviewer",
        "--name",
        "x",
        "--message",
        "hi",
    ]);
    assert_eq!(code, 2, "{refused}");
    let (code, missing) = rig.json(&[
        "agent",
        "--profile",
        "absent",
        "--name",
        "x",
        "--message",
        "hi",
    ]);
    assert_eq!(code, 2, "{missing}");
    assert!(
        missing["error"]
            .as_str()
            .unwrap()
            .contains("profile absent"),
        "{missing}"
    );
    let (_, listed) = rig.json(&["profiles"]);
    assert_eq!(listed[0]["name"], "reviewer");
    assert_eq!(listed[0]["thinking"], "medium");
}

#[test]
fn an_ambiguous_launch_is_reconciled_with_backoff_without_repeating_the_task() {
    let rig = Rig::new("launch-retry");
    rig.snapshot("state", now(), 0.0, 8);
    fs::write(rig.dir.join("clock"), now().to_string()).unwrap();
    // Herdr's start fails once.
    rig.script(
        "herdr",
        &fs::read_to_string(rig.dir.join("bin/herdr")).unwrap().replace(
            "  'agent start'*|",
            "  'agent start'*) if ! test -f \"$RIG/started-once\"; then touch \"$RIG/started-once\"; echo 'timed out waiting for agent startup' >&2; exit 1; fi; printf '{}\\n' ;;\n  ",
        ),
    );
    let observer = super::place::placement_observer(&rig);
    let (code, queued) = rig.json(&["agent", "--name", "w", "--message", "go"]);
    drop(observer);
    assert_eq!(code, 1, "{queued}");
    assert_eq!(queued["queued"], true);
    assert!(
        queued["retrying"].as_str().unwrap().contains("timed out"),
        "{queued}"
    );
    // Its request owns this terminal across retries; never close or allocate another.
    assert!(!rig.log("herdr.log").contains("pane close w2:p1"));
    let ticket = &rig.tickets()[0];
    assert_eq!(ticket["state"], "pending");
    assert_eq!(ticket["retry"]["attempts"], 1);
    // Before the backoff ends, admission leaves it.
    rig.run(&["serve", "--once", "--interval", "1"]);
    assert_eq!(rig.tickets()[0]["state"], "pending");
    // Admission is independent of the CI runner's real load and disk.
    rig.config("free_core_fraction_min = 0\nreservation_load = 0\nmemory_reserve_bytes = 0\ndisk_free_min_percent = 0\n");
    let next = rig.tickets()[0]["retry"]["next_ms"].as_u64().unwrap();
    fs::write(rig.dir.join("clock"), next.to_string()).unwrap();
    rig.run(&["serve", "--once", "--interval", "1"]);
    let ticket = &rig.tickets()[0];
    assert_eq!(ticket["state"], "pending", "{ticket}");
    let next = ticket["retry"]["next_ms"].as_u64().unwrap();
    fs::write(rig.dir.join("clock"), next.to_string()).unwrap();
    rig.run(&["serve", "--once", "--interval", "1"]);
    let ticket = &rig.tickets()[0];
    assert_eq!(ticket["state"], "failed", "{ticket}");
    let error = ticket["error"].as_str().unwrap();
    assert!(error.contains("startup outcome is unknown"), "{error}");
    assert!(
        error.contains("timed out waiting for agent startup"),
        "{error}"
    );
    assert_eq!(rig.log("herdr.log").matches("agent start w ").count(), 1);
    assert_eq!(rig.log("herdr.log").matches("tab create").count(), 1);
}

#[test]
fn a_3kb_task_launches_on_a_line_herdr_accepts() {
    let rig = Rig::new("long-task");
    rig.snapshot("state", now(), 0.0, 8);
    let task = "word ".repeat(600);
    let _observer = super::place::placement_observer(&rig);
    let (code, result) = rig.json(&["agent", "--name", "long", "--message", &task]);
    assert_eq!(code, 0, "{result}");
    let log = rig.log("herdr.log");
    let line = start_line(&log, "long");
    assert!(line.len() < 1024, "{} bytes: {line}", line.len());
    let path = line.rsplit_once(" @").unwrap().1;
    assert_eq!(fs::read_to_string(path).unwrap(), task);
}

#[test]
fn a_multiline_task_goes_through_a_file() {
    let rig = Rig::new("multiline-task");
    rig.snapshot("state", now(), 0.0, 8);
    let _observer = super::place::placement_observer(&rig);
    // A multi-line task goes through a file: Herdr refuses an argument with a newline.
    let mut cmd = rig.cmd(&["agent", "--name", "multi", "--message-file", "-", "--json"]);
    let mut child = cmd
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), b"Line one.\nLine two.\n").unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    let log = rig.log("herdr.log");
    let line = start_line(&log, "multi");
    let task = line.rsplit_once(" @").unwrap().1;
    let contract = task.replace(".task.md", ".contract.md");
    assert_eq!(
        line,
        format!(
            "agent start multi --kind pi --pane w2:p1 --timeout 120000 -- --name multi --append-system-prompt {contract} @{task}"
        )
    );
    assert_eq!(fs::read_to_string(task).unwrap(), "Line one.\nLine two.\n");
    assert_eq!(fs::read_to_string(contract).unwrap(), CONTRACT);
}

/// The one line Herdr types for the rig's only launch, as the stub shell-quoted it.
fn typed_line(rig: &Rig) -> String {
    let log = rig.log("typed.log");
    assert_eq!(log.lines().count(), 1, "{log}");
    log.trim_end_matches('\n').to_owned()
}

#[test]
fn a_3kb_task_is_typed_as_a_short_line_for_every_kind() {
    for kind in ["pi", "claude", "codex"] {
        let rig = Rig::new(&format!("typed-{kind}"));
        rig.snapshot("state", now(), 0.0, 8);
        let task = "word ".repeat(600);
        let _observer = super::place::placement_observer(&rig);
        let (code, result) = rig.json(&[
            "agent",
            "--kind",
            kind,
            "--name",
            "long",
            "--message",
            &task,
        ]);
        assert_eq!(code, 0, "{kind}: {result}");
        let line = typed_line(&rig);
        assert!(line.len() < 1024, "{kind}: {} bytes: {line}", line.len());
        assert!(!line.contains("word word"), "{kind}: {line}");
        let files: Vec<_> = fs::read_dir(rig.dir.join("state/launches"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with(".task.md"))
            .collect();
        assert_eq!(files.len(), 1, "{kind}");
        assert_eq!(fs::read_to_string(&files[0]).unwrap(), task, "{kind}");
    }
}

#[test]
fn quotes_backticks_and_newlines_reach_the_task_file_unchanged() {
    let task = "it's \"quoted\" and `ticked` $HOME $(x)\nsecond 'line'\n\\ end\n";
    for kind in ["pi", "claude", "codex"] {
        let rig = Rig::new(&format!("exact-{kind}"));
        rig.snapshot("state", now(), 0.0, 8);
        let _observer = super::place::placement_observer(&rig);
        let (code, result) = rig.json(&[
            "agent",
            "--kind",
            kind,
            "--name",
            "exact",
            "--message",
            task,
        ]);
        assert_eq!(code, 0, "{kind}: {result}");
        let line = typed_line(&rig);
        assert!(
            !line.contains('\n') && !line.contains("ticked") && !line.contains("quoted"),
            "{kind}: {line}"
        );
        let path = fs::read_dir(rig.dir.join("state/launches"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().ends_with(".task.md"))
            .unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), task, "{kind}");
    }
}

#[test]
fn a_peer_launch_is_not_refused_for_a_long_caller_path() {
    // The caller's state directory is long; the peer's own paths are what its line holds.
    let rig = Rig::new("long-caller-path");
    rig.peer();
    rig.snapshot("state", now(), 0.0, 8);
    let prefix = rig.dir.join("d".repeat(200));
    let deep = prefix.join("e".repeat(485 - prefix.as_os_str().len() - 1));
    assert_eq!(deep.as_os_str().len(), 485);
    // work::LINE_BUDGET is 960. Files::at puts task and contract paths on the line.
    assert!(2 * deep.as_os_str().len() > 960);
    fs::create_dir_all(&deep).unwrap();
    rig.ingest_peers();
    let copy = Command::new("cp")
        .arg("-R")
        .arg(rig.dir.join("state/."))
        .arg(&deep)
        .status()
        .unwrap();
    assert!(copy.success());
    let mut command = rig.cmd(&["serve", "--interval", "3600"]);
    command.env("DOGSLED_STATE", &deep);
    let _observer = Rig::background(command);
    wait_publication_at(&rig, &deep, |frame| {
        frame["views"]["hosts"]["data"]
            .as_array()
            .is_some_and(|hosts| {
                hosts.iter().any(|host| {
                    host["id"] == "8103"
                        && host["target"] == "netcup-dev"
                        && host["sampled_ms"] == rig.read("remote.json")["sampled_ms"]
                        && host["reachable"] == true
                })
            })
    });
    let task = "word ".repeat(600);
    let out = rig
        .cmd(&[
            "agent",
            "--host",
            "netcup",
            "--name",
            "far",
            "--message",
            &task,
            "--json",
        ])
        .env("DOGSLED_STATE", &deep)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(rig.log("ssh.log").contains("host launch"), "{text}");
}

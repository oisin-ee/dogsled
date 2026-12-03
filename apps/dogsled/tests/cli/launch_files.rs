use super::*;
use sha2::{Digest as _, Sha256};
use std::fmt::Write as _;
use std::io::Write as _;

const CONTENT: &str = "input for this launch\n";
const CAPACITY: &str = "free_core_fraction_min = 0\nreservation_load = 0\nmemory_reserve_bytes = 0\ndisk_free_min_percent = 0\n";
const RETENTION_MS: u64 = 30 * 24 * 60 * 60 * 1000;

fn rig(name: &str) -> Rig {
    let rig = Rig::short(name);
    rig.snapshot("state", now(), 0.0, 8);
    rig.config(CAPACITY);
    fs::write(rig.dir.join("home/note.txt"), CONTENT).unwrap();
    rig
}

fn serve_once(rig: &Rig) {
    let out = rig.run(&["serve", "--once", "--interval", "1"]);
    assert!(out.status.success(), "{out:?}");
}

fn files(rig: &Rig, state: &str, id: &str) -> PathBuf {
    rig.dir
        .join(state)
        .join("launches")
        .join(format!("{id}.files"))
}

fn peer_rig(name: &str, older: bool) -> Rig {
    let rig = rig(name);
    rig.launch_peer();
    if older {
        fs::write(rig.dir.join("older-peer"), "").unwrap();
    }
    let ssh = SSH_SCRIPT.replace(
        "  *'host launch'*)",
        r#"  *'host launch-files-put '*)
    if test -f "$RIG/older-peer"; then
      echo "error: unrecognized subcommand 'launch-files-put'" >&2
      exit 2
    fi
    for remote do :; done
    remote=${remote#* host }
    DOGSLED_STATE="$RIG/peer-state" sh -c '"$DOGSLED_BIN" host '"$remote" ;;
  *'host execution-evidence '*|*'host release-references '*|*'host logs '*)
    for remote do :; done
    remote=${remote#* host }
    DOGSLED_STATE="$RIG/peer-state" sh -c '"$DOGSLED_BIN" host '"$remote" ;;
  *'host launch '*)
    for remote do :; done
    cmp "$RIG/home/note.txt" "$RIG"/peer-state/launches/*.files/note.txt || exit 98
    printf 'present\n' > "$RIG/at-peer-launch"
    remote=${remote#* host }
    DOGSLED_STATE="$RIG/peer-state" sh -c '"$DOGSLED_BIN" host '"$remote" ;;
  *'unused launch fixture'*)"#,
    );
    rig.script("ssh", &ssh);
    rig
}

/// `Rig::json` appends `--json` after `--`, where `run` takes it as part of the command.
fn run_json(rig: &Rig, args: &[&str]) -> (i32, Value) {
    let out = rig.cmd(args).output().unwrap();
    let value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: {} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (out.status.code().unwrap(), value)
}

fn run(rig: &Rig, host: &str) -> (i32, Value) {
    let _observer = observation::seeded(rig);
    run_json(
        rig,
        &[
            "run", "--json", "--host", host, "--file", "note.txt", "--", "true",
        ],
    )
}

#[test]
fn peer_run_stores_input_before_launch_and_sets_job_environment() {
    let rig = peer_rig("files-peer-run", false);
    let (code, result) = run(&rig, "netcup");
    assert_eq!(code, 0, "{result}");
    let dir = files(&rig, "peer-state", result["id"].as_str().unwrap());
    assert_eq!(rig.log("at-peer-launch"), "present\n");
    assert_eq!(fs::read_to_string(dir.join("note.txt")).unwrap(), CONTENT);
    let herdr = rig.log("herdr.log");
    assert!(
        herdr.lines().any(|line| {
            line.starts_with("pane run ")
                && line.contains("DOGSLED_FILES=")
                && line.contains(dir.to_str().unwrap())
        }),
        "{herdr}"
    );
}

#[test]
fn local_spawn_stores_input_and_task_line_before_agent_start() {
    let rig = rig("files-local-spawn");
    let herdr = HERDR_SCRIPT.replace(
        "if test \"$1 $2\" = 'agent start'; then",
        r#"if test "$1 $2" = 'agent start'; then
  for task do :; done
  task=${task#@}
  files=${task%.task.md}.files
  cmp "$RIG/home/note.txt" "$files/note.txt" || exit 98
  grep -Fx "Input files: $files" "$task" > "$RIG/at-agent-start" || exit 98"#,
    );
    rig.script("herdr", &herdr);
    let mut mcp = mcp::Client::start(&rig);
    let (result, failed) = mcp.call(
        "spawn",
        &json!({"name":"worker","task":"Read the input.","files":["note.txt"]}),
    );
    assert!(!failed, "{result}");
    assert_eq!(result["queued"], true, "{result}");
    let id = result["id"].as_str().unwrap();
    let dir = files(&rig, "state", id);
    assert_eq!(fs::read_to_string(dir.join("note.txt")).unwrap(), CONTENT);
    assert!(!rig.log("herdr.log").contains("agent start"));
    serve_once(&rig);
    assert_eq!(rig.tickets()[0]["state"], "admitted");
    assert_eq!(
        rig.log("at-agent-start"),
        format!("Input files: {}\n", dir.display())
    );
}

#[test]
fn oversized_input_refuses_entire_call_before_creating_a_ticket_or_files() {
    let rig = rig("files-limit");
    fs::File::create(rig.dir.join("home/oversized.bin"))
        .unwrap()
        .set_len(11 * 1024 * 1024)
        .unwrap();
    let (code, refused) = run_json(
        &rig,
        &[
            "run",
            "--json",
            "--file",
            "note.txt",
            "--file",
            "oversized.bin",
            "--",
            "true",
        ],
    );
    assert_eq!(code, 2, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("larger than 10 MiB"),
        "{refused}"
    );
    assert_eq!(rig.tickets(), json!([]));
    assert!(!rig.dir.join("state/launches").exists());
}

#[test]
fn older_peer_refuses_files_without_starting_launch() {
    let rig = peer_rig("files-old-peer", true);
    let (code, refused) = run(&rig, "netcup");
    assert_eq!(code, 2, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("netcup runs an older dogsled"),
        "{refused}"
    );
    let ssh = rig.log("ssh.log");
    assert!(ssh.contains("host launch-files-put "), "{ssh}");
    assert!(!ssh.contains("host launch "), "{ssh}");
    assert!(!rig.dir.join("peer-state/launches").exists());
    assert!(!rig.log("herdr.log").contains("pane run"));
}

fn put(rig: &Rig, request: &str, envelope: &[u8]) -> Output {
    let mut child = rig
        .cmd(&[
            "host",
            "launch-files-put",
            "--request",
            request,
            "--input",
            "-",
            "--json",
        ])
        .env("DOGSLED_STATE", rig.dir.join("peer-state"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(envelope).unwrap();
    child.wait_with_output().unwrap()
}

fn envelope(id: &str, content: &str) -> Vec<u8> {
    let mut sha256 = String::new();
    for byte in Sha256::digest(content.as_bytes()) {
        write!(sha256, "{byte:02x}").unwrap();
    }
    let header = json!({"version":1,"request":id,"files":[{
        "name":"note.txt", "bytes":content.len(), "sha256":sha256
    }]});
    format!("{header}\n{content}").into_bytes()
}

#[test]
fn peer_replays_identical_envelope_and_refuses_conflicts() {
    let rig = rig("files-replay");
    let id = "request-one";
    let envelope_bytes = envelope(id, CONTENT);
    let dir = files(&rig, "peer-state", id);
    let note = dir.join("note.txt");
    let mut corrupt = envelope_bytes.clone();
    *corrupt.last_mut().unwrap() = b'!';
    assert_eq!(put(&rig, id, &corrupt).status.code(), Some(2));
    assert!(!dir.exists());
    let first = put(&rig, id, &envelope_bytes);
    assert!(first.status.success(), "{first:?}");
    let written = fs::metadata(&note).unwrap().modified().unwrap();
    let replayed = put(&rig, id, &envelope_bytes);
    assert!(replayed.status.success(), "{replayed:?}");
    assert_eq!(replayed.stdout, first.stdout);
    let conflict = put(&rig, id, &envelope(id, "different"));
    assert_eq!(conflict.status.code(), Some(2), "{conflict:?}");
    assert!(
        String::from_utf8_lossy(&conflict.stdout).contains("launch files conflict"),
        "{conflict:?}"
    );
    assert_eq!(fs::read_to_string(&note).unwrap(), CONTENT);
    assert_eq!(fs::metadata(&note).unwrap().modified().unwrap(), written);
}

fn settle_and_age(rig: &Rig, state: &str, id: &str) {
    let deadline = Instant::now() + PROCESS_DEADLINE;
    let ended = loop {
        let job = rig.state_at(state, &["job", id]);
        if let Some(ended) = job["ended_ms"].as_u64() {
            assert_eq!(job["exit"], 0, "{job}");
            if state == "peer-state" {
                let mut snapshot = rig.read("remote.json");
                snapshot["jobs"] = json!([job]);
                snapshot["sampled_ms"] = json!(now());
                rig.put("remote.json", &snapshot);
                rig.expire_cache();
                rig.ingest_peers();
            }
            break ended;
        }
        assert!(Instant::now() < deadline, "job did not end: {job}");
        std::thread::sleep(Duration::from_millis(10));
    };
    for _ in 0..2 {
        serve_once(rig);
    }
    let attempt = rig.admission(id);
    assert!(
        attempt["ordinary_release"]["acknowledgement"].is_object(),
        "{attempt}"
    );
    let accepted = attempt["ordinary_release"]["acknowledgement"]["accepted_ms"]
        .as_u64()
        .unwrap();
    fs::write(
        rig.dir.join("clock"),
        (accepted.max(ended) + RETENTION_MS + 1).to_string(),
    )
    .unwrap();
    serve_once(rig);
}

#[test]
fn launch_retention_removes_inputs_with_launch_records() {
    let rig = rig("files-local-retain");
    let (code, result) = run(&rig, "local");
    assert_eq!(code, 0, "{result}");
    let id = result["id"].as_str().unwrap();
    let dir = files(&rig, "state", id);
    assert!(dir.join("note.txt").is_file());
    assert!(rig.launch_record(id, "receipt").is_object());
    settle_and_age(&rig, "state", id);
    assert!(rig.launch_record(id, "receipt").is_null());
    assert!(!dir.exists());
}

#[test]
fn peer_run_origin_inputs_expire_with_admission() {
    let rig = peer_rig("files-origin-retain", false);
    let (code, result) = run(&rig, "netcup");
    assert_eq!(code, 0, "{result}");
    let id = result["id"].as_str().unwrap();
    let dir = files(&rig, "state", id);
    assert!(dir.join("note.txt").is_file());
    assert!(rig.has_admission(id));
    assert!(rig.launch_record(id, "receipt").is_null());
    settle_and_age(&rig, "peer-state", id);
    assert!(!rig.has_admission(id));
    assert!(!dir.exists());
}

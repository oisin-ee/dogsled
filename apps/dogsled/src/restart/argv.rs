//! The start command of a Pi that Dogsled did not launch as a child.
//!
//! A Pi session file keeps the session's name, model, provider, and thinking level, and it is
//! the session that `--session` selects. The first prompt is already in its transcript. Every
//! other start flag changes what Pi loads or allows, and the session does not keep it. Such a
//! Pi is resumed only when its start command has no flag of that kind, because a resume
//! without the flag would quietly change the session's tools, prompts, or resources.

/// Start flags with a value that the session keeps, or that select the session.
const KEPT_WITH_VALUE: [&str; 9] = [
    "--name",
    "-n",
    "--model",
    "--provider",
    "--thinking",
    "--session",
    "--session-id",
    "--session-dir",
    "--fork",
];
/// Start switches that select the session.
const KEPT_SWITCHES: [&str; 4] = ["--continue", "-c", "--resume", "-r"];

/// The start flags in `args` (Pi's arguments, without the program) that the session does not
/// keep, in order and without repeats. Words that are not flags are the first prompt and its
/// files; the transcript already holds them. A word after `--` is always prompt text.
pub(crate) fn foreign(args: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == "--" {
            break;
        }
        if word.len() < 2 || !word.starts_with('-') {
            continue;
        }
        let (flag, inline) = match word.split_once('=') {
            Some((flag, _)) if flag.starts_with("--") => (flag, true),
            _ => (word.as_str(), false),
        };
        if KEPT_WITH_VALUE.contains(&flag) {
            if !inline {
                words.next();
            }
        } else if !KEPT_SWITCHES.contains(&flag) && !found.iter().any(|seen| seen == flag) {
            found.push(flag.to_owned());
        }
    }
    found
}

/// The Pi process in a `herdr pane process-info` result, and its arguments without the
/// program. Pi names its process `pi`.
pub(crate) fn pi_arguments(info: &serde_json::Value) -> Option<Vec<String>> {
    info["foreground_processes"]
        .as_array()?
        .iter()
        .find(|process| {
            process["name"].as_str() == Some("pi")
                || process["argv"][0]
                    .as_str()
                    .is_some_and(|program| program.rsplit('/').next() == Some("pi"))
        })
        .and_then(|process| process["argv"].as_array())
        .map(|argv| {
            argv.iter()
                .skip(1)
                .filter_map(|word| word.as_str().map(str::to_owned))
                .collect()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn a_lead_start_command_has_only_flags_the_session_keeps() {
        let none: [String; 0] = [];
        let args = words("--name tidy-docs --model tier/plan-claude --thinking xhigh");
        assert_eq!(foreign(&args), none);
        let args = words("-n x --provider p --model=m:high --session /s.jsonl -c @task.md go on");
        assert_eq!(foreign(&args), none);
    }

    #[test]
    fn flags_the_session_does_not_keep_are_named_once() {
        let args = words(
            "--name a --tools read,bash --append-system-prompt p.md --tools=read -e x.ts -- --mode rpc",
        );
        assert_eq!(
            foreign(&args),
            ["--tools", "--append-system-prompt", "-e"].map(str::to_owned)
        );
    }

    #[test]
    fn the_pi_process_is_found_among_the_foreground_processes() {
        let info = serde_json::json!({"foreground_processes": [
            {"name": "dogsled", "argv": ["/bin/dogsled", "board"]},
            {"name": "pi", "argv": ["pi", "--name", "a"]},
        ]});
        assert_eq!(pi_arguments(&info), Some(words("--name a")));
        let info = serde_json::json!({"foreground_processes": [
            {"name": "node", "argv": ["/usr/local/bin/pi", "--thinking", "low"]},
        ]});
        assert_eq!(pi_arguments(&info), Some(words("--thinking low")));
        assert_eq!(
            pi_arguments(&serde_json::json!({"foreground_processes": []})),
            None
        );
    }
}

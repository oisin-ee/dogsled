#!/usr/bin/env python3
"""Check GitHub's proposed merge in a dedicated Dogsled job, then land the PR."""

import argparse
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys

REPO = "oisin-ee/dogsled"
MOON = ("proto", "run", "moon", "--")


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def run(*args):
    print("+", *args, flush=True)
    subprocess.run(args, check=True)


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def pull(number, expected):
    pr = json.loads(output("gh", "pr", "view", number, "--repo", REPO, "--json",
                           "state,isDraft,isCrossRepository,baseRefName,headRefName,headRefOid,reviewDecision"))
    require(pr["state"] == "OPEN" and not pr["isCrossRepository"] and pr["baseRefName"] == "main",
            "Expected an open same-repository PR targeting main.")
    require(not pr["headRefName"].startswith("release-please--"), "Use the release gate for a release PR.")
    require(pr["headRefOid"] == expected, "PR head changed; inspect the new revision.")
    require(pr["reviewDecision"] != "CHANGES_REQUESTED", "Address the requested changes first.")
    return pr


def clean():
    require(not output("git", "status", "--porcelain"), "Landing checkout is dirty; preserving it.")


def changed(base, commit):
    names = subprocess.check_output(["git", "diff", "--name-only", "--no-renames", "-z", base, commit])
    return [Path(name.decode()) for name in names.split(b"\0") if name]


def checks(base, commit, tests):
    run("git", "diff", "--check", base, commit)
    paths = changed(base, commit)
    if any(path.suffix != ".md" for path in paths):
        targets = [":lint", ":clippy-wasm", "web:clippy", "workspace:typecheck", "brand:check"]
        # Compile native shells only for edits to that shell, not a platform matrix.
        if any(path.is_relative_to("apps/ios") and path.suffix != ".md" for path in paths):
            require(platform.system() == "Darwin", "iOS changes need a macOS landing job.")
            targets.append("ios:build")
        if any(path.is_relative_to("apps/android") and path.suffix != ".md" for path in paths):
            targets.append("android:check")
        run(*MOON, "run", *targets, "--affected", "remote", "--base", base, "--head", commit, "--concurrency", "1")
    if tests:
        projects = json.loads(output(*MOON, "query", "projects"))["projects"]
        grouped = {}
        for test in tests:
            path = Path(test)
            require(path.is_file() and not path.is_symlink() and path.name.endswith(".test.ts")
                    and not path.is_absolute() and ".." not in path.parts,
                    f"Expected a repository-relative .test.ts file: {test}")
            run("git", "ls-files", "--error-unmatch", "--", test)
            owner = max((p for p in projects if path.is_relative_to(p["source"])),
                        key=lambda p: len(Path(p["source"]).parts))
            if owner["id"] == "workspace":
                require(path.parent == Path("packages/pi-dogsled/pi"), f"No test runner for {test}")
            grouped.setdefault(owner["id"], []).append(str(path.relative_to(owner["source"])))
        for project, files in grouped.items():
            if project == "workspace":
                run(*MOON, "run", "pi-todo:generate")
                run("proto", "run", "node", "--", "--test", *files)
            else:
                require(project.startswith("pi-") or project == "brand", f"No Vitest task for {project}")
                run(*MOON, "run", f"{project}:test", "--", *files)
    clean()
    require(output("git", "rev-parse", "HEAD") == commit, "A check changed the checkout revision.")


def land(args):
    require(re.fullmatch(r"[1-9][0-9]*", args.pr) and re.fullmatch(r"[0-9a-f]{40}", args.head),
            "Supply a PR number and its full head SHA.")
    require(os.environ.get("DOGSLED_STATE") and not os.environ.get("GITHUB_ACTIONS"),
            "Run the landing command as a Dogsled machine-host job.")
    require(Path.cwd() == Path(output("git", "rev-parse", "--show-toplevel")), "Run from the checkout root.")
    branch = output("git", "branch", "--show-current")
    require(branch.startswith(f"land/pr-{args.pr}-") and
            output("git", "rev-parse", "--git-dir") != output("git", "rev-parse", "--git-common-dir"),
            "Use a fresh Dogsled job worktree named land/pr-N-ATTEMPT, based on origin/main.")
    require(output("git", "remote", "get-url", "origin").removesuffix(".git") in {
        f"https://github.com/{REPO}", f"git@github.com:{REPO}", f"ssh://git@github.com/{REPO}"
    }, "Unexpected origin repository.")
    clean()
    require(pull(args.pr, args.head)["headRefName"] != branch, "Do not use the PR branch as the job worktree.")
    run("git", "fetch", "--no-tags", "origin", f"refs/pull/{args.pr}/merge")
    commit, base, head = output("git", "rev-list", "--parents", "-n1", "FETCH_HEAD").split()
    require(head == args.head and base == output("git", "rev-parse", "HEAD"),
            "The job base or PR head is stale. Start a fresh landing job.")
    run("git", "switch", "--no-overwrite-ignore", "--detach", commit)
    try:
        checks(base, commit, args.test)
        tree = output("git", "rev-parse", "HEAD^{tree}")
        print(f"Checked PR #{args.pr}: base={base} head={head} tree={tree}", flush=True)
        pr = pull(args.pr, head)
        if pr["isDraft"]:
            run("gh", "pr", "ready", args.pr, "--repo", REPO)
        require(output("git", "ls-remote", "origin", "refs/heads/main").split()[0] == base,
                "main advanced during checks. The PR was not merged.")
        run("gh", "pr", "merge", args.pr, "--repo", REPO, "--squash", "--match-head-commit", head)
        result = json.loads(output("gh", "pr", "view", args.pr, "--repo", REPO, "--json", "state,mergeCommit"))
        require(result["state"] == "MERGED", "GitHub did not merge the PR.")
        merged = result["mergeCommit"]["oid"]
        run("git", "fetch", "--no-tags", "origin", "refs/heads/main")
        run("git", "merge-base", "--is-ancestor", merged, "FETCH_HEAD")
        # GitHub conditions a squash on the head, not the base. Never report
        # the checked candidate as proof for a different integrated tree.
        require(output("git", "rev-parse", f"{merged}^{{tree}}") == tree,
                f"PR merged at {merged}, but main advanced in the merge window. This tree is NOT verified.")
        print(f"Landed #{args.pr}: head={head} main={merged}", flush=True)
    finally:
        clean()
        run("git", "switch", "--no-overwrite-ignore", branch)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pr")
    parser.add_argument("head")
    parser.add_argument("--test", action="append", default=[], metavar="FILE", help="focused Pi or brand test file")
    try:
        land(parser.parse_args())
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)

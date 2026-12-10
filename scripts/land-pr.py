#!/usr/bin/env python3
"""Check the PR integrated with main in a dedicated Dogsled job, then land it."""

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


def owner_of(path, projects):
    return max((p for p in projects if path.is_relative_to(p["source"])),
               key=lambda p: len(Path(p["source"]).parts))


def targets_for(paths, projects):
    # The workspace owns both the CLI and the Pi shim. A workspace script or
    # guide must not schedule either build. Moon owns each project's task DAG.
    targets = set()
    for path in paths:
        if path.suffix == ".py" and path.is_file():
            compile(path.read_bytes(), str(path), "exec")
        if path.suffix == ".md":
            continue
        owner = owner_of(path, projects)["id"]
        if owner == "workspace":
            if path.is_relative_to("apps/dogsled"):
                targets.add("workspace:lint")
            if path.is_relative_to("packages/pi-dogsled/pi") or path == Path("tsconfig.json"):
                targets.add("workspace:typecheck")
            if str(path) in {"Cargo.toml", "Cargo.lock", "clippy.toml", "crates/clippy.toml", "rust-toolchain.toml"} or path.is_relative_to(".cargo"):
                targets.add("workspace:lint")
                targets.update(p["id"] + ":lint" for p in projects if p["language"] == "rust")
            if str(path) in {"package.json", "packages/pi-dogsled/package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml", "tsconfig.base.json", "packages/.oxlintrc.json", "oxlint.config.ts"}:
                targets.add("workspace:typecheck")
                targets.update(p["id"] + ":lint" for p in projects if p["language"] == "typescript")
        elif owner == "android":
            targets.add("android:check")
        elif owner == "ios":
            require(platform.system() == "Darwin", "iOS changes need a macOS landing job.")
            targets.update({"ios:lint", "ios:build"})
        else:
            targets.add(f"{owner}:clippy" if owner == "web" else f"{owner}:lint")
            if owner.endswith("-wasm"):
                targets.add(f"{owner}:clippy-wasm")
            if owner == "brand":
                targets.add("brand:check")
    return sorted(targets)


def checks(base, commit, tests):
    run("git", "diff", "--check", base, commit)
    projects = json.loads(output(*MOON, "query", "projects"))["projects"]
    paths = changed(base, commit)
    targets = targets_for(paths, projects)
    if targets:
        run(*MOON, "run", *targets, "--concurrency", "1")
    else:
        print("No application compile or lint target for the changed paths.", flush=True)
    if tests:
        grouped = {}
        for test in tests:
            path = Path(test)
            require(path.is_file() and not path.is_symlink() and path.name.endswith(".test.ts")
                    and not path.is_absolute() and ".." not in path.parts,
                    f"Expected a repository-relative .test.ts file: {test}")
            run("git", "ls-files", "--error-unmatch", "--", test)
            owner = owner_of(path, projects)
            if owner["id"] == "workspace":
                require(path.parent == Path("packages/pi-dogsled/pi"), f"No test runner for {test}")
            grouped.setdefault(owner["id"], []).append(str(path.relative_to(owner["source"])))
        for project, files in grouped.items():
            if project == "workspace":
                run(*MOON, "run", "pi-todo:generate")
                run("proto", "run", "node", "--", "--test", *files)
            else:
                require(project.startswith("pi-") or project == "brand", f"No Vitest task for {project}")
                run(*MOON, "run", f"{project}:test", "--output-style", "stream", "--", *files)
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
    # Admission can take time. Pin live main when this job starts, without
    # moving the branch Dogsled created or discarding any local commit.
    run("git", "fetch", "--no-tags", "origin", "refs/heads/main")
    base = output("git", "rev-parse", "FETCH_HEAD")
    run("git", "merge-base", "--is-ancestor", "HEAD", base)
    run("git", "diff", "--quiet", "HEAD", base, "--", "scripts/land-pr.py")
    run("git", "fetch", "--no-tags", "origin", f"refs/pull/{args.pr}/head")
    head = output("git", "rev-parse", "FETCH_HEAD")
    require(head == args.head, "The PR head changed. Inspect the new revision.")
    # The synthetic merge ref can lag a push. Integrate the exact published
    # inputs instead. A merge conflict aborts before any build or PR change.
    tree = output("git", "merge-tree", "--write-tree", "--no-messages", base, head)
    commit = output("git", "commit-tree", tree, "-p", base, "-p", head, "-m", f"Check PR #{args.pr}")
    run("git", "switch", "--no-overwrite-ignore", "--detach", commit)
    try:
        checks(base, commit, args.test)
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

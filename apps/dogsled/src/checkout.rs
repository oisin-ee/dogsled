//! Repository identity and home-relative checkout provisioning.

use crate::diagnostic::{Cause, Context, Diagnostic, Operation};
use crate::error::{Error, Result};
use crate::hosts::{Fleet, Host};
use crate::prepare;
use crate::shell::Shell;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Repository {
    pub path: String,
    pub origin: String,
    /// Where a peer host keeps this repository, relative to its home: see `peer_relative`.
    pub relative: String,
    pub working_root: String,
}

/// Validate a GitHub slug before any repository or transport effect.
pub fn slug_origin(slug: &str) -> Result<String> {
    let valid_part = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    };
    if !matches!(slug.split_once('/'), Some((owner, name)) if valid_part(owner) && valid_part(name))
    {
        return Err(Error::Invalid(
            "repository must be a GitHub slug owner/name".into(),
        ));
    }
    Ok(format!("git@github.com:{slug}.git"))
}

fn matching(
    shell: &dyn Shell,
    home: &str,
    path: &Path,
    origin: &str,
) -> Result<Option<Repository>> {
    // Linked worktrees and repositories without origins are not candidates.
    if !path.join(".git").is_dir() {
        return Ok(None);
    }
    let url = shell.run(
        "git",
        &[
            "-C".into(),
            path.display().to_string(),
            "remote".into(),
            "get-url".into(),
            "origin".into(),
        ],
    )?;
    if !url.ok() || !crate::repos::same_origin(url.stdout.trim(), origin) {
        return Ok(None);
    }
    let found = discover(shell, &path.display().to_string(), home, true)
        .map_err(|_| Error::Invalid("repository checkout discovery failed".into()))?;
    Ok(found.filter(|repo| std::fs::canonicalize(&repo.path).ok() == path.canonicalize().ok()))
}

/// Resolve a main checkout without changing any existing checkout.
pub fn resolve(
    shell: &dyn Shell,
    ledger: &crate::ledger::Ledger,
    home: &str,
    origin: &str,
) -> Result<(Repository, bool)> {
    let repository =
        identity(origin).ok_or_else(|| Error::Invalid("invalid repository origin".into()))?;
    let (_, slug) = repository
        .split_once('/')
        .ok_or_else(|| Error::Invalid("invalid repository identity".into()))?;
    let (owner, name) = slug
        .rsplit_once('/')
        .ok_or_else(|| Error::Invalid("invalid repository identity".into()))?;
    let dev = Path::new(home).join("dev");
    // Keep the existing lock shared with leads across destination choice and clone.
    ledger.with_lock("lead-checkout", || {
        std::fs::create_dir_all(&dev)?;
        let mut paths = std::fs::read_dir(&dev)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();
        for path in paths {
            if let Some(repo) = matching(shell, home, &path, origin)? {
                return Ok((repo, false));
            }
        }
        let preferred = dev.join(name);
        let path = if preferred.try_exists()? || preferred.symlink_metadata().is_ok() {
            dev.join(format!("{owner}-{name}"))
        } else {
            preferred
        };
        if path.try_exists()? || path.symlink_metadata().is_ok() {
            return Err(Error::Invalid(
                "repository clone destination is already occupied".into(),
            ));
        }
        let cloned = shell.run_setup(
            "git",
            &["clone".into(), origin.into(), path.display().to_string()],
        )?;
        if !cloned.ok() {
            // Git stderr can contain credentials. Never return it to callers.
            return Err(Error::Invalid("repository clone failed".into()));
        }
        let repo = matching(shell, home, &path, origin)?.ok_or_else(|| {
            Error::Invalid("cloned checkout does not match its repository".into())
        })?;
        Ok((repo, true))
    })
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Opened {
    pub repository: String,
    pub host: String,
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub dirty: usize,
    pub cloned: bool,
}

pub fn open(
    shell: &dyn Shell,
    ledger: &crate::ledger::Ledger,
    home: &str,
    host_label: &str,
    slug: &str,
) -> Result<Opened> {
    let origin = slug_origin(slug)?;
    let repository =
        identity(&origin).ok_or_else(|| Error::Invalid("invalid repository origin".into()))?;
    let (repo, cloned) = resolve(shell, ledger, home, &origin)?;
    let read = |args: &[&str]| {
        let mut argv = vec!["--no-optional-locks".into(), "-C".into(), repo.path.clone()];
        argv.extend(args.iter().map(|arg| (*arg).into()));
        shell.run("git", &argv)
    };
    let branch = read(&["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    let head = read(&["rev-parse", "--verify", "HEAD"])?;
    let status = read(&["status", "--porcelain"])?;
    if !status.ok() {
        return Err(Error::Invalid("repository status failed".into()));
    }
    Ok(Opened {
        repository,
        host: host_label.into(),
        path: repo.path,
        branch: branch.ok().then(|| branch.stdout.trim().to_owned()),
        head: head.ok().then(|| head.stdout.trim().to_owned()),
        dirty: status.stdout.lines().count(),
        cloned,
    })
}

pub fn discover(
    shell: &dyn Shell,
    cwd: &str,
    home: &str,
    required: bool,
) -> Result<Option<Repository>> {
    let check = shell.run(
        "git",
        &[
            "-C".into(),
            cwd.into(),
            "rev-parse".into(),
            "--is-inside-work-tree".into(),
        ],
    )?;
    if !check.ok() {
        if required {
            return Err(Error::Invalid(format!(
                "not a repository: {cwd}: {}",
                check.stderr.trim()
            )));
        }
        return Ok(None);
    }
    let path = prepare::main_checkout(shell, cwd)?;
    let origin = shell
        .run_ok(
            "git",
            &[
                "-C".into(),
                path.display().to_string(),
                "remote".into(),
                "get-url".into(),
                "origin".into(),
            ],
        )?
        .stdout
        .trim()
        .to_owned();
    if origin.is_empty() {
        return Err(Error::Invalid("repository origin is empty".into()));
    }
    let home = Path::new(home)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(home));
    let relative = peer_relative(
        &origin,
        &path
            .strip_prefix(home)
            .unwrap_or(&path)
            .display()
            .to_string(),
    );
    let working_root = shell
        .run_ok(
            "git",
            &[
                "-C".into(),
                cwd.into(),
                "rev-parse".into(),
                "--show-toplevel".into(),
            ],
        )?
        .stdout
        .trim()
        .to_owned();
    Ok(Some(Repository {
        path: path.display().to_string(),
        origin,
        relative,
        working_root,
    }))
}

pub fn ensure(
    fleet: &Fleet,
    host: &Host,
    repo: &Repository,
    request: &crate::work::Request,
) -> Result<String> {
    let validity = crate::work::request_validity(fleet.ledger, request)?;
    crate::jobs::check_validity(fleet.ledger, validity.as_ref())?;
    let validity =
        validity.ok_or_else(|| Error::Invalid("request validity is unprovable".into()))?;
    if host.is_local() {
        return local(
            fleet.shell,
            &fleet.home,
            &host.label,
            &repo.path,
            &repo.origin,
            fleet.ledger,
            Some((&request.id, validity)),
        );
    }
    fleet.remote_setup(
        host,
        &[
            "checkout".into(),
            "--request-validity".into(),
            crate::jobs::REQUEST_VALIDITY_PROTOCOL_VERSION.to_string(),
            "--request-id".into(),
            request.id.clone(),
            "--request-created-ms".into(),
            validity.created_ms.to_string(),
            "--path".into(),
            repo.relative.clone(),
            "--origin".into(),
            repo.origin.clone(),
            "--host-label".into(),
            host.label.clone(),
        ],
    )
}

/// The protocol of `host repo-open`. A peer without it cannot open a repository for a caller.
pub const OPEN_VERSION: u32 = 1;

/// Where a peer host keeps a repository, relative to its home. A repository with a remote
/// identity lives at the standard `dev/<name>`, so the caller's own layout never decides
/// it. A repository without one keeps `fallback`, its path relative to the caller's home.
pub fn peer_relative(origin: &str, fallback: &str) -> String {
    parts(origin)
        .and_then(|(_, path)| {
            let name = path.rsplit('/').next()?;
            let plain = !name.is_empty()
                && name != "."
                && name != ".."
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
            plain.then(|| format!("dev/{name}"))
        })
        .unwrap_or_else(|| fallback.to_owned())
}

/// Host and repository path that a git remote URL names. The ssh, scp-like, and
/// https spellings of one repository give the same identity. A local path has none.
fn parts(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let (authority, path) = if let Some((scheme, rest)) = url.split_once("://") {
        if !matches!(
            scheme,
            "https" | "http" | "ssh" | "git" | "git+ssh" | "ssh+git"
        ) {
            return None;
        }
        rest.split_once('/')?
    } else {
        // scp-like `[user@]host:path`. Git treats a slash before the colon as a local path.
        let (authority, path) = url.split_once(':')?;
        if authority.contains('/') {
            return None;
        }
        (authority, path)
    };
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = host.split_once(':').map_or(host, |(h, _)| h);
    let path = path.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some((host.to_ascii_lowercase(), path.to_owned()))
}

/// Canonical `host/path` identity of a remote URL: host lowercased, path case kept, no `.git`.
/// Matches `repositoryIdentity` in `packages/pi-dogsled/pi/unit-protocol.ts`; both read
/// `apps/dogsled/tests/fixtures/repository-identity.json`.
pub fn identity(url: &str) -> Option<String> {
    parts(url).map(|(host, path)| format!("{host}/{path}"))
}

/// Whether two origin URLs name the same repository. URLs without a host and
/// repository path must match exactly.
fn same_repository(a: &str, b: &str) -> bool {
    match (parts(a), parts(b)) {
        (Some(a), Some(b)) => a == b,
        _ => a.trim() == b.trim(),
    }
}

pub fn local(
    shell: &dyn Shell,
    home: &str,
    host: &str,
    path: &str,
    origin: &str,
    ledger: &crate::ledger::Ledger,
    authority: Option<(&str, crate::jobs::Validity)>,
) -> Result<String> {
    let (id, validity) = authority.ok_or_else(|| {
        Error::Invalid(
            "request validity is unprovable; provisioning requires its original request".into(),
        )
        .because(Cause::ValidityUnprovable)
    })?;
    crate::jobs::receive_request_validity(ledger, id, Some(validity))?;
    let check = || {
        crate::jobs::match_request_validity(
            crate::jobs::request_validity(ledger, id)?,
            Some(validity),
        )?;
        crate::jobs::check_validity(ledger, Some(&validity))
    };
    check()?;
    let path = Path::new(home).join(path);
    let display = path.display().to_string();
    if path.exists() {
        let actual = shell.run(
            "git",
            &[
                "-C".into(),
                display.clone(),
                "remote".into(),
                "get-url".into(),
                "origin".into(),
            ],
        )?;
        let root = shell.run(
            "git",
            &[
                "-C".into(),
                display.clone(),
                "rev-parse".into(),
                "--show-toplevel".into(),
            ],
        )?;
        let same_root = root.ok()
            && Path::new(root.stdout.trim()).canonicalize().ok() == path.canonicalize().ok();
        if !actual.ok() || !same_repository(actual.stdout.trim(), origin) || !same_root {
            return Err(
                Error::Invalid(format!("{host}: checkout identity mismatch")).with_diagnostic(
                    Diagnostic::new(
                        Operation::Checkout,
                        Cause::CheckoutIdentityMismatch,
                        Context::new(None, None, Some(&display)),
                    ),
                ),
            );
        }
    } else {
        check()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let cloned = shell
            .run_setup(
                "git",
                &["clone".into(), "--".into(), origin.into(), display.clone()],
            )
            .map_err(|error| {
                error.with_diagnostic(Diagnostic::new(
                    Operation::Checkout,
                    Cause::CloneFailed,
                    Context::new(None, None, Some(&display)),
                ))
            })?;
        if !cloned.ok() {
            return Err(Error::Refused {
                code: crate::error::Refusal::CloneFailed,
                detail: format!("{host}: the peer could not clone the repository"),
            }
            .with_diagnostic(Diagnostic::new(
                Operation::Checkout,
                Cause::CloneFailed,
                Context::new(None, None, Some(&display)),
            )));
        }
        check()?;
        trust_new_checkout(shell, &path).map_err(|error| {
            error.with_diagnostic(Diagnostic::new(
                Operation::Checkout,
                Cause::SetupFailed,
                Context::new(None, None, Some(&display)),
            ))
        })?;
    }
    Ok(display)
}

/// Only the new checkout may acquire trust. Never trust ancestors or all configs.
fn trust_new_checkout(shell: &dyn Shell, path: &Path) -> Result<()> {
    let args = [
        "-C".into(),
        path.display().to_string(),
        "config".into(),
        "ls".into(),
        "--json".into(),
    ];
    let checked = shell.run_setup("mise", &args)?;
    if checked.ok() {
        return Ok(());
    }
    if !checked.stderr.to_lowercase().contains("trust") {
        return Err(Error::Invalid("new checkout setup failed".into()));
    }
    let config = [
        "mise.toml",
        ".mise.toml",
        ".config/mise.toml",
        ".config/mise/config.toml",
    ]
    .into_iter()
    .map(|p| path.join(p))
    .find(|p| p.is_file())
    .ok_or_else(|| Error::Invalid("untrusted config outside new checkout".into()))?;
    shell.run_setup_ok("mise", &["trust".into(), config.display().to_string()])?;
    shell.run_setup_ok("mise", &args)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{identity, peer_relative, same_repository};

    #[test]
    fn a_peer_keeps_an_identified_repository_at_the_standard_path() {
        for origin in [
            "git@github.com:owner/repo.git",
            "https://github.com/owner/repo",
            "ssh://git@gitlab.example/group/sub/repo.git",
        ] {
            assert_eq!(
                peer_relative(origin, "work/elsewhere"),
                "dev/repo",
                "{origin}"
            );
        }
        // No remote identity, or a name that is not one plain path component: the caller's
        // own path relative to home stays.
        for origin in [
            "/srv/git/repo.git",
            "file:///srv/git/repo.git",
            "https://github.com/owner/..",
            "https://github.com/owner/re po.git",
        ] {
            assert_eq!(
                peer_relative(origin, "work/else where"),
                "work/else where",
                "{origin}"
            );
        }
    }

    #[test]
    fn identity_matches_the_shared_fixture() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../tests/fixtures/repository-identity.json"))
                .unwrap();
        assert_eq!(cases.len(), 15);
        for case in cases {
            let origin = case["origin"].as_str().unwrap();
            assert_eq!(
                identity(origin).as_deref(),
                case["identity"].as_str(),
                "{origin:?}"
            );
        }
    }

    #[test]
    fn ssh_and_https_spellings_name_one_repository() {
        let https = "https://github.com/oisin-ee/rondo.git";
        for other in [
            "git@github.com:oisin-ee/rondo.git",
            "git@github.com:oisin-ee/rondo",
            "ssh://git@github.com/oisin-ee/rondo.git",
            "ssh://git@github.com:22/oisin-ee/rondo.git/",
            "https://user@GitHub.com/oisin-ee/rondo",
            "github.com:oisin-ee/rondo.git",
        ] {
            assert!(same_repository(https, other), "{other}");
        }
    }

    #[test]
    fn different_repositories_and_local_paths_stay_distinct() {
        let https = "https://github.com/oisin-ee/rondo.git";
        for other in [
            "git@github.com:oisin-ee/dogsled.git",
            "git@github.com:someone/rondo.git",
            "git@gitlab.com:oisin-ee/rondo.git",
            "/srv/git/oisin-ee/rondo.git",
            "file:///github.com/oisin-ee/rondo.git",
        ] {
            assert!(!same_repository(https, other), "{other}");
        }
        assert!(same_repository("/srv/git/rondo.git", "/srv/git/rondo.git"));
        assert!(!same_repository("/srv/git/rondo.git", "/srv/git/rondo"));
    }
}

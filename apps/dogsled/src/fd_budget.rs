//! One descriptor budget for the listeners. Leave room for files, SQLite, and child I/O.

use nix::sys::resource::{Resource::RLIMIT_NOFILE, getrlimit, rlim_t, setrlimit};
use std::io;

const RESERVED: usize = 32;

#[derive(Debug, Clone, Copy)]
pub(crate) struct FdBudget {
    pub observation: usize,
    pub refusals: usize,
    pub producer: usize,
    pub portal: usize,
    pub gateway: usize,
}

impl FdBudget {
    pub(crate) fn raise() -> io::Result<Self> {
        let (soft, hard) = getrlimit(RLIMIT_NOFILE)?;
        #[cfg(not(target_os = "macos"))]
        let hard_for_process = hard;
        #[cfg(target_os = "macos")]
        let hard_for_process = hard.min(platform_ceiling()?);
        let effective = if hard_for_process > soft {
            match setrlimit(RLIMIT_NOFILE, hard_for_process, hard) {
                Ok(()) => hard_for_process,
                Err(error) => {
                    eprintln!("dogsled: cannot raise the open file limit: {error}");
                    soft
                }
            }
        } else {
            soft.min(hard_for_process)
        };
        Ok(Self::for_limit(effective))
    }

    pub(crate) fn current() -> io::Result<Self> {
        let (soft, _) = getrlimit(RLIMIT_NOFILE)?;
        Ok(Self::for_limit(soft))
    }

    fn for_limit(soft: rlim_t) -> Self {
        let soft = usize::try_from(soft).unwrap_or(usize::MAX);
        // After the fixed reserve, leave half for work that opens files or makes outbound
        // connections, including producer requests that call the observation socket.
        let share = soft.saturating_sub(RESERVED) / 8;
        let observation = share.min(72);
        let refusals = (observation / 8).min(8);
        Self {
            observation: observation - refusals,
            refusals,
            producer: share.min(128),
            portal: share.min(128),
            gateway: share.min(128),
        }
    }
}

#[cfg(target_os = "macos")]
fn platform_ceiling() -> io::Result<rlim_t> {
    // The Darwin kernel enforces this ceiling even if the hard resource limit is unlimited.
    let output = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "kern.maxfilesperproc"])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("cannot read kern.maxfilesperproc"));
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_fd_budget_reserves_headroom_and_caps_each_listener() {
        for soft in (0..4096).chain([rlim_t::MAX]) {
            let caps = FdBudget::for_limit(soft);
            let total =
                caps.observation + caps.refusals + caps.producer + caps.portal + caps.gateway;
            assert!(
                total
                    <= usize::try_from(soft)
                        .unwrap_or(usize::MAX)
                        .saturating_sub(RESERVED)
                        / 2
            );
            if soft >= 64 {
                assert!(caps.observation > 0);
                assert!(caps.producer > 0);
                assert!(caps.portal > 0);
                assert!(caps.gateway > 0);
            }
        }
        let caps = FdBudget::for_limit(4096);
        assert_eq!(
            (caps.observation, caps.refusals, caps.producer),
            (64, 8, 128)
        );
    }
}

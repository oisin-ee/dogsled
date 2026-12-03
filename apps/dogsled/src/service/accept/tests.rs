use super::*;
use crate::fd_budget::FdBudget;
use crate::ledger::Ledger;
use crate::service::LaneDiagnostics;
use crate::test_support::WAIT_DEADLINE;
use nix::sys::resource::{Resource::RLIMIT_NOFILE, getrlimit, setrlimit};

#[test]
fn service_fd_accept_recovers_after_emfile() {
    // Resource limits affect the entire process. Only this test's child lowers them.
    const CHILD: &str = "DOGSLED_FD_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "service::accept::tests::service_fd_accept_recovers_after_emfile",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}
{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    }

    let (_, hard) = getrlimit(RLIMIT_NOFILE).unwrap();
    let hard = hard.min(128);
    let soft = hard.min(64);
    setrlimit(RLIMIT_NOFILE, soft, hard).unwrap();
    let _budget = FdBudget::raise().unwrap();
    assert_eq!(getrlimit(RLIMIT_NOFILE).unwrap(), (hard, hard));
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(recover());
}

async fn recover() {
    let ledger = Ledger::temporary();
    std::fs::create_dir_all(&ledger.dir).unwrap();
    let path = crate::observation::socket_path(&ledger.dir, "accept.sock").unwrap();
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let _client = std::os::unix::net::UnixStream::connect(&path).unwrap();
    let meter = Meter::new("observation", 2, None);
    let mut accept = Acceptor::new(meter.clone());
    let mut files = Vec::new();
    loop {
        match std::fs::File::open("/dev/null") {
            Ok(file) => files.push(file),
            Err(error) => {
                assert_eq!(error.raw_os_error(), Some(nix::libc::EMFILE));
                break;
            }
        }
    }

    let accepted = accept.accept(|| listener.accept());
    tokio::pin!(accepted);
    tokio::time::timeout(WAIT_DEADLINE, async {
        while !meter.counts().failing {
            assert!(futures_util::poll!(&mut accepted).is_pending());
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();

    files.clear();
    // When accept(2) has no descriptor for a pending connection, Linux leaves the
    // connection queued, but XNU closes it (bsd/kern/uipc_syscalls.c, rdar://8554930).
    // A new client gives both kernels a connection to accept after recovery.
    let _retry = std::os::unix::net::UnixStream::connect(&path).unwrap();
    let mut diagnostics = LaneDiagnostics::default();
    diagnostics.socket(&ledger, &meter);
    let failing = crate::store::read(&ledger, crate::tables::failing_lanes).unwrap();
    assert_eq!(failing.len(), 1);
    assert_eq!(failing[0].lane, "observation");
    assert!(failing[0].error.as_ref().unwrap().contains("accept failed"));
    let (_socket, active) = tokio::time::timeout(WAIT_DEADLINE, accepted).await.unwrap();
    assert_eq!(meter.counts().active, 1);
    assert!(meter.counts().errors > 0);
    diagnostics.socket(&ledger, &meter);
    let failing = crate::store::read(&ledger, crate::tables::failing_lanes).unwrap();
    assert_eq!(failing.len(), 0, "{failing:?}");
    drop(active);
    assert_eq!(meter.counts().active, 0);
}

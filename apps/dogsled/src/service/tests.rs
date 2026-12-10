use super::{Lane, LaneDiagnostics, following};
use crate::error::Error;
use crate::ledger::Ledger;
use std::os::unix::net::UnixDatagram;

#[test]
fn lane_passes_wake_observation_only_when_published_failures_change() {
    let ledger = Ledger::temporary();
    std::fs::create_dir_all(&ledger.dir).unwrap();
    let socket = UnixDatagram::bind(ledger.dir.join("observation-wake.sock")).unwrap();
    socket.set_nonblocking(true).unwrap();
    let wakes = || std::iter::from_fn(|| socket.recv(&mut [0; 16]).ok()).count();
    let passes = || -> i64 {
        crate::store::read(&ledger, |tx| {
            Ok(tx.query_row(
                "SELECT last_ms FROM service_lanes WHERE lane = 'handoff'",
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap()
    };
    let mut diagnostics = LaneDiagnostics::default();
    let mut pass = |result| diagnostics.action(&ledger, Lane::Handoff, result);
    let failure = || Err(Error::Invalid("handoff failed".into()));

    pass(Ok(()));
    let first = passes();
    std::thread::sleep(std::time::Duration::from_millis(2));
    pass(Ok(()));
    assert!(passes() > first, "a healthy pass is still recorded");
    assert_eq!(wakes(), 0, "observation publishes no healthy lane");
    // Observation publishes each failing pass, and the recovery that removes it.
    for _ in 0..2 {
        pass(failure());
        assert_eq!(wakes(), 1);
    }
    pass(Ok(()));
    assert_eq!(wakes(), 1);
    pass(Ok(()));
    assert_eq!(wakes(), 0);
    std::fs::remove_dir_all(&ledger.dir).unwrap();
}

#[test]
fn an_overrun_pass_skips_the_missed_intervals() {
    let start = std::time::Instant::now();
    let second = std::time::Duration::from_secs;
    assert_eq!(
        following(start, second(10), start + second(3)),
        start + second(10)
    );
    assert_eq!(
        following(start, second(10), start + second(35)),
        start + second(40)
    );
    assert_eq!(
        following(start, second(10), start + second(40)),
        start + second(50)
    );
}

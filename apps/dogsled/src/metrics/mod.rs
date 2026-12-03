//! Host-local derived metrics and their shared report boundary.
mod harvest;
mod index;
pub(crate) mod report;
mod store;

#[cfg(test)]
mod tests;

use dogsled_contract::metrics::{MetricsReport, RunGroup, ToolGroup, Window};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::ledger::Ledger;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Options {
    pub window: Window,
    pub group: ToolGroup,
    pub run_group: RunGroup,
    pub tool: Option<String>,
}

impl Options {
    pub(crate) fn parse(
        window: &str,
        group: &str,
        run_group: &str,
        tool: Option<&str>,
    ) -> Result<Self> {
        Ok(serde_json::from_value(
            serde_json::json!({"window":window,"group":group,"run_group":run_group,"tool":tool}),
        )?)
    }
}

pub(crate) fn lane(
    ledger: &Ledger,
    home: &str,
    published: &crate::observation::Published,
) -> Result<()> {
    let reports: Vec<crate::hosts::HostReport> =
        crate::observation::read::view(published, "hosts")?;
    pass(ledger, home, &reports)
}

fn pass(ledger: &Ledger, home: &str, reports: &[crate::hosts::HostReport]) -> Result<()> {
    let source = harvest::Source::read(ledger)?;
    let mut connection = store::open(ledger)?;
    let now = crate::ledger::now_ms();
    index::pass(
        &mut connection,
        ledger,
        home,
        &source.bindings(reports),
        now,
    )?;
    source.write(
        &mut connection,
        &crate::shell::System {
            budget: ledger.budget,
        },
    )?;
    store::retain(&mut connection, now)?;
    store::write(&mut connection, |tx| {
        for host in reports {
            for name in [&host.host.label, &host.host.id] {
                tx.execute(
                    "INSERT INTO fleet_names(name,seen_ms) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET seen_ms=excluded.seen_ms",
                    rusqlite::params![name, crate::rows::integer(now)?],
                )?;
            }
        }
        tx.execute("INSERT INTO index_state(id,indexed_ms) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET indexed_ms=excluded.indexed_ms", [crate::rows::integer(crate::ledger::now_ms())?])?;
        Ok(())
    })
}

pub(crate) fn local(ledger: &Ledger, options: &Options) -> Result<MetricsReport> {
    report::local(&mut store::open(ledger)?, options, crate::ledger::now_ms())
}

pub(crate) fn errors(ledger: &Ledger, window: Window, tool: &str) -> Result<report::ToolErrors> {
    report::errors(
        &mut store::open(ledger)?,
        window,
        tool,
        crate::ledger::now_ms(),
    )
}

pub(crate) fn children(ledger: &Ledger, window: Window) -> Result<report::ChildEndings> {
    report::children(
        &mut store::open(ledger)?,
        &ledger.dir.join("launches"),
        window,
        crate::ledger::now_ms(),
    )
}

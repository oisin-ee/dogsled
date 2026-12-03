//! Portal and inbox publications: their checks, their lanes, and the last known value of each
//! projection. A snapshot that omits a projection marks that projection unavailable and keeps
//! its last value.

use dogsled_contract::{
    BoardView, PORTAL_VERSION, PortalEvent, PortalSnapshot,
    agents::{AgentView, RepoList},
    autonomy::AutonomyView,
    inbox::InboxView,
};

use super::Freshness;
use crate::{api_request::ObservationStamp, messages, region::RequestError};

/// The order of one physical attempt's portal publications, as `decode_live` checks it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Stamp(Option<(String, u64)>);

impl Stamp {
    /// Whether this client accepts a portal event. A status, or a snapshot of a new epoch, may
    /// follow anything. Version 2, a nonempty epoch, a nonzero revision and no lower revision
    /// of the same epoch are required; the caller retires the attempt otherwise.
    pub(crate) fn accept(&mut self, event: &PortalEvent) -> bool {
        let PortalEvent::Snapshot(snapshot) = event else {
            return true;
        };
        if snapshot.version != PORTAL_VERSION || snapshot.epoch.is_empty() || snapshot.revision == 0
        {
            return false;
        }
        if self.0.as_ref().is_some_and(|(epoch, revision)| {
            *epoch == snapshot.epoch && *revision > snapshot.revision
        }) {
            return false;
        }
        self.0 = Some((snapshot.epoch.clone(), snapshot.revision));
        true
    }
}

/// A board and the publication that it was cut from.
struct Board {
    view: BoardView,
    epoch: String,
    revision: u64,
}

/// How current each lane and each projection is. The view shows them.
#[derive(Default, Clone)]
pub(crate) struct Lanes {
    pub(crate) portal: Freshness,
    pub(crate) inbox: Freshness,
    pub(crate) board: Freshness,
    pub(crate) agents: Freshness,
    pub(crate) catalogue: Freshness,
}

/// The last publication of each lane and the last value of each projection. Slices read them;
/// nothing here reaches a view.
#[derive(Default)]
pub(crate) struct Publications {
    /// The last snapshot, without the projections kept below. A slice reads its other fields.
    pub(crate) snapshot: Option<Box<PortalSnapshot>>,
    board: Option<Board>,
    /// How many live boards were accepted; a read compares it across epochs.
    live_boards: u64,
    pub(crate) agents: Option<Vec<AgentView>>,
    pub(crate) catalogue: Option<RepoList>,
    /// The Dogsled release of the serving portal.
    pub(crate) version: Option<String>,
    /// The fleet switch. None while the portal is paused or the connection is lost.
    pub(crate) autonomy: Option<AutonomyView>,
    pub(crate) inbox: Option<InboxView>,
    pub(crate) lanes: Lanes,
}

impl Publications {
    /// The newest board that the portal has seen.
    pub(crate) fn board(&self) -> Option<&BoardView> {
        self.board.as_ref().map(|board| &board.view)
    }

    /// The count of accepted live boards, taken when a read is issued.
    pub(crate) const fn live_boards(&self) -> u64 {
        self.live_boards
    }

    /// The board of a read, ordered with the live boards by its stamp. Inside one epoch the
    /// higher revision wins. Across epochs the read wins only if no live board arrived after it
    /// was issued (`live_boards` then).
    pub(crate) fn read(&mut self, view: BoardView, stamp: ObservationStamp, live_boards: u64) {
        let newer = self.board.as_ref().is_none_or(|board| {
            if board.epoch == stamp.epoch {
                stamp.revision >= board.revision
            } else {
                self.live_boards == live_boards
            }
        });
        if newer {
            self.board = Some(Board {
                view,
                epoch: stamp.epoch,
                revision: stamp.revision,
            });
            self.lanes.board = Freshness::Current;
        }
    }

    /// Apply an accepted portal event. A status leaves the inbox alone. Returns whether the
    /// event carried a board.
    pub(crate) fn portal(&mut self, event: PortalEvent) -> bool {
        match event {
            PortalEvent::Snapshot(snapshot) => self.snapshot(snapshot),
            PortalEvent::Status(_) => {
                self.lanes.portal =
                    Freshness::Unavailable(messages::not_observed("Portal unavailable"));
                self.pause();
                false
            }
        }
    }

    fn snapshot(&mut self, mut snapshot: Box<PortalSnapshot>) -> bool {
        if !snapshot.dogsled.is_empty() {
            self.version = Some(std::mem::take(&mut snapshot.dogsled));
        }
        let board = snapshot.board.take();
        let published = board.is_some();
        mark(&mut self.lanes.board, published, "Board unavailable");
        // A board older than the retained one, from a read or another attempt, is dropped; the
        // other projections of this snapshot still apply. Across epochs the live board wins.
        let newer = self.board.as_ref().is_none_or(|board| {
            board.epoch != snapshot.epoch || snapshot.revision >= board.revision
        });
        if let Some(view) = board.filter(|_| newer) {
            self.live_boards = self.live_boards.wrapping_add(1);
            self.board = Some(Board {
                view,
                epoch: snapshot.epoch.clone(),
                revision: snapshot.revision,
            });
        }
        let agents = snapshot.agents.take();
        mark(
            &mut self.lanes.agents,
            agents.is_some(),
            "Agents unavailable",
        );
        if agents.is_some() {
            self.agents = agents;
        }
        let catalogue = snapshot.repos.take();
        mark(
            &mut self.lanes.catalogue,
            catalogue.is_some(),
            "Repositories unavailable",
        );
        if let Some(list) = catalogue {
            // A failed fetch without repositories carries no catalogue facts: keep the
            // retained choices beside the new error.
            self.catalogue = Some(match self.catalogue.take() {
                Some(retained) if list.error.is_some() && list.repos.is_empty() => RepoList {
                    repos: retained.repos,
                    error: list.error,
                },
                _ => list,
            });
        }
        self.autonomy = snapshot.autonomy.take();
        self.snapshot = Some(snapshot);
        self.lanes.portal = Freshness::Current;
        published
    }

    /// The portal published that it cannot observe: each projection keeps its last value and
    /// is unavailable, and the fleet switch is unknown.
    fn pause(&mut self) {
        self.lanes.board = Freshness::Unavailable(messages::not_observed("Board unavailable"));
        self.lanes.agents = Freshness::Unavailable(messages::not_observed("Agents unavailable"));
        self.lanes.catalogue =
            Freshness::Unavailable(messages::not_observed("Repositories unavailable"));
        self.autonomy = None;
    }

    /// Apply an inbox publication. A failure keeps the last inbox and leaves the portal alone.
    pub(crate) fn inbox(&mut self, result: Result<InboxView, String>) {
        match result {
            Ok(inbox) => {
                self.inbox = Some(inbox);
                self.lanes.inbox = Freshness::Current;
            }
            Err(_) => {
                self.lanes.inbox =
                    Freshness::Unavailable(messages::not_observed("Inbox unavailable"));
            }
        }
    }

    /// The connection is lost. Every lane carries `reason`: a lane with current or stale data
    /// keeps it and is stale, any other lane is unavailable. The fleet switch is unknown.
    pub(crate) fn lost(&mut self, reason: &RequestError) {
        let Lanes {
            portal,
            inbox,
            board,
            agents,
            catalogue,
        } = &mut self.lanes;
        for lane in [portal, inbox, board, agents, catalogue] {
            *lane = match lane {
                Freshness::Current | Freshness::Stale(_) => Freshness::Stale(reason.clone()),
                Freshness::Waiting | Freshness::Unavailable(_) => {
                    Freshness::Unavailable(reason.clone())
                }
            };
        }
        self.autonomy = None;
    }
}

/// A projection that a snapshot carried is current; one that it omitted is unavailable.
fn mark(lane: &mut Freshness, published: bool, title: &str) {
    *lane = if published {
        Freshness::Current
    } else {
        Freshness::Unavailable(messages::not_observed(title))
    };
}

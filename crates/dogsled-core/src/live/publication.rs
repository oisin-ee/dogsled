//! Portal and inbox publications: their checks, their lanes, and the last known value of each
//! projection. A snapshot that omits a projection marks that projection unavailable and keeps
//! its last value.

use std::collections::BTreeSet;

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
    /// Every epoch that a later epoch replaced, for the whole identity: a board of one of
    /// them never wins again. An epoch changes only when the backend restarts, so the set
    /// stays small. It is cleared with the identity, with the rest of this state.
    replaced: BTreeSet<String>,
    pub(crate) agents: Option<Vec<AgentView>>,
    agents_stamp: Option<(String, u64)>,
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

    /// Keep a board of a read or a publication if it is the newest, from either source:
    ///
    /// - a board of a replaced epoch never wins again;
    /// - inside the retained epoch, an equal or higher revision wins;
    /// - an epoch never seen wins, at any revision, and the retained epoch is replaced.
    ///
    /// Only an accepted board makes the board lane current. Returns whether it was accepted.
    fn keep(&mut self, view: BoardView, epoch: &str, revision: u64) -> bool {
        if self.replaced.contains(epoch) {
            return false;
        }
        match &self.board {
            Some(board) if board.epoch == epoch && revision < board.revision => return false,
            Some(board) if board.epoch != epoch => {
                self.replaced.insert(board.epoch.clone());
            }
            _ => {}
        }
        self.board = Some(Board {
            view,
            epoch: epoch.to_owned(),
            revision,
        });
        self.lanes.board = Freshness::Current;
        true
    }

    /// The board of a read, ordered with the live boards by its stamp. Returns whether it was
    /// accepted.
    pub(crate) fn read(&mut self, view: BoardView, stamp: &ObservationStamp) -> bool {
        self.keep(view, &stamp.epoch, stamp.revision)
    }

    pub(crate) fn read_board_and_agents(
        &mut self,
        data: dogsled_contract::endpoints::BoardAndAgents,
        stamp: &ObservationStamp,
    ) -> bool {
        if !self.keep(data.board, &stamp.epoch, stamp.revision) {
            return false;
        }
        self.keep_agents(Some(data.agents), &stamp.epoch, stamp.revision);
        true
    }

    fn keep_agents(&mut self, agents: Option<Vec<AgentView>>, epoch: &str, revision: u64) {
        if self.replaced.contains(epoch)
            || self
                .agents_stamp
                .as_ref()
                .is_some_and(|(e, r)| e == epoch && *r > revision)
        {
            return;
        }
        self.agents_stamp = Some((epoch.to_owned(), revision));
        mark(
            &mut self.lanes.agents,
            agents.is_some(),
            "Agents unavailable",
        );
        if agents.is_some() {
            self.agents = agents;
        }
    }

    /// Apply an accepted portal event. A status leaves the inbox alone. Returns whether the
    /// event's board was accepted.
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
        // A rejected board changes neither the board nor its lane; the other projections of
        // this snapshot still apply. An omitted board is unavailable.
        let accepted = match snapshot.board.take() {
            Some(view) => self.keep(view, &snapshot.epoch, snapshot.revision),
            None => {
                mark(&mut self.lanes.board, false, "Board unavailable");
                false
            }
        };
        self.keep_agents(snapshot.agents.take(), &snapshot.epoch, snapshot.revision);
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
        accepted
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

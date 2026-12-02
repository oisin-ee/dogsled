//! Portal and inbox publications: their checks and their two independent lanes.

use dogsled_contract::{
    BoardView, PORTAL_VERSION, PortalEvent, PortalSnapshot, PortalStatus, inbox::InboxView,
};

use super::Freshness;
use crate::messages;

/// Why a portal publication was not applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rejection {
    /// Not version 2, an empty epoch or revision 0: this client cannot read the stream.
    Invalid,
    /// A lower revision of the epoch already shown. The frame is dropped.
    OutOfOrder,
}

/// The order of one physical attempt's portal publications, as `decode_live` checks it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Stamp(Option<(String, u64)>);

impl Stamp {
    /// Check a portal event. A status, or a snapshot of a new epoch, may follow anything.
    pub(crate) fn check(&mut self, event: &PortalEvent) -> Result<(), Rejection> {
        let PortalEvent::Snapshot(snapshot) = event else {
            return Ok(());
        };
        if snapshot.version != PORTAL_VERSION || snapshot.epoch.is_empty() || snapshot.revision == 0
        {
            return Err(Rejection::Invalid);
        }
        if self.0.as_ref().is_some_and(|(epoch, revision)| {
            *epoch == snapshot.epoch && *revision > snapshot.revision
        }) {
            return Err(Rejection::OutOfOrder);
        }
        self.0 = Some((snapshot.epoch.clone(), snapshot.revision));
        Ok(())
    }
}

/// The last publication of each lane. Slices read them; nothing here reaches a view.
#[derive(Default)]
pub(crate) struct Publications {
    /// The last snapshot. A slice reads its gaps for a projection that it omits.
    pub(crate) snapshot: Option<Box<PortalSnapshot>>,
    /// The last board when `snapshot` has none: from the first read, or moved out of an
    /// earlier snapshot. A missing projection is not an empty board.
    board: Option<BoardView>,
    pub(crate) inbox: Option<InboxView>,
    pub(crate) portal_lane: Freshness,
    pub(crate) inbox_lane: Freshness,
}

impl Publications {
    /// The newest board that the portal has seen.
    pub(crate) fn board(&self) -> Option<&BoardView> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.board.as_ref())
            .or(self.board.as_ref())
    }

    /// The board of the first read, before any publication.
    pub(crate) fn read(&mut self, board: BoardView) {
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.board = None;
        }
        self.board = Some(board);
    }

    /// Apply a checked portal event. A status leaves the inbox alone. Returns whether the
    /// event carried a board.
    pub(crate) fn portal(&mut self, event: PortalEvent) -> bool {
        match event {
            PortalEvent::Snapshot(snapshot) => {
                if snapshot.board.is_some() {
                    self.board = None;
                } else if let Some(board) = self.snapshot.take().and_then(|old| old.board) {
                    self.board = Some(board);
                }
                let board = snapshot.board.is_some();
                self.snapshot = Some(snapshot);
                self.portal_lane = Freshness::Current;
                board
            }
            PortalEvent::Status(PortalStatus { error, .. }) => {
                self.portal_lane =
                    Freshness::Unavailable(messages::not_observed("Portal unavailable", error));
                false
            }
        }
    }

    /// Apply an inbox publication. A failure leaves the portal alone.
    pub(crate) fn inbox(&mut self, result: Result<InboxView, String>) {
        match result {
            Ok(inbox) => {
                self.inbox = Some(inbox);
                self.inbox_lane = Freshness::Current;
            }
            Err(message) => {
                self.inbox_lane =
                    Freshness::Unavailable(messages::not_observed("Inbox unavailable", message));
            }
        }
    }

    /// The connection is lost: both lanes keep their data and become stale.
    pub(crate) fn lost(&mut self) {
        for lane in [&mut self.portal_lane, &mut self.inbox_lane] {
            if !matches!(lane, Freshness::Waiting) {
                *lane = Freshness::Stale;
            }
        }
    }
}

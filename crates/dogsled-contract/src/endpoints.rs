//! Owner routes of `dogsled web` that the core reads as typed endpoints.
//!
//! `dogsled web` answers a failure with `{"error": ...}`, `{"error": ..., "code": ...}` or an
//! empty body, not with the common error envelope. A reader classifies such a reply by its
//! status and keeps the body only as a diagnostic.

use crate::{BoardView, NoError};

crate::endpoint!(
    /// The board: hosts, and the rows and todos of each repository.
    GetBoard,
    Get,
    "/api/board",
    (),
    (),
    (),
    BoardView,
    NoError
);

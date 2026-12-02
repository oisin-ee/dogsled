//! Generated failure cases reach shells; the core owns keep-or-clear policy.
use facet::Facet;
use serde::{Deserialize, Serialize};

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewError {
    pub title: String,
    pub description: Option<String>,
    pub actions: Vec<ErrorAction>,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorAction {
    pub label: String,
    pub recovery: Recovery,
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Recovery {
    Retry(Region),
    LoadLatest(Region),
    SignIn,
    GoBack,
    SignOut,
}

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Region {
    Greeting,
    SignIn,
    SignOut,
    /// The `Dogsled` app's first read, `GET /api/board`.
    Board,
    /// The `Dogsled` app's live stream.
    Live,
}

/// The case is independent of its display copy. Server messages are data, not UI instructions.
/// The `Dogsled` app leaves every `message` empty: no reply, frame or SDK text reaches its view.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum RequestError {
    SignedOut { view: ViewError, message: String },
    NotFound { view: ViewError },
    Denied { view: ViewError, message: String },
    BadInput { view: ViewError, message: String },
    RateLimited { view: ViewError, message: String },
    Unavailable { view: ViewError, message: String },
    Offline { view: ViewError },
    InvalidReply { view: ViewError },
}

impl RequestError {
    pub(crate) const fn confirms_absence(&self) -> bool {
        matches!(self, Self::NotFound { .. } | Self::Denied { .. })
            || matches!(self, Self::SignedOut { .. })
    }
}

macro_rules! submission {
    ($name:ident, $failure:ty) => {
        #[derive(
            facet::Facet, Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize,
        )]
        #[repr(C)]
        pub enum $name {
            #[default]
            Idle,
            Pending,
            Failed($failure),
        }
    };
}
submission!(Submission, RequestError);

#[derive(Facet, Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum Refresh {
    #[default]
    Idle,
    Refreshing,
    Failed(RequestError),
}

/// A read region's rendering state, independent of its typed data and errors.
#[derive(Facet, Debug, Clone, PartialEq, Serialize)]
#[repr(u8)]
pub enum RegionRendering {
    Loading,
    CommonFailure(RequestError),
    DeclaredFailure,
    Ready { refresh: Refresh },
    NotApplicable,
}

pub(crate) trait RegionState {
    type Data;
    fn ready(data: Self::Data) -> Self;
    fn failed(error: RequestError) -> Self;
    fn refresh_mut(&mut self) -> Option<&mut Refresh>;
}

macro_rules! region {
    ($name:ident, $data:ty) => {
        #[derive(facet::Facet, Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
        #[repr(C)]
        pub enum $name {
            Loading,
            Failed($crate::region::RequestError),
            Ready {
                data: $data,
                refresh: $crate::region::Refresh,
            },
        }
        impl Default for $name {
            fn default() -> Self {
                Self::Loading
            }
        }
        impl $name {
            pub fn data(&self) -> Option<&$data> {
                match self {
                    Self::Ready { data, .. } => Some(data),
                    _ => None,
                }
            }
            pub fn begin_refresh(&mut self) {
                match self {
                    Self::Ready { refresh, .. } => *refresh = $crate::region::Refresh::Refreshing,
                    _ => *self = Self::Loading,
                }
            }
        }
        impl $crate::region::RegionState for $name {
            type Data = $data;
            fn ready(data: Self::Data) -> Self {
                Self::Ready {
                    data,
                    refresh: $crate::region::Refresh::Idle,
                }
            }
            fn failed(error: $crate::region::RequestError) -> Self {
                Self::Failed(error)
            }
            fn refresh_mut(&mut self) -> Option<&mut $crate::region::Refresh> {
                match self {
                    Self::Ready { refresh, .. } => Some(refresh),
                    _ => None,
                }
            }
        }
    };
}
pub(crate) use region;

/// Read endpoints in this sample have no declared failures.
pub(crate) fn settle<R: RegionState>(region: &mut R, result: Result<R::Data, RequestError>) {
    match result {
        Ok(data) => *region = R::ready(data),
        Err(error) => {
            if !error.confirms_absence()
                && let Some(refresh) = region.refresh_mut()
            {
                *refresh = Refresh::Failed(error);
            } else {
                *region = R::failed(error);
            }
        }
    }
}

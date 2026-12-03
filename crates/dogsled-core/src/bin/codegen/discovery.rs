//! Finds the core's read regions in the reflected type registry.
//!
//! A read region is a concrete enum that the `region!` macro declares. The
//! macro gives every region the same shape, so the generator finds them by
//! their shape and not by their names: a `Ready` variant that holds a data
//! and a refresh marks a read, a `Loading` variant and a typed `Failed`
//! variant give its states, and an optional `NotApplicable` variant marks a
//! region that can be inactive.
//!
//! A write submission has `Idle`, `Pending`, and `Failed`, so it never
//! matches. The core's own rendering projection holds a refresh but no data,
//! so it never matches either. Both stay outside the plan, and the plan
//! needs no list of names to keep them out.
//!
//! The payload of a read is whatever the region holds. The generator keeps
//! the reflected payload as it is, so the companion names the type the
//! shells already know, and a set stays a set.
//!
//! The canonical types that a read refers to, the request error, the
//! refresh, and the view error, are resolved from the registry itself. The
//! namespace of the candidate never decides which types are canonical: a
//! type of another namespace that shares a simple name is a different type,
//! and it does not pass as the core's own.

use std::collections::BTreeMap;

use facet_generate::{
    Registry,
    reflection::format::{ContainerFormat, Format, Named, QualifiedTypeName, VariantFormat},
};

/// The variant that marks a read.
const READY: &str = "Ready";
/// The variant that marks a load in progress.
const LOADING: &str = "Loading";
/// The variant that holds the failure.
const FAILED: &str = "Failed";
/// The variant that marks an inactive region.
const NOT_APPLICABLE: &str = "NotApplicable";
/// The field that holds the region's data.
const DATA: &str = "data";
/// The field that holds the region's refresh.
const REFRESH: &str = "refresh";
/// The failure case that carries a common request error.
const COMMON: &str = "Common";
/// The failure case that carries a declared domain error.
const DECLARED: &str = "Declared";
/// The field that holds a declared failure's error.
const ERROR: &str = "error";
/// The field that holds a declared failure's localized copy.
const VIEW: &str = "view";
/// The type that every region refreshes through.
const REFRESH_TYPE: &str = "Refresh";
/// The type that a common failure carries.
const REQUEST_ERROR_TYPE: &str = "RequestError";
/// The type that holds a declared failure's localized copy.
const VIEW_ERROR_TYPE: &str = "ViewError";
/// The type that a view error's recovery actions live in.
const ERROR_ACTION_TYPE: &str = "ErrorAction";
/// The field that holds a view error's title.
const TITLE: &str = "title";
/// The field that holds a view error's description.
const DESCRIPTION: &str = "description";
/// The field that holds a view error's recovery actions.
const ACTIONS: &str = "actions";

/// The cases the canonical request error carries.
const REQUEST_ERROR_CASES: &[&str] = &[
    "SignedOut",
    "NotFound",
    "Denied",
    "BadInput",
    "RateLimited",
    "Unavailable",
    "Offline",
    "InvalidReply",
];

/// The cases the canonical refresh carries.
const REFRESH_CASES: [&str; 3] = ["Idle", "Refreshing", "Failed"];

/// One read region's reflected shape.
///
/// The names keep their qualified identity, so two types that share a short
/// name in different namespaces stay apart, and the payload keeps the
/// format the core declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadRegion {
    /// The region's own qualified name, as the shells already know it.
    pub(crate) name: QualifiedTypeName,
    /// The type the region holds when it is ready.
    pub(crate) data: Format,
    /// The type the region fails with.
    pub(crate) failure: QualifiedTypeName,
    /// How the failure reports itself.
    pub(crate) failure_kind: FailureKind,
    /// Whether the region can be inactive.
    pub(crate) not_applicable: bool,
}

/// How a region's failure reports itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureKind {
    /// The region fails with a request error.
    Common,
    /// The region fails with a failure set that has a common case and a
    /// declared case.
    CommonAndDeclared,
}

/// The core's canonical types, resolved from the registry.
///
/// The canonical types live in the root namespace of the registry. A
/// candidate's own namespace never decides which types are canonical: a
/// read that lives in another namespace still refers to the root types, and
/// a type of another namespace that shares a simple name is a different
/// type.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Canonical {
    /// The core's request error.
    request_error: QualifiedTypeName,
    /// The core's refresh.
    refresh: QualifiedTypeName,
    /// The core's view error.
    view_error: QualifiedTypeName,
}

/// A candidate that the registry offers but that is not a read region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RejectedCandidate {
    /// The candidate's qualified name.
    pub(crate) name: QualifiedTypeName,
    /// Why the candidate is not a read region.
    pub(crate) reason: Rejection,
}

/// Why a candidate is not a read region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rejection {
    /// The `Ready` variant does not hold exactly a data and a refresh.
    MalformedReady,
    /// The enum has no `Loading` variant.
    NoLoadingVariant,
    /// The enum has no `Failed` variant with one failure payload.
    NoFailedVariant,
    /// The enum has a variant that a read region cannot have.
    UnsupportedVariant,
    /// The region's failure is neither a request error nor a failure set with
    /// a common case and a declared case.
    UnsupportedFailure,
    /// The registry holds none of the core's canonical types.
    MissingCanonicalTypes,
}

impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let reason = match self {
            Self::MalformedReady => "has a Ready variant without a data and a refresh",
            Self::NoLoadingVariant => "has no Loading variant",
            Self::NoFailedVariant => "has no Failed variant with one failure payload",
            Self::UnsupportedVariant => "has a variant that a read region cannot have",
            Self::UnsupportedFailure => "fails with an unsupported failure type",
            Self::MissingCanonicalTypes => "cannot be read without the core's canonical types",
        };
        f.write_str(reason)
    }
}

/// The read regions of a registry.
#[derive(Debug, Clone, Default)]
pub(crate) struct ReadPlan {
    /// The read regions, ordered by name.
    pub(crate) regions: Vec<ReadRegion>,
    /// The candidates that look like reads but are not.
    pub(crate) rejected: Vec<RejectedCandidate>,
}

/// Finds the read regions in `registry`.
///
/// The registry holds every type the app reaches, so the generator reads the
/// regions from the same source as the shells' types. An enum that is not a
/// read is not a candidate: the marker is a `Ready` variant that holds a
/// data and a refresh.
#[must_use]
pub(crate) fn discover(registry: &Registry) -> ReadPlan {
    let by_name: BTreeMap<&QualifiedTypeName, &ContainerFormat> = registry.iter().collect();
    let mut plan = ReadPlan::default();
    let Some(canonical) = Canonical::resolve(&by_name) else {
        // Without the core's canonical types no candidate can be read. The
        // generator fails closed on every candidate instead of writing a
        // companion that names no region.
        for (name, format) in registry {
            if enum_variants(format).is_some_and(is_read_marker) {
                plan.rejected.push(RejectedCandidate {
                    name: name.clone(),
                    reason: Rejection::MissingCanonicalTypes,
                });
            }
        }
        plan.rejected
            .sort_by(|left, right| left.name.cmp(&right.name));
        return plan;
    };
    for (name, format) in registry {
        let Some(variants) = enum_variants(format) else {
            continue;
        };
        if !is_read_marker(variants) {
            continue;
        }
        match read_region(name, variants, &by_name, &canonical) {
            Ok(found) => plan.regions.push(found),
            Err(reason) => plan.rejected.push(RejectedCandidate {
                name: name.clone(),
                reason,
            }),
        }
    }
    plan.regions
        .sort_by(|left, right| left.name.cmp(&right.name));
    plan.rejected
        .sort_by(|left, right| left.name.cmp(&right.name));
    plan
}

/// Whether the enum looks like a read.
///
/// The marker is a `Ready` variant that holds a data and a refresh. The
/// core's own rendering projection holds a refresh but no data, and every
/// submission and recovery address holds no `Ready` variant at all, so none
/// of them is a candidate.
fn is_read_marker(variants: &BTreeMap<u32, Named<VariantFormat>>) -> bool {
    variants.values().any(|variant| {
        variant.name == READY
            && matches!(
                &variant.value,
                VariantFormat::Struct(fields)
                    if field(fields, DATA).is_some() && field(fields, REFRESH).is_some()
            )
    })
}

/// The variants of an enum container, or `None` for any other container.
fn enum_variants(format: &ContainerFormat) -> Option<&BTreeMap<u32, Named<VariantFormat>>> {
    match format {
        ContainerFormat::Enum(variants, _, _) => Some(variants),
        ContainerFormat::UnitStruct(_)
        | ContainerFormat::NewTypeStruct(_, _)
        | ContainerFormat::TupleStruct(_, _)
        | ContainerFormat::Struct(_, _) => None,
    }
}

/// Reads one region's shape from its variants.
fn read_region(
    name: &QualifiedTypeName,
    variants: &BTreeMap<u32, Named<VariantFormat>>,
    by_name: &BTreeMap<&QualifiedTypeName, &ContainerFormat>,
    canonical: &Canonical,
) -> Result<ReadRegion, Rejection> {
    let mut ready = None;
    let mut failure = None;
    let mut not_applicable = false;
    let mut loading = false;
    for variant in variants.values() {
        match variant.name.as_str() {
            READY => ready = Some(&variant.value),
            LOADING => {
                if !matches!(variant.value, VariantFormat::Unit) {
                    return Err(Rejection::UnsupportedVariant);
                }
                loading = true;
            }
            FAILED => failure = Some(&variant.value),
            NOT_APPLICABLE => {
                if !matches!(variant.value, VariantFormat::Unit) {
                    return Err(Rejection::UnsupportedVariant);
                }
                not_applicable = true;
            }
            _ => return Err(Rejection::UnsupportedVariant),
        }
    }
    if !loading {
        return Err(Rejection::NoLoadingVariant);
    }
    let failure = failure.ok_or(Rejection::NoFailedVariant)?;
    let VariantFormat::NewType(inner) = failure else {
        return Err(Rejection::NoFailedVariant);
    };
    let Format::TypeName(failure) = inner.as_ref() else {
        return Err(Rejection::NoFailedVariant);
    };
    let failure = failure.clone();
    let failure_kind = failure_kind(&failure, by_name, canonical)?;
    let ready = ready.ok_or(Rejection::MalformedReady)?;
    let VariantFormat::Struct(fields) = ready else {
        return Err(Rejection::MalformedReady);
    };
    if fields.len() != 2 {
        return Err(Rejection::MalformedReady);
    }
    let data = field(fields, DATA).ok_or(Rejection::MalformedReady)?;
    let refresh = field(fields, REFRESH).ok_or(Rejection::MalformedReady)?;
    let Format::TypeName(refresh) = refresh else {
        return Err(Rejection::MalformedReady);
    };
    if refresh != &canonical.refresh {
        return Err(Rejection::MalformedReady);
    }
    Ok(ReadRegion {
        name: name.clone(),
        data: data.clone(),
        failure_kind,
        failure,
        not_applicable,
    })
}

/// How a failure type reports itself.
///
/// A region fails either with the core's request error or with a failure set
/// that has a common case and a declared case. Any other failure is not a
/// read.
fn failure_kind(
    failure: &QualifiedTypeName,
    by_name: &BTreeMap<&QualifiedTypeName, &ContainerFormat>,
    canonical: &Canonical,
) -> Result<FailureKind, Rejection> {
    if failure == &canonical.request_error {
        return Ok(FailureKind::Common);
    }
    let variants = by_name
        .get(failure)
        .and_then(|format| enum_variants(format))
        .ok_or(Rejection::UnsupportedFailure)?;
    let mut common = None;
    let mut declared = None;
    for variant in variants.values() {
        match variant.name.as_str() {
            COMMON => common = Some(&variant.value),
            DECLARED => declared = Some(&variant.value),
            _ => return Err(Rejection::UnsupportedFailure),
        }
    }
    let common = common.ok_or(Rejection::UnsupportedFailure)?;
    let declared = declared.ok_or(Rejection::UnsupportedFailure)?;
    let VariantFormat::NewType(inner) = common else {
        return Err(Rejection::UnsupportedFailure);
    };
    let Format::TypeName(error) = inner.as_ref() else {
        return Err(Rejection::UnsupportedFailure);
    };
    if error != &canonical.request_error {
        return Err(Rejection::UnsupportedFailure);
    }
    let VariantFormat::Struct(fields) = declared else {
        return Err(Rejection::UnsupportedFailure);
    };
    if fields.len() != 2 {
        return Err(Rejection::UnsupportedFailure);
    }
    let error = field(fields, ERROR).ok_or(Rejection::UnsupportedFailure)?;
    if !matches!(error, Format::TypeName(_)) {
        return Err(Rejection::UnsupportedFailure);
    }
    let view = field(fields, VIEW).ok_or(Rejection::UnsupportedFailure)?;
    let Format::TypeName(view) = view else {
        return Err(Rejection::UnsupportedFailure);
    };
    if view != &canonical.view_error {
        return Err(Rejection::UnsupportedFailure);
    }
    Ok(FailureKind::CommonAndDeclared)
}

impl Canonical {
    /// Resolves the core's canonical types from the registry.
    ///
    /// The canonical types are the root-namespace types of the core, and
    /// their shapes confirm them: the request error carries the core's expected
    /// cases, each with the core's view error; the refresh holds an idle
    /// state, a running state, and a failed reload with that request error;
    /// and the view error holds a title, an optional description, and the
    /// recovery actions.
    fn resolve(by_name: &BTreeMap<&QualifiedTypeName, &ContainerFormat>) -> Option<Self> {
        let view_error = QualifiedTypeName::root(VIEW_ERROR_TYPE.to_owned());
        if !is_view_error(&view_error, by_name) {
            return None;
        }
        let request_error = QualifiedTypeName::root(REQUEST_ERROR_TYPE.to_owned());
        if !is_request_error(&request_error, &view_error, by_name) {
            return None;
        }
        let refresh = QualifiedTypeName::root(REFRESH_TYPE.to_owned());
        if !is_refresh(&refresh, &request_error, by_name) {
            return None;
        }
        Some(Self {
            request_error,
            refresh,
            view_error,
        })
    }
}

/// Whether the name is the core's canonical request error.
///
/// The name alone is not enough: another crate can declare a type of the
/// same simple name. The canonical request error is the core's own type of
/// that name, and it carries the core's expected cases, each with the core's
/// own view error.
fn is_request_error(
    name: &QualifiedTypeName,
    view_error: &QualifiedTypeName,
    by_name: &BTreeMap<&QualifiedTypeName, &ContainerFormat>,
) -> bool {
    let Some(variants) = by_name.get(name).and_then(|format| enum_variants(format)) else {
        return false;
    };
    if variants.len() != REQUEST_ERROR_CASES.len() {
        return false;
    }
    for &case in REQUEST_ERROR_CASES {
        let Some(variant) = variants.values().find(|variant| variant.name == case) else {
            return false;
        };
        let VariantFormat::Struct(fields) = &variant.value else {
            return false;
        };
        let expected_fields = match case {
            "SignedOut" => 2,
            "Denied" | "BadInput" | "RateLimited" | "Unavailable" => 2,
            _ => 1,
        };
        if fields.len() != expected_fields {
            return false;
        }
        if field(fields, VIEW) != Some(&Format::TypeName(view_error.clone())) {
            return false;
        }
        if expected_fields == 2 && field(fields, "message") != Some(&Format::Str) {
            return false;
        }
    }
    true
}

/// Whether the name is the core's canonical refresh.
///
/// The refresh is the state every read refreshes through. It holds an idle
/// state, a running state, and a failed reload that carries the canonical
/// request error.
fn is_refresh(
    name: &QualifiedTypeName,
    request_error: &QualifiedTypeName,
    by_name: &BTreeMap<&QualifiedTypeName, &ContainerFormat>,
) -> bool {
    let Some(variants) = by_name.get(name).and_then(|format| enum_variants(format)) else {
        return false;
    };
    if variants.len() != REFRESH_CASES.len() {
        return false;
    }
    for case in REFRESH_CASES {
        let Some(variant) = variants.values().find(|variant| variant.name == case) else {
            return false;
        };
        if case == FAILED {
            let VariantFormat::NewType(inner) = &variant.value else {
                return false;
            };
            let Format::TypeName(error) = inner.as_ref() else {
                return false;
            };
            if error != request_error {
                return false;
            }
        } else if !matches!(variant.value, VariantFormat::Unit) {
            return false;
        }
    }
    true
}

/// Whether the name is the core's canonical view error.
///
/// The view error is the localized copy a failure carries. It holds a title,
/// an optional description, and the recovery actions.
fn is_view_error(
    name: &QualifiedTypeName,
    by_name: &BTreeMap<&QualifiedTypeName, &ContainerFormat>,
) -> bool {
    let Some(ContainerFormat::Struct(fields, _)) = by_name.get(name) else {
        return false;
    };
    let Some(title) = field(fields, TITLE) else {
        return false;
    };
    if !matches!(title, Format::Str) {
        return false;
    }
    let Some(description) = field(fields, DESCRIPTION) else {
        return false;
    };
    let Format::Option(inner) = description else {
        return false;
    };
    if !matches!(inner.as_ref(), Format::Str) {
        return false;
    }
    let Some(actions) = field(fields, ACTIONS) else {
        return false;
    };
    let Format::Seq(inner) = actions else {
        return false;
    };
    let Format::TypeName(action) = inner.as_ref() else {
        return false;
    };
    action == &QualifiedTypeName::root(ERROR_ACTION_TYPE.to_owned())
}

/// The format of one named field.
fn field<'a>(fields: &'a [Named<Format>], wanted: &str) -> Option<&'a Format> {
    fields
        .iter()
        .find(|field| field.name == wanted)
        .map(|field| &field.value)
}

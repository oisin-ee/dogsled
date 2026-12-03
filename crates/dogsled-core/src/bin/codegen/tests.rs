//! Tests for the read-region discovery and the companions it drives.
//!
//! Production assertions name the exact sample reads. Synthetic reflected
//! types cover declared failures, inactive states, collections, and rejection.

use anyhow::Result;
use facet::Facet;
use facet_generate::Registry;
use facet_generate::reflection::RegistryBuilder;
use facet_generate::reflection::format::{
    ContainerFormat, Format, Namespace, QualifiedTypeName, VariantFormat,
};

use dogsled_core::region::{Refresh, RequestError, ViewError};

use super::discovery::{FailureKind, ReadPlan, ReadRegion, RejectedCandidate, Rejection, discover};

/// A declared error remains a concrete payload, not display copy.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum DeclaredError {
    Invalid,
}

#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum DeclaredFailure {
    Common(RequestError),
    Declared {
        error: DeclaredError,
        view: ViewError,
    },
}

#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum DeclaredRegion {
    Loading,
    Failed(DeclaredFailure),
    Ready { data: String, refresh: Refresh },
    NotApplicable,
}

/// A read whose payload is a string.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum ScalarRegion {
    Loading,
    Failed(RequestError),
    Ready { data: String, refresh: Refresh },
}

/// A read whose payload is a list.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum ListRegion {
    Loading,
    Failed(RequestError),
    Ready { data: Vec<String>, refresh: Refresh },
}

/// A read whose payload is a set.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum SetRegion {
    Loading,
    Failed(RequestError),
    Ready {
        data: std::collections::BTreeSet<String>,
        refresh: Refresh,
    },
}

/// A read whose `Ready` variant carries a field that a region cannot have.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum ExtraFieldRegion {
    Loading,
    Failed(RequestError),
    Ready {
        data: String,
        refresh: Refresh,
        extra: String,
    },
}

/// A read whose `Ready` variant has no refresh.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum NoRefreshRegion {
    Loading,
    Failed(RequestError),
    Ready { data: String },
}

/// A read whose failure is neither a request error nor a failure set.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum UnsupportedFailureRegion {
    Loading,
    Failed(String),
    Ready { data: String, refresh: Refresh },
}

/// A failure set with no common case.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum DeclaredOnlyFailure {
    Declared { error: String, view: String },
}

/// A read that fails with a set that has no common case.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum DeclaredOnlyRegion {
    Loading,
    Failed(DeclaredOnlyFailure),
    Ready { data: String, refresh: Refresh },
}

/// A failure that is neither a request error nor a failure set.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum StrangeFailure {
    Odd,
}

/// A read that fails with such a failure.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum StrangeFailureRegion {
    Loading,
    Failed(StrangeFailure),
    Ready { data: String, refresh: Refresh },
}

/// A write submission, which never matches a read.
#[derive(Facet, Debug, Clone, PartialEq)]
#[repr(u8)]
enum Submission {
    Idle,
    Pending,
    Failed(RequestError),
}

/// The reflected registry of the invalid candidates.
fn invalid_registry() -> Result<Registry> {
    Ok(RegistryBuilder::new()
        .add_type::<ScalarRegion>()?
        .add_type::<ListRegion>()?
        .add_type::<SetRegion>()?
        .add_type::<DeclaredRegion>()?
        .add_type::<ExtraFieldRegion>()?
        .add_type::<NoRefreshRegion>()?
        .add_type::<UnsupportedFailureRegion>()?
        .add_type::<DeclaredOnlyRegion>()?
        .add_type::<StrangeFailureRegion>()?
        .add_type::<Submission>()?
        .build()?)
}

/// The production registry of the core's own types.
fn production_registry() -> Result<Registry> {
    Ok(super::core_types()?.registry())
}

/// Production plus synthetic shapes, used only for namespace tests.
fn fixture_registry() -> Result<Registry> {
    let mut registry = production_registry()?;
    registry.extend(invalid_registry()?);
    Ok(registry)
}

/// A synthetic companion exercises cases absent from the sample app.
fn synthetic_companion(language: super::Language) -> Result<String> {
    companion_of(language, &invalid_registry()?)
}

/// The production plan of the core's own types.
fn production_plan() -> Result<ReadPlan> {
    Ok(discover(&production_registry()?))
}

/// The region of the plan with the given name.
fn region_of<'a>(plan: &'a ReadPlan, name: &str) -> Result<&'a ReadRegion> {
    plan.regions
        .iter()
        .find(|region| region.name.name == name)
        .ok_or_else(|| anyhow::anyhow!("{name} is not a read region"))
}

/// The rejected candidate of the plan with the given name.
fn rejected_of<'a>(plan: &'a ReadPlan, name: &str) -> Result<&'a RejectedCandidate> {
    plan.rejected
        .iter()
        .find(|candidate| candidate.name.name == name)
        .ok_or_else(|| anyhow::anyhow!("{name} was not rejected"))
}

/// The companion of the production plan in the given language.
fn companion(language: super::Language) -> Result<String> {
    let plan = production_plan()?;
    let companions = super::emit::Companions::from_plan(&plan);
    super::render_companion(language, &companions)
}

/// The companion of a plan that the given registry holds.
fn companion_of(language: super::Language, registry: &Registry) -> Result<String> {
    let plan = discover(registry);
    let companions = super::emit::Companions::from_plan(&plan);
    super::render_companion(language, &companions)
}

/// The reflected shape of a production type, under a namespaced name.
///
/// The shape keeps its own references to the root request error and the
/// root refresh, so the candidate is a read of the core's types that lives
/// in another namespace.
fn namespaced_read(registry: &Registry, name: &str, namespace: &str) -> Result<Registry> {
    let mut namespaced = registry.clone();
    let source = QualifiedTypeName::root(name.to_owned());
    let shape = registry
        .get(&source)
        .ok_or_else(|| anyhow::anyhow!("{name} is not in the production registry"))?
        .clone();
    namespaced.insert(
        QualifiedTypeName::namespaced(namespace.to_owned(), name.to_owned()),
        shape,
    );
    Ok(namespaced)
}

/// The reflected shape of a production type.
fn fixture_shape(name: &str) -> Result<ContainerFormat> {
    fixture_registry()?
        .get(&QualifiedTypeName::root(name.to_owned()))
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("{name} is not in the production registry"))
}

/// The registry of the core's canonical types alone.
fn canonical_registry() -> Result<Registry> {
    let registry = production_registry()?;
    let mut only = Registry::new();
    for canonical in ["ViewError", "ErrorAction", "RequestError", "Refresh"] {
        let key = QualifiedTypeName::root(canonical.to_owned());
        let shape = registry
            .get(&key)
            .ok_or_else(|| anyhow::anyhow!("the core has no {canonical}"))?
            .clone();
        only.insert(key, shape);
    }
    Ok(only)
}

/// The registry of one read of another namespace, with the core's canonical
/// types.
///
/// The registry holds no read of the root namespace, so the companion names
/// only the read of the other namespace.
fn namespaced_only_read(name: &str, namespace: &str) -> Result<Registry> {
    let mut only = canonical_registry()?;
    let shape = fixture_shape(name)?;
    only.insert(
        QualifiedTypeName::namespaced(namespace.to_owned(), name.to_owned()),
        shape,
    );
    Ok(only)
}

/// The registry of the core's own declared-failure read and a copy of it,
/// with its failure, in another namespace.
///
/// The copied read fails with the copied failure, so the companion matches
/// two failure sets that share a simple name.
fn mixed_declared_failure_read(region: &str, failure: &str, namespace: &str) -> Result<Registry> {
    let registry = fixture_registry()?;
    let registry = namespaced_read(&registry, failure, namespace)?;
    let mut registry = namespaced_read(&registry, region, namespace)?;
    set_failed_payload(
        &mut registry,
        &QualifiedTypeName::namespaced(namespace.to_owned(), region.to_owned()),
        &QualifiedTypeName::namespaced(namespace.to_owned(), failure.to_owned()),
    )?;
    Ok(registry)
}

/// Points the read's failed variant at the given failure type.
fn set_failed_payload(
    registry: &mut Registry,
    region: &QualifiedTypeName,
    failure: &QualifiedTypeName,
) -> Result<()> {
    let shape = registry
        .get_mut(region)
        .ok_or_else(|| anyhow::anyhow!("the registry has no {}", region.name))?;
    let ContainerFormat::Enum(variants, _, _) = shape else {
        return Err(anyhow::anyhow!("{} is not an enum", region.name));
    };
    let failed = variants
        .values_mut()
        .find(|variant| variant.name == "Failed")
        .ok_or_else(|| anyhow::anyhow!("{} has no failed variant", region.name))?;
    let VariantFormat::NewType(inner) = &mut failed.value else {
        return Err(anyhow::anyhow!("the failed variant holds no type"));
    };
    **inner = Format::TypeName(failure.clone());
    Ok(())
}

/// The reflected shape of a production read, under a name of another
/// namespace that shares its simple name with the core's request error.
fn foreign_request_error(registry: &Registry) -> Result<Registry> {
    let mut foreign = registry.clone();
    let source = QualifiedTypeName::root("RequestError".to_owned());
    let shape = registry
        .get(&source)
        .ok_or_else(|| anyhow::anyhow!("the core has no request error"))?
        .clone();
    foreign.insert(
        QualifiedTypeName::namespaced("other_crate".to_owned(), "RequestError".to_owned()),
        shape,
    );
    Ok(foreign)
}

#[test]
fn the_production_registry_finds_every_read_region() -> Result<()> {
    let plan = production_plan()?;
    assert!(
        plan.rejected.is_empty(),
        "the core has a malformed read candidate: {:?}",
        plan.rejected
    );
    let names: Vec<&str> = plan
        .regions
        .iter()
        .map(|region| region.name.name.as_str())
        .collect();
    assert_eq!(names, vec!["GreetingRegion",]);
    assert!(
        plan.regions
            .iter()
            .all(|region| region.failure_kind == FailureKind::Common)
    );
    Ok(())
}

#[test]
fn the_core_rendering_projection_is_not_a_read_region() -> Result<()> {
    let plan = production_plan()?;
    assert!(
        plan.regions
            .iter()
            .all(|region| region.name.name != "RegionRendering"),
        "the rendering projection was taken for a read region"
    );
    assert!(
        plan.rejected
            .iter()
            .all(|candidate| candidate.name.name != "RegionRendering"),
        "the rendering projection was rejected as a malformed read"
    );
    Ok(())
}

#[test]
fn the_core_rendering_projection_is_registered_but_excluded() -> Result<()> {
    // The projection is in the production registry, so the exclusion is a
    // property of the shape and not of an absent type.
    let registry = production_registry()?;
    assert!(
        registry.contains_key(&QualifiedTypeName::root("RegionRendering".to_owned())),
        "the rendering projection is not in the production registry"
    );
    let plan = production_plan()?;
    assert!(
        plan.regions
            .iter()
            .all(|region| region.name.name != "RegionRendering")
    );
    Ok(())
}

#[test]
fn the_production_plan_holds_no_region_name_twice() -> Result<()> {
    let plan = production_plan()?;
    let mut names: Vec<&str> = plan
        .regions
        .iter()
        .map(|region| region.name.name.as_str())
        .collect();
    names.sort_unstable();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len(), "a region name appears twice");
    Ok(())
}

#[test]
fn a_production_region_keeps_its_qualified_name() -> Result<()> {
    let plan = production_plan()?;
    for region in &plan.regions {
        let Format::TypeName(payload) = &region.data else {
            continue;
        };
        assert_eq!(
            payload.namespace, region.name.namespace,
            "the payload of {} lost its namespace",
            region.name.name
        );
    }
    Ok(())
}

#[test]
fn a_production_common_region_fails_with_a_request_error() -> Result<()> {
    let plan = production_plan()?;
    let region = region_of(&plan, "GreetingRegion")?;
    assert_eq!(region.failure_kind, FailureKind::Common);
    assert_eq!(region.failure.name, "RequestError");
    Ok(())
}

#[test]
fn a_synthetic_declared_region_selects_only_the_marker() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    let region = region_of(&plan, "DeclaredRegion")?;
    assert_eq!(region.failure_kind, FailureKind::CommonAndDeclared);
    assert_eq!(region.failure.name, "DeclaredFailure");
    Ok(())
}

#[test]
fn a_synthetic_optional_region_reports_its_inactive_state() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    let region = region_of(&plan, "DeclaredRegion")?;
    assert!(region.not_applicable);
    Ok(())
}

#[test]
fn a_synthetic_scalar_payload_keeps_its_format() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    let region = region_of(&plan, "ScalarRegion")?;
    assert_eq!(region.data, Format::Str);
    Ok(())
}

#[test]
fn a_synthetic_list_payload_keeps_its_format() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    let region = region_of(&plan, "ListRegion")?;
    let Format::Seq(inner) = &region.data else {
        return Err(anyhow::anyhow!(
            "the payload is not a list: {:?}",
            region.data
        ));
    };
    assert_eq!(inner.as_ref(), &Format::Str);
    Ok(())
}

#[test]
fn a_production_named_payload_keeps_its_qualified_type() -> Result<()> {
    let plan = production_plan()?;
    let region = region_of(&plan, "GreetingRegion")?;
    let Format::TypeName(payload) = &region.data else {
        return Err(anyhow::anyhow!("the payload is not a named type"));
    };
    assert_eq!(payload.name, "GreetingData");
    Ok(())
}

#[test]
fn a_set_payload_stays_a_set() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    let region = region_of(&plan, "SetRegion")?;
    let Format::Set(inner) = &region.data else {
        return Err(anyhow::anyhow!(
            "the payload is not a set: {:?}",
            region.data
        ));
    };
    assert_eq!(inner.as_ref(), &Format::Str);
    Ok(())
}

#[test]
fn a_scalar_and_a_list_read_are_read_regions() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    let scalar = region_of(&plan, "ScalarRegion")?;
    assert_eq!(scalar.data, Format::Str);
    let list = region_of(&plan, "ListRegion")?;
    assert!(matches!(list.data, Format::Seq(_)));
    Ok(())
}

#[test]
fn a_submission_is_not_a_read_region() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    assert!(
        plan.regions
            .iter()
            .all(|region| region.name.name != "Submission")
    );
    assert!(
        plan.rejected
            .iter()
            .all(|candidate| candidate.name.name != "Submission")
    );
    Ok(())
}

#[test]
fn an_unsupported_candidate_is_rejected() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    let rejected = rejected_of(&plan, "ExtraFieldRegion")?;
    assert_eq!(rejected.reason, Rejection::MalformedReady);
    Ok(())
}

#[test]
fn a_region_without_a_refresh_is_not_a_candidate() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    assert!(
        plan.regions
            .iter()
            .all(|region| region.name.name != "NoRefreshRegion")
    );
    assert!(
        plan.rejected
            .iter()
            .all(|candidate| candidate.name.name != "NoRefreshRegion")
    );
    Ok(())
}

#[test]
fn a_region_with_an_unsupported_failure_is_rejected() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    let rejected = rejected_of(&plan, "UnsupportedFailureRegion")?;
    assert_eq!(rejected.reason, Rejection::NoFailedVariant);
    Ok(())
}

#[test]
fn a_failure_without_a_common_case_is_rejected() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    let rejected = rejected_of(&plan, "DeclaredOnlyRegion")?;
    assert_eq!(rejected.reason, Rejection::UnsupportedFailure);
    Ok(())
}

#[test]
fn a_failure_that_is_not_a_failure_set_is_rejected() -> Result<()> {
    let plan = discover(&invalid_registry()?);
    let rejected = rejected_of(&plan, "StrangeFailureRegion")?;
    assert_eq!(rejected.reason, Rejection::UnsupportedFailure);
    Ok(())
}

#[test]
fn two_reads_that_share_a_simple_name_stay_apart() -> Result<()> {
    // A read of the core's types that lives in another namespace keeps its
    // own name, and the core's own read of the same name stays apart.
    let registry = production_registry()?;
    let namespaced = namespaced_read(&registry, "GreetingRegion", "other")?;
    let plan = discover(&namespaced);
    let reads: Vec<&QualifiedTypeName> = plan
        .regions
        .iter()
        .filter(|region| region.name.name == "GreetingRegion")
        .map(|region| &region.name)
        .collect();
    let [root, other] = reads.as_slice() else {
        return Err(anyhow::anyhow!("the reads did not stay apart: {reads:?}"));
    };
    assert_eq!(root.namespace, Namespace::Root);
    assert_eq!(other.namespace, Namespace::Named("other".to_owned()));
    Ok(())
}

#[test]
fn a_read_of_another_namespace_still_refers_to_the_core_types() -> Result<()> {
    // The candidate's own namespace never decides which types are
    // canonical: a read that lives in another namespace still refers to
    // the root request error and the root refresh.
    let registry = production_registry()?;
    let namespaced = namespaced_read(&registry, "GreetingRegion", "other")?;
    let plan = discover(&namespaced);
    let region = plan
        .regions
        .iter()
        .find(|region| region.name.namespace == Namespace::Named("other".to_owned()))
        .ok_or_else(|| anyhow::anyhow!("the namespaced read was not found"))?;
    assert_eq!(region.failure_kind, FailureKind::Common);
    assert_eq!(
        region.failure,
        QualifiedTypeName::root("RequestError".to_owned())
    );
    Ok(())
}

#[test]
fn a_same_named_type_of_another_namespace_is_not_the_core_type() -> Result<()> {
    // A type of another namespace that shares a simple name with a core
    // type is a different type, so a read that fails with it is not a read
    // of the core's own types.
    let registry = production_registry()?;
    let foreign = foreign_request_error(&registry)?;
    let plan = discover(&foreign);
    assert!(
        plan.regions
            .iter()
            .all(|region| region.failure.name != "RequestError"
                || region.failure.namespace == Namespace::Root),
        "a foreign request error passed as the core's own"
    );
    Ok(())
}

#[test]
fn a_read_that_fails_with_a_foreign_request_error_is_rejected() -> Result<()> {
    // The foreign error has the core's shape and cases, so only its
    // namespace tells it apart. The read that fails with it is not a read.
    let registry = production_registry()?;
    let mut foreign = foreign_request_error(&registry)?;
    set_failed_payload(
        &mut foreign,
        &QualifiedTypeName::root("GreetingRegion".to_owned()),
        &QualifiedTypeName::namespaced("other_crate".to_owned(), "RequestError".to_owned()),
    )?;
    let plan = discover(&foreign);
    let rejected = rejected_of(&plan, "GreetingRegion")?;
    assert_eq!(rejected.reason, Rejection::UnsupportedFailure);
    Ok(())
}

#[test]
fn the_web_companion_names_the_concrete_read_types() -> Result<()> {
    let source = companion(super::Language::Typescript)?;
    assert!(source.contains("import type {"), "{source}");
    assert!(source.contains("GreetingRegion,"), "{source}");
    assert!(source.contains("export type ReadRegion ="), "{source}");
    assert!(source.contains("| GreetingRegion"), "{source}");
    Ok(())
}

#[test]
fn the_web_companion_declares_the_rendering_accessor() -> Result<()> {
    let source = companion(super::Language::Typescript)?;
    assert!(
        source.contains("export function regionRendering(region: ReadRegion): RegionRendering {"),
        "{source}"
    );
    // The projection reads the core's own type, so it declares no type.
    assert!(source.contains("RegionRendering,"), "{source}");
    Ok(())
}

#[test]
fn the_web_companion_forwards_a_common_failure_and_the_refresh() -> Result<()> {
    let source = companion(super::Language::Typescript)?;
    assert!(
        source.contains("return { kind: \"CommonFailure\", value: region.value };"),
        "{source}"
    );
    assert!(
        source.contains("return { kind: \"Ready\", refresh: region.refresh };"),
        "{source}"
    );
    Ok(())
}

#[test]
fn the_web_companion_marks_a_declared_failure() -> Result<()> {
    let source = synthetic_companion(super::Language::Typescript)?;
    assert!(
        source.contains("return { kind: \"DeclaredFailure\" };"),
        "{source}"
    );
    Ok(())
}

#[test]
fn the_web_companion_covers_the_inactive_state() -> Result<()> {
    let source = synthetic_companion(super::Language::Typescript)?;
    assert!(
        source.contains("return { kind: \"NotApplicable\" };"),
        "{source}"
    );
    Ok(())
}

#[test]
fn the_web_companion_of_a_common_only_plan_has_no_declared_case() -> Result<()> {
    // A plan whose reads fail with a request error has no failure set, so
    // the projection has no declared case to select.
    let registry = production_registry()?;
    let plan = discover(&registry);
    let mut common_only = plan.clone();
    common_only
        .regions
        .retain(|region| region.failure_kind == FailureKind::Common);
    assert!(
        !common_only.regions.is_empty(),
        "the core has no read that fails with a request error"
    );
    let companions = super::emit::Companions::from_plan(&common_only);
    let source = super::render_companion(super::Language::Typescript, &companions)?;
    assert!(!source.contains("case \"Declared\""), "{source}");
    assert!(
        source.contains("return { kind: \"CommonFailure\", value: region.value };"),
        "{source}"
    );
    Ok(())
}

#[test]
fn the_swift_companion_forwards_common_failures_and_refresh() -> Result<()> {
    let source = companion(super::Language::Swift)?;
    assert!(
        source.contains("var regionRendering: RegionRendering"),
        "{source}"
    );
    assert!(
        source.contains("return .commonFailure(failure)"),
        "{source}"
    );
    assert!(
        source.contains("return .ready(refresh: refresh)"),
        "{source}"
    );
    assert!(!source.contains("public enum RegionRendering"), "{source}");
    Ok(())
}

#[test]
fn the_swift_companion_marks_a_declared_failure() -> Result<()> {
    let source = synthetic_companion(super::Language::Swift)?;
    assert!(source.contains("return .declaredFailure"), "{source}");
    Ok(())
}

#[test]
fn the_kotlin_companion_covers_the_inactive_state() -> Result<()> {
    let source = synthetic_companion(super::Language::Kotlin)?;
    assert!(
        source.contains("is DeclaredRegion.NotApplicable -> RegionRendering.NotApplicable"),
        "{source}"
    );
    assert!(
        source.contains("is ScalarRegion.Ready -> RegionRendering.Ready(this.refresh)"),
        "{source}"
    );
    Ok(())
}

#[test]
fn the_kotlin_companion_is_an_extension_property() -> Result<()> {
    let source = companion(super::Language::Kotlin)?;
    assert!(
        source.contains("val GreetingRegion.regionRendering: RegionRendering"),
        "{source}"
    );
    Ok(())
}

#[test]
fn the_companions_declare_no_types_of_their_own() -> Result<()> {
    let source = companion(super::Language::Typescript)?;
    assert!(!source.contains("export class"), "{source}");
    Ok(())
}

/// The companion of a plan that holds one read of another namespace.
fn namespaced_companion(language: super::Language, namespace: &str) -> Result<String> {
    let registry = namespaced_only_read("GreetingRegion", namespace)?;
    companion_of(language, &registry)
}

#[test]
fn the_web_companion_names_a_read_of_another_namespace_through_its_import() -> Result<()> {
    let source = namespaced_companion(super::Language::Typescript, "other")?;
    // The namespace import belongs to the generator's own module header.
    assert!(
        source.contains("import * as Other from \"./other\";"),
        "{source}"
    );
    assert!(source.contains("| Other.GreetingRegion"), "{source}");
    // A dotted named import would not compile.
    assert!(
        !source.contains("import type { Other.GreetingRegion"),
        "{source}"
    );
    Ok(())
}

#[test]
fn the_web_companion_keeps_the_root_types_in_the_web_module() -> Result<()> {
    let source = companion(super::Language::Typescript)?;
    // The web's own types live in one module, so the companion names them in
    // one import from that module.
    assert!(source.contains("import type {"), "{source}");
    assert!(source.contains("} from \"./app\";"), "{source}");
    assert!(source.contains("GreetingRegion,"), "{source}");
    Ok(())
}

#[test]
fn the_swift_companion_imports_the_namespace_of_a_read() -> Result<()> {
    let source = namespaced_companion(super::Language::Swift, "other")?;
    assert!(source.contains("import Other"), "{source}");
    assert!(
        source.contains("extension Other.GreetingRegion {"),
        "{source}"
    );
    Ok(())
}

/// Whether the companion declares the accessor of the given receiver.
fn has_kotlin_accessor(source: &str, receiver: &str) -> bool {
    source.contains(&format!("val {receiver}.regionRendering: RegionRendering"))
}

/// Whether the companion matches the given case of the given failure set.
fn has_kotlin_failure_case(source: &str, failure: &str, case: &str) -> bool {
    source.contains(&format!("is {failure}.{case} ->"))
}

#[test]
fn the_kotlin_companion_qualifies_the_namespace_of_a_read() -> Result<()> {
    let source = namespaced_companion(super::Language::Kotlin, "other")?;
    // The companion names the read of another namespace with its own
    // module, so the read cannot pass for the core's own read.
    assert!(
        has_kotlin_accessor(&source, "app.other.GreetingRegion"),
        "{source}"
    );
    // The module path owns the name, so no import can shadow it.
    assert!(!source.contains("import app.other"), "{source}");
    Ok(())
}

/// The Kotlin companion of a plan that holds the core's own read and a read
/// of another namespace that shares its name.
fn mixed_namespace_kotlin_companion(name: &str, namespace: &str) -> Result<String> {
    let registry = production_registry()?;
    let registry = namespaced_read(&registry, name, namespace)?;
    companion_of(super::Language::Kotlin, &registry)
}

#[test]
fn the_kotlin_companion_keeps_two_reads_of_the_same_name_apart() -> Result<()> {
    let source = mixed_namespace_kotlin_companion("GreetingRegion", "other")?;
    // The core's own read keeps its plain name, and the read of the other
    // namespace keeps its own module.
    assert!(has_kotlin_accessor(&source, "GreetingRegion"), "{source}");
    assert!(
        has_kotlin_accessor(&source, "app.other.GreetingRegion"),
        "{source}"
    );
    // An import of the foreign read would make both accessors name it.
    assert!(!source.contains("import app.other"), "{source}");
    Ok(())
}

/// The Kotlin companion of a plan that holds the core's own declared-failure
/// read and a copy of it, with its failure, in another namespace.
fn mixed_namespace_failure_companion() -> Result<String> {
    let registry = mixed_declared_failure_read("DeclaredRegion", "DeclaredFailure", "other")?;
    companion_of(super::Language::Kotlin, &registry)
}

#[test]
fn the_kotlin_companion_keeps_two_declared_failures_of_the_same_name_apart() -> Result<()> {
    let source = mixed_namespace_failure_companion()?;
    // Each read matches its own failure set.
    assert!(
        has_kotlin_failure_case(&source, "DeclaredFailure", "Common"),
        "{source}"
    );
    assert!(
        has_kotlin_failure_case(&source, "app.other.DeclaredFailure", "Common"),
        "{source}"
    );
    assert!(
        has_kotlin_failure_case(&source, "app.other.DeclaredFailure", "Declared"),
        "{source}"
    );
    // An import of the foreign failure would make both matches name it.
    assert!(!source.contains("import app.other"), "{source}");
    Ok(())
}

#[test]
fn the_companion_renders_a_namespace_with_the_library_casing() -> Result<()> {
    // The library owns the casing of a namespace, so a namespace with an
    // underscore is named the way the library names it.
    let source = namespaced_companion(super::Language::Typescript, "http_api")?;
    assert!(
        source.contains("import * as HttpApi from \"./http_api\";"),
        "{source}"
    );
    assert!(source.contains("| HttpApi.GreetingRegion"), "{source}");
    Ok(())
}

#[test]
fn the_companion_keeps_two_reads_of_the_same_name_apart() -> Result<()> {
    let registry = production_registry()?;
    let namespaced = namespaced_read(&registry, "GreetingRegion", "other")?;
    let plan = discover(&namespaced);
    let companions = super::emit::Companions::from_plan(&plan);
    let source = super::render_companion(super::Language::Typescript, &companions)?;
    assert!(source.contains("| GreetingRegion"), "{source}");
    assert!(source.contains("| Other.GreetingRegion"), "{source}");
    Ok(())
}

/// Canonical field validation rejects shape drift before discovering reads.
#[test]
fn canonical_request_errors_require_exact_named_fields() -> Result<()> {
    use facet_generate::reflection::format::Named;

    for case in [
        "SignedOut",
        "NotFound",
        "Denied",
        "BadInput",
        "RateLimited",
        "Unavailable",
        "Offline",
        "InvalidReply",
    ] {
        for mutation in [
            "missing-view",
            "wrong-view",
            "foreign-view",
            "extra-field",
            "tuple",
            "missing-message",
            "wrong-message",
        ] {
            let expected_fields = match case {
                "SignedOut" => 2,
                "Denied" | "BadInput" | "RateLimited" | "Unavailable" => 2,
                _ => 1,
            };
            if expected_fields == 1 && matches!(mutation, "missing-message" | "wrong-message") {
                continue;
            }
            let mut registry = production_registry()?;
            let key = QualifiedTypeName::root("RequestError".to_owned());
            let Some(ContainerFormat::Enum(variants, _, _)) = registry.get_mut(&key) else {
                return Err(anyhow::anyhow!("RequestError is not registered as an enum"));
            };
            let variant = variants
                .values_mut()
                .find(|variant| variant.name == case)
                .ok_or_else(|| anyhow::anyhow!("missing case {case}"))?;
            let VariantFormat::Struct(fields) = &mut variant.value else {
                return Err(anyhow::anyhow!("{case} does not use named fields"));
            };
            match mutation {
                "missing-view" => fields.retain(|field| field.name != "view"),
                "missing-message" => fields.retain(|field| field.name != "message"),
                "extra-field" => fields.push(Named::new(&Format::Str, "extra".to_owned())),
                "tuple" => {
                    variant.value = VariantFormat::NewType(Box::new(Format::TypeName(
                        QualifiedTypeName::root("ViewError".to_owned()),
                    )))
                }
                other => {
                    let field_name = if other == "wrong-message" {
                        "message"
                    } else {
                        "view"
                    };
                    let field = fields
                        .iter_mut()
                        .find(|field| field.name == field_name)
                        .ok_or_else(|| anyhow::anyhow!("missing {field_name}"))?;
                    field.value = if other == "foreign-view" {
                        Format::TypeName(QualifiedTypeName::namespaced(
                            "other".to_owned(),
                            "ViewError".to_owned(),
                        ))
                    } else if other == "wrong-message" {
                        Format::U32
                    } else {
                        Format::Str
                    };
                }
            }
            let plan = discover(&registry);
            assert!(plan.regions.is_empty(), "{case}: {mutation}");
            assert_eq!(
                rejected_of(&plan, "GreetingRegion")?.reason,
                Rejection::MissingCanonicalTypes,
                "{case}: {mutation}"
            );
        }
    }
    Ok(())
}

#[test]
fn missing_canonical_types_reject_reads() -> Result<()> {
    for name in ["ViewError", "RequestError", "Refresh"] {
        let mut registry = production_registry()?;
        registry.remove(&QualifiedTypeName::root(name.to_owned()));
        let plan = discover(&registry);
        assert!(plan.regions.is_empty());
        assert_eq!(
            rejected_of(&plan, "GreetingRegion")?.reason,
            Rejection::MissingCanonicalTypes
        );
    }
    Ok(())
}

#[test]
fn malformed_read_variants_fail_closed() -> Result<()> {
    for (mutation, reason) in [
        ("no-loading", Rejection::NoLoadingVariant),
        ("no-failed", Rejection::NoFailedVariant),
        ("extra-variant", Rejection::UnsupportedVariant),
        ("loading-payload", Rejection::UnsupportedVariant),
        ("foreign-refresh", Rejection::MalformedReady),
    ] {
        let mut registry = production_registry()?;
        let Some(ContainerFormat::Enum(variants, _, _)) =
            registry.get_mut(&QualifiedTypeName::root("GreetingRegion".to_owned()))
        else {
            return Err(anyhow::anyhow!("missing GreetingRegion"));
        };
        match mutation {
            "no-loading" => variants.retain(|_, variant| variant.name != "Loading"),
            "no-failed" => variants.retain(|_, variant| variant.name != "Failed"),
            "extra-variant" => {
                variants
                    .values_mut()
                    .find(|variant| variant.name == "Loading")
                    .ok_or_else(|| anyhow::anyhow!("no Loading"))?
                    .name = "Other".to_owned()
            }
            "loading-payload" => {
                variants
                    .values_mut()
                    .find(|variant| variant.name == "Loading")
                    .ok_or_else(|| anyhow::anyhow!("no Loading"))?
                    .value = VariantFormat::NewType(Box::new(Format::Str))
            }
            _ => {
                let ready = variants
                    .values_mut()
                    .find(|variant| variant.name == "Ready")
                    .ok_or_else(|| anyhow::anyhow!("no Ready"))?;
                let VariantFormat::Struct(fields) = &mut ready.value else {
                    return Err(anyhow::anyhow!("Ready is not a struct"));
                };
                fields
                    .iter_mut()
                    .find(|field| field.name == "refresh")
                    .ok_or_else(|| anyhow::anyhow!("no refresh"))?
                    .value = Format::TypeName(QualifiedTypeName::namespaced(
                    "other".to_owned(),
                    "Refresh".to_owned(),
                ));
            }
        }
        assert_eq!(
            rejected_of(&discover(&registry), "GreetingRegion")?.reason,
            reason,
            "{mutation}"
        );
    }
    Ok(())
}

#[test]
fn recovery_addresses_and_submissions_are_excluded() -> Result<()> {
    let plan = production_plan()?;
    let names = ["Region", "Recovery", "Submission"];
    for name in names {
        assert!(plan.regions.iter().all(|region| region.name.name != name));
        assert!(
            plan.rejected
                .iter()
                .all(|candidate| candidate.name.name != name)
        );
    }
    Ok(())
}

#[test]
fn declared_companions_forward_common_failures_unchanged() -> Result<()> {
    let web = synthetic_companion(super::Language::Typescript)?;
    assert!(web.contains("value: region.value.value"), "{web}");
    let swift = synthetic_companion(super::Language::Swift)?;
    assert!(swift.contains("return .commonFailure(error)"), "{swift}");
    let kotlin = synthetic_companion(super::Language::Kotlin)?;
    assert!(
        kotlin.contains("RegionRendering.CommonFailure(failure.value)"),
        "{kotlin}"
    );
    assert!(
        kotlin.contains("RegionRendering.DeclaredFailure"),
        "{kotlin}"
    );
    Ok(())
}

#[test]
fn companions_stay_inside_existing_output_roots() {
    use std::path::Path;
    let root = Path::new("output");
    assert_eq!(
        super::companion_path(super::Language::Typescript, root),
        root.join("read-region.ts")
    );
    assert_eq!(
        super::companion_path(super::Language::Swift, root),
        root.join("app/Sources/App/ReadRegions.swift")
    );
    assert_eq!(
        super::companion_path(super::Language::Kotlin, root),
        root.join("app/ReadRegions.kt")
    );
}

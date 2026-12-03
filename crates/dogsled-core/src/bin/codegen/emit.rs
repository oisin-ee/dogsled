//! Emits the shared read-region companions for the web and the native shells.
//!
//! The companions name the concrete read types that the core already
//! generates. They add no data of their own: the web receives a union of
//! the existing app types, and the native shells receive accessors that read
//! the rendering state of the region they are given.
//!
//! The rendering projection itself is the core's own `RegionRendering`, so
//! the companions only read it. Each companion is a plugin on the language's
//! own generator, so it is written with that language's emitter and its
//! module helpers. The companion declares no types of its own, so the
//! generator runs it against an empty registry.
//!
//! The carriers hold only what the emission reads: the qualified names of
//! the region and of its failure, how the failure reports itself, and
//! whether the region can be inactive. The payload's format stays in the
//! discovery, which owns it.
//!
//! Every name is rendered by the language's own emitter, and every import
//! comes from the generator's own module header, so the casing and the
//! import syntax belong to the library. A type of another namespace keeps
//! its full identity: the companion names it with the module that owns it,
//! so two types that share a short name stay apart.

use std::{collections::BTreeMap, io};

use facet_generate::{
    Registry,
    generation::{
        CodeGeneratorConfig, Emitter,
        indent::{IndentConfig, IndentWrite, IndentedWriter},
        kotlin::Kotlin,
        plugin::EmitterPlugin,
        swift::Swift,
        typescript::TypeScript,
    },
    reflection::format::{Format, Namespace, QualifiedTypeName},
};

use super::discovery::{FailureKind, ReadPlan, ReadRegion};

/// The web companion's module name.
pub(crate) const TYPESCRIPT_MODULE: &str = "read-region";
/// The Swift package directory preserves the existing generated package name.
pub(crate) const SWIFT_PACKAGE: &str = "app";
/// The Swift source module uses the generator's upper-camel casing.
pub(crate) const SWIFT_MODULE: &str = "App";
/// The Kotlin companion's module name.
pub(crate) const KOTLIN_MODULE: &str = "app";

/// The web companion's union name.
pub(crate) const READ_REGION: &str = "ReadRegion";
/// The native accessor's name.
pub(crate) const REGION_RENDERING: &str = "regionRendering";
/// The core's rendering projection, which every companion reads.
pub(crate) const REGION_RENDERING_TYPE: &str = "RegionRendering";
/// The module the web's own types live in.
pub(crate) const TYPESCRIPT_APP_MODULE: &str = "./app";

/// One region, as the emission reads it.
#[derive(Debug, Clone)]
pub(crate) struct CompanionRegion {
    /// The region's own qualified name.
    pub(crate) name: QualifiedTypeName,
    /// The type the region fails with.
    pub(crate) failure: QualifiedTypeName,
    /// How the failure reports itself.
    pub(crate) failure_kind: FailureKind,
    /// Whether the region can be inactive.
    pub(crate) not_applicable: bool,
}

/// The web companion: a union of the concrete read types.
#[derive(Debug, Clone)]
pub(crate) struct TypeScriptReadRegion {
    /// The regions the union covers.
    pub(crate) regions: Vec<CompanionRegion>,
}

impl EmitterPlugin<TypeScript> for TypeScriptReadRegion {
    fn module_helpers(
        &self,
        w: &mut dyn IndentWrite,
        config: &CodeGeneratorConfig,
    ) -> io::Result<()> {
        let lang = TypeScript::new(config, &Registry::new());
        // The web's own types live in one module, so the root types are
        // named in one import from that module. A type of another namespace
        // keeps its namespace, and the generator's own module header imports
        // that namespace.
        let root_regions: Vec<&CompanionRegion> = self
            .regions
            .iter()
            .filter(|region| matches!(region.name.namespace, Namespace::Root))
            .collect();
        writeln!(w, "import type {{")?;
        writeln!(w, "    {REGION_RENDERING_TYPE},")?;
        for region in root_regions {
            writeln!(w, "    {},", region.name.name)?;
        }
        writeln!(w, "}} from \"{TYPESCRIPT_APP_MODULE}\";")?;
        writeln!(w)?;
        writeln!(w, "/** Every read region the core can hand the shell. */")?;
        writeln!(w, "export type {READ_REGION} =")?;
        for region in &self.regions {
            writeln!(
                w,
                "    | {}",
                rendered(&Format::TypeName(region.name.clone()), &lang)?
            )?;
        }
        writeln!(w, "    ;")?;
        writeln!(w)?;
        write_typescript_rendering(w, &self.regions)
    }
}

/// Writes the web's rendering projection.
///
/// The projection reads the generated union's own cases, so it declares no
/// type of its own. A common failure and the refresh are forwarded
/// unchanged, and a declared failure selects only the marker.
///
/// A case is written only when a region of the plan has it, so the emitted
/// switch stays comparable with the union it reads.
fn write_typescript_rendering(
    w: &mut dyn IndentWrite,
    regions: &[CompanionRegion],
) -> io::Result<()> {
    let has_declared = regions
        .iter()
        .any(|region| region.failure_kind == FailureKind::CommonAndDeclared);
    let has_not_applicable = regions.iter().any(|region| region.not_applicable);
    writeln!(w, "/** The rendering state of this region. */")?;
    writeln!(
        w,
        "export function {REGION_RENDERING}(region: {READ_REGION}): {REGION_RENDERING_TYPE} {{"
    )?;
    writeln!(w, "    switch (region.kind) {{")?;
    writeln!(w, "        case \"Loading\":")?;
    writeln!(w, "            return {{ kind: \"Loading\" }};")?;
    writeln!(w, "        case \"Ready\":")?;
    writeln!(
        w,
        "            return {{ kind: \"Ready\", refresh: region.refresh }};"
    )?;
    if has_not_applicable {
        writeln!(w, "        case \"NotApplicable\":")?;
        writeln!(w, "            return {{ kind: \"NotApplicable\" }};")?;
    }
    writeln!(w, "        case \"Failed\":")?;
    if has_declared {
        writeln!(w, "            switch (region.value.kind) {{")?;
        writeln!(w, "                case \"Common\":")?;
        writeln!(
            w,
            "                    return {{ kind: \"CommonFailure\", value: region.value.value }};"
        )?;
        writeln!(w, "                case \"Declared\":")?;
        writeln!(
            w,
            "                    return {{ kind: \"DeclaredFailure\" }};"
        )?;
        writeln!(w, "                default:")?;
        writeln!(
            w,
            "                    return {{ kind: \"CommonFailure\", value: region.value }};"
        )?;
        writeln!(w, "            }}")?;
    } else {
        writeln!(
            w,
            "            return {{ kind: \"CommonFailure\", value: region.value }};"
        )?;
    }
    writeln!(w, "    }}")?;
    writeln!(w, "}}")
}

/// The Swift companion: an accessor per region.
#[derive(Debug, Clone)]
pub(crate) struct SwiftReadRegion {
    /// The regions the accessors cover.
    pub(crate) regions: Vec<CompanionRegion>,
}

impl EmitterPlugin<Swift> for SwiftReadRegion {
    fn module_helpers(
        &self,
        w: &mut dyn IndentWrite,
        config: &CodeGeneratorConfig,
    ) -> io::Result<()> {
        let lang = Swift::new(config, &Registry::new());
        for region in &self.regions {
            let name = rendered(&Format::TypeName(region.name.clone()), &lang)?;
            writeln!(w, "extension {name} {{")?;
            writeln!(w, "    /// The rendering state of this region.")?;
            writeln!(
                w,
                "    public var {REGION_RENDERING}: {REGION_RENDERING_TYPE} {{"
            )?;
            writeln!(w, "        switch self {{")?;
            writeln!(w, "        case .loading:")?;
            writeln!(w, "            return .loading")?;
            writeln!(w, "        case .failed(let failure):")?;
            match region.failure_kind {
                FailureKind::Common => {
                    writeln!(w, "            return .commonFailure(failure)")?;
                }
                FailureKind::CommonAndDeclared => {
                    writeln!(w, "            switch failure {{")?;
                    writeln!(w, "            case .common(let error):")?;
                    writeln!(w, "                return .commonFailure(error)")?;
                    writeln!(w, "            case .declared(_, _):")?;
                    writeln!(w, "                return .declaredFailure")?;
                    writeln!(w, "            }}")?;
                }
            }
            writeln!(w, "        case .ready(_, let refresh):")?;
            writeln!(w, "            return .ready(refresh: refresh)")?;
            if region.not_applicable {
                writeln!(w, "        case .notApplicable:")?;
                writeln!(w, "            return .notApplicable")?;
            }
            writeln!(w, "        }}")?;
            writeln!(w, "    }}")?;
            writeln!(w, "}}")?;
            writeln!(w)?;
        }
        Ok(())
    }
}

/// The Kotlin companion: an accessor per region.
#[derive(Debug, Clone)]
pub(crate) struct KotlinReadRegion {
    /// The regions the accessors cover.
    pub(crate) regions: Vec<CompanionRegion>,
}

impl EmitterPlugin<Kotlin> for KotlinReadRegion {
    fn module_helpers(
        &self,
        w: &mut dyn IndentWrite,
        config: &CodeGeneratorConfig,
    ) -> io::Result<()> {
        let lang = Kotlin::new(config, &Registry::new());
        for region in &self.regions {
            let name = rendered(
                &Format::TypeName(kotlin_type_name(&region.name, config)),
                &lang,
            )?;
            writeln!(w, "val {name}.{REGION_RENDERING}: {REGION_RENDERING_TYPE}")?;
            writeln!(w, "    get() = when (this) {{")?;
            writeln!(
                w,
                "        is {name}.Loading -> {REGION_RENDERING_TYPE}.Loading"
            )?;
            writeln!(w, "        is {name}.Failed -> ")?;
            match region.failure_kind {
                FailureKind::Common => {
                    writeln!(
                        w,
                        "            {REGION_RENDERING_TYPE}.CommonFailure(this.value)"
                    )?;
                }
                FailureKind::CommonAndDeclared => {
                    let failure = rendered(
                        &Format::TypeName(kotlin_type_name(&region.failure, config)),
                        &lang,
                    )?;
                    writeln!(w, "            when (val failure = this.value) {{")?;
                    writeln!(
                        w,
                        "                is {failure}.Common -> {REGION_RENDERING_TYPE}.CommonFailure(failure.value)"
                    )?;
                    writeln!(
                        w,
                        "                is {failure}.Declared -> {REGION_RENDERING_TYPE}.DeclaredFailure"
                    )?;
                    writeln!(w, "            }}")?;
                }
            }
            writeln!(
                w,
                "        is {name}.Ready -> {REGION_RENDERING_TYPE}.Ready(this.refresh)"
            )?;
            if region.not_applicable {
                writeln!(
                    w,
                    "        is {name}.NotApplicable -> {REGION_RENDERING_TYPE}.NotApplicable"
                )?;
            }
            writeln!(w, "    }}")?;
            writeln!(w)?;
        }
        Ok(())
    }
}

/// The companions of one generation run.
#[derive(Debug, Clone)]
pub(crate) struct Companions {
    /// The regions the companions cover.
    pub(crate) regions: Vec<CompanionRegion>,
}

impl Companions {
    /// The carriers of a read plan.
    pub(crate) fn from_plan(plan: &ReadPlan) -> Self {
        Self {
            regions: plan.regions.iter().map(CompanionRegion::from).collect(),
        }
    }

    /// The web companion.
    #[must_use]
    pub(crate) fn typescript(&self) -> TypeScriptReadRegion {
        TypeScriptReadRegion {
            regions: self.regions.clone(),
        }
    }

    /// The Swift companion.
    #[must_use]
    pub(crate) fn swift(&self) -> SwiftReadRegion {
        SwiftReadRegion {
            regions: self.regions.clone(),
        }
    }

    /// The Kotlin companion.
    #[must_use]
    pub(crate) fn kotlin(&self) -> KotlinReadRegion {
        KotlinReadRegion {
            regions: self.regions.clone(),
        }
    }
}

impl From<&ReadRegion> for CompanionRegion {
    fn from(region: &ReadRegion) -> Self {
        Self {
            name: region.name.clone(),
            failure: region.failure.clone(),
            failure_kind: region.failure_kind,
            not_applicable: region.not_applicable,
        }
    }
}

/// The configuration of the web companion.
///
/// The namespaces that the companion names are the ones the generator's
/// module header imports, so the header owns the casing and the import
/// syntax. The web's own types are imported from the web's module, not from
/// a namespace.
pub(crate) fn typescript_config(regions: &[CompanionRegion]) -> CodeGeneratorConfig {
    let mut config = CodeGeneratorConfig::new(TYPESCRIPT_MODULE.to_owned());
    let mut external: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for region in regions {
        collect_namespace(&mut config, &mut external, &region.name);
    }
    config.external_definitions = external;
    config
}

/// The configuration of the Swift companion.
///
/// Swift imports every namespace it names, so the companion's names are the
/// external definitions of the module header.
pub(crate) fn swift_config(regions: &[CompanionRegion]) -> CodeGeneratorConfig {
    let mut config = CodeGeneratorConfig::new(SWIFT_MODULE.to_owned());
    let mut external: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for region in regions {
        collect_namespace(&mut config, &mut external, &region.name);
        if region.failure_kind == FailureKind::CommonAndDeclared {
            collect_namespace(&mut config, &mut external, &region.failure);
        }
    }
    config.external_definitions = external;
    config
}

/// The configuration of the Kotlin companion.
///
/// The companion lives in the core's own Kotlin package, so a type of that
/// package needs no import.
pub(crate) fn kotlin_config() -> CodeGeneratorConfig {
    CodeGeneratorConfig::new(KOTLIN_MODULE.to_owned())
}

/// Records one named type as a namespace the module header imports.
fn collect_namespace(
    config: &mut CodeGeneratorConfig,
    external: &mut BTreeMap<String, Vec<String>>,
    name: &QualifiedTypeName,
) {
    let Namespace::Named(namespace) = &name.namespace else {
        return;
    };
    config.referenced_namespaces.insert(namespace.clone());
    external
        .entry(namespace.clone())
        .or_default()
        .push(name.name.clone());
}

/// Keeps root types local and qualifies foreign types with their generated module.
fn kotlin_type_name(name: &QualifiedTypeName, config: &CodeGeneratorConfig) -> QualifiedTypeName {
    let Namespace::Named(namespace) = &name.namespace else {
        return name.clone();
    };
    let module = CodeGeneratorConfig::new(namespace.clone()).with_parent(config.module_name());
    QualifiedTypeName::namespaced(module.module_name().to_owned(), name.name.clone())
}

/// The text the language's own emitter writes for a format.
fn rendered<L>(format: &Format, lang: &L) -> io::Result<String>
where
    Format: Emitter<L>,
{
    let mut buffer = Vec::new();
    let mut writer = IndentedWriter::new(&mut buffer, IndentConfig::Space(0));
    format.write(&mut writer, lang)?;
    String::from_utf8(buffer).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

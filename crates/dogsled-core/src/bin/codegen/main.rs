//! Generates reflected core types and read-region companions for each shell.

mod discovery;
mod emit;

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use crux_core::type_generation::facet::{CodeGenerator, Config, TypeRegistry};
use facet_generate::Registry;
use facet_generate::generation::{
    kotlin::KotlinCodeGenerator, swift::SwiftCodeGenerator, typescript::TypeScriptCodeGenerator,
};

#[derive(Clone, Copy)]
pub(crate) enum Language {
    Typescript,
    Swift,
    Kotlin,
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let language = match args
        .next()
        .ok_or_else(|| anyhow!("language required"))?
        .as_str()
    {
        "typescript" => Language::Typescript,
        "swift" => Language::Swift,
        "kotlin" => Language::Kotlin,
        _ => return Err(anyhow!("unsupported language")),
    };
    let output = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow!("output directory required"))?,
    );
    let app = core_types()?;
    let config = Config::builder("app", &output).build();
    match language {
        Language::Typescript => app.typescript(&config)?,
        Language::Swift => app.swift(&config)?,
        Language::Kotlin => app.kotlin(&config)?,
    }
    let registry = app.registry();
    let plan = discovery::discover(&registry);
    // A malformed read is a core defect, not a type the shells can omit.
    if let Some(rejected) = plan.rejected.first() {
        return Err(anyhow!(
            "the read region {} {}",
            rejected.name.name,
            rejected.reason
        ));
    }
    write_companion(language, &output, &emit::Companions::from_plan(&plan))
}

fn core_types() -> Result<CodeGenerator> {
    Ok(TypeRegistry::new()
        .register_type::<dogsled_core::region::RegionRendering>()?
        .register_app::<dogsled_core::Dogsled>()?
        .build()?)
}

/// Companions reference existing generated types and declare no new payloads.
fn write_companion(language: Language, output: &Path, companions: &emit::Companions) -> Result<()> {
    let source = render_companion(language, companions)?;
    let path = companion_path(language, output);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, source)?;
    Ok(())
}

fn render_companion(language: Language, companions: &emit::Companions) -> Result<String> {
    let mut source = Vec::new();
    match language {
        Language::Typescript => {
            let config = emit::typescript_config(&companions.regions);
            let generator = TypeScriptCodeGenerator::new(&config)
                .with_plugins(vec![std::sync::Arc::new(companions.typescript())]);
            generator.output(&mut source, &Registry::new())?;
        }
        Language::Swift => {
            let config = emit::swift_config(&companions.regions);
            let generator = SwiftCodeGenerator::new(&config)
                .with_plugins(vec![std::sync::Arc::new(companions.swift())]);
            generator.output(&mut source, &Registry::new())?;
        }
        Language::Kotlin => {
            let config = emit::kotlin_config();
            let generator = KotlinCodeGenerator::new(&config)
                .with_plugins(vec![std::sync::Arc::new(companions.kotlin())]);
            generator.output(&mut source, &Registry::new())?;
        }
    }
    Ok(String::from_utf8(source)?)
}

fn companion_path(language: Language, output: &Path) -> PathBuf {
    match language {
        Language::Typescript => output.join("read-region.ts"),
        Language::Swift => output
            .join(emit::SWIFT_PACKAGE)
            .join("Sources")
            .join(emit::SWIFT_MODULE)
            .join("ReadRegions.swift"),
        Language::Kotlin => output.join(emit::KOTLIN_MODULE).join("ReadRegions.kt"),
    }
}

#[cfg(test)]
mod tests;

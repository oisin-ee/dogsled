use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, ensure};
use crux_core::{bridge::Requests, capability::Operation};
use dogsled_core::{app, live::LiveOperation, region::RegionRendering};
use facet::{Def, Facet, Shape, StructKind, Type, UserType};
use facet_generate::reflection::format::{ContainerFormat, QualifiedTypeName};

/// Start from the Rust shapes, not registry keys: the registry has already coalesced
/// any two types with the same generated name by the time we can inspect it.
#[test]
fn native_types_have_distinct_names_and_keep_their_public_tags() -> Result<()> {
    let registry = super::production_registry()?;
    let mut pending = vec![
        app::Event::SHAPE,
        app::ViewModel::SHAPE,
        Requests::<app::EffectFfi>::SHAPE,
        <app::PortalHttp as Operation>::Output::SHAPE,
        <LiveOperation as Operation>::Output::SHAPE,
        RegionRendering::SHAPE,
    ];
    let mut visited = HashSet::new();
    let mut owners = BTreeMap::new();
    while let Some(shape) = pending.pop() {
        if !visited.insert(shape.id) {
            continue;
        }
        pending.extend(shape.type_params.iter().map(facet::TypeParam::shape));
        if !matches!(shape.def, Def::Undefined) {
            continue; // Options and collections encode their contents, not a named type.
        }
        let name = shape
            .get_builtin_attr_value::<&str>("rename")
            .unwrap_or_else(|| shape.effective_name());
        match shape.ty {
            Type::User(UserType::Struct(s)) => {
                push_fields(&mut pending, s.fields);
                if s.kind == StructKind::Tuple || shape.has_builtin_attr("transparent") {
                    continue;
                }
            }
            Type::User(UserType::Enum(e)) => {
                let Some(ContainerFormat::Enum(generated, _, _)) =
                    registry.get(&QualifiedTypeName::root(name.to_owned()))
                else {
                    anyhow::bail!("missing native enum {name}");
                };
                let mut public = 0;
                // Serde uses the declaration index, including any preceding skipped cases.
                for (tag, variant) in e.variants.iter().enumerate() {
                    if !variant.has_builtin_attr("skip") {
                        let native = generated.get(&u32::try_from(tag)?);
                        ensure!(
                            native.is_some_and(|v| v.name == variant.effective_name()),
                            "{name}::{} does not have Rust tag {tag}",
                            variant.name
                        );
                        push_fields(&mut pending, variant.data.fields);
                        public += 1;
                    }
                }
                ensure!(generated.len() == public, "extra native variant of {name}");
            }
            _ => continue,
        }
        if let Some(first) = owners.insert(name, shape.module_path) {
            anyhow::bail!(
                "duplicate native type {name}: {first:?} and {:?}",
                shape.module_path
            );
        }
        ensure!(
            registry.contains_key(&QualifiedTypeName::root(name.to_owned())),
            "missing native type {name}"
        );
    }
    Ok(())
}

fn push_fields(pending: &mut Vec<&'static Shape>, fields: &[facet::Field]) {
    pending.extend(
        fields
            .iter()
            .filter(|f| !f.should_skip_serializing_unconditional())
            .map(facet::Field::shape),
    );
}

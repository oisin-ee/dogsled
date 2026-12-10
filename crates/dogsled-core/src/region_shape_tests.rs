use crate::{
    region::{RequestError, ViewError},
    sample::ViewModel,
};
use facet::{Facet, Shape, Type, UserType};
use std::collections::HashSet;

fn check(shape: &'static Shape, seen: &mut HashSet<facet::ConstTypeId>) -> Result<(), String> {
    if !seen.insert(shape.id) {
        return Ok(());
    }
    let inspect =
        |fields: &[facet::Field], seen: &mut HashSet<facet::ConstTypeId>| -> Result<(), String> {
            for field in fields {
                let shape = field.shape();
                let name = field.name.to_lowercase();
                if (name.contains("error") || name.contains("failure"))
                    && (shape.id == String::SHAPE.id || shape.id == Option::<String>::SHAPE.id)
                {
                    return Err(format!("{} must use a typed failure", field.name));
                }
                if name.contains("busy") && shape.id == bool::SHAPE.id {
                    return Err(format!(
                        "{} must use region or submission state",
                        field.name
                    ));
                }
                check(shape, seen)?;
            }
            Ok(())
        };
    match shape.ty {
        Type::User(UserType::Struct(s)) => inspect(s.fields, seen)?,
        Type::User(UserType::Enum(e)) => {
            for variant in e.variants {
                if variant.name == "Failed" {
                    if variant.data.fields.len() != 1 {
                        return Err("Failed must carry one typed failure".into());
                    }
                    let failure = variant.data.fields[0].shape();
                    if failure.id != RequestError::SHAPE.id {
                        let Type::User(UserType::Enum(endpoint)) = failure.ty else {
                            return Err("Failed must preserve common and declared cases".into());
                        };
                        let common = endpoint.variants.iter().find(|v| v.name == "Common");
                        let declared = endpoint.variants.iter().find(|v| v.name == "Declared");
                        if !common.is_some_and(|v| {
                            v.data.fields.len() == 1
                                && v.data.fields[0].shape().id == RequestError::SHAPE.id
                        }) || !declared.is_some_and(|v| {
                            v.data.fields.len() == 2
                                && v.data.fields.iter().any(|f| {
                                    f.name == "error"
                                        && matches!(f.shape().ty, Type::User(UserType::Enum(_)))
                                })
                                && v.data.fields.iter().any(|f| {
                                    f.name == "view" && f.shape().id == ViewError::SHAPE.id
                                })
                        }) {
                            return Err(
                                "Endpoint failure must preserve Common and Declared with copy"
                                    .into(),
                            );
                        }
                    }
                }
                inspect(variant.data.fields, seen)?;
            }
        }
        _ => {}
    }
    for param in shape.type_params {
        check(param.shape, seen)?;
    }
    Ok(())
}

#[test]
fn views_have_no_loose_failure_strings_or_busy_flags() {
    assert_eq!(check(ViewModel::SHAPE, &mut HashSet::new()), Ok(()));
    assert_eq!(
        check(crate::app::ViewModel::SHAPE, &mut HashSet::new()),
        Ok(())
    );
}

#[test]
fn guard_rejects_nested_legacy_shapes() {
    #[derive(Facet)]
    struct Legacy {
        request_error: Option<String>,
    }
    #[derive(Facet)]
    struct Busy {
        request_busy: bool,
    }
    #[derive(Facet)]
    #[repr(C)]
    enum Failure {
        Failed(String),
    }
    let Failure::Failed(value) = Failure::Failed(String::new());
    assert!(value.is_empty());
    #[derive(Facet)]
    #[repr(C)]
    enum NoCopy {
        Common(RequestError),
        Declared { error: crate::region::Recovery },
    }
    #[derive(Facet)]
    #[repr(C)]
    enum MissingCopySubmission {
        Failed(NoCopy),
    }
    let no_copy = NoCopy::Declared {
        error: crate::region::Recovery::GoBack,
    };
    let MissingCopySubmission::Failed(no_copy) = MissingCopySubmission::Failed(no_copy);
    assert!(matches!(
        no_copy,
        NoCopy::Declared {
            error: crate::region::Recovery::GoBack
        }
    ));
    let common = NoCopy::Common(RequestError::NotFound {
        view: crate::messages::error("Missing", "", None),
    });
    assert!(matches!(
        common,
        NoCopy::Common(RequestError::NotFound { .. })
    ));
    for shape in [
        Vec::<Legacy>::SHAPE,
        Busy::SHAPE,
        Failure::SHAPE,
        MissingCopySubmission::SHAPE,
    ] {
        assert!(check(shape, &mut HashSet::new()).is_err());
    }
}

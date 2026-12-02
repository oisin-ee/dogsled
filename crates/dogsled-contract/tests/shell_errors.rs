use dogsled_contract::{CommonError, errors};
use serde::{Serialize, de::DeserializeOwned};
use std::fmt::Debug;

fn roundtrip<T: Serialize + DeserializeOwned + Debug + PartialEq>(value: T) -> T {
    let bytes = bincode::serialize(&value).unwrap();
    let decoded = bincode::deserialize(&bytes).unwrap();
    assert_eq!(value, decoded);
    decoded
}

#[test]
fn contract_errors_cross_the_binary_bridge_without_conversion() {
    for error in [
        CommonError::Unauthorized(errors::Unauthorized::new("Sign in.".into())),
        CommonError::Forbidden(errors::Forbidden::new("No access.".into())),
        CommonError::NotFound(errors::NotFound::new()),
        CommonError::BadInput(errors::BadInput::new("Check input.".into())),
        CommonError::TooManyRequests(errors::TooManyRequests::new("Wait.".into())),
        CommonError::ServiceUnavailable(errors::ServiceUnavailable::new("Unavailable.".into())),
    ] {
        roundtrip(error);
    }
    assert_eq!(
        serde_json::to_value(roundtrip(errors::NotFound::new())).unwrap(),
        serde_json::json!({})
    );
    assert_eq!(
        serde_json::to_value(roundtrip(errors::Unauthorized::new("message".into()))).unwrap(),
        serde_json::json!({"message": "message"})
    );
}
#[cfg(feature = "facet")]
mod reflection {
    use super::*;
    use facet_generate::{
        generation::{
            CodeGeneratorConfig, kotlin::KotlinCodeGenerator, swift::SwiftCodeGenerator,
            typescript::TypeScriptCodeGenerator,
        },
        reflection::{RegistryBuilder, format::QualifiedTypeName},
    };

    mod first {
        dogsled_contract::error_body!(FirstProblem, status: 409, { revision: u64 });
        dogsled_contract::endpoint_errors!(FirstUpdateError as UpdateError { FirstProblem });
    }
    mod second {
        dogsled_contract::error_body!(SecondProblem, status: 422, { limit: usize });
        dogsled_contract::endpoint_errors!(SecondUpdateError as UpdateError { SecondProblem });
    }

    #[derive(facet::Facet)]
    struct AliasBridge {
        first: first::UpdateError,
        second: second::UpdateError,
    }

    #[test]
    fn local_aliases_keep_distinct_rust_identities_in_every_generator() {
        use facet::Facet;
        assert_eq!(
            first::UpdateError::SHAPE.type_identifier,
            "FirstUpdateError"
        );
        assert_eq!(
            second::UpdateError::SHAPE.type_identifier,
            "SecondUpdateError"
        );
        roundtrip(first::UpdateError::FirstProblem(first::FirstProblem::new(
            7,
        )));
        roundtrip(second::UpdateError::SecondProblem(
            second::SecondProblem::new(500),
        ));
        let registry = RegistryBuilder::new()
            .add_type::<AliasBridge>()
            .unwrap()
            .build()
            .unwrap();
        let expected = [
            "AliasBridge",
            "FirstProblem",
            "FirstUpdateError",
            "SecondProblem",
            "SecondUpdateError",
        ];
        assert_eq!(
            registry.keys().cloned().collect::<Vec<_>>(),
            expected.map(|name| QualifiedTypeName::root(name.into()))
        );
        let config = CodeGeneratorConfig::new("app".into());
        let mut ts = Vec::new();
        let mut swift = Vec::new();
        let mut kotlin = Vec::new();
        TypeScriptCodeGenerator::new(&config)
            .output(&mut ts, &registry)
            .unwrap();
        SwiftCodeGenerator::new(&config)
            .output(&mut swift, &registry)
            .unwrap();
        KotlinCodeGenerator::new(&config)
            .output(&mut kotlin, &registry)
            .unwrap();
        for bytes in [ts, swift, kotlin] {
            let source = String::from_utf8(bytes).unwrap();
            for name in expected {
                assert!(source.contains(name), "missing {name}: {source}");
            }
            assert!(source.contains("FirstUpdateError"));
            assert!(source.contains("SecondUpdateError"));
        }
    }

    #[test]
    fn contract_registry_contains_only_unique_root_names() {
        #[derive(facet::Facet)]
        struct Bridge {
            common: CommonError,
        }
        let registry = RegistryBuilder::new()
            .add_type::<Bridge>()
            .unwrap()
            .build()
            .unwrap();
        let mut expected = vec![
            "Bridge",
            "CommonError",
            "Unauthorized",
            "Forbidden",
            "NotFound",
            "BadInput",
            "TooManyRequests",
            "ServiceUnavailable",
        ];
        expected.sort_unstable();
        assert_eq!(
            registry.keys().cloned().collect::<Vec<_>>(),
            expected
                .into_iter()
                .map(|name| QualifiedTypeName::root(name.into()))
                .collect::<Vec<_>>()
        );
    }
}

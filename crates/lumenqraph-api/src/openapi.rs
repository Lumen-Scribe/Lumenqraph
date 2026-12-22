//! Runtime loading of the repository's canonical OpenAPI specification.

const OPENAPI_YAML: &str = include_str!("../../../openapi.yaml");

pub fn build() -> serde_json::Value {
    serde_yaml::from_str(OPENAPI_YAML).expect("openapi.yaml must be a valid OpenAPI document")
}

#[cfg(test)]
mod tests {
    use super::build;

    #[test]
    fn loads_canonical_openapi_spec() {
        let spec = build();

        assert_eq!(spec["openapi"], "3.1.0");
        assert!(spec["paths"]["/health"]["get"].is_object());
    }
}

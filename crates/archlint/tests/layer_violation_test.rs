mod common;

use archlint::config::{Config, LayerConfig};
use archlint::detectors::layer_violation::LayerViolationDetector;
use archlint::detectors::Detector;
use common::{analyze_fixture_with_config, create_config_with_rule};

fn get_layer_config() -> Config {
    let layers = vec![
        LayerConfig {
            name: "domain".to_string(),
            path: "**/domain/**".to_string(),
            allowed_imports: vec![],
        },
        LayerConfig {
            name: "infra".to_string(),
            path: "**/infra/**".to_string(),
            allowed_imports: vec!["domain".to_string()],
        },
    ];

    let options_yaml = format!("layers:\n{}", serde_yaml::to_string(&layers).unwrap());
    create_config_with_rule("layer_violation", Some(&options_yaml))
}

#[test]
fn test_domain_imports_infra_violation() {
    let config = get_layer_config();
    let ctx = analyze_fixture_with_config("layers/violation", config);
    let detector = LayerViolationDetector;
    let smells = detector.detect(&ctx);

    assert_ne!(smells.len(), 0, "Expected to detect layer violation");
    assert!(smells.iter().any(|s| {
        s.files.iter().any(|f| f.ends_with("user.ts"))
            && s.locations
                .iter()
                .any(|l| l.description.contains("layer 'infra'"))
    }));
}

#[test]
fn test_valid_layers_ok() {
    let config = get_layer_config();
    let ctx = analyze_fixture_with_config("layers/valid", config);
    let detector = LayerViolationDetector;
    let smells = detector.detect(&ctx);

    assert_eq!(
        smells.len(),
        0,
        "Expected no layer violations in valid fixture"
    );
}

#[test]
fn test_no_layers_config() {
    let ctx = common::analyze_fixture("layers/violation");
    let detector = LayerViolationDetector;
    let smells = detector.detect(&ctx);

    assert_eq!(
        smells.len(),
        0,
        "Expected no violations when no layers are configured"
    );
}

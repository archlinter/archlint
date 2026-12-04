mod common;

use archlint::detectors::circular_type_deps::CircularTypeDepsDetector;
use archlint::detectors::Detector;
use common::analyze_fixture;

#[test]
fn test_type_cycle_detected() {
    let ctx = analyze_fixture("type_cycles/basic");
    let detector = CircularTypeDepsDetector;
    let smells = detector.detect(&ctx);

    assert_ne!(
        smells.len(),
        0,
        "Expected to detect circular type dependency"
    );
    assert!(smells.iter().any(|s| {
        s.files.iter().any(|f| f.ends_with("a.ts")) && s.files.iter().any(|f| f.ends_with("b.ts"))
    }));
}

#[test]
fn test_mixed_cycle_not_type_only() {
    let ctx = analyze_fixture("type_cycles/mixed");
    let detector = CircularTypeDepsDetector;
    let smells = detector.detect(&ctx);

    // In mixed, a.ts uses normal import, b.ts uses import type.
    // CircularTypeDepsDetector only looks for cycles where ALL edges are type-only.
    assert_eq!(
        smells.len(),
        0,
        "Expected no type-only cycle for mixed imports"
    );
}

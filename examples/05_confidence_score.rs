//! Finite bounded floating-point probability (`ConfidenceScore`).
//!
//! Least-power choice: IEEE-754 floats admit `NaN` and `±inf`, which poison
//! comparisons, sorting, and JSON serialization. Declaring `0.0..=1.0`
//! structurally excludes `NaN`, `±inf`, and out-of-range values at ingress.

/// Classifier confidence probability in `[0.0, 1.0]` (never `NaN` or infinite).
#[verin::domain(0.0..=1.0)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConfidenceScore(f64);

/// Classify a prediction without defensive `is_nan()` or range checks.
fn triage_label(score: ConfidenceScore) -> &'static str {
    let p = *score.as_inner();
    if p >= 0.85 {
        "auto-approve"
    } else if p >= 0.50 {
        "manual-review"
    } else {
        "reject"
    }
}

fn main() {
    let high = ConfidenceScore::try_new(0.92).unwrap();
    assert_eq!(triage_label(high), "auto-approve");

    assert_eq!(
        ConfidenceScore::try_new(f64::NAN).unwrap_err(),
        ConfidenceScoreError::IsNan
    );
    assert_eq!(
        ConfidenceScore::try_new(f64::INFINITY).unwrap_err(),
        ConfidenceScoreError::IsInfinite
    );
    assert_eq!(
        ConfidenceScore::try_new(1.05).unwrap_err(),
        ConfidenceScoreError::AboveMax { value: 1.05 }
    );
}

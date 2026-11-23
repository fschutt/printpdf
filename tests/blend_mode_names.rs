//! The JSON form of the blend modes and the deprecated names of the two inner enums.
//!
//! `BlendMode` is untagged, so its JSON holds only the kebab-case name of the inner mode. The names
//! of the variants (`Separable`, `NonSeparable`, and the misspelled `Seperable`, `NonSeperable`) are
//! not part of any document, and a document written under the old names reads back unchanged.

use printpdf::{BlendMode, ExtendedGraphicsState, NonSeparableBlendMode, SeparableBlendMode};

fn all_modes() -> Vec<(&'static str, BlendMode)> {
    use NonSeparableBlendMode as N;
    use SeparableBlendMode as S;
    vec![
        ("normal", BlendMode::Separable(S::Normal)),
        ("multiply", BlendMode::Separable(S::Multiply)),
        ("screen", BlendMode::Separable(S::Screen)),
        ("overlay", BlendMode::Separable(S::Overlay)),
        ("darken", BlendMode::Separable(S::Darken)),
        ("lighten", BlendMode::Separable(S::Lighten)),
        ("color-dodge", BlendMode::Separable(S::ColorDodge)),
        ("color-burn", BlendMode::Separable(S::ColorBurn)),
        ("hard-light", BlendMode::Separable(S::HardLight)),
        ("soft-light", BlendMode::Separable(S::SoftLight)),
        ("difference", BlendMode::Separable(S::Difference)),
        ("exclusion", BlendMode::Separable(S::Exclusion)),
        ("hue", BlendMode::NonSeparable(N::Hue)),
        ("saturation", BlendMode::NonSeparable(N::Saturation)),
        ("color", BlendMode::NonSeparable(N::Color)),
        ("luminosity", BlendMode::NonSeparable(N::Luminosity)),
    ]
}

#[test]
fn json_written_before_the_rename_reads_into_the_new_variants() {
    for (name, mode) in all_modes() {
        let json = format!("\"{name}\"");
        let parsed: BlendMode = serde_json::from_str(&json).expect(&json);
        assert_eq!(parsed, mode, "{json}");
    }
}

#[test]
fn the_new_variants_serialize_to_the_same_json() {
    for (name, mode) in all_modes() {
        assert_eq!(serde_json::to_string(&mode).unwrap(), format!("\"{name}\""));
    }
}

#[test]
fn a_graphics_state_keeps_its_blend_mode_in_json() {
    let gs = ExtendedGraphicsState::default()
        .with_blend_mode(BlendMode::NonSeparable(NonSeparableBlendMode::Luminosity));
    let mut json = serde_json::to_value(&gs).unwrap();
    assert_eq!(json["blendMode"], "luminosity");

    json["blendMode"] = "screen".into();
    let back: ExtendedGraphicsState = serde_json::from_value(json).unwrap();
    assert_eq!(*back.blend_mode(), BlendMode::screen());
}

#[test]
#[allow(deprecated)]
fn the_misspelled_type_names_still_compile() {
    use printpdf::{NonSeperableBlendMode, SeperableBlendMode};

    let separable: SeperableBlendMode = SeperableBlendMode::Multiply;
    assert_eq!(BlendMode::Separable(separable), BlendMode::multiply());

    let non_separable: NonSeperableBlendMode = NonSeperableBlendMode::Hue;
    assert_eq!(BlendMode::NonSeparable(non_separable), BlendMode::hue());
}

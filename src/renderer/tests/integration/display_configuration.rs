use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use roonscape_renderer::{
    OledProtectionConfiguration, load_oled_protection_configuration,
    oled_protection_from_display_configuration,
};
use serde_json::{Value, json};

#[test]
fn an_omitted_oled_protection_block_uses_defaults() {
    let configuration = oled_protection_from_display_configuration(&fixture(
        "display-configuration-default-oled-protection.json",
    ))
    .expect("Display Configuration without an OLED protection block should be valid");

    assert_oled_protection_defaults(configuration);
}

#[test]
fn a_missing_display_configuration_file_uses_oled_protection_defaults() {
    let task_directory = tempfile::tempdir().expect("temporary directory should be available");
    let configuration =
        load_oled_protection_configuration(&task_directory.path().join("display.json"))
            .expect("a fresh host should use OLED protection defaults");

    assert_oled_protection_defaults(configuration);
}

#[test]
fn loads_all_oled_protection_settings_from_the_host_file() {
    let task_directory = tempfile::tempdir().expect("temporary directory should be available");
    let configuration_file = task_directory.path().join("display.json");
    fs::write(
        &configuration_file,
        fixture("display-configuration-oled-protection.json"),
    )
    .expect("test Display Configuration should be writable");

    let configuration = load_oled_protection_configuration(&configuration_file)
        .expect("host OLED protection settings should load");

    assert_eq!(
        configuration.inactivity_grace_period(),
        Duration::from_secs(240)
    );
    assert_eq!(configuration.inactivity_dimmed_opacity(), 0.3);
    assert_eq!(configuration.pixel_shift_cadence(), Duration::from_secs(45));
    assert_eq!(
        configuration.layout_flip_dwell(),
        Some(Duration::from_secs(1200))
    );
    assert!(configuration.dark_palette_only());
}

#[test]
fn accepts_oled_protection_with_disabled_layout_mirroring() {
    let mut candidate = configured_display();
    candidate["oledProtection"]["layoutFlipDwellSeconds"] = Value::Null;

    let configuration = oled_protection_from_display_configuration(&candidate.to_string())
        .expect("null layout dwell should be valid");
    assert_eq!(configuration.layout_flip_dwell(), None);
}

#[test]
fn accepts_whole_seconds_with_decimal_or_exponent_notation() {
    let contents = fixture("display-configuration-oled-protection.json")
        .replace(": 240,", ": 240.0,")
        .replace(": 45,", ": 4.5e1,")
        .replace(": 1200,", ": 1200.0,");
    let configuration = oled_protection_from_display_configuration(&contents)
        .expect("whole seconds should be valid regardless of number notation");

    assert_eq!(
        configuration.inactivity_grace_period(),
        Duration::from_secs(240)
    );
    assert_eq!(configuration.pixel_shift_cadence(), Duration::from_secs(45));
    assert_eq!(
        configuration.layout_flip_dwell(),
        Some(Duration::from_secs(1200))
    );
}

#[test]
fn rejects_oled_protection_outside_the_shared_contract() {
    for (key, value) in [
        ("inactivityGracePeriodSeconds", json!(0)),
        (
            "inactivityGracePeriodSeconds",
            json!(9_007_199_254_740_992_u64),
        ),
        ("inactivityDimmedOpacity", json!(0)),
        ("inactivityDimmedOpacity", json!(1)),
        ("pixelShiftCadenceSeconds", json!(-1)),
        ("pixelShiftCadenceSeconds", json!(1.5)),
        ("layoutFlipDwellSeconds", json!(0)),
        ("layoutFlipDwellSeconds", json!(1.5)),
        ("darkPaletteOnly", json!("false")),
        ("unknownSetting", json!(true)),
    ] {
        let mut candidate = configured_display();
        candidate["oledProtection"][key] = value;
        assert!(
            oled_protection_from_display_configuration(&candidate.to_string()).is_err(),
            "unexpectedly accepted {candidate}",
        );
    }
}

#[test]
fn rejects_unknown_top_level_fields() {
    let mut candidate = configured_display();
    candidate["unknownSetting"] = json!(true);
    assert!(oled_protection_from_display_configuration(&candidate.to_string()).is_err());
}

#[test]
fn the_renderer_warns_about_invalid_display_configuration_before_startup() {
    let task_directory = tempfile::tempdir().expect("temporary directory should be available");
    let configuration_file = task_directory.path().join("display.json");
    fs::write(&configuration_file, r#"{"oledProtection":{}}"#).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_roonscape-renderer"))
        .arg("--config")
        .arg(configuration_file)
        .env("ROONSCAPE_CAPTURE_VIEWPORT", "invalid")
        .output()
        .expect("renderer executable should start");
    let stderr = String::from_utf8(output.stderr).unwrap();

    assert!(
        stderr.contains("Display Configuration violates the schema:"),
        "{stderr}"
    );
    assert!(
        stderr.contains("Using default OLED protection settings."),
        "{stderr}"
    );
    assert!(
        stderr.contains("ROONSCAPE_CAPTURE_VIEWPORT must use WIDTHxHEIGHT"),
        "{stderr}"
    );
}

#[test]
fn requires_a_boolean_lyrics_preference() {
    for enabled in [json!(true), json!(false)] {
        let mut configuration = configured_display();
        configuration["lyricsEnabled"] = enabled;
        assert!(oled_protection_from_display_configuration(&configuration.to_string()).is_ok());
    }
    for invalid in [Value::Null, json!("true"), json!(1)] {
        let mut configuration = configured_display();
        configuration["lyricsEnabled"] = invalid;
        assert!(oled_protection_from_display_configuration(&configuration.to_string()).is_err());
    }
    let mut configuration = configured_display();
    configuration
        .as_object_mut()
        .unwrap()
        .remove("lyricsEnabled");
    assert!(oled_protection_from_display_configuration(&configuration.to_string()).is_err());
}

fn assert_oled_protection_defaults(settings: OledProtectionConfiguration) {
    assert_eq!(settings.inactivity_grace_period(), Duration::from_secs(300));
    assert_eq!(settings.inactivity_dimmed_opacity(), 0.35);
    assert_eq!(settings.pixel_shift_cadence(), Duration::from_secs(60));
    assert_eq!(settings.layout_flip_dwell(), Some(Duration::from_secs(900)));
    assert!(!settings.dark_palette_only());
}

fn configured_display() -> Value {
    serde_json::from_str(&fixture("display-configuration-oled-protection.json")).unwrap()
}

fn fixture(name: &str) -> String {
    let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../shared/fixtures")
        .join(name);
    fs::read_to_string(fixture_path)
        .expect("shared Display Configuration fixture should be readable")
}

use std::env;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use jsonschema::Validator;
use serde::Deserialize;
use serde_json::Value;

const DISPLAY_CONFIGURATION_SCHEMA: &str =
    include_str!("../../shared/schema/display-configuration.schema.json");
static DISPLAY_CONFIGURATION_VALIDATOR: LazyLock<Validator> = LazyLock::new(|| {
    let schema: Value = serde_json::from_str(DISPLAY_CONFIGURATION_SCHEMA)
        .expect("embedded Display Configuration schema should be valid JSON");
    jsonschema::options()
        .build(&schema)
        .expect("embedded Display Configuration schema should compile")
});

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OledProtectionConfiguration {
    inactivity_grace_period: Duration,
    inactivity_dimmed_opacity: f64,
    pixel_shift_cadence: Duration,
    layout_flip_dwell: Option<Duration>,
    dark_palette_only: bool,
}

#[derive(Debug)]
pub enum DisplayConfigurationError {
    Io(io::Error),
    Json(serde_json::Error),
    Schema(String),
    Invalid(&'static str),
    MissingHome,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OledProtectionConfigurationFile {
    inactivity_grace_period_seconds: f64,
    inactivity_dimmed_opacity: f64,
    pixel_shift_cadence_seconds: f64,
    layout_flip_dwell_seconds: Option<f64>,
    dark_palette_only: bool,
}

impl Default for OledProtectionConfiguration {
    fn default() -> Self {
        Self {
            inactivity_grace_period: Duration::from_secs(300),
            inactivity_dimmed_opacity: 0.35,
            pixel_shift_cadence: Duration::from_secs(60),
            layout_flip_dwell: Some(Duration::from_secs(900)),
            dark_palette_only: false,
        }
    }
}

impl OledProtectionConfiguration {
    pub fn new(
        inactivity_grace_period: Duration,
        inactivity_dimmed_opacity: f64,
        pixel_shift_cadence: Duration,
        layout_flip_dwell: Option<Duration>,
        dark_palette_only: bool,
    ) -> Result<Self, DisplayConfigurationError> {
        if inactivity_grace_period.is_zero() {
            return Err(DisplayConfigurationError::Invalid(
                "inactivity grace period must be greater than zero",
            ));
        }
        if !(0.0 < inactivity_dimmed_opacity && inactivity_dimmed_opacity < 1.0) {
            return Err(DisplayConfigurationError::Invalid(
                "dimmed opacity must be greater than zero and less than one",
            ));
        }
        if pixel_shift_cadence.is_zero() {
            return Err(DisplayConfigurationError::Invalid(
                "pixel-shift cadence must be greater than zero",
            ));
        }
        if layout_flip_dwell == Some(Duration::ZERO) {
            return Err(DisplayConfigurationError::Invalid(
                "layout mirroring dwell must be greater than zero when enabled",
            ));
        }

        Ok(Self {
            inactivity_grace_period,
            inactivity_dimmed_opacity,
            pixel_shift_cadence,
            layout_flip_dwell,
            dark_palette_only,
        })
    }

    pub fn inactivity_grace_period(self) -> Duration {
        self.inactivity_grace_period
    }

    pub fn inactivity_dimmed_opacity(self) -> f64 {
        self.inactivity_dimmed_opacity
    }

    pub fn pixel_shift_cadence(self) -> Duration {
        self.pixel_shift_cadence
    }

    pub fn layout_flip_dwell(self) -> Option<Duration> {
        self.layout_flip_dwell
    }

    pub fn dark_palette_only(self) -> bool {
        self.dark_palette_only
    }
}

impl fmt::Display for DisplayConfigurationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "could not read Display Configuration: {error}"),
            Self::Json(error) => write!(formatter, "Display Configuration is not valid: {error}"),
            Self::Schema(error) => write!(
                formatter,
                "Display Configuration violates the schema: {error}"
            ),
            Self::Invalid(message) => formatter.write_str(message),
            Self::MissingHome => {
                formatter.write_str("HOME must be set when XDG_CONFIG_HOME is absent")
            }
        }
    }
}

impl Error for DisplayConfigurationError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::Schema(_) | Self::Invalid(_) | Self::MissingHome => None,
        }
    }
}

pub fn oled_protection_from_display_configuration(
    contents: &str,
) -> Result<OledProtectionConfiguration, DisplayConfigurationError> {
    let candidate: Value =
        serde_json::from_str(contents).map_err(DisplayConfigurationError::Json)?;
    DISPLAY_CONFIGURATION_VALIDATOR
        .validate(&candidate)
        .map_err(|error| DisplayConfigurationError::Schema(error.to_string()))?;
    let Some(settings) = candidate.get("oledProtection") else {
        return Ok(OledProtectionConfiguration::default());
    };
    let settings = OledProtectionConfigurationFile::deserialize(settings)
        .map_err(DisplayConfigurationError::Json)?;

    OledProtectionConfiguration::new(
        Duration::from_secs(settings.inactivity_grace_period_seconds as u64),
        settings.inactivity_dimmed_opacity,
        Duration::from_secs(settings.pixel_shift_cadence_seconds as u64),
        settings
            .layout_flip_dwell_seconds
            .map(|seconds| Duration::from_secs(seconds as u64)),
        settings.dark_palette_only,
    )
}

pub fn load_oled_protection_configuration(
    configuration_file: &Path,
) -> Result<OledProtectionConfiguration, DisplayConfigurationError> {
    match fs::read_to_string(configuration_file) {
        Ok(contents) => oled_protection_from_display_configuration(&contents),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok(OledProtectionConfiguration::default())
        }
        Err(error) => Err(DisplayConfigurationError::Io(error)),
    }
}

pub fn display_configuration_file_path() -> Result<PathBuf, DisplayConfigurationError> {
    if let Some(config_root) = env::var_os("XDG_CONFIG_HOME") {
        return Ok(PathBuf::from(config_root).join("roonscape/display.json"));
    }

    let home = env::var_os("HOME").ok_or(DisplayConfigurationError::MissingHome)?;
    Ok(PathBuf::from(home).join(".config/roonscape/display.json"))
}

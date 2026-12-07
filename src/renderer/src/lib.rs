mod capture_control;
mod configuration;
mod contract;
mod diagnostics;
mod fixture_navigation;
mod frame_pacing;
mod gradient;
mod identity_row;
mod ipc;
mod keyboard;
mod layout;
mod metadata;
mod palette;
mod pigment_currents;
mod pixbuf_pixels;
mod presentation;
mod resolution;
mod transition;
mod typography;

pub use capture_control::{
    CaptureControl, CaptureControlError, CaptureControlEvent, FixtureSelection,
    FixtureSelectionIdentity, PaintedFixtureSelection,
};
pub use configuration::{
    ConfigurationError, OledProtectionConfiguration, configuration_file_path,
    load_oled_protection_configuration, oled_protection_from_configuration,
};
pub use contract::{
    ArtworkReference, LyricCue, LyricState, NowPlaying, Playback, PlaybackSnapshot,
    RoonAvailability, SnapshotError, SynchronizedLyrics, Timing, TimingPosition, TrackedOutput,
    TrackedZone, parse_snapshot,
};
pub use diagnostics::{
    Diagnostics, DiagnosticsConfiguration, DiagnosticsConfigurationError,
    current_process_memory_bytes,
};
pub use fixture_navigation::FixtureNavigation;
pub use frame_pacing::FramePacing;
pub use gradient::{NowPlayingGradient, NowPlayingGradientCacheKey, NowPlayingGradientLookup};
pub use identity_row::{IdentityNames, IdentityRowVisibility, NowPlayingIdentityRow};
pub use ipc::{
    ConnectionState, SnapshotEvent, SnapshotReader, SnapshotSocketError, SnapshotSubscription,
    read_snapshot_from_socket,
};
pub use keyboard::{NavigationIntent, RendererAction, RendererKey, RendererKeyboard};
pub use layout::{
    ArtworkContent, ArtworkDecoration, ArtworkDimensions, ArtworkFieldAnchors, ArtworkLayout,
    ArtworkPrintPlateGeometry, ArtworkPrintPlateLayout, BottomAnchor, IdentityRowLayout,
    MetadataFitting, MetadataFontSizes, NowPlayingFooterContent, NowPlayingInformationLayout,
    NowPlayingLayout, NowPlayingRole, NowPlayingTypography, StatusIndicatorDecoration,
    StatusIndicatorLayout, StatusScreenFontSize, StatusScreenLayout, StatusScreenSlot, Viewport,
};
pub use metadata::{
    MetadataDensity, MetadataGroupPlan, MetadataLayout, MetadataLineLayout, MetadataLinePlan,
    MetadataTypography, metadata_layout,
};
pub use palette::{Oklab, PaletteError, PalettePreference, PresentationPalette, Rgb};
pub use pigment_currents::{PigmentCurrents, PigmentPool};
pub use pixbuf_pixels::pixbuf_rgba;
pub use presentation::{
    LayoutFlip, LayoutOffset, LyricHandoff, LyricInformation, LyricPresentation,
    NowPlayingPresentation, Presentation, PresentationActivity, PresentationActivityMotion,
    PresentationActivityWaveform, PresentationBehavior, PresentationError, PresentationFrame,
    PresentationIdentity, PresentationProgress, PresentationState, PresentationTime,
    PresentationUpdate, StatusIndicator, StatusIndicatorEmphasis, StatusIndicatorMotion,
    StatusIndicatorSymbol, StatusScreen, classify_presentation_update, presentation_from_snapshot,
};
pub use resolution::{
    ArtworkResolutionError, ResolvedPresentation, resolve_capture_presentation,
    resolve_presentation, resolve_presentation_ref, resolve_presentation_with_palette,
};
pub use transition::{PresentationRevision, PresentationTransition, ReplacementFade};
pub use typography::{
    FALLBACK_FONT_FILES, FALLBACK_FONT_LICENSES, NowPlayingTitleFace, TypographyError,
    TypographySelection, register_packaged_fallback_fonts, select_capture_typography,
    select_typography,
};

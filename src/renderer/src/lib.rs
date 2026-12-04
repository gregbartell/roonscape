mod capture_control;
mod contract;
mod diagnostics;
mod display_configuration;
mod fixture_navigation;
mod frame_pacing;
mod gradient;
mod identity_row;
mod ipc;
mod keyboard;
mod layout;
mod metadata;
mod palette;
mod pixbuf_pixels;
mod presentation;
mod resolution;
mod transition;
mod typography;

pub use capture_control::{
    CaptureControl, CaptureControlError, CaptureControlEvent, FixtureSelection,
    FixtureSelectionIdentity, PaintedFixtureSelection,
};
pub use contract::{
    ArtworkReference, Availability, LyricCue, NowPlaying, Playback, PresentationSnapshot,
    SnapshotError, SynchronizedLyrics, Timing, TimingPosition, TrackedOutput, TrackedZone,
    parse_snapshot,
};
pub use diagnostics::{
    Diagnostics, DiagnosticsConfiguration, DiagnosticsConfigurationError,
    current_process_memory_bytes,
};
pub use display_configuration::{
    DisplayConfigurationError, OledProtectionConfiguration, display_configuration_file_path,
    load_oled_protection_configuration, oled_protection_from_display_configuration,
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
    ArtworkPrintPlateGeometry, ArtworkPrintPlateLayout, BottomAnchor, FullFieldFontSize,
    FullFieldLayout, FullFieldSlot, IdentityRowLayout, InactivityLayout, MetadataFitting,
    MetadataFontSizes, NowPlayingFooterContent, NowPlayingInformationLayout, NowPlayingLayout,
    NowPlayingRole, NowPlayingTypography, PresentationStatusDecoration, PresentationStatusLayout,
    Viewport,
};
pub use metadata::{
    MetadataDensity, MetadataGroupPlan, MetadataLayout, MetadataLineLayout, MetadataLinePlan,
    MetadataTypography, metadata_layout,
};
pub use palette::{PaletteError, PalettePreference, PresentationPalette, Rgb};
pub use pixbuf_pixels::pixbuf_rgba;
pub use presentation::{
    FullFieldPresentation, INACTIVE_HORIZONTAL_BOUND, INACTIVE_VERTICAL_BOUND, InactivityTransform,
    LayoutOffset, LyricHandoff, LyricPresentation, NowPlayingPresentation, Presentation,
    PresentationActivity, PresentationActivityMotion, PresentationActivityWaveform,
    PresentationBehavior, PresentationError, PresentationFrame, PresentationIdentity,
    PresentationProgress, PresentationState, PresentationStatus, PresentationStatusEmphasis,
    PresentationStatusMotion, PresentationStatusSymbol, PresentationTime, PresentationUpdate,
    classify_presentation_update, presentation_from_snapshot,
};
pub use resolution::{
    ArtworkResolutionError, ResolvedPresentation, resolve_capture_presentation,
    resolve_presentation, resolve_presentation_with_palette,
};
pub use transition::{PresentationRevision, PresentationTransition, ReplacementFade};
pub use typography::{
    FALLBACK_FONT_FILES, FALLBACK_FONT_LICENSES, NowPlayingTitleFace, TypographyError,
    TypographySelection, register_packaged_fallback_fonts, select_capture_typography,
    select_typography,
};

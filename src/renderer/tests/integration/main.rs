// Share compilation, linking, and schema initialization across integration tests.
// Font registration retains its own process to exercise first-time initialization.
mod capture_control;
mod configuration;
mod diagnostics;
mod feature_integration;
mod fixture_navigation;
mod foreground_shift_layout;
mod identity_row;
mod keyboard;
mod metadata_layout;
mod now_playing_gradient;
mod now_playing_layout;
mod palette;
mod presentation;
mod resolved_presentation;
mod snapshot_contract;
mod socket_snapshot;
mod status_screen_layout;
mod transitions;
mod typography;

#[path = "../support/representative_viewports.rs"]
mod representative_viewports;
#[path = "../support/mod.rs"]
mod support;

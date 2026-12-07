use crate::representative_viewports;
use crate::support;

use std::{fs, path::Path};

use gtk::pango::{self, FontDescription, Layout};
use gtk::prelude::FontMapExt;
use roonscape_renderer::{
    ArtworkContent, ArtworkDecoration, ArtworkDimensions, ArtworkLayout, ArtworkReference,
    LayoutFlip, NowPlayingFooterContent, NowPlayingLayout, NowPlayingRole, Presentation,
    StatusIndicatorDecoration, Viewport, parse_snapshot, presentation_from_snapshot,
    register_packaged_fallback_fonts, resolve_presentation,
};

#[test]
fn artwork_right_keeps_its_outer_edge_during_lyrics_layout_travel() {
    let artwork_left = now_playing("lyrics-long-masthead.json");
    let mut artwork_right = artwork_left.clone();
    artwork_right.layout_flip = LayoutFlip::ArtworkRight;
    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let layouts = [0.0, 0.5, 1.0].map(|progress| {
            let layout =
                NowPlayingLayout::for_composition_progress(&artwork_right, viewport, progress);
            (progress, layout)
        });
        let [(_, ordinary), (_, midpoint), (_, lyrics)] = &layouts;
        assert!(ordinary.artwork_field_width_px > midpoint.artwork_field_width_px);
        assert!(midpoint.artwork_field_width_px > lyrics.artwork_field_width_px);
        for (progress, layout) in layouts {
            let left =
                NowPlayingLayout::for_composition_progress(&artwork_left, viewport, progress);
            let gutter = layout.outer_gutter_px;
            assert_eq!(layout.information.left_viewport_x_px, gutter);
            assert_eq!(
                layout.artwork_left_viewport_x_px + layout.artwork_field_width_px,
                viewport.width_px - gutter
            );
            let rail_plus_gap = gutter + layout.information.utility_width_px + layout.column_gap_px;
            assert!(
                rail_plus_gap.abs_diff(layout.artwork_left_viewport_x_px) <= 1,
                "{viewport:?}, composition={progress}"
            );
            assert_eq!(
                layout.information.utility_width_px,
                left.information.utility_width_px
            );
            assert_eq!(layout.typography, left.typography);
            assert_eq!(
                layout.information.musical_metadata_width_px,
                left.information.musical_metadata_width_px,
                "{viewport:?}, composition={progress}"
            );
        }
    }
}

#[test]
fn preferred_cue_size_scales_with_viewport_height() {
    let presentation = now_playing("lyrics-one-line.json");
    for (height, expected) in [
        (720, 42),
        (900, 42),
        (1080, 48),
        (1200, 53),
        (2160, 96),
        (2400, 107),
        (3000, 118),
    ] {
        let layout = NowPlayingLayout::for_presentation(
            &presentation,
            roonscape_renderer::Viewport::new(height * 2, height),
        );
        assert_eq!(layout.typography.lyric_cue_px, expected, "height={height}");
    }
}

#[test]
fn timing_and_status_variants_reserve_identical_composition_geometry() {
    let progress = now_playing("playing.json");
    let activity = now_playing("indeterminate-progress.json");
    let statuses = [
        now_playing("loading.json").status,
        progress.status,
        now_playing("paused.json").status,
    ];
    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        for composition_progress in [0.0, 0.25, 0.5, 1.0] {
            let baseline = NowPlayingLayout::for_composition_progress(
                &progress,
                viewport,
                composition_progress,
            );
            for status in statuses {
                for (timing, activity) in [
                    (None, None),
                    (progress.progress.clone(), None),
                    (None, activity.activity.clone()),
                ] {
                    let mut variant = progress.clone();
                    variant.status = status;
                    variant.progress = timing;
                    variant.activity = activity;
                    let mut actual = NowPlayingLayout::for_composition_progress(
                        &variant,
                        viewport,
                        composition_progress,
                    );
                    // Content roles differ; every geometric field must remain identical.
                    actual.metadata_roles.clone_from(&baseline.metadata_roles);
                    actual.footer_content = baseline.footer_content;
                    assert_eq!(
                        actual, baseline,
                        "{viewport:?}, composition={composition_progress}"
                    );
                }
            }
        }
    }
}

#[test]
fn lyrics_layout_yields_artwork_space_at_every_peer_viewport() {
    for fixture_name in [
        "lyrics-one-line.json",
        "lyrics-two-line.json",
        "lyrics-three-line.json",
        "lyrics-four-lines.json",
        "lyrics-long-masthead.json",
        "lyrics-missing-artwork.json",
    ] {
        let presentation = now_playing(fixture_name);
        assert!(presentation.lyrics.is_some(), "{fixture_name}");

        for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
            let ordinary = NowPlayingLayout::for_viewport(viewport);
            let lyrics = NowPlayingLayout::for_presentation(&presentation, viewport);

            assert!(
                lyrics.artwork_column_width_px < ordinary.artwork_column_width_px,
                "lyrics should make room without removing artwork: {fixture_name} at {viewport:?}"
            );
            assert_eq!(
                lyrics.artwork_column_width_px,
                ((viewport.height_px as f64 * 0.68).round() as u32)
                    .min((viewport.width_px as f64 * 0.42).round() as u32),
                "{fixture_name} at {viewport:?}"
            );
            assert!(
                lyrics.information.utility_width_px > ordinary.information.utility_width_px,
                "the lyric rail should receive the yielded space: {fixture_name} at {viewport:?}"
            );
            assert_eq!(lyrics.footer_anchor, ordinary.footer_anchor);
            assert_eq!(
                lyrics.status_indicator, ordinary.status_indicator,
                "status geometry should remain anchored: {fixture_name} at {viewport:?}"
            );
            assert!(lyrics.metadata_height_budget_px > 0);
        }
    }
}

#[test]
fn lyrics_rail_transition_extends_into_artwork_and_lyric_reel() {
    let mut presentation = now_playing("lyrics-one-line.json");
    presentation.layout_flip = LayoutFlip::ArtworkLeft;
    let full_hd = Viewport::new(1920, 1080);

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS
        .into_iter()
        .chain([full_hd])
    {
        let lyrics = NowPlayingLayout::for_presentation(&presentation, viewport);
        let transition = NowPlayingLayout::lyrics_rail_transition_px(viewport);
        let artwork_left = lyrics.artwork_left_viewport_x_px;
        let artwork_right = artwork_left + lyrics.artwork_field_width_px;
        let rail_start = lyrics.information.left_viewport_x_px;
        let rail_end = rail_start + lyrics.lyric_width_px;

        assert!(
            artwork_left < transition.start && transition.start < artwork_right,
            "{viewport:?}: {transition:?} should start inside artwork {artwork_left}..{artwork_right}"
        );
        assert!(
            rail_start < transition.end && transition.end < rail_end,
            "{viewport:?}: {transition:?} should end inside the Lyric Reel {rail_start}..{rail_end}"
        );

        if viewport == full_hd {
            let width = f64::from(viewport.width_px);
            let start = f64::from(transition.start) / width;
            let end = f64::from(transition.end) / width;
            assert!(
                (start - 0.20).abs() < 0.01 && (end - 0.56).abs() < 0.01,
                "{viewport:?}: expected a normalized span near 0.20..0.56, got {start:.4}..{end:.4}"
            );
        }
    }
}

#[test]
fn lyrics_layout_geometry_interpolates_without_moving_stable_roles() {
    let presentation = now_playing("lyrics-one-line.json");
    let viewport = roonscape_renderer::Viewport::new(1_280, 720);
    let mut ordinary_presentation = presentation.clone();
    ordinary_presentation.lyrics = None;
    let ordinary = NowPlayingLayout::for_composition_progress(&presentation, viewport, 0.0);
    let midpoint = NowPlayingLayout::for_composition_progress(&presentation, viewport, 0.5);
    let lyrics = NowPlayingLayout::for_composition_progress(&presentation, viewport, 1.0);

    assert_eq!(
        ordinary,
        NowPlayingLayout::for_presentation(&ordinary_presentation, viewport)
    );
    assert_eq!(
        lyrics,
        NowPlayingLayout::for_presentation(&presentation, viewport)
    );
    assert!(
        lyrics.artwork_field_width_px < midpoint.artwork_field_width_px
            && midpoint.artwork_field_width_px < ordinary.artwork_field_width_px
    );
    assert!(
        ordinary.information.utility_width_px < midpoint.information.utility_width_px
            && midpoint.information.utility_width_px < lyrics.information.utility_width_px
    );
    assert_eq!(midpoint.status_indicator, ordinary.status_indicator);
    assert_eq!(midpoint.footer_anchor, ordinary.footer_anchor);
    assert_eq!(midpoint.footer_height_px, ordinary.footer_height_px);
}

struct UtilitySizeExpectation {
    symbol_px: u32,
    status_px: u32,
    time_px: u32,
    activity_heading_px: u32,
    activity_detail_px: u32,
    identity_px: u32,
    identity_label_px: u32,
    separator_px: u32,
}

fn now_playing(fixture_name: &str) -> roonscape_renderer::NowPlayingPresentation {
    let snapshot = parse_snapshot(&support::fixture(fixture_name))
        .expect("Now Playing layout fixture should be a valid shared snapshot");
    let Presentation::NowPlaying(presentation) = presentation_from_snapshot(&snapshot)
        .expect("available fixture should produce Now Playing")
    else {
        panic!("available fixture should produce Now Playing");
    };
    presentation
}

fn artwork_dimensions(fixture_name: &str) -> ArtworkDimensions {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../shared/fixtures/artwork")
        .join(fixture_name);
    let artwork = gdk_pixbuf::Pixbuf::from_file(path).expect("artwork fixture should be decodable");
    ArtworkDimensions::new(
        artwork
            .width()
            .try_into()
            .expect("artwork width should be positive"),
        artwork
            .height()
            .try_into()
            .expect("artwork height should be positive"),
    )
}

fn now_playing_with_unusable_artwork() -> roonscape_renderer::NowPlayingPresentation {
    let repository_root = tempfile::tempdir().expect("temporary repository root should be created");
    fs::write(repository_root.path().join("broken.jpg"), b"not an image")
        .expect("unusable artwork fixture should be written");
    let mut snapshot =
        parse_snapshot(&support::fixture("playing.json")).expect("Playing fixture should be valid");
    snapshot.artwork = Some(ArtworkReference {
        revision: 42,
        path: "broken.jpg".to_owned(),
    });
    let presentation = presentation_from_snapshot(&snapshot)
        .expect("snapshot with unusable artwork should produce a presentation");
    let Presentation::NowPlaying(now_playing) =
        resolve_presentation(&presentation, repository_root.path()).presentation
    else {
        panic!("usable metadata should retain Now Playing layout");
    };
    now_playing
}

#[test]
fn uses_each_representative_landscape_field_with_a_stable_metadata_hierarchy() {
    let presentation = now_playing("playing.json");

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let layout = NowPlayingLayout::for_presentation(&presentation, viewport);

        assert_eq!(
            layout.outer_gutter_px * 2
                + layout.artwork_column_width_px
                + layout.column_gap_px
                + layout.information.utility_width_px,
            viewport.width_px,
            "the composition should use the complete viewport without letterboxing"
        );
        assert_eq!(
            layout.metadata_roles,
            vec![
                NowPlayingRole::StatusIndicator,
                NowPlayingRole::Title,
                NowPlayingRole::Artist,
                NowPlayingRole::Album,
                NowPlayingRole::Progress,
            ]
        );
        assert!(layout.information.utility_width_px > 0);
        assert!(layout.typography.title.preferred_px >= layout.typography.title.reduced_px);
        assert!(layout.typography.title.reduced_px >= layout.typography.title.minimum_px);
        assert!(layout.typography.title.minimum_px >= 36);
        assert!(layout.typography.artist.minimum_px >= 20);
        assert!(layout.typography.album.minimum_px >= 18);
        assert!(layout.status_indicator.font_px >= 20);
        assert!(layout.typography.time_px >= 20);
        assert!(layout.typography.identity_px >= 20);
    }
}

#[test]
fn uses_selected_responsive_status_and_utility_sizes() {
    let expected = [
        UtilitySizeExpectation {
            symbol_px: 31,
            status_px: 22,
            time_px: 22,
            activity_heading_px: 22,
            activity_detail_px: 21,
            identity_px: 22,
            identity_label_px: 19,
            separator_px: 5,
        },
        UtilitySizeExpectation {
            symbol_px: 34,
            status_px: 24,
            time_px: 23,
            activity_heading_px: 23,
            activity_detail_px: 23,
            identity_px: 22,
            identity_label_px: 19,
            separator_px: 5,
        },
        UtilitySizeExpectation {
            symbol_px: 45,
            status_px: 32,
            time_px: 31,
            activity_heading_px: 31,
            activity_detail_px: 31,
            identity_px: 22,
            identity_label_px: 19,
            separator_px: 5,
        },
        UtilitySizeExpectation {
            symbol_px: 45,
            status_px: 32,
            time_px: 31,
            activity_heading_px: 31,
            activity_detail_px: 31,
            identity_px: 27,
            identity_label_px: 24,
            separator_px: 6,
        },
        UtilitySizeExpectation {
            symbol_px: 41,
            status_px: 29,
            time_px: 28,
            activity_heading_px: 28,
            activity_detail_px: 28,
            identity_px: 26,
            identity_label_px: 23,
            separator_px: 5,
        },
        UtilitySizeExpectation {
            symbol_px: 82,
            status_px: 58,
            time_px: 56,
            activity_heading_px: 56,
            activity_detail_px: 56,
            identity_px: 52,
            identity_label_px: 46,
            separator_px: 10,
        },
        UtilitySizeExpectation {
            symbol_px: 82,
            status_px: 58,
            time_px: 56,
            activity_heading_px: 56,
            activity_detail_px: 56,
            identity_px: 52,
            identity_label_px: 46,
            separator_px: 10,
        },
    ];

    for (viewport, expected) in representative_viewports::REPRESENTATIVE_VIEWPORTS
        .into_iter()
        .zip(expected)
    {
        let layout = NowPlayingLayout::for_viewport(viewport);

        assert_eq!(
            layout.status_indicator.symbol_size_px, expected.symbol_px,
            "{viewport:?}"
        );
        assert_eq!(
            layout.status_indicator.decoration,
            StatusIndicatorDecoration::CircleFree,
            "Now Playing should use the compact circle-free treatment at {viewport:?}",
        );
        assert_eq!(
            layout.status_indicator.symbol_gap_px,
            ((expected.status_px as f64) * 0.42).round() as u32,
            "the glyph-to-label gap should remain approximately 0.42 em at {viewport:?}",
        );
        assert_eq!(
            layout.status_indicator.letter_spacing_px,
            ((expected.status_px as f64) * 0.105).round() as u32,
            "status tracking should remain approximately 0.105 em at {viewport:?}",
        );
        assert_eq!(
            layout.status_indicator.font_px, expected.status_px,
            "{viewport:?}"
        );
        assert_eq!(layout.typography.time_px, expected.time_px, "{viewport:?}");
        assert_eq!(
            layout.typography.activity_heading_px, expected.activity_heading_px,
            "{viewport:?}"
        );
        assert_eq!(
            layout.typography.activity_detail_px, expected.activity_detail_px,
            "{viewport:?}"
        );
        assert_eq!(
            layout.typography.identity_px, expected.identity_px,
            "{viewport:?}"
        );
        assert_eq!(
            layout.identity_row.label_px, expected.identity_label_px,
            "{viewport:?}"
        );
        assert_eq!(
            layout.identity_row.separator_size_px, expected.separator_px,
            "{viewport:?}"
        );
    }
}

#[test]
fn keeps_ordinary_identity_names_complete_at_every_peer_viewport() {
    let renderer_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    register_packaged_fallback_fonts(renderer_root)
        .expect("packaged identity fonts should register");
    let font_map = pangocairo::FontMap::new();
    font_map.changed();
    let context = font_map.create_context();

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let layout = NowPlayingLayout::for_viewport(viewport);
        for (label, name, maximum_width_px) in [
            (
                "OUTPUT",
                "Speaker System",
                layout.identity_row.output_phrase_max_width_px,
            ),
            (
                "ZONE",
                "Living Room",
                layout.identity_row.zone_phrase_max_width_px,
            ),
        ] {
            let label_width_px = identity_text_width(
                &context,
                label,
                layout.identity_row.label_px,
                layout.identity_row.label_letter_spacing_px,
            );
            let name_width_px =
                identity_text_width(&context, name, layout.typography.identity_px, 0);
            let phrase_width_px = label_width_px + layout.identity_row.label_gap_px + name_width_px;

            assert!(
                phrase_width_px <= maximum_width_px,
                "{label} {name} should remain complete at {viewport:?}: {label_width_px}px + {}px + {name_width_px}px = {phrase_width_px}px exceeds {}px",
                layout.identity_row.label_gap_px,
                maximum_width_px,
            );
        }
    }
}

fn identity_text_width(
    context: &pango::Context,
    text: &str,
    font_size_px: u32,
    letter_spacing_px: u32,
) -> u32 {
    let line = Layout::new(context);
    let mut font = FontDescription::from_string("IBM Plex Sans");
    font.set_absolute_size(f64::from(font_size_px * pango::SCALE as u32));
    font.set_weight(pango::Weight::Semibold);
    font.set_variations(Some("wdth=96"));
    line.set_font_description(Some(&font));
    line.set_text(text);
    if letter_spacing_px > 0 {
        let attributes = pango::AttrList::new();
        attributes.insert(pango::AttrInt::new_letter_spacing(
            letter_spacing_px as i32 * pango::SCALE,
        ));
        line.set_attributes(Some(&attributes));
    }
    line.pixel_size().0 as u32
}

#[test]
fn groups_progress_or_activity_with_compact_bounded_identities_in_one_footer() {
    let determinate = now_playing("playing.json");
    let indeterminate = now_playing("indeterminate-progress.json");
    let expected_rail_heights_px = [(4, 2), (5, 2), (5, 2), (6, 3), (8, 4), (12, 6), (12, 6)];

    for (viewport, (fill_height_px, track_height_px)) in
        representative_viewports::REPRESENTATIVE_VIEWPORTS
            .into_iter()
            .zip(expected_rail_heights_px)
    {
        let determinate = NowPlayingLayout::for_presentation(&determinate, viewport);
        let indeterminate = NowPlayingLayout::for_presentation(&indeterminate, viewport);

        assert_eq!(
            determinate.footer_content,
            NowPlayingFooterContent::DeterminateProgress,
        );
        assert_eq!(
            indeterminate.footer_content,
            NowPlayingFooterContent::IndeterminateActivity,
        );
        assert_eq!(
            (
                determinate.footer_gap_px,
                determinate.identity_row,
                determinate.information,
            ),
            (
                indeterminate.footer_gap_px,
                indeterminate.identity_row,
                indeterminate.information,
            ),
            "determinate and indeterminate content should use the same footer geometry at {viewport:?}",
        );
        assert_eq!(
            determinate.footer_gap_px,
            ((viewport.height_px as f64) * 0.0185)
                .round()
                .clamp(18.0, 40.0) as u32,
            "footer content and identities should use the selected responsive gap at {viewport:?}",
        );
        assert_eq!(
            (
                determinate.progress_fill_height_px,
                determinate.progress_track_height_px,
            ),
            (fill_height_px, track_height_px),
            "determinate progress should use the selected two-weight rail at {viewport:?}",
        );
        assert!(
            determinate.progress_fill_height_px > determinate.progress_track_height_px,
            "the played segment should remain heavier than the track at {viewport:?}",
        );
        assert_eq!(
            determinate.time_spacing_px,
            ((determinate.typography.time_px as f64) * 0.58).round() as u32,
            "timing should follow progress by approximately 0.58 em at {viewport:?}",
        );

        let identity = determinate.identity_row;
        assert!(
            identity.output_phrase_max_width_px
                + identity.zone_phrase_max_width_px
                + identity.separator_size_px
                + identity.phrase_gap_px * 2
                <= determinate.information.utility_width_px,
            "identity phrases should be capped at half of the usable row at {viewport:?}",
        );
        assert_eq!(
            identity.label_gap_px,
            ((determinate.typography.identity_px as f64) * 0.42).round() as u32,
            "identity labels should sit approximately 0.42 em before their names at {viewport:?}",
        );
        assert_eq!(
            identity.label_px,
            ((determinate.typography.identity_px as f64) * 0.885).round() as u32,
            "identity labels should remain subordinate but comfortably readable at {viewport:?}",
        );
    }
}

#[test]
fn budgets_the_complete_stacked_activity_copy_in_the_footer() {
    let indeterminate = now_playing("indeterminate-progress.json");

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let layout = NowPlayingLayout::for_presentation(&indeterminate, viewport);
        let heading_line_height_px = (layout.typography.activity_heading_px * 5 + 2) / 4;
        let detail_line_height_px = (layout.typography.activity_detail_px * 5 + 2) / 4;
        let activity_copy_height_px = heading_line_height_px + detail_line_height_px;
        let activity_height_px = activity_copy_height_px.max(layout.activity_waveform_height_px);
        let identity_height_px = (layout.typography.identity_px * 5 + 2) / 4;

        assert_eq!(
            layout.footer_height_px,
            activity_height_px + layout.footer_gap_px + identity_height_px,
            "the footer should reserve both rendered activity lines and the waveform at {viewport:?}",
        );
        assert_eq!(
            layout.metadata_region_bottom_viewport_y_px,
            layout.footer_anchor.bottom_viewport_y_px - layout.footer_height_px,
            "metadata should stop above the complete activity footer at {viewport:?}",
        );
    }
}

#[test]
fn tightens_the_title_to_credit_gap_by_thirty_percent() {
    let expected_gaps = [22, 22, 22, 22, 22, 40, 40];

    for (viewport, expected_gap_px) in representative_viewports::REPRESENTATIVE_VIEWPORTS
        .into_iter()
        .zip(expected_gaps)
    {
        let layout = NowPlayingLayout::for_viewport(viewport);

        assert_eq!(layout.artist_spacing_px, expected_gap_px, "{viewport:?}");
        assert_eq!(
            layout.metadata_fitting.normal_title_to_credit_gap_px, expected_gap_px,
            "{viewport:?}",
        );
        assert_eq!(
            layout.metadata_fitting.compact_title_to_credit_gap_px,
            ((viewport.height_px as f64) * 0.014)
                .round()
                .clamp(14.0, 28.0) as u32,
            "{viewport:?}",
        );
        assert!(
            layout.album_spacing_px < layout.artist_spacing_px,
            "{viewport:?}"
        );
        assert_eq!(
            layout.album_spacing_px,
            ((layout.typography.album.preferred_px as f64) * 0.38).round() as u32,
            "{viewport:?}",
        );
    }
}

#[test]
fn promotes_album_to_the_first_credit_spacing_when_artist_is_missing() {
    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let layout = NowPlayingLayout::for_viewport(viewport);

        assert_eq!(
            layout.spacing_before_album_px(false),
            layout.artist_spacing_px,
            "the surviving Album should use the Title-to-credit gap at {viewport:?}",
        );
        assert_eq!(
            layout.spacing_before_album_px(true),
            layout.album_spacing_px,
            "Album should remain grouped with a preceding Artist at {viewport:?}",
        );
    }
}

#[test]
fn applies_one_small_upward_optical_correction_to_the_centered_metadata_group() {
    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let layout = NowPlayingLayout::for_viewport(viewport);

        assert_eq!(
            layout.metadata_optical_correction_px,
            ((viewport.height_px as f64) * 0.004)
                .round()
                .clamp(3.0, 10.0) as u32,
            "{viewport:?}",
        );
    }
}

#[test]
fn centers_metadata_between_status_and_the_visually_raised_footer() {
    let presentation = now_playing("playing.json");

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let layout = NowPlayingLayout::for_presentation(&presentation, viewport);
        let expected_top = layout
            .artwork_field_anchors
            .status_indicator_top_viewport_y_px
            + layout.status_indicator.symbol_size_px;
        let visual_footer_top = layout.footer_anchor.bottom_viewport_y_px - layout.footer_height_px;

        assert_eq!(layout.metadata_region_top_viewport_y_px, expected_top);
        assert_eq!(
            layout.metadata_region_bottom_viewport_y_px, visual_footer_top,
            "the centered metadata region should end at the visible footer at {viewport:?}",
        );
        assert!(
            layout.metadata_region_bottom_viewport_y_px > layout.metadata_region_top_viewport_y_px,
            "the centered metadata region should remain usable at {viewport:?}",
        );
        let example_group_height_px = layout.metadata_height_budget_px / 3;
        assert_eq!(
            layout.metadata_group_offset_px(example_group_height_px),
            (layout.metadata_region_bottom_viewport_y_px
                - layout.metadata_region_top_viewport_y_px
                - example_group_height_px)
                / 2
                - layout.metadata_optical_correction_px,
            "the complete metadata group should receive one centered offset at {viewport:?}",
        );
    }
}

#[test]
fn keeps_every_information_role_on_one_rail_with_only_musical_metadata_capped() {
    let presentation = now_playing("playing.json");

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let layout = NowPlayingLayout::for_presentation(&presentation, viewport);
        let information = layout.information;
        let expected_musical_metadata_width = information
            .utility_width_px
            .min(((viewport.height_px as f64) * 0.72).round() as u32);

        assert_eq!(
            information.left_viewport_x_px,
            layout.outer_gutter_px + layout.artwork_column_width_px + layout.column_gap_px,
            "the shared information rail should begin after artwork and gutter at {viewport:?}",
        );
        assert_eq!(
            information.left_viewport_x_px + information.utility_width_px + layout.outer_gutter_px,
            viewport.width_px,
            "the utility rail should retain all space through the trailing gutter at {viewport:?}",
        );
        assert_eq!(
            information.musical_metadata_width_px, expected_musical_metadata_width,
            "only Title, Artist, and Album should use the height-led measure cap at {viewport:?}",
        );
    }
}

#[test]
fn contains_the_artwork_and_its_depth_at_representative_landscape_viewports() {
    let expected_border_widths_px = [1, 1, 1, 1, 1, 2, 2];
    let expected_shadows_px = [
        (2, 10),
        (3, 12),
        (3, 16),
        (3, 16),
        (3, 14),
        (6, 28),
        (7, 31),
    ];

    for ((viewport, expected_border_width_px), expected_shadow_px) in
        representative_viewports::REPRESENTATIVE_VIEWPORTS
            .into_iter()
            .zip(expected_border_widths_px)
            .zip(expected_shadows_px)
    {
        let layout = NowPlayingLayout::for_viewport(viewport);
        let expected_artwork_size = ((viewport.height_px as f64) * 0.84)
            .round()
            .min(((viewport.width_px as f64) * 0.56).round())
            as u32;
        let vertical_clearance = (viewport
            .height_px
            .saturating_sub(layout.artwork_field_height_px))
            / 2;
        let shadow_extent =
            layout.artwork_shadow_offset_px + layout.artwork_shadow_blur_px.div_ceil(2);

        assert_eq!(
            layout.artwork_field_width_px, layout.artwork_field_height_px,
            "artwork should retain its square field at {viewport:?}"
        );
        assert_eq!(
            layout.artwork_field_width_px, expected_artwork_size,
            "artwork should use the lesser of 84% height and 56% width at {viewport:?}",
        );
        assert_eq!(
            layout.artwork_field_anchors.artwork_top_viewport_y_px, vertical_clearance,
            "the responsive artwork square should remain vertically centered at {viewport:?}",
        );
        assert_eq!(
            layout.artwork_border_width_px, expected_border_width_px,
            "the keyline should stay crisp and gain a second pixel only at television scale at {viewport:?}",
        );
        assert_eq!(
            (
                layout.artwork_shadow_offset_px,
                layout.artwork_shadow_blur_px
            ),
            expected_shadow_px,
            "the artwork surface should use the quieter responsive shadow at {viewport:?}",
        );
        assert!(
            layout.artwork_field_width_px <= layout.artwork_column_width_px,
            "artwork should remain inside its column at {viewport:?}"
        );
        assert!(
            shadow_extent <= vertical_clearance,
            "artwork depth should remain inside the viewport at {viewport:?}"
        );
    }
}

#[test]
fn scales_the_identity_label_tracking_across_peer_viewports() {
    let expected_letter_spacing_px = [1, 1, 1, 1, 1, 2, 2];

    for (viewport, letter_spacing_px) in representative_viewports::REPRESENTATIVE_VIEWPORTS
        .into_iter()
        .zip(expected_letter_spacing_px)
    {
        let layout = NowPlayingLayout::for_viewport(viewport);

        assert_eq!(
            layout.identity_row.label_letter_spacing_px, letter_spacing_px,
            "identity labels should use slight positive tracking at {viewport:?}",
        );
    }
}

#[test]
fn uses_distinct_responsive_print_plate_offsets_inside_the_artwork_gutter() {
    let expected_offsets_px = [
        (8, 6),
        (10, 7),
        (13, 9),
        (13, 9),
        (12, 8),
        (24, 16),
        (26, 18),
    ];

    for (viewport, expected_offsets_px) in representative_viewports::REPRESENTATIVE_VIEWPORTS
        .into_iter()
        .zip(expected_offsets_px)
    {
        let layout = NowPlayingLayout::for_viewport(viewport);
        let plate = layout.artwork_print_plate;

        assert_eq!(
            (plate.offset_x_px, plate.offset_y_px),
            expected_offsets_px,
            "the print plate should use the selected asymmetric offset at {viewport:?}",
        );
        assert!(
            plate.offset_x_px < layout.column_gap_px,
            "the strict information rail should remain clear of the print plate at {viewport:?}",
        );
    }
}

#[test]
fn positions_the_print_plate_on_the_visible_artwork_rectangle() {
    let non_square = now_playing("non-square-artwork.json");
    let square = now_playing("playing.json");
    let missing = now_playing("missing-artwork.json");
    let reservation = ArtworkDimensions::new(800, 800);
    let plate = roonscape_renderer::ArtworkPrintPlateLayout {
        offset_x_px: 24,
        offset_y_px: 16,
    };

    let non_square =
        ArtworkLayout::for_presentation(&non_square, Some(artwork_dimensions("non-square.svg")))
            .print_plate_geometry(reservation, 2, plate);
    assert_eq!(non_square.footprint, ArtworkDimensions::new(800, 452));
    assert_eq!((non_square.left_px, non_square.top_px), (24, 190));

    let square = ArtworkLayout::for_presentation(&square, Some(artwork_dimensions("playing.svg")))
        .print_plate_geometry(reservation, 2, plate);
    assert_eq!(square.footprint, reservation);
    assert_eq!((square.left_px, square.top_px), (24, 16));

    let missing =
        ArtworkLayout::for_presentation(&missing, None).print_plate_geometry(reservation, 2, plate);
    assert_eq!(missing.footprint, reservation);
    assert_eq!((missing.left_px, missing.top_px), (24, 16));
}

#[test]
fn fits_supplied_decoration_to_the_actual_image_bounds() {
    let non_square = now_playing("non-square-artwork.json");
    let intrinsic_dimensions = artwork_dimensions("non-square.svg");

    assert_ne!(
        intrinsic_dimensions.width_px,
        intrinsic_dimensions.height_px
    );
    let layout = ArtworkLayout::for_presentation(&non_square, Some(intrinsic_dimensions));
    assert_eq!(
        layout,
        ArtworkLayout {
            content: ArtworkContent::Supplied,
            decoration: ArtworkDecoration::ContainedImage(intrinsic_dimensions),
        }
    );
    assert_eq!(
        layout.fitted_image_with_border(ArtworkDimensions::new(800, 800), 1),
        Some(ArtworkDimensions::new(798, 449)),
        "the image should fit inside its one-pixel border",
    );
    assert_eq!(
        layout.visible_decoration_with_border(ArtworkDimensions::new(800, 800), 1),
        ArtworkDimensions::new(800, 451),
        "the visible decoration should add the border around the contained image",
    );
}

#[test]
fn keeps_extreme_fitted_dimensions_visible() {
    let non_square = now_playing("non-square-artwork.json");
    let reservation = ArtworkDimensions::new(566, 566);

    for (intrinsic, expected) in [
        (
            ArtworkDimensions::new(2000, 1),
            ArtworkDimensions::new(564, 1),
        ),
        (
            ArtworkDimensions::new(1, 2000),
            ArtworkDimensions::new(1, 564),
        ),
    ] {
        assert_eq!(
            ArtworkLayout::for_presentation(&non_square, Some(intrinsic))
                .fitted_image_with_border(reservation, 1),
            Some(expected),
            "valid artwork should retain at least one visible pixel on each axis",
        );
    }
}

#[test]
fn preserves_square_decoration_for_square_and_missing_artwork() {
    let square = now_playing("playing.json");
    let missing = now_playing("missing-artwork.json");
    let reservation = ArtworkDimensions::new(800, 800);
    assert_eq!(
        ArtworkLayout::for_presentation(&missing, None),
        ArtworkLayout {
            content: ArtworkContent::QuietField,
            decoration: ArtworkDecoration::QuietSquareField,
        }
    );
    assert_eq!(
        ArtworkLayout::for_presentation(&missing, None)
            .visible_decoration_with_border(reservation, 1),
        reservation,
        "the quiet fallback should decorate the complete square field",
    );
    let square_dimensions = artwork_dimensions("playing.svg");
    assert_eq!(
        ArtworkLayout::for_presentation(&square, Some(square_dimensions))
            .visible_decoration_with_border(reservation, 1),
        reservation,
        "square supplied artwork should retain its framed dimensions",
    );
}

#[test]
fn keeps_the_square_reservation_invariant_across_artwork_conditions() {
    let square = now_playing("playing.json");
    let non_square = now_playing("non-square-artwork.json");
    let missing = now_playing("missing-artwork.json");
    let unusable = now_playing_with_unusable_artwork();

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let square_geometry = NowPlayingLayout::for_presentation(&square, viewport);
        let expected_reservation = (
            square_geometry.artwork_column_width_px,
            square_geometry.artwork_field_width_px,
            square_geometry.artwork_field_height_px,
            square_geometry.artwork_print_plate,
            square_geometry.information,
        );
        for (condition, presentation) in [
            ("non-square", &non_square),
            ("missing", &missing),
            ("unusable", &unusable),
        ] {
            let geometry = NowPlayingLayout::for_presentation(presentation, viewport);
            assert_eq!(
                (
                    geometry.artwork_column_width_px,
                    geometry.artwork_field_width_px,
                    geometry.artwork_field_height_px,
                    geometry.artwork_print_plate,
                    geometry.information,
                ),
                expected_reservation,
                "{condition} artwork must not change the reserved square geometry at {viewport:?}",
            );
        }
    }
}

#[test]
fn anchors_the_information_rail_and_footer_to_the_reserved_square_at_every_viewport() {
    let presentations = [
        now_playing("playing.json"),
        now_playing("non-square-artwork.json"),
        now_playing("missing-artwork.json"),
        now_playing_with_unusable_artwork(),
        now_playing("long-identities.json"),
    ];

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        for presentation in &presentations {
            let layout = NowPlayingLayout::for_presentation(presentation, viewport);
            let anchors = layout.artwork_field_anchors;
            let footer_anchor = layout.footer_anchor;
            let expected_artwork_top_viewport_y_px =
                (viewport.height_px - layout.artwork_field_height_px) / 2;
            let expected_artwork_bottom_viewport_y_px =
                expected_artwork_top_viewport_y_px + layout.artwork_field_height_px;
            let expected_rail_inset_px = ((viewport.height_px as f64) * 0.013).round() as u32;
            let expected_footer_raise_px = ((viewport.height_px as f64) * 0.048).round() as u32;

            assert_eq!(
                (
                    anchors.artwork_top_viewport_y_px,
                    anchors.status_indicator_top_viewport_y_px,
                    anchors.information_rail_bottom_viewport_y_px,
                    footer_anchor.bottom_viewport_y_px,
                    anchors.artwork_bottom_viewport_y_px,
                ),
                (
                    expected_artwork_top_viewport_y_px,
                    expected_artwork_top_viewport_y_px + expected_rail_inset_px,
                    expected_artwork_bottom_viewport_y_px - expected_rail_inset_px,
                    expected_artwork_bottom_viewport_y_px
                        - expected_rail_inset_px
                        - expected_footer_raise_px,
                    expected_artwork_bottom_viewport_y_px,
                ),
                "the rail and raised footer should use the rendered square reservation at {viewport:?}",
            );
            assert_eq!(
                anchors.information_rail_inset_px, expected_rail_inset_px,
                "the rail should sit approximately 1.3vh inside the artwork clearance at {viewport:?}",
            );
            assert_eq!(
                layout.footer_optical_raise_px, expected_footer_raise_px,
                "the footer should receive one approximately 4.8vh optical raise at {viewport:?}",
            );
        }
    }
}

#[test]
fn converts_the_square_anchors_to_metadata_container_margins() {
    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let layout = NowPlayingLayout::for_viewport(viewport);
        let anchors = layout.artwork_field_anchors;
        let footer_anchor = layout.footer_anchor;
        let artwork_top_clearance_px = anchors.artwork_top_viewport_y_px;
        let artwork_bottom_clearance_px = viewport.height_px - anchors.artwork_bottom_viewport_y_px;

        assert_eq!(
            anchors.status_indicator_margin_top_px(0),
            artwork_top_clearance_px + anchors.information_rail_inset_px,
            "the metadata container should preserve the status square inset at {viewport:?}",
        );
        assert_eq!(
            viewport.height_px - anchors.information_rail_bottom_viewport_y_px,
            artwork_bottom_clearance_px + anchors.information_rail_inset_px,
            "the information rail should preserve the same square-relative bottom inset at {viewport:?}",
        );
        assert_eq!(
            footer_anchor.margin_bottom_px(0),
            artwork_bottom_clearance_px
                + anchors.information_rail_inset_px
                + layout.footer_optical_raise_px,
            "the metadata container should optically raise the complete footer at {viewport:?}",
        );
    }
}

#[test]
fn replaces_the_determinate_timeline_with_activity_for_indeterminate_playing() {
    let determinate = now_playing("playing.json");
    let indeterminate = now_playing("indeterminate-progress.json");

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let determinate = NowPlayingLayout::for_presentation(&determinate, viewport);
        let indeterminate = NowPlayingLayout::for_presentation(&indeterminate, viewport);

        assert!(
            determinate
                .metadata_roles
                .contains(&NowPlayingRole::Progress),
            "determinate progress should retain its hierarchy at {viewport:?}"
        );
        assert!(
            !indeterminate
                .metadata_roles
                .contains(&NowPlayingRole::Progress),
            "indeterminate Playing should omit determinate timing at {viewport:?}"
        );
        assert!(
            indeterminate
                .metadata_roles
                .contains(&NowPlayingRole::Activity),
            "indeterminate Playing should retain visible activity at {viewport:?}"
        );
    }
}

#[test]
fn keeps_footer_geometry_stable_for_long_identities() {
    let ordinary = now_playing("playing.json");
    let long_identities = now_playing("long-identities.json");

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let ordinary = NowPlayingLayout::for_presentation(&ordinary, viewport);
        let long = NowPlayingLayout::for_presentation(&long_identities, viewport);

        assert_eq!(
            (long.information, long.identity_row, long.footer_gap_px),
            (
                ordinary.information,
                ordinary.identity_row,
                ordinary.footer_gap_px,
            ),
            "identity content must not move or resize the footer at {viewport:?}"
        );
    }
}

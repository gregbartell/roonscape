use crate::{representative_viewports, support};

use roonscape_renderer::{
    FullFieldLayout, NowPlayingLayout, NowPlayingOrientation, Presentation, Viewport,
    parse_snapshot, presentation_from_snapshot,
};

fn assert_shift_clearance(
    viewport: Viewport,
    name: &str,
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
) {
    // Each box translates rigidly, so clearance at the extremes covers
    // every offset inside the envelope.
    assert!(
        left >= 18
            && top >= 12
            && right + 18 <= viewport.width_px
            && bottom + 12 <= viewport.height_px,
        "{name} at {viewport:?} crosses the pixel-shift envelope: ({left}, {top}) to ({right}, {bottom})"
    );
}

#[test]
fn now_playing_layout_keeps_foreground_inside_the_pixel_shift_envelope() {
    let snapshot = parse_snapshot(&support::fixture("playing.json")).unwrap();
    let Presentation::NowPlaying(mut presentation) = presentation_from_snapshot(&snapshot).unwrap()
    else {
        panic!("expected Now Playing");
    };

    for (viewport, orientation) in representative_viewports::REPRESENTATIVE_VIEWPORTS
        .into_iter()
        .flat_map(|viewport| {
            [
                NowPlayingOrientation::ArtworkLeft,
                NowPlayingOrientation::ArtworkRight,
            ]
            .map(|orientation| (viewport, orientation))
        })
    {
        presentation.orientation = orientation;
        for progress in [0.0, 0.5, 1.0] {
            let layout =
                NowPlayingLayout::for_composition_progress(&presentation, viewport, progress);
            let artwork_left = layout.artwork_left_viewport_x_px;
            let artwork_right = artwork_left + layout.artwork_field_width_px;
            let artwork_top = (viewport.height_px - layout.artwork_field_height_px) / 2;
            let artwork_bottom = artwork_top + layout.artwork_field_height_px;
            // The native shadow's support extends to six standard deviations.
            let shadow_extent = 3 * layout.artwork_shadow_blur_px;
            assert_shift_clearance(
                viewport,
                "artwork and shadow",
                artwork_left - shadow_extent,
                artwork_top + layout.artwork_shadow_offset_px - shadow_extent,
                artwork_right + shadow_extent,
                artwork_bottom + layout.artwork_shadow_offset_px + shadow_extent,
            );
            assert_shift_clearance(
                viewport,
                "print plate",
                artwork_left + layout.artwork_print_plate.offset_x_px,
                artwork_top + layout.artwork_print_plate.offset_y_px,
                artwork_right + layout.artwork_print_plate.offset_x_px,
                artwork_bottom + layout.artwork_print_plate.offset_y_px,
            );
            let rail = layout.information;
            assert_shift_clearance(
                viewport,
                "information rail",
                rail.left_viewport_x_px,
                layout
                    .artwork_field_anchors
                    .presentation_status_top_viewport_y_px,
                rail.left_viewport_x_px + rail.utility_width_px,
                layout.footer_anchor.bottom_viewport_y_px,
            );
        }
    }
}

#[test]
fn full_field_layout_keeps_composition_and_identity_inside_the_pixel_shift_envelope() {
    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        let layout = FullFieldLayout::for_viewport(viewport);
        assert_shift_clearance(
            viewport,
            "Full-field composition",
            layout.composition_left_viewport_x_px,
            layout.presentation_status_slot.top_viewport_y_px,
            layout.composition_left_viewport_x_px + layout.composition_width_px,
            layout.explanation_slot.bottom_viewport_y_px(),
        );
        let identity_right =
            viewport.width_px - layout.outer_gutter_px - layout.identity_right_inset_px;
        let identity_bottom = layout.identity_anchor.bottom_viewport_y_px;
        assert_shift_clearance(
            viewport,
            "Full-field identity row",
            identity_right - layout.identity_width_px,
            identity_bottom - layout.identity_px,
            identity_right,
            identity_bottom,
        );
    }
}

use gdk_pixbuf::{Colorspace, Pixbuf};

use super::*;
use crate::NowPlayingLayout;

fn artwork(color: impl Fn(usize, usize) -> [u8; 3]) -> Pixbuf {
    let color = &color;
    let pixels: Vec<_> = (0..64)
        .flat_map(|y| (0..64).flat_map(move |x| color(x, y)))
        .collect();
    Pixbuf::from_mut_slice(pixels, Colorspace::Rgb, false, 8, 64, 64, 64 * 3)
}

fn frame(currents: &PigmentCurrents, seconds: f64) -> [PigmentPool; 6] {
    let viewport = Viewport::WINDOWED_FIXTURE;
    let layout = NowPlayingLayout::for_viewport(viewport);
    let left = layout.artwork_left_viewport_x_px;
    currents.evaluate(
        Duration::from_secs_f64(seconds),
        viewport,
        left..left + layout.artwork_field_width_px,
    )
}

#[test]
fn extracts_vivid_color_pockets_from_the_palette_sample() {
    let rgb = [[236, 48, 37], [40, 200, 72], [34, 76, 239], [246, 216, 34]];
    let artwork = artwork(|x, y| rgb[usize::from(x >= 32) + 2 * usize::from(y >= 32)]);
    let (palette, currents) =
        PigmentCurrents::prepare(&artwork, PalettePreference::Balanced).expect("visible artwork");
    assert_eq!(palette, PresentationPalette::from_pixbuf(&artwork).unwrap());
    assert_eq!(currents.cover_field().len(), 64 * 64);
    assert_eq!(currents.pockets().len(), 4);
    let field = currents.cover_field();
    let interior = field[16 * 64 + 16];
    let boundary = field[16 * 64 + 31];
    let peer = field[16 * 64 + 48];
    assert!(peer.a < boundary.a && boundary.a < interior.a);
    assert!((boundary.a - interior.a).abs() < (boundary.a - peer.a).abs());
    for (index, [red, green, blue]) in rgb.into_iter().enumerate() {
        let color = Rgb { red, green, blue }.oklab();
        let pocket = currents
            .pockets()
            .iter()
            .find(|pocket| {
                (pocket.color.lightness - color.lightness).abs() < 0.001
                    && (pocket.color.a - color.a).abs() < 0.001
                    && (pocket.color.b - color.b).abs() < 0.001
            })
            .expect("a pocket for each quadrant's color");
        assert!((pocket.share - 0.25).abs() < 0.001);
        assert!((pocket.home[0] - (0.25 + 0.5 * (index % 2) as f64)).abs() < 0.02);
        assert!((pocket.home[1] - (0.25 + 0.5 * (index / 2) as f64)).abs() < 0.02);
    }
}

#[test]
fn excludes_incidental_marks_from_pockets() {
    let artwork = artwork(|x, y| match (x, y) {
        (1..=8, 1..=7) => [255, 26, 0],
        (32.., _) => [47, 161, 194],
        _ => [61, 54, 137],
    });
    let (_, currents) =
        PigmentCurrents::prepare(&artwork, PalettePreference::Balanced).expect("visible artwork");
    assert_eq!(currents.pockets().len(), 2);
    assert!(
        currents
            .pockets()
            .iter()
            .all(|pocket| pocket.color.a < 0.08)
    );
    let coverage: f64 = currents.pockets().iter().map(|pocket| pocket.share).sum();
    assert!((0.984..0.989).contains(&coverage));
    for second in 0..60 {
        assert!(
            frame(&currents, f64::from(second))
                .iter()
                .all(|pool| pool.color.a < 0.08)
        );
    }
}

#[test]
fn a_badge_at_the_center_cannot_tint_a_monochrome_pool() {
    let artwork = artwork(|x, y| match (x, y) {
        (28..=35, 28..=34) => [255, 26, 0],
        _ => [165, 165, 165],
    });
    let (_, currents) =
        PigmentCurrents::prepare(&artwork, PalettePreference::Balanced).expect("visible artwork");
    assert_eq!(currents.pockets().len(), 1);
    assert_eq!(currents.chroma_gain(), 1.0);
    for second in 0..60 {
        assert!(
            frame(&currents, f64::from(second))
                .iter()
                .all(|pool| pool.color.a.hypot(pool.color.b) < 0.002)
        );
    }
}

#[test]
fn follows_continuous_tv_paced_currents_in_stage_coordinates() {
    let artwork = artwork(|x, y| {
        if x < 32 {
            [175 + x as u8, 42, 73]
        } else {
            [59, 118 + y as u8 / 2, 216]
        }
    });
    let (_, currents) =
        PigmentCurrents::prepare(&artwork, PalettePreference::Balanced).expect("visible artwork");
    let viewport = Viewport::new(1600, 900);
    let layout = NowPlayingLayout::for_viewport(viewport);
    let left = layout.artwork_left_viewport_x_px;
    let right = left + layout.artwork_field_width_px;
    let evaluate =
        |seconds| currents.evaluate(Duration::from_secs_f64(seconds), viewport, left..right);

    let start = evaluate(0.0);
    let relocated = currents.evaluate(Duration::ZERO, viewport, left + 100..right + 100);
    assert_eq!(
        start
            .iter()
            .zip(relocated)
            .filter(|(a, b)| **a != *b)
            .count(),
        3
    );

    let mut previous = start;
    let mut last_lap = [None; 6];
    let mut laps = [0; 6];
    let mut color_changed = false;
    for second in 1..=130 {
        let frame = evaluate(f64::from(second));
        let next = evaluate(f64::from(second) + 0.01);
        for (index, pool) in frame.iter().enumerate() {
            let [tx, ty] = pool.tangent;
            assert!((tx.hypot(ty) - 1.0).abs() < 0.000_01);
            assert!((0.10..0.50).contains(&pool.radius));
            let [x, y] = pool.position;
            let dx = next[index].position[0] - x;
            let dy = next[index].position[1] - y;
            assert!((0.0..0.004).contains(&dx.hypot(dy)));
            assert!((dx * tx + dy * ty) / dx.hypot(dy) > 0.999);
            assert!((next[index].radius - pool.radius).abs() < 0.001);
            assert!((next[index].color.lightness - pool.color.lightness).abs() < 0.001);
            color_changed |= (pool.color.lightness - start[index].color.lightness).abs() > 0.001;
            if previous[index].position[1] < 0.5 && y >= 0.5 {
                if let Some(last) = last_lap[index] {
                    assert!((40..=60).contains(&(second - last)));
                    laps[index] += 1;
                }
                last_lap[index] = Some(second);
            }
        }
        previous = frame;
    }
    assert!(laps.into_iter().all(|count| count > 0));
    assert!(
        color_changed,
        "probes must respond to shading within their home regions"
    );
}

#[test]
fn identical_sampled_pixels_reproduce_the_descriptor_and_frame() {
    let pixels = |x: usize, y: usize| {
        if (x / 16 + y / 16).is_multiple_of(2) {
            [87, 172, 48]
        } else {
            [130, 47, 189]
        }
    };
    let (_, first) = PigmentCurrents::prepare(&artwork(pixels), PalettePreference::Balanced)
        .expect("visible artwork");
    let (_, second) = PigmentCurrents::prepare(&artwork(pixels), PalettePreference::Balanced)
        .expect("visible artwork");
    assert_eq!(first, second);
    for time in [0.0, 17.42, 57.0, 1_234_567.89] {
        assert_eq!(frame(&first, time), frame(&second, time));
    }

    let changed = artwork(|x, y| pixels(63 - x, y));
    let (_, changed) =
        PigmentCurrents::prepare(&changed, PalettePreference::Balanced).expect("visible artwork");
    assert_ne!(first.seed(), changed.seed());
    assert_ne!(
        frame(&first, 0.0)[0].position,
        frame(&changed, 0.0)[0].position
    );

    let rgba_pixels: Vec<_> = (0..64)
        .flat_map(|y| {
            (0..64).flat_map(move |x| {
                let [r, g, b] = pixels(x, y);
                [r, g, b, 255]
            })
        })
        .collect();
    let opaque_rgba = Pixbuf::from_mut_slice(rgba_pixels, Colorspace::Rgb, true, 8, 64, 64, 64 * 4);
    let (_, third) = PigmentCurrents::prepare(&opaque_rgba, PalettePreference::Balanced)
        .expect("visible artwork");
    assert_eq!(first, third);
    assert_eq!(frame(&first, 17.42), frame(&third, 17.42));
}

#[test]
fn monochrome_and_cream_covers_gain_lightness_separation_without_new_hues() {
    for color in [[32, 32, 32], [244, 231, 197]] {
        let artwork = artwork(|_, _| color);
        let (palette, currents) = PigmentCurrents::prepare(&artwork, PalettePreference::Balanced)
            .expect("visible artwork");
        assert_eq!(currents.pockets().len(), 1);
        assert_eq!(currents.chroma_gain(), 1.0);

        let [red, green, blue] = color;
        let cover_color = Rgb { red, green, blue }.oklab();
        let colors = frame(&currents, 19.5).map(|pool| pool.color);
        let mut lightnesses = colors.map(|color| color.lightness);
        lightnesses.sort_by(f64::total_cmp);
        assert!(lightnesses[5] - lightnesses[0] >= 0.04);
        assert!(lightnesses[2] - lightnesses[0] > 0.005);
        assert!(lightnesses[4] - lightnesses[2] > 0.005);
        for field in [palette.artwork_field, palette.metadata_field] {
            let field_color = field.oklab();
            assert!(colors.iter().any(|color| {
                (color.lightness - field_color.lightness).abs() < 0.08
                    && (color.a - field_color.a).abs() < 0.015
                    && (color.b - field_color.b).abs() < 0.015
            }));
        }
        for color in colors {
            if red == blue {
                assert!(color.a.hypot(color.b) < 0.000_01);
            } else {
                assert!(color.b > 0.0);
                assert!((color.a / color.b - cover_color.a / cover_color.b).abs() < 0.15);
            }
        }
    }
}

#[test]
fn monochrome_line_art_keeps_its_ink_and_paper_tones() {
    let artwork = artwork(|x, y| {
        if (30..34).contains(&x) || (30..34).contains(&y) {
            [76, 76, 76]
        } else {
            [222, 222, 222]
        }
    });
    let (palette, currents) =
        PigmentCurrents::prepare(&artwork, PalettePreference::Balanced).unwrap();
    assert_eq!(currents.pockets().len(), 2);
    assert_eq!(currents.chroma_gain(), 1.0);
    let colors = frame(&currents, 7.0).map(|pool| pool.color);
    assert!(colors.iter().any(|color| color.lightness < 0.45));
    assert!(colors.iter().any(|color| color.lightness > 0.85));
    for field in [
        palette.artwork_field,
        palette.metadata_field,
        palette.background,
    ] {
        let field_color = field.oklab();
        assert!(colors.iter().any(|color| {
            (color.lightness - field_color.lightness).abs() < 0.08
                && color.a.hypot(color.b) < 0.000_01
        }));
    }
    assert!(colors.iter().all(|color| color.a.hypot(color.b) < 0.000_01));
}

#[test]
fn rectangular_transparent_covers_preserve_normalized_area_and_home() {
    let pixels: Vec<_> = (0..64 * 24)
        .flat_map(|i| {
            if i % 64 < 32 {
                [230, 20, 20, 0]
            } else {
                [20, 120, 230, 255]
            }
        })
        .collect();
    let artwork = Pixbuf::from_mut_slice(pixels, Colorspace::Rgb, true, 8, 64, 24, 64 * 4);
    let (_, currents) = PigmentCurrents::prepare(&artwork, PalettePreference::Balanced).unwrap();
    assert_eq!(currents.cover_field().len(), 64 * 64);
    let [blue] = currents.pockets() else {
        panic!("expected one visible color pocket")
    };
    assert_eq!(blue.share, 0.5);
    assert!((blue.home[0] - 0.75).abs() < 0.02);
    assert!((blue.home[1] - 0.50).abs() < 0.03);
    assert!(blue.color.b < -0.15);
}

#[test]
fn dark_only_bounds_pool_lightness_while_balanced_keeps_high_key_artwork_light() {
    let artwork = artwork(|x, y| {
        if (20..44).contains(&x) && (20..44).contains(&y) {
            [229, 154, 115]
        } else {
            [244, 231, 197]
        }
    });
    let (balanced_palette, balanced) =
        PigmentCurrents::prepare(&artwork, PalettePreference::Balanced).unwrap();
    let (dark_palette, dark) =
        PigmentCurrents::prepare(&artwork, PalettePreference::DarkOnly).unwrap();
    assert!(balanced_palette.background.oklab().lightness > 0.75);
    let dark_ceiling = dark_palette.artwork_field.oklab().lightness;
    assert!(dark_ceiling < 0.32);
    assert_eq!(dark.cover_field(), balanced.cover_field());
    assert_eq!(dark.pockets(), balanced.pockets());
    for time in [0.0, 1.0, 30.0, 60.0] {
        for (light, dark) in frame(&balanced, time).into_iter().zip(frame(&dark, time)) {
            assert_eq!(light.position, dark.position);
            assert!(light.color.lightness > 0.68);
            assert!(dark.color.lightness <= dark_ceiling);
            assert!(
                dark.color.b > 0.015,
                "darkening retains the cover's warm tones"
            );
        }
    }
}

#[test]
fn gain_is_conservative_when_chroma_is_concentrated_in_a_meaningful_pocket() {
    let artwork = artwork(|x, y| {
        if (23..41).contains(&x) && (23..41).contains(&y) {
            [35, 102, 232]
        } else {
            [90, 90, 90]
        }
    });
    let (_, currents) =
        PigmentCurrents::prepare(&artwork, PalettePreference::Balanced).expect("visible artwork");
    assert_eq!(currents.pockets().len(), 2);
    assert!((1.05..=1.5).contains(&currents.chroma_gain()));
}

#[test]
fn flow_offsets_stay_bounded_and_smooth_after_multi_day_uptime() {
    let artwork = artwork(|x, _y| {
        if x < 32 {
            [210, 80, 40]
        } else {
            [40, 110, 210]
        }
    });
    let (_, currents) =
        PigmentCurrents::prepare(&artwork, PalettePreference::Balanced).expect("visible artwork");
    let thirty_days = Duration::from_secs(30 * 24 * 60 * 60);
    let (broad_a, detail_a) = currents.flow_offsets(thirty_days);
    let (broad_b, detail_b) = currents.flow_offsets(thirty_days + Duration::from_millis(16));
    for value in broad_a.into_iter().chain(detail_a) {
        assert!(
            value.is_finite() && value.abs() < 200.0,
            "Flow offset must stay tightly bounded for f32 precision; got {value}"
        );
    }
    let step_broad = (broad_b[0] - broad_a[0]).hypot(broad_b[1] - broad_a[1]);
    let step_detail = (detail_b[0] - detail_a[0]).hypot(detail_b[1] - detail_a[1]);
    assert!(
        (0.000_5..0.002).contains(&step_broad),
        "Broad flow step at 30 days should stay smooth at ~0.00077; got {step_broad}"
    );
    assert!(
        (0.000_8..0.003).contains(&step_detail),
        "Detail flow step at 30 days should stay smooth at ~0.00115; got {step_detail}"
    );
}

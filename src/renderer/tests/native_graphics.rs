#[allow(dead_code)]
#[path = "../src/content_evidence.rs"]
mod content_evidence;
// Qt must run on the process's main thread. This harness exercises the same
// native window and scene interface as the Renderer under the native session.
#[allow(dead_code)]
#[path = "../src/qt_window.rs"]
mod qt_window;

#[allow(dead_code)]
#[path = "../src/text_preparation.rs"]
mod text_preparation;

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::time::Duration;

use qt_window::{
    Color, Graphic, GraphicGeometry, PigmentCurrentsFrame, Rect, Scene, Sprite, SpriteGeometry,
    SpriteKind, Texture, Uploader, Window, WindowEvents,
};
use roonscape_renderer::{
    LayoutFlip, LayoutOffset, NowPlayingGradient, NowPlayingGradientLookup, NowPlayingLayout,
    PalettePreference, PigmentCurrents, Presentation, PresentationPalette, Rgb, Viewport,
    parse_snapshot, presentation_from_snapshot,
};

enum ExpectedPixels {
    Exact(Vec<u8>),
    SaveReference,
    SavedReference,
    SavedReferenceWithin(u8),
    Capture(&'static str),
}

impl From<Vec<u8>> for ExpectedPixels {
    fn from(pixels: Vec<u8>) -> Self {
        Self::Exact(pixels)
    }
}

struct GradientCase<'a> {
    scene: Scene<'a>,
    expected: ExpectedPixels,
    viewport: Viewport,
}

struct GradientCheck<'a> {
    cases: VecDeque<GradientCase<'a>>,
    submitted: bool,
    passed: usize,
    reference: Option<Vec<u8>>,
    captures: Captures,
}

impl WindowEvents for GradientCheck<'_> {
    fn render(&mut self, frame: &qt_window::RenderFrame<'_>) {
        if self.submitted && !self.passed.is_multiple_of(2) {
            frame.submit(&self.cases.front().unwrap().scene);
        }
    }
    fn update(&mut self, window: &Window, _: i64, viewport: Viewport, _: u32) {
        let Some(case) = self.cases.front() else {
            return;
        };
        if viewport != case.viewport {
            window.resize(case.viewport);
            window.wake();
            return;
        }
        if !self.submitted {
            window.request_capture();
            if self.passed.is_multiple_of(2) {
                window.submit(&case.scene);
            }
            self.submitted = true;
        }
    }
    fn input(&mut self, _: &Window, event: i32) {
        if event == 99 {
            panic!("Native graphics check exceeded its display deadline");
        }
    }
    fn painted(&mut self, window: &Window, _: qt_window::PaintedFrame) {
        if !self.submitted {
            return;
        }
        let case = self.cases.front().unwrap();
        let Ok(actual) = window.capture(case.viewport) else {
            return;
        };
        let expected = match &case.expected {
            ExpectedPixels::Exact(pixels) => Some(pixels),
            ExpectedPixels::SavedReference | ExpectedPixels::SavedReferenceWithin(_) => {
                Some(self.reference.as_ref().expect("missing reference frame"))
            }
            ExpectedPixels::SaveReference | ExpectedPixels::Capture(_) => None,
        };
        if let Some(expected) = expected {
            assert_eq!(actual.len(), expected.len());
            let tolerance = match case.expected {
                ExpectedPixels::SavedReferenceWithin(value) => value,
                _ => 0,
            };
            if let Some(index) = actual
                .iter()
                .zip(expected)
                .position(|(a, b)| a.abs_diff(*b) > tolerance)
            {
                panic!(
                    "GPU compositing mismatch at ({}, {}), channel {}: actual {}, expected {}",
                    index / 4 % case.viewport.width_px as usize,
                    index / 4 / case.viewport.width_px as usize,
                    index % 4,
                    actual[index],
                    expected[index]
                );
            }
            println!(
                "native graphics match reference pixels at {}×{}",
                case.viewport.width_px, case.viewport.height_px
            );
        } else if let ExpectedPixels::Capture(name) = case.expected {
            assert!(self.captures.insert(name, actual).is_none());
            println!("native graphics captured {name}");
        } else {
            self.reference = Some(actual);
            println!(
                "native graphics reference captured at {}×{}",
                case.viewport.width_px, case.viewport.height_px
            );
        }
        self.passed += 1;
        self.cases.pop_front();
        self.submitted = false;
        if self.cases.is_empty() {
            window.quit();
        } else {
            window.wake();
        }
    }
}

const CURRENTS_VIEWPORT: Viewport = Viewport::new(641, 367);
const UPSCALED_ODD_VIEWPORT: Viewport = Viewport::new(1291, 733);
const UPSCALED_HD_VIEWPORT: Viewport = Viewport::new(1920, 1080);
const UPSCALED_4K_VIEWPORT: Viewport = Viewport::new(3840, 2160);
const UPSCALED_REEL_CASES: [(Viewport, [(&str, &str); 4]); 3] = [
    (
        UPSCALED_ODD_VIEWPORT,
        [
            ("up1291 oled", "up1291 oled right"),
            ("up1291 vivid left", "up1291 vivid right"),
            ("up1291 pastel left", "up1291 pastel right"),
            ("up1291 dark Balanced left", "up1291 dark Balanced right"),
        ],
    ),
    (
        UPSCALED_HD_VIEWPORT,
        [
            ("up1080 oled", "up1080 oled right"),
            ("up1080 vivid left", "up1080 vivid right"),
            ("up1080 pastel left", "up1080 pastel right"),
            ("up1080 dark Balanced left", "up1080 dark Balanced right"),
        ],
    ),
    (
        UPSCALED_4K_VIEWPORT,
        [
            ("up2160 oled", "up2160 oled right"),
            ("up2160 vivid left", "up2160 vivid right"),
            ("up2160 pastel left", "up2160 pastel right"),
            ("up2160 dark Balanced left", "up2160 dark Balanced right"),
        ],
    ),
];
const PIGMENT_TEST_ARTWORK_PIXEL: [u8; 4] = [184, 160, 179, 255];
const BLENDS: [(&str, [f32; 3]); 4] = [
    ("reveal early", [0.83, 0.17, 0.0]),
    ("reveal later", [0.31, 0.69, 0.0]),
    ("interrupted reveal", [0.13, 0.29, 0.58]),
    ("reveal settled", [0.0, 0.0, 1.0]),
];
const MIXED_BLEND: (&str, [f32; 3]) = ("mixed static and animated", [0.37, 0.63, 0.0]);
const MULTI_BATCH_PIGMENT_SOURCES: [&str; 6] = [
    "up1291 start",
    "up1291 later",
    "up1291 oled",
    "up1291 mono dark",
    "up1291 vivid left",
    "up1291 vivid later",
];
const MULTI_BATCH_PIGMENT_WEIGHTS_5: [f32; 5] = [0.15, 0.19, 0.21, 0.23, 0.22];
const MULTI_BATCH_PIGMENT_WEIGHTS_6: [f32; 6] = [0.11, 0.14, 0.17, 0.19, 0.21, 0.18];
type Captures = HashMap<&'static str, Vec<u8>>;

fn quadrant_cover(colors: [[u8; 3]; 4]) -> gdk_pixbuf::Pixbuf {
    let pixels: Vec<_> = (0..64 * 64)
        .flat_map(|index| colors[(index / 64 / 32) * 2 + (index % 64 / 32)])
        .collect();
    gdk_pixbuf::Pixbuf::from_mut_slice(pixels, gdk_pixbuf::Colorspace::Rgb, false, 8, 64, 64, 192)
}

fn currents_graphic_at<'a>(
    viewport: Viewport,
    currents: &PigmentCurrents,
    palette: PresentationPalette,
    preference: PalettePreference,
    flip: LayoutFlip,
    millis: u64,
    live: f32,
) -> Graphic<'a> {
    Graphic {
        pigment_currents: Some(PigmentCurrentsFrame::new(
            currents,
            palette,
            preference,
            viewport,
            flip,
            Duration::from_millis(millis),
            live,
        )),
        geometry: GraphicGeometry {
            background: Color::new(palette.background, 1.0),
            weight: 1.0,
            ..GraphicGeometry::default()
        },
        ..Graphic::default()
    }
}

fn currents_graphic<'a>(
    currents: &PigmentCurrents,
    palette: PresentationPalette,
    preference: PalettePreference,
    flip: LayoutFlip,
    millis: u64,
    live: f32,
) -> Graphic<'a> {
    currents_graphic_at(
        CURRENTS_VIEWPORT,
        currents,
        palette,
        preference,
        flip,
        millis,
        live,
    )
}

fn currents_layouts_at(
    viewport: Viewport,
    flip: LayoutFlip,
) -> (NowPlayingLayout, NowPlayingLayout) {
    let snapshot = parse_snapshot(include_str!("../../shared/fixtures/playing.json")).unwrap();
    let Presentation::NowPlaying(mut presentation) = presentation_from_snapshot(&snapshot).unwrap()
    else {
        panic!("Playing Fixture Scenario needs a Now Playing Screen");
    };
    presentation.layout_flip = flip;
    (
        NowPlayingLayout::for_composition_progress(&presentation, viewport, 0.0),
        NowPlayingLayout::for_composition_progress(&presentation, viewport, 1.0),
    )
}

fn currents_layouts() -> (NowPlayingLayout, NowPlayingLayout) {
    currents_layouts_at(CURRENTS_VIEWPORT, LayoutFlip::ArtworkLeft)
}

fn add_pigment_currents_cases<'a>(
    cases: &mut VecDeque<GradientCase<'a>>,
    uploader: Uploader<'a>,
    noise: &Texture<'a>,
    opaque_artwork: &Texture<'a>,
    rgba_artwork: &Texture<'a>,
) -> [PresentationPalette; 5] {
    let mut capture = |name, graphics, sprites| {
        cases.push_back(GradientCase {
            scene: Scene { graphics, sprites },
            expected: ExpectedPixels::Capture(name),
            viewport: CURRENTS_VIEWPORT,
        });
    };
    let bright_cover = quadrant_cover([
        [254, 223, 162],
        [253, 196, 183],
        [192, 231, 250],
        [211, 244, 213],
    ]);
    let vivid_cover = quadrant_cover([[12, 128, 132], [224, 49, 92], [21, 50, 186], [207, 113, 7]]);
    let balanced = PalettePreference::Balanced;
    let dark_only = PalettePreference::DarkOnly;
    let left = LayoutFlip::ArtworkLeft;
    let right = LayoutFlip::ArtworkRight;
    let (bright_palette, bright) = PigmentCurrents::prepare(&bright_cover, balanced).unwrap();
    let (dark_palette, dark) = PigmentCurrents::prepare(&bright_cover, dark_only).unwrap();
    let (vivid_palette, vivid) = PigmentCurrents::prepare(&vivid_cover, balanced).unwrap();
    let dark_balanced_cover =
        quadrant_cover([[106, 13, 38], [72, 8, 28], [49, 9, 23], [87, 19, 35]]);
    let (dark_balanced_palette, dark_balanced) =
        PigmentCurrents::prepare(&dark_balanced_cover, balanced).unwrap();
    assert!(
        dark_balanced_palette.primary_text.relative_luminance()
            > dark_balanced_palette.background.relative_luminance(),
        "The crimson cover should select a dark palette in Balanced mode"
    );
    let pastel_cover = quadrant_cover([
        [250, 235, 249],
        [241, 151, 219],
        [248, 195, 234],
        [250, 242, 246],
    ]);
    let (mut pastel_palette, pastel) = PigmentCurrents::prepare(&pastel_cover, balanced).unwrap();
    pastel_palette.artwork_field = pixel_rgb([239, 228, 238, 255]);
    pastel_palette.background = pixel_rgb([236, 234, 240, 255]);
    pastel_palette.metadata_field = pixel_rgb([237, 239, 240, 255]);
    capture(
        "pastel pink",
        vec![currents_graphic(
            &pastel,
            pastel_palette,
            balanced,
            left,
            0,
            1.0,
        )],
        vec![],
    );
    let dark_frame = currents_graphic(&dark, dark_palette, dark_only, left, 0, 1.0);
    let vivid_at =
        |flip, time, live| currents_graphic(&vivid, vivid_palette, balanced, flip, time, live);
    let vivid_frame = vivid_at(left, 0, 1.0);

    let lookup = NowPlayingGradientLookup::new(bright_palette, CURRENTS_VIEWPORT);
    let gradient = uploader.lookup(&lookup.colors).unwrap();
    let bright_at = |time| {
        let mut frame = currents_graphic(&bright, bright_palette, balanced, left, time, 1.0);
        frame.gradient = Some(gradient.clone());
        frame.noise = Some(noise.clone());
        frame.geometry.origin = lookup.origin;
        frame.geometry.step_x = lookup.step_x;
        frame.geometry.step_y = lookup.step_y;
        frame
    };
    let bright_frame = bright_at(0);
    let mut static_frame = bright_frame.clone();
    static_frame.pigment_currents = None;

    for (name, frame) in [
        ("start", bright_frame.clone()),
        ("next", bright_at(16)),
        ("later", bright_at(5000)),
        (
            "bright settled",
            currents_graphic(&bright, bright_palette, balanced, left, 0, 0.0),
        ),
        ("repeat", bright_frame.clone()),
        ("static", static_frame.clone()),
        ("OLED dark", dark_frame.clone()),
        (
            "dark Balanced",
            currents_graphic(
                &dark_balanced,
                dark_balanced_palette,
                balanced,
                left,
                0,
                1.0,
            ),
        ),
        ("vivid start", vivid_frame.clone()),
        // Sample motion over a tenth of the nominal 40-second lap.
        ("vivid motion", vivid_at(left, 4000, 1.0)),
        ("vivid later", vivid_at(left, 5000, 1.0)),
        ("vivid mirrored", vivid_at(right, 0, 1.0)),
    ] {
        capture(name, vec![frame], vec![]);
    }

    let artwork = uploader.rgba(1, 1, &PIGMENT_TEST_ARTWORK_PIXEL).unwrap();
    let (ordinary, lyrics) = currents_layouts();
    for (name, layout) in [("ordinary layout", ordinary), ("lyrics layout", lyrics)] {
        let mut frame = vivid_frame.clone();
        let width = layout.artwork_field_width_px as f32;
        let x = layout.artwork_left_viewport_x_px as f32;
        let y = ((CURRENTS_VIEWPORT.height_px as f32 - width * 0.4) / 2.0).round();
        let height = (width * 0.4).round();
        frame.artwork = Some(artwork.clone());
        let ink = Color::new(vivid_palette.primary_text, 1.0);
        frame.geometry.artwork_bounds = Rect::new(x, y, width, height);
        frame.geometry.border = ink;
        frame.geometry.border_width = 2.0;
        frame.geometry.plate_bounds = Rect::new(x + 12.0, y + 8.0, width, height);
        frame.geometry.plate = Color::new(vivid_palette.accent, 1.0);
        frame.geometry.shadow_radius = 6.0;
        frame.geometry.shadow_y = 2.0;
        frame.geometry.shadow_alpha = 0.5;
        let foreground = Sprite {
            geometry: SpriteGeometry {
                bounds: Rect::new(
                    layout.information.left_viewport_x_px as f32,
                    70.0,
                    40.0,
                    20.0,
                ),
                clip: Rect::viewport(CURRENTS_VIEWPORT),
                color: ink,
                ..SpriteGeometry::default()
            },
            ..Sprite::default()
        };
        capture(name, vec![frame], vec![foreground]);
    }

    for (name, weights) in BLENDS {
        let graphics = weights
            .into_iter()
            .zip([&bright_frame, &vivid_frame, &dark_frame])
            .map(|(weight, frame)| {
                let mut frame = frame.clone();
                frame.geometry.weight = weight;
                frame
            })
            .collect();
        capture(name, graphics, vec![]);
    }
    let (name, [static_weight, vivid_weight, _]) = MIXED_BLEND;
    static_frame.geometry.weight = static_weight;
    let mut vivid_mixed = vivid_frame.clone();
    vivid_mixed.geometry.weight = vivid_weight;
    capture(name, vec![static_frame, vivid_mixed], vec![]);

    // Scene::fade_artwork() must match explicit two-slot blending for opaque
    // RGB artwork, RGBA artwork, quiet fields, and OLED protection without
    // cloning background slots.
    let make_decorated_currents = |artwork: Option<Texture<'a>>| {
        let mut frame = vivid_frame.clone();
        let bounds = Rect::new(80.25, 92.5, 220.75, 180.125);
        frame.artwork = artwork;
        frame.geometry.artwork_bounds = bounds;
        frame.geometry.border = Color::new(vivid_palette.primary_text, 0.25);
        frame.geometry.border_width = 2.0;
        frame.geometry.plate_bounds =
            Rect::new(bounds.x + 12.0, bounds.y + 8.0, bounds.width, bounds.height);
        frame.geometry.plate = Color::new(vivid_palette.accent, 1.0);
        frame.geometry.quiet = Color::new(vivid_palette.artwork_field, 1.0);
        frame.geometry.muted = Color::new(vivid_palette.muted_text, 1.0);
        frame.geometry.shadow_radius = 14.0;
        frame.geometry.shadow_y = 4.0;
        frame.geometry.shadow_alpha = 0.45;
        frame
    };
    let explicit_fade = |base: &Graphic<'a>, opacity: f32| {
        if opacity == 0.0 {
            let mut bg = base.clone();
            bg.clear_artwork();
            return Scene {
                graphics: vec![bg],
                sprites: vec![],
            };
        }
        if opacity == 1.0 {
            return Scene {
                graphics: vec![base.clone()],
                sprites: vec![],
            };
        }
        let mut full = base.clone();
        full.geometry.weight *= opacity;
        let mut bg = base.clone();
        bg.clear_artwork();
        bg.geometry.weight *= 1.0 - opacity;
        Scene {
            graphics: vec![full, bg],
            sprites: vec![],
        }
    };
    for artwork in [
        Some(opaque_artwork.clone()),
        Some(rgba_artwork.clone()),
        None,
    ] {
        let base = make_decorated_currents(artwork);
        for opacity in [0.0_f32, 0.37, 0.5, 1.0] {
            let reference = explicit_fade(&base, opacity);
            let mut faded = Scene {
                graphics: vec![base.clone()],
                sprites: vec![],
            };
            faded.fade_artwork(opacity);
            assert_eq!(faded.graphics.len(), 1);
            cases.push_back(GradientCase {
                scene: reference,
                expected: ExpectedPixels::SaveReference,
                viewport: CURRENTS_VIEWPORT,
            });
            cases.push_back(GradientCase {
                scene: faded,
                expected: if opacity == 0.0 || opacity == 1.0 {
                    ExpectedPixels::SavedReference
                } else {
                    ExpectedPixels::SavedReferenceWithin(1)
                },
                viewport: CURRENTS_VIEWPORT,
            });
        }
        let mut reference_oled = explicit_fade(&base, 0.5);
        reference_oled.apply_oled_protection(LayoutOffset { x: 12.0, y: -8.0 }, 1.0, 0.6);
        let mut faded_oled = Scene {
            graphics: vec![base],
            sprites: vec![],
        };
        faded_oled.fade_artwork(0.5);
        faded_oled.apply_oled_protection(LayoutOffset { x: 12.0, y: -8.0 }, 1.0, 0.6);
        assert_eq!(faded_oled.graphics.len(), 1);
        cases.push_back(GradientCase {
            scene: reference_oled,
            expected: ExpectedPixels::SaveReference,
            viewport: CURRENTS_VIEWPORT,
        });
        cases.push_back(GradientCase {
            scene: faded_oled,
            expected: ExpectedPixels::SavedReferenceWithin(1),
            viewport: CURRENTS_VIEWPORT,
        });
    }

    // Upscaled odd (1291x733) and HD (1920x1080) viewports exceed the FBO
    // height cap so bilinear upsampling, canonical deduplication, cache
    // invalidation, and border clamping are exercised directly.
    let mono_dark_cover = quadrant_cover([[24, 24, 24]; 4]);
    let (mono_dark_palette, mono_dark) =
        PigmentCurrents::prepare(&mono_dark_cover, dark_only).unwrap();
    let capture_at = |cases: &mut VecDeque<GradientCase<'a>>, viewport, name, graphics, sprites| {
        cases.push_back(GradientCase {
            scene: Scene { graphics, sprites },
            expected: ExpectedPixels::Capture(name),
            viewport,
        });
    };

    for (viewport, names) in UPSCALED_REEL_CASES {
        let palettes = [
            (&dark, dark_palette, dark_only),
            (&vivid, vivid_palette, balanced),
            (&pastel, pastel_palette, balanced),
            (&dark_balanced, dark_balanced_palette, balanced),
        ];
        for ((left_name, right_name), (currents, palette, preference)) in
            names.into_iter().zip(palettes)
        {
            for (name, flip) in [(left_name, left), (right_name, right)] {
                let frame =
                    currents_graphic_at(viewport, currents, palette, preference, flip, 0, 1.0);
                capture_at(cases, viewport, name, vec![frame], vec![]);
            }
        }
    }

    let odd = UPSCALED_ODD_VIEWPORT;
    let odd_lookup = NowPlayingGradientLookup::new(bright_palette, odd);
    let odd_gradient = uploader.lookup(&odd_lookup.colors).unwrap();
    let odd_bright = |millis| {
        let mut frame =
            currents_graphic_at(odd, &bright, bright_palette, balanced, left, millis, 1.0);
        frame.gradient = Some(odd_gradient.clone());
        frame.noise = Some(noise.clone());
        frame.geometry.origin = odd_lookup.origin;
        frame.geometry.step_x = odd_lookup.step_x;
        frame.geometry.step_y = odd_lookup.step_y;
        frame
    };
    let odd_vivid = |flip, millis, live| {
        currents_graphic_at(odd, &vivid, vivid_palette, balanced, flip, millis, live)
    };
    let odd_oled = currents_graphic_at(odd, &dark, dark_palette, dark_only, left, 0, 1.0);
    let odd_mono = currents_graphic_at(odd, &mono_dark, mono_dark_palette, dark_only, left, 0, 1.0);
    let odd_vivid_left = odd_vivid(left, 0, 1.0);
    let odd_vivid_right = odd_vivid(right, 0, 1.0);
    let odd_vivid_later = odd_vivid(left, 5000, 1.0);
    let odd_bright_settled =
        currents_graphic_at(odd, &bright, bright_palette, balanced, left, 5000, 0.0);
    let mut odd_bright_dimmed = odd_bright_settled.clone();
    odd_bright_dimmed.geometry.weight = 0.35;
    let mut odd_static = odd_bright(0);
    odd_static.pigment_currents = None;

    for (name, frame) in [
        ("up1291 start", odd_bright(0)),
        ("up1291 next", odd_bright(16)),
        ("up1291 later", odd_bright(5000)),
        ("up1291 mono dark", odd_mono.clone()),
        ("up1291 vivid later", odd_vivid_later.clone()),
        ("up1291 bright settled", odd_bright_settled),
        ("up1291 bright dimmed", odd_bright_dimmed),
    ] {
        capture_at(cases, odd, name, vec![frame], vec![]);
    }

    // Multi-batch (>= 5) distinct animated Pigment Currents slots must evict
    // prior-batch FBOs cleanly (pool size is 4) and match the weighted sum of
    // their solo renders within 1 LSB across both 3+2 and 3+3 batch shapes.
    let multi_batch_sources = [
        odd_bright(0),
        odd_bright(5000),
        odd_oled,
        odd_mono,
        odd_vivid_left.clone(),
        odd_vivid_later,
    ];
    for i in 0..multi_batch_sources.len() {
        for j in (i + 1)..multi_batch_sources.len() {
            assert_ne!(
                multi_batch_sources[i].pigment_currents, multi_batch_sources[j].pigment_currents,
                "multi-batch regression slots {i} and {j} must not deduplicate"
            );
        }
    }
    for (name, weights) in [
        ("up1291 multi batch 5", &MULTI_BATCH_PIGMENT_WEIGHTS_5[..]),
        ("up1291 multi batch 6", &MULTI_BATCH_PIGMENT_WEIGHTS_6[..]),
    ] {
        let graphics = weights
            .iter()
            .zip(&multi_batch_sources)
            .map(|(&weight, source)| {
                let mut slot = source.clone();
                slot.geometry.weight = weight;
                slot
            })
            .collect();
        capture_at(cases, odd, name, graphics, vec![]);
    }

    // Canonical FBO deduplication & same-artwork Layout Flip blends at 1291x733.
    let mut flip_left = odd_vivid_left.clone();
    flip_left.geometry.weight = 0.31;
    let mut flip_right = odd_vivid_right.clone();
    flip_right.geometry.weight = 0.69;
    capture_at(
        cases,
        odd,
        "up1291 flip blend",
        vec![flip_left, flip_right],
        vec![],
    );

    let mut same_a = odd_vivid_left.clone();
    same_a.geometry.weight = 0.5;
    let mut same_b = odd_vivid_left.clone();
    same_b.geometry.weight = 0.5;
    capture_at(
        cases,
        odd,
        "up1291 same blend",
        vec![same_a, same_b],
        vec![],
    );

    // Static <-> animated toggle at 1291x733.
    capture_at(cases, odd, "up1291 static", vec![odd_static], vec![]);

    // Multi-slot (1, 2, 3, 4 slots) & single-slot Pigment Currents parity
    // with and without artwork, including multi-batch additive blending (4 slots).
    let make_slot = |artwork: Option<Texture<'a>>, weight: f32| {
        let mut frame = odd_vivid_left.clone();
        frame.geometry.weight = weight;
        if let Some(texture) = artwork {
            let bounds = Rect::new(160.25, 150.5, 320.75, 320.125);
            frame.artwork = Some(texture);
            frame.geometry.artwork_bounds = bounds;
            frame.geometry.border = Color::new(vivid_palette.primary_text, 0.2);
            frame.geometry.border_width = 2.0;
            frame.geometry.plate_bounds =
                Rect::new(bounds.x + 12.0, bounds.y + 8.0, bounds.width, bounds.height);
            frame.geometry.plate = Color::new(vivid_palette.accent, 1.0);
            frame.geometry.shadow_radius = 20.0;
            frame.geometry.shadow_y = 6.0;
            frame.geometry.shadow_alpha = 0.4;
        }
        frame
    };
    for with_artwork in [false, true] {
        let art = || with_artwork.then(|| opaque_artwork.clone());
        cases.push_back(GradientCase {
            scene: Scene {
                graphics: vec![make_slot(art(), 1.0)],
                sprites: vec![],
            },
            expected: ExpectedPixels::SaveReference,
            viewport: odd,
        });
        for weights in [
            vec![0.5_f32, 0.5],
            vec![0.5, 0.25, 0.25],
            vec![0.25, 0.25, 0.25, 0.25],
        ] {
            cases.push_back(GradientCase {
                scene: Scene {
                    graphics: weights.into_iter().map(|w| make_slot(art(), w)).collect(),
                    sprites: vec![],
                },
                expected: ExpectedPixels::SavedReferenceWithin(1),
                viewport: odd,
            });
        }
    }

    // Fractional artwork edges: opaque RGB vs RGBA exact equivalence (0 LSB)
    // and OLED pixel-shift parity (scale 1.0 and 2.0) on Pigment Currents.
    let shifted_currents = |artwork: Texture<'a>, x: f32, y: f32| {
        let mut frame = odd_vivid_left.clone();
        let bounds = Rect::new(160.25 + x, 150.5 + y, 320.75, 320.125);
        frame.artwork = Some(artwork);
        frame.geometry.artwork_bounds = bounds;
        frame.geometry.border = Color::new(vivid_palette.primary_text, 0.16);
        frame.geometry.border_width = 2.0;
        frame.geometry.plate_bounds =
            Rect::new(bounds.x + 12.0, bounds.y + 8.0, bounds.width, bounds.height);
        frame.geometry.plate = Color::new(vivid_palette.accent, 1.0);
        frame.geometry.shadow_radius = 28.0;
        frame.geometry.shadow_y = 6.0;
        frame.geometry.shadow_alpha = 0.38;
        Scene {
            graphics: vec![frame],
            sprites: vec![],
        }
    };
    cases.push_back(GradientCase {
        scene: shifted_currents(rgba_artwork.clone(), 0.0, 0.0),
        expected: ExpectedPixels::SaveReference,
        viewport: odd,
    });
    cases.push_back(GradientCase {
        scene: shifted_currents(opaque_artwork.clone(), 0.0, 0.0),
        expected: ExpectedPixels::SavedReference,
        viewport: odd,
    });
    for (device_scale, offset, logical_x, logical_y) in [
        (1.0, LayoutOffset { x: 18.0, y: -12.0 }, 18.0, -12.0),
        (2.0, LayoutOffset { x: 3.0, y: 2.0 }, 1.5, 1.0),
    ] {
        cases.push_back(GradientCase {
            scene: shifted_currents(opaque_artwork.clone(), logical_x, logical_y),
            expected: ExpectedPixels::SaveReference,
            viewport: odd,
        });
        let mut shifted = shifted_currents(opaque_artwork.clone(), 0.0, 0.0);
        shifted.apply_oled_protection(offset, device_scale, 1.0);
        cases.push_back(GradientCase {
            scene: shifted,
            expected: ExpectedPixels::SavedReference,
            viewport: odd,
        });
    }

    // Ring-boundary continuity, 0 LSB parity vs monolithic 2-slot & RGBA,
    // and 0 LSB ArtworkLeft <-> ArtworkRight mirroring with artwork present.
    // Build a horizontally symmetric opaque RGB (format=5) texture with a
    // vertical color gradient so horizontal mirroring is exact to 0 LSB even
    // under bilinear filtering across odd viewports.
    let sym_dir = tempfile::tempdir().unwrap();
    let sym_path = sym_dir.path().join("sym-opaque.png");
    let sym_pixels: Vec<u8> = vec![
        210, 90, 60, 210, 90, 60, 210, 90, 60, 210, 90, 60, // row 0 (stride 12)
        45, 175, 220, 45, 175, 220, 45, 175, 220, 45, 175, 220, // row 1 (stride 12)
    ];
    gdk_pixbuf::Pixbuf::from_mut_slice(sym_pixels, gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 2, 12)
        .savev(&sym_path, "png", &[])
        .unwrap();
    let sym_decoded = qt_window::DecodedImage::open(&sym_path)
        .unwrap()
        .palette_image()
        .unwrap();
    let sym_opaque = uploader.image(&sym_decoded).unwrap();

    let ring_scene = |viewport: Viewport,
                      flip: LayoutFlip,
                      animated: bool,
                      artwork: Texture<'a>,
                      bounds: Rect,
                      plate_bounds: Rect,
                      weight: f32,
                      artwork_opacity: f32| {
        let mut frame = if animated {
            currents_graphic_at(viewport, &vivid, vivid_palette, balanced, flip, 0, 1.0)
        } else {
            let mut g = odd_bright(0);
            g.pigment_currents = None;
            g
        };
        frame.artwork = Some(artwork);
        frame.geometry.artwork_bounds = bounds;
        frame.geometry.border = Color::new(vivid_palette.primary_text, 0.2);
        frame.geometry.border_width = 2.0;
        frame.geometry.plate_bounds = plate_bounds;
        frame.geometry.plate = Color::new(vivid_palette.accent, 1.0);
        frame.geometry.shadow_radius = 28.0;
        frame.geometry.shadow_y = 6.0;
        frame.geometry.shadow_alpha = 0.38;
        frame.geometry.weight = weight;
        frame.geometry.artwork_opacity = artwork_opacity;
        frame
    };

    // 3-region ring (1-slot opaque RGB) vs monolithic fullscreen (2-slot 0.5+0.5)
    // and vs 2-region RGBA (format=0) across ArtworkLeft/Right, fractional OLED
    // pixel-shift offsets, dimmed weight, partial artwork_opacity, static & animated.
    let odd_w_f = odd.width_px as f32;
    for (flip, animated, bounds, weight, art_opacity) in [
        (
            left,
            true,
            Rect::new(160.25 + 18.0, 150.5 - 12.0, 320.75, 320.125),
            1.0_f32,
            1.0_f32,
        ),
        (
            right,
            true,
            Rect::new(
                odd_w_f - 160.25 - 320.75 - 18.0,
                150.5 + 12.0,
                320.75,
                320.125,
            ),
            1.0,
            1.0,
        ),
        (
            left,
            true,
            Rect::new(160.25 - 18.0, 150.5 + 12.0, 320.75, 320.125),
            0.35,
            1.0,
        ),
        (
            left,
            true,
            Rect::new(160.25, 150.5, 320.75, 320.125),
            1.0,
            0.5,
        ),
        (
            left,
            true,
            Rect::new(160.25, 150.5, 320.75, 320.125),
            1.0,
            0.6,
        ),
        (
            left,
            false,
            Rect::new(160.25 + 18.0, 150.5 - 12.0, 320.75, 320.125),
            1.0,
            1.0,
        ),
        (
            left,
            false,
            Rect::new(160.25 - 18.0, 150.5 + 12.0, 320.75, 320.125),
            0.35,
            1.0,
        ),
    ] {
        let plate = Rect::new(bounds.x + 12.0, bounds.y + 8.0, bounds.width, bounds.height);
        let single_rgba = ring_scene(
            odd,
            flip,
            animated,
            rgba_artwork.clone(),
            bounds,
            plate,
            weight,
            art_opacity,
        );
        let single_opaque = ring_scene(
            odd,
            flip,
            animated,
            opaque_artwork.clone(),
            bounds,
            plate,
            weight,
            art_opacity,
        );
        let half_opaque = ring_scene(
            odd,
            flip,
            animated,
            opaque_artwork.clone(),
            bounds,
            plate,
            weight * 0.5,
            art_opacity,
        );
        // Fractional opacity mixes two identical background colors on the
        // fullscreen path, which can round differently from a direct sample
        // in the ring. Binary opacity weights preserve exact parity.
        let expected = || {
            if art_opacity == 0.6 {
                ExpectedPixels::SavedReferenceWithin(1)
            } else {
                ExpectedPixels::SavedReference
            }
        };
        let zero_slot = Graphic::default();
        cases.push_back(GradientCase {
            scene: Scene {
                graphics: vec![half_opaque.clone(), half_opaque.clone(), zero_slot],
                sprites: vec![],
            },
            expected: ExpectedPixels::SaveReference,
            viewport: odd,
        });
        cases.push_back(GradientCase {
            scene: Scene {
                graphics: vec![half_opaque.clone(), half_opaque],
                sprites: vec![],
            },
            expected: expected(),
            viewport: odd,
        });
        cases.push_back(GradientCase {
            scene: Scene {
                graphics: vec![single_rgba],
                sprites: vec![],
            },
            expected: expected(),
            viewport: odd,
        });
        cases.push_back(GradientCase {
            scene: Scene {
                graphics: vec![single_opaque],
                sprites: vec![],
            },
            expected: expected(),
            viewport: odd,
        });
    }

    // 2-slot ring-decomposed parity vs monolithic 3-slot (0 LSB exact):
    // same-geometry opaque RGB & RGBA crossfades, mismatched overlapping
    // geometry, Layout Flip reveal (slot 0 no-art + slot 1 opaque art),
    // mixed static+animated, static+static, ArtworkLeft & ArtworkRight,
    // across both odd 1291x733 and 1920x1080 viewports.
    let push_pair_parity = |cases: &mut VecDeque<GradientCase<'a>>,
                            viewport: Viewport,
                            slot0: Graphic<'a>,
                            slot1: Graphic<'a>| {
        cases.push_back(GradientCase {
            scene: Scene {
                graphics: vec![slot0.clone(), slot1.clone(), Graphic::default()],
                sprites: vec![],
            },
            expected: ExpectedPixels::SaveReference,
            viewport,
        });
        cases.push_back(GradientCase {
            scene: Scene {
                graphics: vec![slot0, slot1],
                sprites: vec![],
            },
            expected: ExpectedPixels::SavedReference,
            viewport,
        });
    };
    let make_pair_slot = |viewport: Viewport,
                          flip: LayoutFlip,
                          currents_kind: Option<bool>,
                          static_lookup: Option<(&Texture<'a>, [u32; 3])>,
                          artwork: Option<Texture<'a>>,
                          bounds: Rect,
                          plate_bounds: Rect,
                          weight: f32,
                          artwork_opacity: f32| {
        let mut frame = match currents_kind {
            Some(true) => {
                currents_graphic_at(viewport, &bright, bright_palette, balanced, flip, 0, 1.0)
            }
            Some(false) => {
                currents_graphic_at(viewport, &vivid, vivid_palette, balanced, flip, 5000, 1.0)
            }
            None => {
                let mut g = Graphic {
                    geometry: GraphicGeometry {
                        background: Color::new(bright_palette.background, 1.0),
                        weight: 1.0,
                        ..GraphicGeometry::default()
                    },
                    ..Graphic::default()
                };
                if let Some((grad, steps)) = static_lookup {
                    g.gradient = Some(grad.clone());
                    g.noise = Some(noise.clone());
                    g.geometry.origin = steps[0];
                    g.geometry.step_x = steps[1];
                    g.geometry.step_y = steps[2];
                }
                g
            }
        };
        frame.artwork = artwork;
        frame.geometry.artwork_bounds = bounds;
        frame.geometry.border = Color::new(vivid_palette.primary_text, 0.2);
        frame.geometry.border_width = 2.0;
        frame.geometry.plate_bounds = plate_bounds;
        frame.geometry.plate = Color::new(vivid_palette.accent, 1.0);
        frame.geometry.shadow_radius = 28.0;
        frame.geometry.shadow_y = 6.0;
        frame.geometry.shadow_alpha = 0.38;
        frame.geometry.weight = weight;
        frame.geometry.artwork_opacity = artwork_opacity;
        frame
    };

    let hd = UPSCALED_HD_VIEWPORT;
    let hd_lookup = NowPlayingGradientLookup::new(bright_palette, hd);
    let hd_gradient = uploader.lookup(&hd_lookup.colors).unwrap();
    for (vp, grad_tex) in [(odd, &odd_gradient), (hd, &hd_gradient)] {
        let vp_w = vp.width_px as f32;
        let left_bounds = Rect::new(160.25, 150.5, 320.75, 320.125);
        let left_plate = Rect::new(
            left_bounds.x + 12.0,
            left_bounds.y + 8.0,
            left_bounds.width,
            left_bounds.height,
        );
        let right_bounds = Rect::new(vp_w - 160.25 - 320.75, 150.5, 320.75, 320.125);
        let right_plate = Rect::new(
            right_bounds.x + 12.0,
            right_bounds.y + 8.0,
            right_bounds.width,
            right_bounds.height,
        );
        let compact_bounds = Rect::new(190.5, 180.25, 250.5, 250.5);
        let compact_plate = Rect::new(
            compact_bounds.x + 10.0,
            compact_bounds.y + 6.0,
            compact_bounds.width,
            compact_bounds.height,
        );
        let left_steps = NowPlayingGradientLookup::position_steps(vp, left);
        let right_steps = NowPlayingGradientLookup::position_steps(vp, right);

        // 1. Same-geometry 2-slot animated crossfade: opaque RGB (ArtworkLeft & ArtworkRight).
        for (flip, b, p) in [
            (left, left_bounds, left_plate),
            (right, right_bounds, right_plate),
        ] {
            let s0 = make_pair_slot(
                vp,
                flip,
                Some(true),
                None,
                Some(opaque_artwork.clone()),
                b,
                p,
                0.37,
                1.0,
            );
            let s1 = make_pair_slot(
                vp,
                flip,
                Some(false),
                None,
                Some(sym_opaque.clone()),
                b,
                p,
                0.63,
                1.0,
            );
            push_pair_parity(cases, vp, s0, s1);
        }
        // 2. Same-geometry 2-slot animated crossfade: RGBA artwork (no inner box).
        let s0_rgba = make_pair_slot(
            vp,
            left,
            Some(true),
            None,
            Some(rgba_artwork.clone()),
            left_bounds,
            left_plate,
            0.41,
            1.0,
        );
        let s1_rgba = make_pair_slot(
            vp,
            left,
            Some(false),
            None,
            Some(opaque_artwork.clone()),
            left_bounds,
            left_plate,
            0.59,
            1.0,
        );
        push_pair_parity(cases, vp, s0_rgba, s1_rgba);

        // 3. Layout Flip reveal: slot 0 cleared artwork (ArtworkLeft) + slot 1 opaque RGB (ArtworkRight).
        let mut flip_s0 = make_pair_slot(
            vp,
            left,
            Some(true),
            None,
            Some(opaque_artwork.clone()),
            left_bounds,
            left_plate,
            0.43,
            1.0,
        );
        flip_s0.clear_artwork();
        let flip_s1 = make_pair_slot(
            vp,
            right,
            Some(false),
            None,
            Some(opaque_artwork.clone()),
            right_bounds,
            right_plate,
            0.57,
            1.0,
        );
        push_pair_parity(cases, vp, flip_s0, flip_s1);

        // 4. Mismatched overlapping geometry (e.g. Lyrics Layout + track change).
        let mis_s0 = make_pair_slot(
            vp,
            left,
            Some(true),
            None,
            Some(opaque_artwork.clone()),
            left_bounds,
            left_plate,
            0.45,
            1.0,
        );
        let mis_s1 = make_pair_slot(
            vp,
            left,
            Some(false),
            None,
            Some(sym_opaque.clone()),
            compact_bounds,
            compact_plate,
            0.55,
            1.0,
        );
        push_pair_parity(cases, vp, mis_s0, mis_s1);

        // 5. Mixed static + animated 2-slot (both same-geometry opaque art & no-art reveal).
        let mix_s0 = make_pair_slot(
            vp,
            left,
            None,
            Some((grad_tex, left_steps)),
            Some(opaque_artwork.clone()),
            left_bounds,
            left_plate,
            0.37,
            1.0,
        );
        let mix_s1 = make_pair_slot(
            vp,
            left,
            Some(false),
            None,
            Some(sym_opaque.clone()),
            left_bounds,
            left_plate,
            0.63,
            1.0,
        );
        push_pair_parity(cases, vp, mix_s0, mix_s1);

        let mut mix_noart_s0 = make_pair_slot(
            vp,
            right,
            None,
            Some((grad_tex, right_steps)),
            None,
            Rect::default(),
            Rect::default(),
            0.35,
            0.0,
        );
        mix_noart_s0.clear_artwork();
        let mix_noart_s1 = make_pair_slot(
            vp,
            right,
            Some(false),
            None,
            Some(opaque_artwork.clone()),
            right_bounds,
            right_plate,
            0.65,
            1.0,
        );
        push_pair_parity(cases, vp, mix_noart_s0, mix_noart_s1);

        // 6. Static + static 2-slot crossfade.
        let stat_s0 = make_pair_slot(
            vp,
            left,
            None,
            Some((grad_tex, left_steps)),
            Some(opaque_artwork.clone()),
            left_bounds,
            left_plate,
            0.48,
            1.0,
        );
        let stat_s1 = make_pair_slot(
            vp,
            right,
            None,
            Some((grad_tex, right_steps)),
            Some(sym_opaque.clone()),
            right_bounds,
            right_plate,
            0.52,
            1.0,
        );
        push_pair_parity(cases, vp, stat_s0, stat_s1);
    }

    // Mirrored ArtworkLeft vs ArtworkRight with opaque RGB artwork present at odd 1291x733.
    let mirror_left_bounds = Rect::new(160.25, 150.5, 320.5, 320.25);
    let mirror_right_bounds = Rect::new(
        odd_w_f - mirror_left_bounds.x - mirror_left_bounds.width,
        mirror_left_bounds.y,
        mirror_left_bounds.width,
        mirror_left_bounds.height,
    );
    let mirror_left_plate = Rect::new(
        mirror_left_bounds.x + 12.0,
        mirror_left_bounds.y + 8.0,
        mirror_left_bounds.width,
        mirror_left_bounds.height,
    );
    let mirror_right_plate = Rect::new(
        odd_w_f - mirror_left_plate.x - mirror_left_plate.width,
        mirror_left_plate.y,
        mirror_left_plate.width,
        mirror_left_plate.height,
    );
    capture_at(
        cases,
        odd,
        "up1291 ring art left",
        vec![ring_scene(
            odd,
            left,
            true,
            sym_opaque.clone(),
            mirror_left_bounds,
            mirror_left_plate,
            1.0,
            1.0,
        )],
        vec![],
    );
    capture_at(
        cases,
        odd,
        "up1291 ring art right",
        vec![ring_scene(
            odd,
            right,
            true,
            sym_opaque,
            mirror_right_bounds,
            mirror_right_plate,
            1.0,
            1.0,
        )],
        vec![],
    );

    // Upscaled 1920x1080 captures (also exercises viewport resize invalidation).
    let hd_bounds = Rect::new(220.25, 180.5, 520.75, 520.25);
    let hd_plate = Rect::new(
        hd_bounds.x + 16.0,
        hd_bounds.y + 10.0,
        hd_bounds.width,
        hd_bounds.height,
    );
    let hd_half = ring_scene(
        hd,
        left,
        true,
        opaque_artwork.clone(),
        hd_bounds,
        hd_plate,
        0.5,
        1.0,
    );
    let hd_single = ring_scene(
        hd,
        left,
        true,
        opaque_artwork.clone(),
        hd_bounds,
        hd_plate,
        1.0,
        1.0,
    );
    cases.push_back(GradientCase {
        scene: Scene {
            graphics: vec![hd_half.clone(), hd_half.clone(), Graphic::default()],
            sprites: vec![],
        },
        expected: ExpectedPixels::SaveReference,
        viewport: hd,
    });
    cases.push_back(GradientCase {
        scene: Scene {
            graphics: vec![hd_half.clone(), hd_half],
            sprites: vec![],
        },
        expected: ExpectedPixels::SavedReference,
        viewport: hd,
    });
    cases.push_back(GradientCase {
        scene: Scene {
            graphics: vec![hd_single],
            sprites: vec![],
        },
        expected: ExpectedPixels::SavedReference,
        viewport: hd,
    });
    // Return to 1291x733 after resize and static toggle to confirm clean cache
    // invalidation and determinism.
    capture_at(
        cases,
        odd,
        "up1291 start repeat",
        vec![odd_bright(0)],
        vec![],
    );

    // Empty-graphics clear check: bright Pigment Currents frame immediately
    // followed by graphics: vec![] with a small sprite must leave every pixel
    // outside the sprite solid black [0, 0, 0, 255].
    let empty_sprite = Sprite {
        geometry: SpriteGeometry {
            bounds: Rect::new(40.0, 40.0, 60.0, 40.0),
            clip: Rect::viewport(odd),
            color: Color::new(
                Rgb {
                    red: 200,
                    green: 120,
                    blue: 80,
                },
                1.0,
            ),
            ..SpriteGeometry::default()
        },
        ..Sprite::default()
    };
    capture_at(
        cases,
        odd,
        "up1291 empty after bright",
        vec![],
        vec![empty_sprite],
    );

    [
        bright_palette,
        vivid_palette,
        pastel_palette,
        dark_palette,
        dark_balanced_palette,
    ]
}

fn captured_pixels<'a>(captures: &'a Captures, name: &str) -> &'a [[u8; 4]] {
    captures[name].as_chunks::<4>().0
}

fn check_pastel_lyric_rail(captures: &Captures, palette: PresentationPalette) {
    let (_, lyrics) = currents_layouts();
    let start = lyrics.information.left_viewport_x_px as usize;
    let end = start + lyrics.lyric_width_px as usize;
    let frame = captured_pixels(captures, "pastel pink");
    let mut pink_chroma = 0.0;
    let (rows, _) = frame.as_chunks::<{ CURRENTS_VIEWPORT.width_px as usize }>();
    for row in rows {
        for &pixel in &row[start..end] {
            let bg = pixel_rgb(pixel);
            assert!(bg.relative_luminance() > palette.secondary_text.relative_luminance());
            assert!(bg.contrast_ratio(palette.primary_text) >= 7.0);
            assert!(bg.contrast_ratio(palette.secondary_text) >= 3.5);
            pink_chroma += bg.oklab().a;
        }
    }
    pink_chroma /= ((end - start) * CURRENTS_VIEWPORT.height_px as usize) as f64;
    assert!(
        pink_chroma >= 0.042,
        "The Lyric Reel should retain the cover's pink pigment, mean OKLab a = {pink_chroma:.4}"
    );
}

fn check_lyric_gap_smoothness(captures: &Captures) {
    let (_, lyrics) = currents_layouts();
    let edge = (lyrics.artwork_left_viewport_x_px + lyrics.artwork_field_width_px) as usize;
    let rail = lyrics.information.left_viewport_x_px as usize;
    let span = (rail - edge) / 4;
    let height = f64::from(CURRENTS_VIEWPORT.height_px);
    for name in ["pastel pink", "vivid start", "dark Balanced"] {
        let frame = captured_pixels(captures, name);
        let (rows, _) = frame.as_chunks::<{ CURRENTS_VIEWPORT.width_px as usize }>();
        for x in edge..rail - span {
            let (mut lightness_delta, mut chroma_delta) = (0.0, 0.0);
            for row in rows {
                let a = pixel_rgb(row[x]).oklab();
                let b = pixel_rgb(row[x + span]).oklab();
                lightness_delta += (a.lightness - b.lightness).abs();
                chroma_delta += (a.a - b.a).hypot(a.b - b.b);
            }
            let lightness_step = lightness_delta / height;
            let chroma_step = chroma_delta / height;
            assert!(
                lightness_step < 0.012 && chroma_step < 0.009,
                "{name}: abrupt step at x={x} in the column gap (OKLab L {lightness_step:.4}, chroma {chroma_step:.4})"
            );
        }
    }
}

fn check_currents_motion_and_polarity(captures: &Captures) {
    let pixels = |name| captured_pixels(captures, name);
    let (start, next, later) = (pixels("start"), pixels("next"), pixels("later"));
    assert_eq!(captures["start"], captures["repeat"]);
    let channel_step =
        |a: &[u8; 4], b: &[u8; 4]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    let changed = start
        .iter()
        .zip(later)
        .filter(|(a, b)| channel_step(a, b) >= 5)
        .count();
    assert!(
        changed > start.len() / 10,
        "Only {changed} pixels visibly moved"
    );
    assert!(
        start.iter().zip(next).all(|(a, b)| channel_step(a, b) <= 3),
        "Background changed abruptly within one frame"
    );

    let viewport = CURRENTS_VIEWPORT;
    let width = viewport.width_px as usize;
    let height = viewport.height_px as usize;
    let vivid = pixels("vivid start");
    let mirrored = pixels("vivid mirrored");
    for (left, right) in vivid.chunks_exact(width).zip(mirrored.chunks_exact(width)) {
        assert!(
            left.iter().eq(right.iter().rev()),
            "ArtworkRight must mirror all background pixels"
        );
    }

    for frame in [start, later, vivid, pixels("OLED dark")] {
        for y in 0..height - 1 {
            for x in 0..width - 1 {
                let i = y * width + x;
                for neighbor in [&frame[i + 1], &frame[i + width]] {
                    assert!(
                        channel_step(&frame[i], neighbor) <= 5,
                        "Harsh background step at ({x}, {y})"
                    );
                }
            }
        }
    }

    let luminance = |p| pixel_rgb(p).relative_luminance();
    assert!(
        start.iter().all(|&p| luminance(p) > 0.30),
        "Bright cover should stay light in Balanced mode"
    );
    let oled = pixels("OLED dark");
    assert!(
        oled.iter().all(|&p| luminance(p) < 0.042),
        "OLED Protection must cap relative luminance"
    );
    assert!(
        oled.iter().any(|&p| luminance(p) > 0.015),
        "OLED-dark currents should remain visible"
    );
    let mut longest_dark_run = 0usize;
    for row in oled.chunks_exact(width).skip(height / 4).take(height / 2) {
        let mut run = 1usize;
        for pair in row.windows(2) {
            if pair[0] == pair[1] {
                run += 1;
                longest_dark_run = longest_dark_run.max(run);
            } else {
                run = 1;
            }
        }
    }
    assert!(
        longest_dark_run <= 24,
        "Dithering must break up coherent quantization bands on dark fields; longest identical run was {longest_dark_run}px"
    );

    let settled = pixels("bright settled");
    let lit_pixels = start
        .iter()
        .zip(settled)
        .filter(|(live, rest)| luminance(**live) > luminance(**rest) + 0.004)
        .count();
    assert!(
        lit_pixels > width * height / 10,
        "Settling should ease the overlap glow, visibly changed {lit_pixels} pixels"
    );
}

fn check_lyric_rail_and_foreground(captures: &Captures, palette: PresentationPalette) {
    let pixels = |name| captured_pixels(captures, name);
    let vivid = pixels("vivid start");
    let width = CURRENTS_VIEWPORT.width_px as usize;
    let height = CURRENTS_VIEWPORT.height_px as usize;
    let (ordinary, lyrics) = currents_layouts();
    let rail_start = lyrics.information.left_viewport_x_px as usize;
    let rail_end = rail_start + lyrics.lyric_width_px as usize;
    let motion = pixels("vivid motion");
    let change = |range: Range<usize>| {
        let mut lightness = 0.0;
        let mut chroma = 0.0;
        for y in 0..height {
            for x in range.clone() {
                let i = y * width + x;
                let a = pixel_rgb(vivid[i]).oklab();
                let b = pixel_rgb(motion[i]).oklab();
                lightness += (a.lightness - b.lightness).abs();
                chroma += (a.a - b.a).hypot(a.b - b.b);
            }
        }
        let count = (range.len() * height) as f64;
        (lightness / count, chroma / count)
    };
    let third = (rail_end - rail_start) / 3;
    for range in [
        rail_start..rail_start + third,
        rail_start + third..rail_end - third,
        rail_end - third..rail_end,
    ] {
        let (rail_lightness, rail_chroma) = change(range.clone());
        assert!(
            rail_lightness < 0.006 && (0.02..0.09).contains(&rail_chroma),
            "Expected gentle lightness motion with visible chroma motion at {range:?}: ΔL {rail_lightness:.4}, Δab {rail_chroma:.4}"
        );
    }
    for frame in [vivid, motion, pixels("vivid later")] {
        for row in frame.chunks_exact(width) {
            assert!(
                row[rail_start..rail_end].iter().all(|p| {
                    let background = pixel_rgb(*p);
                    background.contrast_ratio(palette.primary_text) >= 7.0
                        && background.contrast_ratio(palette.secondary_text) >= 3.5
                }),
                "The full Lyric Reel rail must preserve cue contrast"
            );
        }
    }

    for (name, layout) in [("ordinary layout", ordinary), ("lyrics layout", lyrics)] {
        let frame = pixels(name);
        for y in 0..48 {
            let rail = y * width + rail_start..y * width + rail_end;
            assert_eq!(
                frame[rail.clone()],
                vivid[rail],
                "Lyrics Layout changed the background"
            );
        }
        let at = |x, y| frame[y * width + x];
        let artwork_x = layout.artwork_left_viewport_x_px as usize;
        let artwork_width = layout.artwork_field_width_px as usize;
        let y = height / 2;
        assert_eq!(at(artwork_x + 10, y), PIGMENT_TEST_ARTWORK_PIXEL);
        assert_eq!(pixel_rgb(at(artwork_x, y)), palette.primary_text);
        assert_eq!(
            pixel_rgb(at(layout.information.left_viewport_x_px as usize + 10, 80)),
            palette.primary_text
        );
        assert_eq!(
            pixel_rgb(at(artwork_x + artwork_width + 6, y)),
            palette.accent
        );
        assert_ne!(at(artwork_x - 4, y), vivid[y * width + artwork_x - 4]);
    }
}

fn check_currents_blends(captures: &Captures, bright_palette: PresentationPalette) {
    let pixels = |name| captured_pixels(captures, name);
    let start = pixels("start");
    let vivid = pixels("vivid start");
    let oled = pixels("OLED dark");
    assert_eq!(
        captures["static"],
        NowPlayingGradient::new(bright_palette, CURRENTS_VIEWPORT).rgba8()
    );
    for (name, weights) in BLENDS.into_iter().chain([MIXED_BLEND]) {
        let first = if name == MIXED_BLEND.0 {
            pixels("static")
        } else {
            start
        };
        for (i, actual) in pixels(name).iter().enumerate() {
            for (channel, &value) in actual[..3].iter().enumerate() {
                let expected: f32 = [first[i], vivid[i], oled[i]]
                    .iter()
                    .zip(weights)
                    .map(|(p, w)| f32::from(p[channel]) * w)
                    .sum();
                assert!(
                    value.abs_diff(expected.round() as u8) <= 1,
                    "Incorrect blend in {name} at pixel {i}, channel {channel}"
                );
            }
        }
    }
}

fn max_identical_run(pixels: &[[u8; 4]], width: usize, height: usize) -> (usize, usize) {
    let mut max_h = 1usize;
    for row in pixels.chunks_exact(width) {
        let mut run = 1usize;
        for pair in row.windows(2) {
            if pair[0] == pair[1] {
                run += 1;
                max_h = max_h.max(run);
            } else {
                run = 1;
            }
        }
    }
    let mut max_v = 1usize;
    for x in 0..width {
        let mut run = 1usize;
        for y in 1..height {
            if pixels[y * width + x] == pixels[(y - 1) * width + x] {
                run += 1;
                max_v = max_v.max(run);
            } else {
                run = 1;
            }
        }
    }
    (max_h, max_v)
}

fn check_upscaled_rail_contrast(
    viewport: Viewport,
    name: &str,
    left: &[[u8; 4]],
    right: &[[u8; 4]],
    palette: PresentationPalette,
) {
    let width = viewport.width_px as usize;
    let primary_luminance = palette.primary_text.relative_luminance();
    let secondary_luminance = palette.secondary_text.relative_luminance();
    let contrast = |a: f64, b: f64| (a.max(b) + 0.05) / (a.min(b) + 0.05);
    for (flip, frame) in [
        (LayoutFlip::ArtworkLeft, left),
        (LayoutFlip::ArtworkRight, right),
    ] {
        let (_, lyrics) = currents_layouts_at(viewport, flip);
        let start = lyrics.information.left_viewport_x_px as usize;
        let end = start + lyrics.lyric_width_px as usize;
        let mut min_primary = f64::INFINITY;
        let mut min_secondary = f64::INFINITY;
        for (y, row) in frame.chunks_exact(width).enumerate() {
            for (dx, &p) in row[start..end].iter().enumerate() {
                let luminance = pixel_rgb(p).relative_luminance();
                let primary = contrast(luminance, primary_luminance);
                let secondary = contrast(luminance, secondary_luminance);
                min_primary = min_primary.min(primary);
                min_secondary = min_secondary.min(secondary);
                assert!(
                    primary >= 7.0 && secondary >= 3.5,
                    "{name} ({flip:?}): rail contrast at ({}, {y}) primary={primary:.2} secondary={secondary:.2}",
                    start + dx
                );
            }
        }
        println!(
            "{name} ({flip:?}): rail contrast primary >= {min_primary:.2}:1, secondary >= {min_secondary:.2}:1"
        );
    }
}

fn check_upscaled_pigment_currents(
    captures: &Captures,
    [
        bright_palette,
        vivid_palette,
        pastel_palette,
        dark_palette,
        dark_balanced_palette,
    ]: [PresentationPalette; 5],
) {
    let pixels = |name| captured_pixels(captures, name);
    let channel_step =
        |a: &[u8; 4], b: &[u8; 4]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    let luminance = |p: [u8; 4]| pixel_rgb(p).relative_luminance();

    let check_viewport_invariants = |viewport: Viewport,
                                     frames: [(&'static str, &'static str, PresentationPalette);
                                         4]| {
        let width = viewport.width_px as usize;
        let height = viewport.height_px as usize;
        let label = format!("{width}x{height}");
        let oled = pixels(frames[0].0);

        // darkPaletteOnly OLED luminance bounds (< 0.042 everywhere, > 0.015 visible).
        let mut max_lum = 0.0_f64;
        let mut min_lum = 1.0_f64;
        for &p in oled {
            let l = luminance(p);
            max_lum = max_lum.max(l);
            min_lum = min_lum.min(l);
        }
        assert!(
            max_lum < 0.042,
            "{label}: OLED darkPaletteOnly luminance {max_lum:.6} exceeded 0.042"
        );
        assert!(
            max_lum > 0.015,
            "{label}: OLED darkPaletteOnly max luminance {max_lum:.6} fell below 0.015"
        );

        // Full-height horizontal and vertical longest dark run <= 24 (including edges).
        let (max_h, max_v) = max_identical_run(oled, width, height);
        assert!(
            max_h <= 24 && max_v <= 24,
            "{label}: OLED dark runs exceeded 24px (H={max_h}, V={max_v})"
        );

        // Clean border/edge clamping and full-frame neighbor smoothness <= 5 LSB.
        let mut max_neighbor_step = 0u8;
        for (left_name, right_name, palette) in frames {
            let left = pixels(left_name);
            let right = pixels(right_name);
            for (y, (l_row, r_row)) in left
                .chunks_exact(width)
                .zip(right.chunks_exact(width))
                .enumerate()
            {
                assert!(
                    l_row.iter().eq(r_row.iter().rev()),
                    "{label} {left_name}: ArtworkRight must mirror ArtworkLeft bit-exactly on row {y}"
                );
            }

            // Exact mirroring also verifies neighbor smoothness for ArtworkRight.
            let frame = left;
            let mut max_frame_step = 0u8;
            for y in 0..height {
                for x in 0..width {
                    let i = y * width + x;
                    if x + 1 < width {
                        let step = channel_step(&frame[i], &frame[i + 1]);
                        max_frame_step = max_frame_step.max(step);
                        assert!(
                            step <= 5,
                            "{label} {left_name}: horizontal step {step} > 5 at ({x}, {y})"
                        );
                    }
                    if y + 1 < height {
                        let step = channel_step(&frame[i], &frame[i + width]);
                        max_frame_step = max_frame_step.max(step);
                        assert!(
                            step <= 5,
                            "{label} {left_name}: vertical step {step} > 5 at ({x}, {y})"
                        );
                    }
                }
            }
            max_neighbor_step = max_neighbor_step.max(max_frame_step);
            println!("{label} {left_name}: max_neighbor_step={max_frame_step}LSB");
            check_upscaled_rail_contrast(viewport, left_name, left, right, palette);
        }

        println!(
            "upscaled {label}: mirror=0LSB, dark_lum=[{min_lum:.5}, {max_lum:.5}], dark_run=(H={max_h}, V={max_v}), max_neighbor_step={max_neighbor_step}LSB"
        );
    };

    let reel_palettes = [
        dark_palette,
        vivid_palette,
        pastel_palette,
        dark_balanced_palette,
    ];
    for (viewport, names) in UPSCALED_REEL_CASES {
        let frames = std::array::from_fn(|index| {
            let (left, right) = names[index];
            (left, right, reel_palettes[index])
        });
        check_viewport_invariants(viewport, frames);
    }

    // Monochrome dark cover full-height H/V dithering check at 1291x733.
    let odd_w = UPSCALED_ODD_VIEWPORT.width_px as usize;
    let odd_h = UPSCALED_ODD_VIEWPORT.height_px as usize;
    let mono = pixels("up1291 mono dark");
    let mono_max_lum = mono.iter().map(|&p| luminance(p)).fold(0.0_f64, f64::max);
    let (mono_h, mono_v) = max_identical_run(mono, odd_w, odd_h);
    assert!(
        mono_max_lum < 0.042,
        "1291x733 mono dark luminance {mono_max_lum:.6} exceeded 0.042"
    );
    assert!(
        mono_h <= 24 && mono_v <= 24,
        "1291x733 mono dark runs exceeded 24px (H={mono_h}, V={mono_v})"
    );
    println!(
        "upscaled 1291x733 mono dark: max_lum={mono_max_lum:.5}, dark_run=(H={mono_h}, V={mono_v})"
    );

    // Temporal smoothness (16 ms <= 3 LSB) and cache invalidation across time,
    // live, static toggle, and viewport resize at 1291x733.
    let start = pixels("up1291 start");
    let next = pixels("up1291 next");
    let later = pixels("up1291 later");
    let max_16ms_step = start
        .iter()
        .zip(next)
        .map(|(a, b)| channel_step(a, b))
        .max()
        .unwrap();
    assert!(
        max_16ms_step <= 3,
        "1291x733 16ms step {max_16ms_step} exceeded 3 LSB"
    );
    let moved = start
        .iter()
        .zip(later)
        .filter(|(a, b)| channel_step(a, b) >= 5)
        .count();
    assert!(
        moved > start.len() / 10,
        "1291x733 time change only moved {moved} pixels (stale cache?)"
    );
    assert_eq!(
        captures["up1291 start"], captures["up1291 start repeat"],
        "1291x733 frame after static toggle and resize must match start bit-exactly"
    );
    assert_eq!(
        captures["up1291 static"],
        NowPlayingGradient::new(bright_palette, UPSCALED_ODD_VIEWPORT).rgba8(),
        "1291x733 static fallback after animated frame must match bit-exactly"
    );

    // Live -> settled (cache invalidation on live) & settled -> dimmed (weight scaling).
    let bright_settled = pixels("up1291 bright settled");
    let lit = later
        .iter()
        .zip(bright_settled)
        .filter(|(live, rest)| luminance(**live) > luminance(**rest) + 0.004)
        .count();
    assert!(
        lit > later.len() / 20,
        "1291x733 live->settled glow difference only hit {lit} pixels (stale cache?)"
    );
    let bright_dimmed = pixels("up1291 bright dimmed");
    for (i, (dimmed, settled)) in bright_dimmed.iter().zip(bright_settled).enumerate() {
        for c in 0..3 {
            let expected = (f32::from(settled[c]) * 0.35).round() as u8;
            assert!(
                dimmed[c].abs_diff(expected) <= 1,
                "1291x733 dimmed pixel {i} channel {c}: got {}, expected {expected}",
                dimmed[c]
            );
        }
    }

    // Canonical FBO deduplication blends: (vivid_left @ 0.31) + (vivid_right @ 0.69)
    // and (vivid_left @ 0.5) + (vivid_left @ 0.5).
    let vivid_left = pixels("up1291 vivid left");
    let vivid_right = pixels("up1291 vivid right");
    for (i, actual) in pixels("up1291 flip blend").iter().enumerate() {
        for c in 0..3 {
            let expected = (f32::from(vivid_left[i][c]) * 0.31
                + f32::from(vivid_right[i][c]) * 0.69)
                .round() as u8;
            assert!(
                actual[c].abs_diff(expected) <= 1,
                "1291x733 flip blend mismatch at pixel {i} channel {c}: got {}, expected {expected}",
                actual[c]
            );
        }
    }
    for (i, actual) in pixels("up1291 same blend").iter().enumerate() {
        for c in 0..3 {
            assert!(
                actual[c].abs_diff(vivid_left[i][c]) <= 1,
                "1291x733 same-artwork blend mismatch at pixel {i} channel {c}: got {}, expected {}",
                actual[c],
                vivid_left[i][c]
            );
        }
    }

    let multi_batch_solos: Vec<_> = MULTI_BATCH_PIGMENT_SOURCES
        .iter()
        .map(|name| pixels(name))
        .collect();
    for (name, weights) in [
        ("up1291 multi batch 5", &MULTI_BATCH_PIGMENT_WEIGHTS_5[..]),
        ("up1291 multi batch 6", &MULTI_BATCH_PIGMENT_WEIGHTS_6[..]),
    ] {
        for (i, actual) in pixels(name).iter().enumerate() {
            for c in 0..3 {
                let expected: f32 = multi_batch_solos
                    .iter()
                    .zip(weights)
                    .map(|(solo, &w)| f32::from(solo[i][c]) * w)
                    .sum();
                let expected = expected.round() as u8;
                assert!(
                    actual[c].abs_diff(expected) <= 1,
                    "1291x733 {name} mismatch at pixel {i} channel {c}: got {}, expected {expected}",
                    actual[c]
                );
            }
        }
    }

    // Ring-boundary continuity & 0 LSB ArtworkLeft <-> ArtworkRight mirroring
    // with opaque RGB artwork present across odd 1291x733 viewport.
    let ring_left = pixels("up1291 ring art left");
    let ring_right = pixels("up1291 ring art right");
    for (y, (l_row, r_row)) in ring_left
        .chunks_exact(odd_w)
        .zip(ring_right.chunks_exact(odd_w))
        .enumerate()
    {
        if let Some(x) = l_row
            .iter()
            .zip(r_row.iter().rev())
            .position(|(a, b)| a != b)
        {
            panic!(
                "1291x733 ring artwork mirror mismatch at ({x}, {y}): left {:?} vs right {:?}",
                l_row[x],
                r_row[odd_w - 1 - x]
            );
        }
    }
    // Verify zero seams along the outer halo boundary (where backgroundOnly
    // meets the decoration halo ring) on both left and right frames.
    for (label, frame) in [("ring left", ring_left), ("ring right", ring_right)] {
        for y in 0..odd_h {
            for x in 0..odd_w {
                // Outside the artwork + plate + border box (shadow + background only),
                // every adjacent pixel pair must remain smooth (<= 5 LSB), including
                // right across the haloRect boundary.
                let in_solid_decor = (156..498).contains(&x) && (146..485).contains(&y)
                    || (odd_w - 498..odd_w - 156).contains(&x) && (146..485).contains(&y);
                if in_solid_decor {
                    continue;
                }
                let i = y * odd_w + x;
                if x + 1 < odd_w {
                    let next_in = (156..498).contains(&(x + 1)) && (146..485).contains(&y)
                        || (odd_w - 498..odd_w - 156).contains(&(x + 1)) && (146..485).contains(&y);
                    if !next_in {
                        let step = channel_step(&frame[i], &frame[i + 1]);
                        assert!(
                            step <= 5,
                            "{label}: halo-boundary seam (horizontal step {step}) at ({x}, {y})"
                        );
                    }
                }
                if y + 1 < odd_h {
                    let next_in = (156..498).contains(&x) && (146..485).contains(&(y + 1))
                        || (odd_w - 498..odd_w - 156).contains(&x) && (146..485).contains(&(y + 1));
                    if !next_in {
                        let step = channel_step(&frame[i], &frame[i + odd_w]);
                        assert!(
                            step <= 5,
                            "{label}: halo-boundary seam (vertical step {step}) at ({x}, {y})"
                        );
                    }
                }
            }
        }
    }

    // Empty-graphics clear check after bright Pigment Currents frame.
    let empty_after_bright = pixels("up1291 empty after bright");
    let mut non_black_sprite_pixels = 0usize;
    for y in 0..odd_h {
        for x in 0..odd_w {
            let p = empty_after_bright[y * odd_w + x];
            let inside_sprite = (38..102).contains(&x) && (38..82).contains(&y);
            if inside_sprite {
                if p != [0, 0, 0, 255] {
                    non_black_sprite_pixels += 1;
                }
            } else {
                assert_eq!(
                    p,
                    [0, 0, 0, 255],
                    "Expected cleared black background outside sprite at ({x}, {y}), got {p:?}"
                );
            }
        }
    }
    assert!(
        non_black_sprite_pixels > 0,
        "Empty-graphics sprite should still render inside its bounds"
    );
    println!(
        "upscaled 1291x733 cache/dedup/clear: max_16ms_step={max_16ms_step}LSB, moved={moved}, glow_lit={lit}, flip_blend<=1LSB, same_blend<=1LSB, empty_clear=OK"
    );
}

fn pixel_rgb([red, green, blue, _]: [u8; 4]) -> Rgb {
    Rgb { red, green, blue }
}

fn main() {
    let window = Window::new(Viewport::new(1280, 720), false).unwrap();
    let uploader = window.uploader();
    let noise = uploader.noise(NowPlayingGradientLookup::noise()).unwrap();
    let dark = PresentationPalette::fallback();
    let mut light = dark;
    light.background = roonscape_renderer::Rgb {
        red: 221,
        green: 232,
        blue: 208,
    };
    light.artwork_field = roonscape_renderer::Rgb {
        red: 240,
        green: 188,
        blue: 142,
    };
    light.metadata_field = roonscape_renderer::Rgb {
        red: 189,
        green: 203,
        blue: 242,
    };
    let mut extremes = dark;
    extremes.background = roonscape_renderer::Rgb {
        red: 0,
        green: 255,
        blue: 255,
    };
    extremes.artwork_field = roonscape_renderer::Rgb {
        red: 0,
        green: 0,
        blue: 0,
    };
    extremes.metadata_field = roonscape_renderer::Rgb {
        red: 255,
        green: 255,
        blue: 0,
    };
    let mut cases = std::collections::VecDeque::new();
    for viewport in [
        Viewport::new(1280, 720),
        Viewport::new(1291, 733),
        Viewport::new(3840, 2160),
    ] {
        for palette in [dark, light, extremes] {
            let lookup = NowPlayingGradientLookup::new(palette, viewport);
            let gradient = uploader.lookup(&lookup.colors).unwrap();
            let scene = Scene {
                graphics: vec![Graphic {
                    gradient: Some(gradient),
                    noise: Some(noise.clone()),
                    artwork: None,
                    pigment_currents: None,
                    geometry: GraphicGeometry {
                        background: Color::new(palette.background, 1.0),
                        quiet: Color::new(palette.artwork_field, 1.0),
                        origin: lookup.origin,
                        step_x: lookup.step_x,
                        step_y: lookup.step_y,
                        weight: 1.0,
                        ..GraphicGeometry::default()
                    },
                }],
                sprites: vec![],
            };
            cases.push_back(GradientCase {
                scene,
                expected: NowPlayingGradient::new(palette, viewport)
                    .into_rgba8()
                    .into(),
                viewport,
            });
        }
    }
    let viewport = Viewport::new(1280, 720);
    let rgb = |red, green, blue| roonscape_renderer::Rgb { red, green, blue };
    cases.push_back(GradientCase {
        scene: Scene {
            graphics: vec![Graphic {
                geometry: GraphicGeometry {
                    background: Color::new(rgb(80, 120, 160), 1.0),
                    weight: 0.4,
                    ..GraphicGeometry::default()
                },
                ..Graphic::default()
            }],
            sprites: vec![Sprite {
                geometry: SpriteGeometry {
                    bounds: Rect::viewport(viewport),
                    clip: Rect::viewport(viewport),
                    color: Color::new(rgb(200, 150, 100), 0.5),
                    dimming: 0.6,
                    ..SpriteGeometry::default()
                },
                ..Sprite::default()
            }],
        },
        expected: [56, 54, 52, 255]
            .repeat(viewport.width_px as usize * viewport.height_px as usize)
            .into(),
        viewport,
    });
    // Opaque source rows can require padding even though the GPU samples RGB.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("odd-width.png");
    let source = vec![
        255, 0, 0, 0, 255, 0, 0, 0, 255, 91, 92, 93, 255, 255, 0, 0, 255, 255, 255, 0, 255, 94, 95,
        96,
    ];
    let pixbuf = gdk_pixbuf::Pixbuf::from_mut_slice(
        source.clone(),
        gdk_pixbuf::Colorspace::Rgb,
        false,
        8,
        3,
        2,
        12,
    );
    pixbuf.savev(&path, "png", &[]).unwrap();
    let decoded = qt_window::DecodedImage::open(&path)
        .unwrap()
        .palette_image()
        .unwrap();
    assert_eq!(decoded.size, Viewport::new(3, 2));
    assert!(!decoded.has_alpha);
    assert_eq!(decoded.stride, 12);
    assert_eq!(&decoded.pixels()[9..12], &[0, 0, 0]);
    let mut expected =
        [0, 0, 0, 255].repeat(viewport.width_px as usize * viewport.height_px as usize);
    for y in 0..2 {
        for x in 0..3 {
            let index = (y * viewport.width_px as usize + x) * 4;
            expected[index..index + 3].copy_from_slice(&source[y * 12 + x * 3..y * 12 + x * 3 + 3]);
        }
    }
    cases.push_back(GradientCase {
        scene: Scene {
            graphics: vec![Graphic {
                geometry: GraphicGeometry {
                    background: Color::new(rgb(0, 0, 0), 1.0),
                    weight: 1.0,
                    ..GraphicGeometry::default()
                },
                ..Graphic::default()
            }],
            sprites: vec![Sprite {
                texture: Some(uploader.image(&decoded).unwrap()),
                geometry: SpriteGeometry {
                    bounds: Rect::new(0.0, 0.0, 3.0, 2.0),
                    uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                    clip: Rect::viewport(viewport),
                    color: Color::new(rgb(255, 255, 255), 1.0),
                    kind: SpriteKind::Image,
                    ..SpriteGeometry::default()
                },
                ..Sprite::default()
            }],
        },
        expected: expected.into(),
        viewport,
    });
    for (weights, expected_pixel) in [
        (vec![0.25, 0.75], [160, 80, 144, 255]),
        (vec![0.25, 0.25, 0.5], [64, 144, 112, 255]),
    ] {
        let colors = [rgb(64, 128, 192), rgb(192, 64, 128), rgb(0, 192, 64)];
        cases.push_back(GradientCase {
            scene: Scene {
                graphics: weights
                    .into_iter()
                    .zip(colors)
                    .map(|(weight, color)| Graphic {
                        geometry: GraphicGeometry {
                            background: Color::new(color, 1.0),
                            weight,
                            ..GraphicGeometry::default()
                        },
                        ..Graphic::default()
                    })
                    .collect(),
                sprites: vec![],
            },
            expected: expected_pixel
                .repeat((viewport.width_px * viewport.height_px) as usize)
                .into(),
            viewport,
        });
    }
    // Palette blends retain every channel before framebuffer conversion.
    // Repeated source textures also exercise reuse when layer order changes.
    let palettes = [dark, light, extremes];
    let gradients: Vec<_> = palettes
        .iter()
        .map(|palette| {
            let lookup = NowPlayingGradientLookup::new(*palette, viewport);
            (uploader.lookup(&lookup.colors).unwrap(), lookup)
        })
        .collect();
    let pixels: Vec<_> = palettes
        .iter()
        .map(|palette| NowPlayingGradient::new(*palette, viewport).into_rgba8())
        .collect();
    for (indices, weights) in [
        (vec![0, 1], vec![0.17_f32, 0.83]),
        (vec![1, 2, 0], vec![0.13_f32, 0.29, 0.58]),
        (vec![2, 1], vec![0.31_f32, 0.69]),
    ] {
        let graphics = indices
            .iter()
            .zip(&weights)
            .map(|(&index, &weight)| {
                let (texture, lookup) = &gradients[index];
                Graphic {
                    gradient: Some(texture.clone()),
                    noise: Some(noise.clone()),
                    geometry: GraphicGeometry {
                        origin: lookup.origin,
                        step_x: lookup.step_x,
                        step_y: lookup.step_y,
                        weight,
                        ..GraphicGeometry::default()
                    },
                    ..Graphic::default()
                }
            })
            .collect();
        let expected: Vec<u8> = (0..(viewport.width_px * viewport.height_px * 4) as usize)
            .map(|channel| {
                if channel % 4 == 3 {
                    return 255;
                }
                let value: f32 = indices
                    .iter()
                    .zip(&weights)
                    .map(|(&index, &weight)| f32::from(pixels[index][channel]) / 255.0 * weight)
                    .sum();
                (value * 255.0).round_ties_even() as u8
            })
            .collect();
        cases.push_back(GradientCase {
            scene: Scene {
                graphics,
                sprites: vec![],
            },
            expected: expected.into(),
            viewport,
        });
    }
    // Reuse one immutable lookup through viewport changes.
    // Neither the texture identity nor its palette alone identifies a raster.
    for (target, coordinates) in [
        (Viewport::new(1291, 733), Viewport::new(1291, 733)),
        (viewport, Viewport::new(1291, 733)),
        (viewport, viewport),
    ] {
        let lookup = NowPlayingGradientLookup::new(dark, coordinates);
        let reference = NowPlayingGradient::new(dark, coordinates).into_rgba8();
        let mut expected = Vec::with_capacity((target.width_px * target.height_px * 4) as usize);
        for y in 0..target.height_px {
            for x in 0..target.width_px {
                let offset = ((y * coordinates.width_px + x) * 4) as usize;
                expected.extend_from_slice(&reference[offset..offset + 4]);
            }
        }
        cases.push_back(GradientCase {
            scene: Scene {
                graphics: vec![Graphic {
                    gradient: Some(gradients[0].0.clone()),
                    noise: Some(noise.clone()),
                    geometry: GraphicGeometry {
                        origin: lookup.origin,
                        step_x: lookup.step_x,
                        step_y: lookup.step_y,
                        weight: 1.0,
                        ..GraphicGeometry::default()
                    },
                    ..Graphic::default()
                }],
                sprites: vec![],
            },
            expected: expected.into(),
            viewport: target,
        });
    }
    // Splitting a layer into exact binary weights must preserve its pixels.
    // Reordering different half-weight layers must also preserve their sum.
    let decorated = |index: usize, bounds: Rect, radius: f32, weight: f32| {
        let palette = palettes[index];
        let (texture, lookup) = &gradients[index];
        Graphic {
            gradient: Some(texture.clone()),
            noise: Some(noise.clone()),
            geometry: GraphicGeometry {
                artwork_bounds: bounds,
                plate_bounds: Rect::new(
                    bounds.x + 12.0,
                    bounds.y + 8.0,
                    bounds.width,
                    bounds.height,
                ),
                background: Color::new(palette.background, 1.0),
                border: Color::new(palette.primary_text, 0.16),
                plate: Color::new(palette.accent, 1.0),
                quiet: Color::new(palette.artwork_field, 1.0),
                muted: Color::new(palette.muted_text, 1.0),
                origin: lookup.origin,
                step_x: lookup.step_x,
                step_y: lookup.step_y,
                border_width: 2.0,
                shadow_radius: radius,
                shadow_y: 6.0,
                shadow_alpha: 0.38,
                weight,
                artwork_opacity: 1.0,
            },
            ..Graphic::default()
        }
    };
    // A shifted composition must match artwork, decorations, and a clipped
    // fading sprite drawn directly at the destination on the same gradient.
    let composition = |x: f32, y: f32| Scene {
        graphics: vec![decorated(
            0,
            Rect::new(160.25 + x, 150.5 + y, 320.75, 320.125),
            28.0,
            1.0,
        )],
        sprites: vec![Sprite {
            geometry: SpriteGeometry {
                bounds: Rect::new(560.0 + x, 220.0 + y, 250.0, 120.0),
                clip: Rect::new(582.0 + x, 232.0 + y, 210.0, 80.0),
                color: Color::new(dark.accent, 1.0),
                fade_top: 18.0,
                fade_top_origin: 241.0 + y,
                fade_bottom: 12.0,
                ..SpriteGeometry::default()
            },
            ..Sprite::default()
        }],
    };
    for (device_scale, offset, logical_x, logical_y) in [
        (1.0, LayoutOffset { x: 18.0, y: -12.0 }, 18.0, -12.0),
        (2.0, LayoutOffset { x: 3.0, y: 2.0 }, 1.5, 1.0),
    ] {
        cases.push_back(GradientCase {
            scene: composition(logical_x, logical_y),
            expected: ExpectedPixels::SaveReference,
            viewport,
        });
        let mut shifted = composition(0.0, 0.0);
        shifted.apply_oled_protection(offset, device_scale, 1.0);
        cases.push_back(GradientCase {
            scene: shifted,
            expected: ExpectedPixels::SavedReference,
            viewport,
        });
    }
    let first_bounds = Rect::new(160.0, 150.0, 320.0, 320.0);
    let second_bounds = Rect::new(600.0, 250.0, 240.0, 240.0);
    for (graphics, expected) in [
        (
            vec![decorated(0, first_bounds, 28.0, 1.0)],
            ExpectedPixels::SaveReference,
        ),
        (
            vec![
                decorated(0, first_bounds, 28.0, 0.5),
                decorated(0, first_bounds, 28.0, 0.5),
            ],
            ExpectedPixels::SavedReference,
        ),
        (
            vec![
                decorated(0, first_bounds, 28.0, 0.5),
                decorated(0, first_bounds, 28.0, 0.25),
                decorated(0, first_bounds, 28.0, 0.25),
            ],
            ExpectedPixels::SavedReference,
        ),
        (
            vec![
                decorated(0, first_bounds, 28.0, 0.5),
                decorated(1, second_bounds, 13.0, 0.5),
            ],
            ExpectedPixels::SaveReference,
        ),
        (
            vec![
                decorated(1, second_bounds, 13.0, 0.5),
                decorated(0, first_bounds, 28.0, 0.5),
            ],
            ExpectedPixels::SavedReference,
        ),
    ] {
        cases.push_back(GradientCase {
            scene: Scene {
                graphics,
                sprites: vec![],
            },
            expected,
            viewport,
        });
    }
    // Equivalent opaque RGB and RGBA uploads must composite identically,
    // including shared geometry, fractional edges, and multiple draw batches.
    let mut opaque_images = Vec::new();
    let mut rgba_images = Vec::new();
    for index in 0..3 {
        let mut pixels = source.clone();
        for row in pixels.as_chunks_mut::<12>().0 {
            for pixel in row[..9].as_chunks_mut::<3>().0 {
                pixel.rotate_left(index);
            }
        }
        let path = directory.path().join(format!("opaque-{index}.png"));
        gdk_pixbuf::Pixbuf::from_mut_slice(
            pixels.clone(),
            gdk_pixbuf::Colorspace::Rgb,
            false,
            8,
            3,
            2,
            12,
        )
        .savev(&path, "png", &[])
        .unwrap();
        let decoded = qt_window::DecodedImage::open(&path)
            .unwrap()
            .palette_image()
            .unwrap();
        opaque_images.push(uploader.image(&decoded).unwrap());
        let rgba: Vec<_> = pixels
            .as_chunks::<12>()
            .0
            .iter()
            .flat_map(|row| row[..9].as_chunks::<3>().0)
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect();
        rgba_images.push(uploader.rgba(3, 2, &rgba).unwrap());
    }
    for (weights, different_geometry) in [
        (vec![1.0], false),
        (vec![0.25, 0.75], false),
        (vec![0.125, 0.25, 0.625], false),
        (vec![0.125, 0.25, 0.625], true),
        (vec![0.125, 0.125, 0.25, 0.5], false),
    ] {
        for (images, expected) in [
            (&rgba_images, ExpectedPixels::SaveReference),
            (&opaque_images, ExpectedPixels::SavedReference),
        ] {
            let graphics = weights
                .iter()
                .enumerate()
                .map(|(index, &weight)| {
                    let bounds = if different_geometry && index == 1 {
                        second_bounds
                    } else {
                        Rect::new(160.25, 150.5, 320.75, 320.125)
                    };
                    let mut graphic = decorated(index % 3, bounds, 28.0, weight);
                    graphic.artwork = Some(images[index % 3].clone());
                    graphic.geometry.shadow_alpha = 0.18 + index as f32 * 0.1;
                    graphic
                })
                .collect();
            cases.push_back(GradientCase {
                scene: Scene {
                    graphics,
                    sprites: vec![],
                },
                expected,
                viewport,
            });
        }
    }
    // Tiled text must sample the same pixels as one texture, including both
    // axes, fractional scaling, filtering gutters, clipping and edge fades.
    for colored in [false, true] {
        let pixels: Vec<u8> = (0..16 * 16)
            .flat_map(|i| {
                let a = ((i * 37) % 256) as u8;
                if colored {
                    [a / 2, a / 3, a / 4, a]
                } else {
                    [a, a, a, a]
                }
            })
            .collect();
        let upload = |pixels: &[u8], width, height| {
            if colored {
                uploader.rgba(width, height, pixels).unwrap()
            } else {
                uploader
                    .mask(
                        width,
                        height,
                        &pixels
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|p| p[3])
                            .collect::<Vec<_>>(),
                    )
                    .unwrap()
            }
        };
        let texture = upload(&pixels, 16, 16);
        let foreground = colored.then(|| uploader.rgba(16, 16, &pixels).unwrap());
        let mut tiles = Vec::new();
        for y in [0, 8] {
            for x in [0, 8] {
                let left = if x == 0 { 0 } else { 7 };
                let top = if y == 0 { 0 } else { 7 };
                let mut region = Vec::new();
                for row in top..top + 9 {
                    region.extend_from_slice(
                        &pixels[(row * 16 + left) * 4..(row * 16 + left + 9) * 4],
                    );
                }
                tiles.push(qt_window::TextTile {
                    texture: upload(&region, 9, 9),
                    foreground: colored.then(|| uploader.rgba(9, 9, &region).unwrap()),
                    bounds: Rect::new(x as f32 / 16.0, y as f32 / 16.0, 0.5, 0.5),
                    uv: Rect::new(
                        (x - left) as f32 / 9.0,
                        (y - top) as f32 / 9.0,
                        8.0 / 9.0,
                        8.0 / 9.0,
                    ),
                });
            }
        }
        for tiled in [false, true] {
            cases.push_back(GradientCase {
                scene: Scene {
                    graphics: vec![],
                    sprites: vec![Sprite {
                        texture: Some(texture.clone()),
                        foreground: foreground.clone(),
                        tiles: tiled.then(|| tiles.clone().into()),
                        geometry: SpriteGeometry {
                            bounds: Rect::new(40.25, 50.5, 512.5, 400.25),
                            uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                            clip: Rect::new(60.0, 70.0, 470.0, 340.0),
                            fade_top: 25.0,
                            fade_bottom: 25.0,
                            color: Color::new(rgb(160, 200, 240), 0.7),
                            kind: if colored {
                                SpriteKind::TextWithForeground
                            } else {
                                SpriteKind::AlphaMask
                            },
                            ..SpriteGeometry::default()
                        },
                        ..Sprite::default()
                    }],
                },
                viewport,
                expected: if tiled {
                    ExpectedPixels::SavedReferenceWithin(1)
                } else {
                    ExpectedPixels::SaveReference
                },
            });
        }
    }
    // Compare the actual tiled Pango raster with its separately shaped word
    // drawings. Translation puts internal tile boundaries inside the viewport.
    use gtk::pango::prelude::*;
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    roonscape_renderer::register_packaged_fallback_fonts(repository).unwrap();
    let families = pangocairo::FontMap::new()
        .list_families()
        .into_iter()
        .map(|family| family.name().to_string())
        .collect();
    let typography = roonscape_renderer::select_capture_typography(
        &families,
        roonscape_renderer::NowPlayingTitleFace::Fallback,
    )
    .unwrap();
    let text = text_preparation::TextPreparation::new(typography, uploader, 1.0);
    let layout = text.layout(
        &"Wide words with round glyphs ".repeat(12),
        text_preparation::Face::Title,
        64,
        0,
    );
    let raster = text.rasterize(&layout, 1.0).unwrap();
    let clip = Rect::new(40.0, 20.0, 1100.0, 120.0);
    let tint = Color::new(rgb(180, 220, 240), 0.8);
    let whole = raster.sprite(-3500.0, 30.0, tint, clip);
    assert!(whole.tiles.is_some());
    let words = text
        .words(&layout, false)
        .unwrap()
        .iter()
        .map(|word| word.text.sprite(-3500.0, 30.0, tint, clip))
        .collect();
    for (sprites, expected) in [
        (words, ExpectedPixels::SaveReference),
        (vec![whole], ExpectedPixels::SavedReferenceWithin(1)),
    ] {
        cases.push_back(GradientCase {
            scene: Scene {
                graphics: vec![],
                sprites,
            },
            expected,
            viewport,
        });
    }
    let palettes @ [bright_palette, vivid_palette, pastel_palette, ..] = add_pigment_currents_cases(
        &mut cases,
        uploader,
        &noise,
        &opaque_images[0],
        &rgba_images[0],
    );
    let case_count = cases.len();
    let mut check = GradientCheck {
        cases,
        submitted: false,
        passed: 0,
        reference: None,
        captures: HashMap::new(),
    };
    window.timer(120000, 99);
    window.run(&mut check).unwrap();
    assert_eq!(
        check.passed, case_count,
        "The native window did not display every test scene"
    );
    check_pastel_lyric_rail(&check.captures, pastel_palette);
    check_lyric_gap_smoothness(&check.captures);
    check_currents_motion_and_polarity(&check.captures);
    check_lyric_rail_and_foreground(&check.captures, vivid_palette);
    check_currents_blends(&check.captures, bright_palette);
    check_upscaled_pigment_currents(&check.captures, palettes);
}

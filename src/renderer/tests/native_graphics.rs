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
    fn render(&mut self, frame: &qt_window::RenderFrame) {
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
const PIGMENT_TEST_ARTWORK_PIXEL: [u8; 4] = [184, 160, 179, 255];
const BLENDS: [(&str, [f32; 3]); 4] = [
    ("reveal early", [0.83, 0.17, 0.0]),
    ("reveal later", [0.31, 0.69, 0.0]),
    ("interrupted reveal", [0.13, 0.29, 0.58]),
    ("reveal settled", [0.0, 0.0, 1.0]),
];
const MIXED_BLEND: (&str, [f32; 3]) = ("mixed static and animated", [0.37, 0.63, 0.0]);
type Captures = HashMap<&'static str, Vec<u8>>;

fn quadrant_cover(colors: [[u8; 3]; 4]) -> gdk_pixbuf::Pixbuf {
    let pixels: Vec<_> = (0..64 * 64)
        .flat_map(|index| colors[(index / 64 / 32) * 2 + (index % 64 / 32)])
        .collect();
    gdk_pixbuf::Pixbuf::from_mut_slice(pixels, gdk_pixbuf::Colorspace::Rgb, false, 8, 64, 64, 192)
}

fn currents_graphic<'a>(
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
            CURRENTS_VIEWPORT,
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

fn currents_layouts() -> (NowPlayingLayout, NowPlayingLayout) {
    let snapshot = parse_snapshot(include_str!("../../shared/fixtures/playing.json")).unwrap();
    let Presentation::NowPlaying(presentation) = presentation_from_snapshot(&snapshot).unwrap()
    else {
        panic!("Playing Fixture Scenario needs a Now Playing Screen");
    };
    (
        NowPlayingLayout::for_composition_progress(&presentation, CURRENTS_VIEWPORT, 0.0),
        NowPlayingLayout::for_composition_progress(&presentation, CURRENTS_VIEWPORT, 1.0),
    )
}

fn add_pigment_currents_cases<'a>(
    cases: &mut VecDeque<GradientCase<'a>>,
    uploader: Uploader<'a>,
    noise: &Texture<'a>,
    opaque_artwork: &Texture<'a>,
    rgba_artwork: &Texture<'a>,
) -> [PresentationPalette; 2] {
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
        ("repeat", bright_frame.clone()),
        ("static", static_frame.clone()),
        ("OLED dark", dark_frame.clone()),
        ("vivid start", vivid_frame.clone()),
        ("vivid later", vivid_at(left, 5000, 1.0)),
        ("vivid mirrored", vivid_at(right, 0, 1.0)),
        ("vivid settled", vivid_at(left, 0, 0.0)),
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
        frame.geometry.plate_bounds = Rect::new(
            bounds.x + 12.0,
            bounds.y + 8.0,
            bounds.width,
            bounds.height,
        );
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
    [bright_palette, vivid_palette]
}

fn captured_pixels<'a>(captures: &'a Captures, name: &str) -> &'a [[u8; 4]] {
    captures[name].as_chunks::<4>().0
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

    let settled = pixels("vivid settled");
    let lit_pixels = vivid
        .iter()
        .zip(settled)
        .filter(|(live, rest)| luminance(**live) > luminance(**rest) + 0.004)
        .count();
    assert!(
        lit_pixels > width * height / 10,
        "Settling should ease the overlap glow"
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
    let later_vivid = pixels("vivid later");
    let change = |range: Range<usize>| {
        let mut lightness = 0.0;
        let mut chroma = 0.0;
        for y in 0..height {
            for x in range.clone() {
                let i = y * width + x;
                let a = pixel_rgb(vivid[i]).oklab();
                let b = pixel_rgb(later_vivid[i]).oklab();
                lightness += (a.lightness - b.lightness).abs();
                chroma += (a.a - b.a).hypot(a.b - b.b);
            }
        }
        let count = (range.len() * height) as f64;
        (lightness / count, chroma / count)
    };
    let art_start = lyrics.artwork_left_viewport_x_px as usize;
    let (art_lightness, art_chroma) =
        change(art_start..art_start + lyrics.artwork_field_width_px as usize);
    let third = (rail_end - rail_start) / 3;
    for range in [
        rail_start..rail_start + third,
        rail_start + third..rail_end - third,
        rail_end - third..rail_end,
    ] {
        let (rail_lightness, rail_chroma) = change(range.clone());
        assert!(
            rail_lightness < art_lightness * 0.85 && rail_chroma < art_chroma * 0.85,
            "Expected calmer rail at {range:?}: lightness {rail_lightness:.3} vs {art_lightness:.3}, chroma {rail_chroma:.3} vs {art_chroma:.3}"
        );
    }
    for frame in [vivid, later_vivid] {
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
    let [bright_palette, vivid_palette] =
        add_pigment_currents_cases(&mut cases, uploader, &noise, &opaque_images[0], &rgba_images[0]);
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
    check_currents_motion_and_polarity(&check.captures);
    check_lyric_rail_and_foreground(&check.captures, vivid_palette);
    check_currents_blends(&check.captures, bright_palette);
}

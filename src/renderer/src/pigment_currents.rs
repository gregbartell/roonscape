use std::f64::consts::{FRAC_1_SQRT_2, TAU};
use std::ops::Range;
use std::time::Duration;

use gdk_pixbuf::Pixbuf;

mod cover;

use cover::Cover;

use crate::palette::{SAMPLE_SIZE, sample_artwork};
use crate::{Oklab, PaletteError, PalettePreference, PresentationPalette, Rgb, Viewport};

const POOL_COUNT: usize = 6;
const MIN_POOL_LIGHTNESS_SPAN: f64 = 0.06;
const LAP_SECONDS: Range<f64> = 40.0..60.0;
const WOBBLE_SECONDS: Range<f64> = 19.0..31.0;
const PROBE_HORIZONTAL_SECONDS: Range<f64> = 11.0..19.0;
const PROBE_VERTICAL_SECONDS: Range<f64> = 13.0..22.0;

const FLOW_ORBIT_RADIUS: f64 = 24.0;
const FLOW_BROAD_SPEEDS: [f64; 2] = [0.048, 0.045];
const FLOW_DETAIL_SPEEDS: [f64; 2] = [0.072, 0.066];

#[derive(Clone, Copy, Debug, PartialEq)]
struct ColorPocket {
    pub color: Oklab,
    pub share: f64,
    pub home: [f64; 2],
    probe_radius: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PigmentPool {
    pub position: [f32; 2],
    pub tangent: [f32; 2],
    pub radius: f32,
    pub color: Oklab,
}

#[derive(Debug, PartialEq)]
pub struct PigmentCurrents {
    cover: Cover,
    pools: [Pool; POOL_COUNT],
    lightness_bounds: [f64; 2],
}

impl PigmentCurrents {
    pub const COVER_SIZE: usize = SAMPLE_SIZE as usize;

    pub fn prepare(
        artwork: &Pixbuf,
        preference: PalettePreference,
    ) -> Result<(PresentationPalette, Self), PaletteError> {
        let sampled = sample_artwork(artwork).ok_or(PaletteError::NoVisiblePixels)?;
        let palette = PresentationPalette::from_sample(&sampled, preference)?;
        let palette_fields = [
            palette.artwork_field,
            palette.metadata_field,
            palette.background,
        ]
        .map(Rgb::oklab);
        let lightness_bounds = pool_lightness_bounds(preference, palette_fields);
        let (cover, pockets) = Cover::prepare(&sampled, palette_fields, palette.accent.oklab());
        let pools = prepare_pools(&pockets, palette_fields, lightness_bounds, cover.seed);
        Ok((
            palette,
            Self {
                cover,
                pools,
                lightness_bounds,
            },
        ))
    }

    /// Row-major OKLab texels, with the first row at the top of the cover.
    #[cfg(test)]
    fn cover_field(&self) -> &[Oklab] {
        &self.cover.field
    }

    #[cfg(test)]
    fn pockets(&self) -> &[ColorPocket] {
        &self.cover.pockets
    }

    pub fn seed(&self) -> u64 {
        self.cover.seed
    }

    #[cfg(test)]
    fn chroma_gain(&self) -> f64 {
        self.cover.chroma_gain
    }

    /// Bounded periodic noise-space offsets computed in f64 so continuous
    /// multi-day uptime never loses f32 precision in the flow-warp shader.
    pub fn flow_offsets(&self, animated_time: Duration) -> ([f32; 4], [f32; 4]) {
        let seconds = animated_time.as_secs_f64();
        let seed_bytes = self.cover.seed.to_le_bytes();
        let base: [f64; 4] = std::array::from_fn(|index| {
            let pair = [seed_bytes[2 * index], seed_bytes[2 * index + 1]];
            f64::from(u16::from_le_bytes(pair)) * (128.0 / 65536.0)
        });
        let orbit = |speed: f64, origin_x: f64, origin_y: f64, phase: f64| -> [f32; 2] {
            let period = TAU * FLOW_ORBIT_RADIUS / speed;
            let (sine, cosine) = angle(seconds, period, phase).sin_cos();
            [
                (origin_x + FLOW_ORBIT_RADIUS * cosine) as f32,
                (origin_y + FLOW_ORBIT_RADIUS * sine) as f32,
            ]
        };
        let broad_a = orbit(FLOW_BROAD_SPEEDS[0], base[0], 0.0, 0.0);
        let broad_b = orbit(FLOW_BROAD_SPEEDS[1], 0.0, base[1], 1.7);
        let detail_a = orbit(FLOW_DETAIL_SPEEDS[0], 0.0, base[2], 3.4);
        let detail_b = orbit(FLOW_DETAIL_SPEEDS[1], base[3], 0.0, 5.1);
        (
            [broad_a[0], broad_a[1], broad_b[0], broad_b[1]],
            [detail_a[0], detail_a[1], detail_b[0], detail_b[1]],
        )
    }

    /// Use the ordinary artwork reservation in artwork-left coordinates.
    /// Positions and radii are in stage-height units, with y increasing down.
    pub fn evaluate(
        &self,
        animated_time: Duration,
        viewport: Viewport,
        ordinary_artwork_bounds_px: Range<u32>,
    ) -> [PigmentPool; POOL_COUNT] {
        let seconds = animated_time.as_secs_f64();
        let height = f64::from(viewport.height_px);
        let aspect = f64::from(viewport.width_px) / height;
        let artwork_center = (f64::from(ordinary_artwork_bounds_px.start)
            + f64::from(ordinary_artwork_bounds_px.end))
            / (2.0 * height);
        let [low, high] = self.lightness_bounds;
        std::array::from_fn(|index| {
            let pool = &self.pools[index];
            let (position, tangent, radius) = pool.motion(seconds, aspect, artwork_center);
            let mut probe = self.cover.sample(pool.probe_position(seconds));
            probe.lightness = cover_lightness(probe.lightness, self.lightness_bounds);
            let mut color = mix_lab(pool.pocket.color, probe, pool.probe_weight);
            color.lightness = (color.lightness + pool.lightness_offset).clamp(low, high);
            color.a *= self.cover.chroma_gain;
            color.b *= self.cover.chroma_gain;
            PigmentPool {
                position,
                tangent,
                radius,
                color,
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Current {
    Artwork,
    Stage,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pool {
    pocket: ColorPocket,
    probe_weight: f64,
    lightness_offset: f64,
    current: Current,
    lane: f64,
    radius: f64,
    lap_seconds: f64,
    phase: f64,
    wobble_phase: f64,
    wobble_seconds: f64,
    probe_horizontal_seconds: f64,
    probe_vertical_seconds: f64,
}

impl Pool {
    fn motion(&self, seconds: f64, aspect: f64, artwork_center: f64) -> ([f32; 2], [f32; 2], f32) {
        let (center_x, radius_x, radius_y) = match self.current {
            Current::Artwork => {
                let span = (aspect - artwork_center).max(aspect * 0.01);
                (aspect - span * 0.5, span * 0.62, 0.42)
            }
            Current::Stage => (aspect * 0.5, aspect * 0.5, 0.5),
        };
        let (sine, cosine) = angle(seconds, self.lap_seconds, self.phase).sin_cos();
        let (wobble_sine, wobble_cosine) =
            angle(seconds, self.wobble_seconds, self.wobble_phase).sin_cos();
        let radial_wobble = 0.15;
        let scale = self.lane * (1.0 + radial_wobble * wobble_sine);
        let scale_rate = self.lane * radial_wobble * wobble_cosine * TAU / self.wobble_seconds;
        let angular_rate = TAU / self.lap_seconds;
        let vx = radius_x * (scale_rate * cosine - scale * angular_rate * sine);
        let vy = radius_y * (scale_rate * sine + scale * angular_rate * cosine);
        let speed = vx.hypot(vy);
        let position = [
            (center_x + radius_x * scale * cosine) as f32,
            (0.5 + radius_y * scale * sine) as f32,
        ];
        let tangent = [(vx / speed) as f32, (vy / speed) as f32];
        let radius = self.radius * (1.0 + 0.12 * wobble_cosine);
        (position, tangent, radius as f32)
    }

    fn probe_position(&self, seconds: f64) -> [f64; 2] {
        let [u, v] = self.pocket.home;
        let radius = self.pocket.probe_radius * FRAC_1_SQRT_2;
        [
            u + radius * angle(seconds, self.probe_horizontal_seconds, self.phase).sin(),
            v + radius * angle(seconds, self.probe_vertical_seconds, self.wobble_phase).cos(),
        ]
    }
}

fn prepare_pools(
    pockets: &[ColorPocket],
    palette_fields: [Oklab; 3],
    lightness_bounds: [f64; 2],
    seed: u64,
) -> [Pool; POOL_COUNT] {
    let mut sources: Vec<_> = pockets
        .iter()
        .copied()
        .map(|mut pocket| {
            pocket.color.lightness = cover_lightness(pocket.color.lightness, lightness_bounds);
            let probe_weight = if pocket.probe_radius > 0.0 { 0.55 } else { 0.0 };
            (pocket, probe_weight)
        })
        .collect();
    if sources.len() < 3 {
        let remaining = POOL_COUNT.saturating_sub(sources.len());
        for color in palette_fields.into_iter().cycle().take(remaining) {
            let nearest = pockets.iter().min_by(|first, second| {
                color_distance_squared(first.color, color)
                    .total_cmp(&color_distance_squared(second.color, color))
            });
            let (home, probe_radius, probe_weight) = nearest
                .filter(|pocket| pocket.probe_radius > 0.0)
                .map_or(([0.5; 2], 0.0, 0.0), |pocket| {
                    (pocket.home, pocket.probe_radius, 0.20)
                });
            sources.push((
                ColorPocket {
                    color,
                    share: 0.25,
                    home,
                    probe_radius,
                },
                probe_weight,
            ));
        }
    }

    let mut by_lightness: Vec<_> = (0..sources.len()).collect();
    by_lightness.sort_by(|&a, &b| {
        sources[a]
            .0
            .color
            .lightness
            .total_cmp(&sources[b].0.color.lightness)
    });
    let span = sources[*by_lightness.last().unwrap()].0.color.lightness
        - sources[by_lightness[0]].0.color.lightness;
    let spread = (MIN_POOL_LIGHTNESS_SPAN - span).max(0.0);
    let mut lightness_offsets = [0.0; POOL_COUNT];
    for (rank, index) in by_lightness.into_iter().enumerate() {
        lightness_offsets[index] = spread * (rank as f64 / (sources.len() - 1) as f64 - 0.5);
    }

    let mut random = SplitMix64(seed);
    let start_family = (random.next() & 1) as usize;
    std::array::from_fn(|index| {
        let source = index % sources.len();
        let (pocket, probe_weight) = sources[source];
        let mut radius = (0.20 + 0.22 * pocket.share.sqrt()).min(0.38);
        if index >= sources.len() {
            radius *= 0.85;
        }
        Pool {
            pocket,
            probe_weight,
            lightness_offset: lightness_offsets[source],
            current: if (index + start_family).is_multiple_of(2) {
                Current::Artwork
            } else {
                Current::Stage
            },
            lane: random.range(0.62..1.04),
            radius,
            lap_seconds: random.range(LAP_SECONDS),
            phase: random.range(0.0..TAU),
            wobble_phase: random.range(0.0..TAU),
            wobble_seconds: random.range(WOBBLE_SECONDS),
            probe_horizontal_seconds: random.range(PROBE_HORIZONTAL_SECONDS),
            probe_vertical_seconds: random.range(PROBE_VERTICAL_SECONDS),
        }
    })
}

fn pool_lightness_bounds(preference: PalettePreference, fields: [Oklab; 3]) -> [f64; 2] {
    if matches!(preference, PalettePreference::Balanced) {
        return [0.0, 1.0];
    }
    let maximum = fields
        .iter()
        .map(|color| color.lightness)
        .fold(0.0, f64::max);
    let minimum = fields
        .iter()
        .map(|color| color.lightness)
        .fold(1.0, f64::min);
    [
        minimum.min(maximum - MIN_POOL_LIGHTNESS_SPAN).max(0.0),
        maximum,
    ]
}

fn cover_lightness(lightness: f64, [low, high]: [f64; 2]) -> f64 {
    low + (high - low) * lightness
}

fn angle(seconds: f64, period: f64, phase: f64) -> f64 {
    phase + TAU * ((seconds % period) / period)
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    fn range(&mut self, range: Range<f64>) -> f64 {
        let unit = (self.next() >> 11) as f64 / (1_u64 << 53) as f64;
        range.start + unit * (range.end - range.start)
    }
}

fn mix_lab(first: Oklab, second: Oklab, amount: f64) -> Oklab {
    Oklab {
        lightness: first.lightness + (second.lightness - first.lightness) * amount,
        a: first.a + (second.a - first.a) * amount,
        b: first.b + (second.b - first.b) * amount,
    }
}

fn color_distance_squared(first: Oklab, second: Oklab) -> f64 {
    let lightness = first.lightness - second.lightness;
    lightness * lightness + 2.56 * squared_distance([first.a, first.b], [second.a, second.b])
}

fn squared_distance([x1, y1]: [f64; 2], [x2, y2]: [f64; 2]) -> f64 {
    (x1 - x2).powi(2) + (y1 - y2).powi(2)
}

#[cfg(test)]
mod tests;

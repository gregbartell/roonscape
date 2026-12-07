use gdk_pixbuf::Pixbuf;

use crate::palette::is_visible_pixel;

use super::{
    ColorPocket, Oklab, POOL_COUNT, PigmentCurrents, Rgb, color_distance_squared, mix_lab,
    squared_distance,
};

const MIN_POCKET_SHARE: f64 = 0.015;
const CLUSTER_COUNT: usize = 8;
const CLUSTER_PASSES: usize = 8;
const CLUSTER_SEPARATION_SQUARED: f64 = 0.055 * 0.055;
const MAX_PROBE_RADIUS: f64 = 0.13;
const PROBE_FILTER_RADIUS_PX: usize = 2;
#[derive(Debug, PartialEq)]
pub(super) struct Cover {
    pub field: Box<[Oklab]>,
    #[cfg(test)]
    pub pockets: Box<[ColorPocket]>,
    pub seed: u64,
    pub chroma_gain: f64,
}

impl Cover {
    pub(super) fn prepare(
        sample: &Pixbuf,
        palette_fields: [Oklab; 3],
        accent: Oklab,
    ) -> (Self, Box<[ColorPocket]>) {
        let cover = CoverSample::new(sample);
        let mean = mean_color(cover.pixels.iter().flatten().copied());
        let pockets = cover.pockets(mean);
        let field = cover.smoothed_field(mean, PigmentCurrents::COVER_SIZE);
        let chroma_gain = cover.chroma_gain(&pockets, palette_fields, accent);
        (
            Self {
                field,
                #[cfg(test)]
                pockets: pockets.clone(),
                seed: cover.seed,
                chroma_gain,
            },
            pockets,
        )
    }

    pub(super) fn sample(&self, uv: [f64; 2]) -> Oklab {
        let size = PigmentCurrents::COVER_SIZE;
        sample_field(&self.field, size, size, uv)
    }
}

struct CoverSample {
    width: usize,
    height: usize,
    pixels: Vec<Option<Oklab>>,
    seed: u64,
}

impl CoverSample {
    fn new(sample: &Pixbuf) -> Self {
        let width = sample.width() as usize;
        let height = sample.height() as usize;
        let channels = sample.n_channels() as usize;
        let bytes = sample.read_pixel_bytes();
        let mut pixels = Vec::with_capacity(width * height);
        let mut seed = 0xcbf2_9ce4_8422_2325;
        let mut hash_byte = |byte| {
            seed = (seed ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        };
        for value in [width, height] {
            hash_byte(value as u8);
        }
        for row in bytes.chunks(sample.rowstride() as usize).take(height) {
            let row = &row[..width * channels];
            for pixel in row.chunks_exact(channels) {
                let visible = is_visible_pixel(pixel);
                let canonical = if visible {
                    [
                        pixel[0],
                        pixel[1],
                        pixel[2],
                        if channels == 3 { 255 } else { pixel[3] },
                    ]
                } else {
                    [0, 0, 0, 0]
                };
                canonical.into_iter().for_each(&mut hash_byte);
                let color = visible.then(|| {
                    Rgb {
                        red: pixel[0],
                        green: pixel[1],
                        blue: pixel[2],
                    }
                    .oklab()
                });
                pixels.push(color);
            }
        }
        Self {
            width,
            height,
            pixels,
            seed,
        }
    }

    fn pockets(&self, mean: Oklab) -> Box<[ColorPocket]> {
        let mut centers = vec![mean];
        let mut distances = vec![f64::INFINITY; self.pixels.len()];
        while centers.len() < CLUSTER_COUNT {
            let center = *centers.last().unwrap();
            let farthest = self
                .pixels
                .iter()
                .zip(&mut distances)
                .filter_map(|(color, distance)| {
                    let color = (*color)?;
                    *distance = distance.min(color_distance_squared(color, center));
                    Some((color, *distance))
                })
                .max_by(|(_, first), (_, second)| first.total_cmp(second));
            match farthest {
                Some((color, distance)) if distance > CLUSTER_SEPARATION_SQUARED => {
                    centers.push(color);
                }
                _ => break,
            }
        }

        let mut labels = vec![None; self.pixels.len()];
        let mut clusters = vec![Cluster::default(); centers.len()];
        for _ in 0..CLUSTER_PASSES {
            clusters.fill(Cluster::default());
            let mut changed = false;
            for (index, color) in self.pixels.iter().enumerate() {
                let Some(color) = *color else { continue };
                let nearest = centers
                    .iter()
                    .map(|&center| color_distance_squared(color, center))
                    .enumerate()
                    .min_by(|(_, first), (_, second)| first.total_cmp(second))
                    .unwrap()
                    .0;
                changed |= labels[index] != Some(nearest);
                labels[index] = Some(nearest);
                clusters[nearest].add(color, self.uv(index));
            }
            if !changed {
                break;
            }
            for (center, cluster) in centers.iter_mut().zip(&clusters) {
                if cluster.count > 0 {
                    *center = cluster.color();
                }
            }
        }

        let mut pockets: Vec<_> = clusters
            .iter()
            .enumerate()
            .filter_map(|(id, cluster)| {
                let share = cluster.count as f64 / self.pixels.len() as f64;
                if share < MIN_POCKET_SHARE {
                    return None;
                }
                let (home, probe_radius) = self.probe_home(&labels, id, cluster.center());
                Some(ColorPocket {
                    color: cluster.color(),
                    share,
                    home,
                    probe_radius,
                })
            })
            .collect();
        pockets.sort_by(|first, second| pocket_strength(second).total_cmp(&pocket_strength(first)));
        pockets.truncate(POOL_COUNT);
        pockets.into_boxed_slice()
    }

    fn uv(&self, index: usize) -> [f64; 2] {
        [
            ((index % self.width) as f64 + 0.5) / self.width as f64,
            ((index / self.width) as f64 + 0.5) / self.height as f64,
        ]
    }

    fn probe_home(&self, labels: &[Option<usize>], id: usize, center: [f64; 2]) -> ([f64; 2], f64) {
        let (home, _, _) = labels
            .iter()
            .enumerate()
            .filter(|&(_, &label)| label == Some(id))
            .map(|(index, _)| {
                let home = self.uv(index);
                let distance = squared_distance(home, center);
                let crosses_region = !self.probe_filter_fits(labels, index, id);
                (home, distance, crosses_region)
            })
            .min_by(|(_, distance_a, crosses_a), (_, distance_b, crosses_b)| {
                crosses_a
                    .cmp(crosses_b)
                    .then_with(|| distance_a.total_cmp(distance_b))
            })
            .unwrap();
        let margin_x = PROBE_FILTER_RADIUS_PX as f64 / self.width as f64;
        let margin_y = PROBE_FILTER_RADIUS_PX as f64 / self.height as f64;
        let radius = labels
            .iter()
            .enumerate()
            .filter(|&(_, &label)| label != Some(id))
            .map(|(index, _)| {
                let [u, v] = self.uv(index);
                let dx = ((u - home[0]).abs() - margin_x).max(0.0);
                let dy = ((v - home[1]).abs() - margin_y).max(0.0);
                dx * dx + dy * dy
            })
            .fold(MAX_PROBE_RADIUS * MAX_PROBE_RADIUS, f64::min)
            .sqrt();
        (home, radius)
    }

    fn probe_filter_fits(&self, labels: &[Option<usize>], index: usize, id: usize) -> bool {
        let x = index % self.width;
        let y = index / self.width;
        let left = x.saturating_sub(PROBE_FILTER_RADIUS_PX);
        let right = (x + PROBE_FILTER_RADIUS_PX + 1).min(self.width);
        let top = y.saturating_sub(PROBE_FILTER_RADIUS_PX);
        let bottom = (y + PROBE_FILTER_RADIUS_PX + 1).min(self.height);
        (top..bottom).all(|row| {
            let offset = row * self.width;
            labels[offset + left..offset + right]
                .iter()
                .all(|&label| label == Some(id))
        })
    }

    fn smoothed_field(&self, fill: Oklab, size: usize) -> Box<[Oklab]> {
        let source: Vec<_> = self
            .pixels
            .iter()
            .map(|color| color.unwrap_or(fill))
            .collect();
        let pixels: Vec<_> = (0..self.height)
            .flat_map(|y| {
                let source = &source;
                (0..self.width).map(move |x| {
                    let left = x.saturating_sub(1);
                    let right = (x + 1).min(self.width - 1);
                    let top = y.saturating_sub(1);
                    let bottom = (y + 1).min(self.height - 1);
                    let at = |x, y| source[y * self.width + x];
                    let neighbors = mix_lab(
                        mix_lab(at(left, y), at(right, y), 0.5),
                        mix_lab(at(x, top), at(x, bottom), 0.5),
                        0.5,
                    );
                    mix_lab(at(x, y), neighbors, 0.5)
                })
            })
            .collect();
        if self.width == size && self.height == size {
            return pixels.into_boxed_slice();
        }
        (0..size * size)
            .map(|index| {
                let u = (index % size) as f64 + 0.5;
                let v = (index / size) as f64 + 0.5;
                sample_field(
                    &pixels,
                    self.width,
                    self.height,
                    [u / size as f64, v / size as f64],
                )
            })
            .collect()
    }

    fn chroma_gain(&self, pockets: &[ColorPocket], fields: [Oklab; 3], accent: Oklab) -> f64 {
        let palette_chroma = fields
            .into_iter()
            .chain([accent])
            .map(chroma)
            .fold(0.0, f64::max);
        let peak = pockets
            .iter()
            .map(|pocket| chroma(pocket.color))
            .fold(0.0, f64::max);
        if palette_chroma < 0.035 || peak < 0.08 {
            return 1.0;
        }

        let mut chromas: Vec<_> = self.pixels.iter().flatten().copied().map(chroma).collect();
        let percentile_index = chromas.len() * 9 / 10;
        let (_, ambient, _) = chromas.select_nth_unstable_by(percentile_index, f64::total_cmp);
        if *ambient >= peak * 0.8 {
            return 1.0;
        }
        (0.10 / ambient.max(0.03)).clamp(1.0, 1.35)
    }
}

#[derive(Clone, Copy, Default)]
struct Cluster {
    lab_sum: [f64; 3],
    uv_sum: [f64; 2],
    count: usize,
}

impl Cluster {
    fn add(&mut self, color: Oklab, [u, v]: [f64; 2]) {
        self.lab_sum[0] += color.lightness;
        self.lab_sum[1] += color.a;
        self.lab_sum[2] += color.b;
        self.uv_sum[0] += u;
        self.uv_sum[1] += v;
        self.count += 1;
    }

    fn color(self) -> Oklab {
        let [lightness, a, b] = self.lab_sum.map(|sum| sum / self.count as f64);
        Oklab { lightness, a, b }
    }

    fn center(self) -> [f64; 2] {
        self.uv_sum.map(|sum| sum / self.count as f64)
    }
}

fn mean_color(pixels: impl Iterator<Item = Oklab>) -> Oklab {
    let mut cover = Cluster::default();
    for color in pixels {
        cover.add(color, [0.0; 2]);
    }
    cover.color()
}

fn sample_field(pixels: &[Oklab], width: usize, height: usize, [u, v]: [f64; 2]) -> Oklab {
    let x = (u * width as f64 - 0.5).clamp(0.0, (width - 1) as f64);
    let y = (v * height as f64 - 0.5).clamp(0.0, (height - 1) as f64);
    let left = x as usize;
    let top = y as usize;
    let right = (left + 1).min(width - 1);
    let bottom = (top + 1).min(height - 1);
    let at = |x, y| pixels[y * width + x];
    mix_lab(
        mix_lab(at(left, top), at(right, top), x.fract()),
        mix_lab(at(left, bottom), at(right, bottom), x.fract()),
        y.fract(),
    )
}

fn pocket_strength(pocket: &ColorPocket) -> f64 {
    pocket.share.sqrt() * (0.03 + chroma(pocket.color))
}

fn chroma(color: Oklab) -> f64 {
    color.a.hypot(color.b)
}

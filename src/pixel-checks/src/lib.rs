//! Whole-frame scans for the Renderer's native graphics test.
//!
//! These loops visit every pixel of 4K captures. The workspace optimizes only
//! this crate in development and test builds, so the Renderer keeps its fast
//! compilation. Callers own the thresholds and the failure messages.

use std::ops::Range;

pub type Pixel = [u8; 4];

/// Relative luminance as a sum of exact per-channel contributions.
pub struct LuminanceTable([[f64; 256]; 3]);

impl LuminanceTable {
    /// `luminance` must be additive across red, green, and blue.
    pub fn new(luminance: impl Fn([u8; 3]) -> f64) -> Self {
        Self(std::array::from_fn(|channel| {
            std::array::from_fn(|value| {
                let mut color = [0; 3];
                color[channel] = value as u8;
                luminance(color)
            })
        }))
    }

    pub fn get(&self, [red, green, blue, _]: Pixel) -> f64 {
        self.0[0][usize::from(red)] + self.0[1][usize::from(green)] + self.0[2][usize::from(blue)]
    }

    /// Lowest and highest relative luminance in a frame.
    pub fn range(&self, frame: &[Pixel]) -> (f64, f64) {
        frame.iter().fold((1.0, 0.0), |(min, max), &pixel| {
            let luminance = self.get(pixel);
            (luminance.min(min), luminance.max(max))
        })
    }

    /// Lowest contrast against each ink within `columns`, or the first pixel
    /// below either minimum.
    pub fn check_contrast(
        &self,
        frame: &[Pixel],
        width: usize,
        columns: Range<usize>,
        ink_luminances: [f64; 2],
        minimums: [f64; 2],
    ) -> Result<[f64; 2], LowContrast> {
        let mut lowest = [f64::INFINITY; 2];
        for (y, row) in frame.chunks_exact(width).enumerate() {
            for (dx, &pixel) in row[columns.clone()].iter().enumerate() {
                let luminance = self.get(pixel);
                let contrasts = ink_luminances
                    .map(|ink| (luminance.max(ink) + 0.05) / (luminance.min(ink) + 0.05));
                if contrasts[0] < minimums[0] || contrasts[1] < minimums[1] {
                    let at = (columns.start + dx, y);
                    return Err(LowContrast { at, contrasts });
                }
                lowest = [lowest[0].min(contrasts[0]), lowest[1].min(contrasts[1])];
            }
        }
        Ok(lowest)
    }
}

#[derive(Debug, PartialEq)]
pub struct LowContrast {
    pub at: (usize, usize),
    pub contrasts: [f64; 2],
}

/// Index of the first byte that differs by more than `tolerance`.
pub fn first_mismatch(actual: &[u8], expected: &[u8], tolerance: u8) -> Option<usize> {
    actual
        .iter()
        .zip(expected)
        .position(|(a, b)| a.abs_diff(*b) > tolerance)
}

/// First row where `right` is not the exact mirror image of `left`.
pub fn first_unmirrored_row(left: &[Pixel], right: &[Pixel], width: usize) -> Option<usize> {
    left.chunks_exact(width)
        .zip(right.chunks_exact(width))
        .position(|(left, right)| !left.iter().eq(right.iter().rev()))
}

#[derive(Debug, PartialEq)]
pub struct HarshStep {
    pub direction: &'static str,
    pub step: u8,
    pub at: (usize, usize),
}

/// Largest channel step between adjacent pixels, or the first above `limit`.
pub fn check_neighbor_steps(
    frame: &[Pixel],
    width: usize,
    height: usize,
    limit: u8,
) -> Result<u8, HarshStep> {
    let mut largest = 0;
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            for (direction, inside, neighbor) in [
                ("horizontal", x + 1 < width, i + 1),
                ("vertical", y + 1 < height, i + width),
            ] {
                if inside {
                    let step = channel_step(&frame[i], &frame[neighbor]);
                    if step > limit {
                        return Err(HarshStep {
                            direction,
                            step,
                            at: (x, y),
                        });
                    }
                    largest = largest.max(step);
                }
            }
        }
    }
    Ok(largest)
}

/// Largest difference in any channel.
pub fn channel_step(a: &Pixel, b: &Pixel) -> u8 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

/// Longest horizontal and vertical runs of identical pixels.
pub fn max_identical_run(pixels: &[Pixel], width: usize, height: usize) -> (usize, usize) {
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

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 5;
    const HEIGHT: usize = 4;
    const GRAY: Pixel = [100, 100, 100, 255];

    fn frame_with(x: usize, y: usize, pixel: Pixel) -> Vec<Pixel> {
        let mut frame = vec![GRAY; WIDTH * HEIGHT];
        frame[y * WIDTH + x] = pixel;
        frame
    }

    #[test]
    fn mismatch_reports_the_first_byte_beyond_tolerance() {
        let expected = [10, 20, 30, 40];
        assert_eq!(first_mismatch(&[10, 21, 29, 40], &expected, 1), None);
        assert_eq!(first_mismatch(&[10, 21, 28, 0], &expected, 1), Some(2));
        assert_eq!(first_mismatch(&[10, 21, 28, 0], &expected, 0), Some(1));
    }

    #[test]
    fn mirroring_reports_the_first_differing_row() {
        let left = frame_with(1, 2, [0; 4]);
        assert_eq!(
            first_unmirrored_row(&left, &frame_with(3, 2, [0; 4]), WIDTH),
            None
        );
        assert_eq!(first_unmirrored_row(&left, &left, WIDTH), Some(2));
    }

    #[test]
    fn neighbor_steps_cover_both_directions_and_the_frame_edges() {
        let check = |x, y| {
            check_neighbor_steps(&frame_with(x, y, [100, 106, 100, 255]), WIDTH, HEIGHT, 5)
                .unwrap_err()
        };
        let harsh = |direction, x, y| HarshStep {
            direction,
            step: 6,
            at: (x, y),
        };
        assert_eq!(check(4, 0), harsh("horizontal", 3, 0));
        assert_eq!(check(0, 3), harsh("vertical", 0, 2));
        let smooth = frame_with(4, 3, [100, 100, 95, 255]);
        assert_eq!(check_neighbor_steps(&smooth, WIDTH, HEIGHT, 5), Ok(5));
    }

    #[test]
    fn identical_runs_reach_the_frame_edges() {
        let mut frame: Vec<Pixel> = (0..WIDTH * HEIGHT).map(|i| [i as u8, 0, 0, 255]).collect();
        assert_eq!(max_identical_run(&frame, WIDTH, HEIGHT), (1, 1));
        frame[17..20].fill(GRAY);
        frame[14] = GRAY;
        assert_eq!(max_identical_run(&frame, WIDTH, HEIGHT), (3, 2));
    }

    #[test]
    fn luminance_and_contrast_report_the_offending_pixel() {
        let table = LuminanceTable::new(|[red, green, blue]| {
            (f64::from(red) + 2.0 * f64::from(green) + f64::from(blue)) / 1024.0
        });
        let frame = frame_with(3, 1, [0, 200, 0, 255]);
        assert_eq!(table.range(&frame), (400.0 / 1024.0, 400.0 / 1024.0));
        let frame = frame_with(3, 1, [0, 0, 0, 255]);
        assert_eq!(table.range(&frame), (0.0, 400.0 / 1024.0));

        let check =
            |columns, minimums| table.check_contrast(&frame, WIDTH, columns, [1.0, 0.5], minimums);
        assert!(check(0..3, [2.0, 1.0]).is_ok());
        assert!(check(0..5, [2.0, 1.0]).is_ok());
        // Gray pixels contrast about 2.4 and 1.2 with the inks.
        for minimums in [[3.0, 1.0], [2.0, 2.0]] {
            let low = check(1..5, minimums).unwrap_err();
            assert_eq!(low.at, (1, 0));
        }
        let inverted = table
            .check_contrast(&frame, WIDTH, 0..5, [0.0, 0.0], [2.0, 2.0])
            .unwrap_err();
        assert_eq!((inverted.at, inverted.contrasts), ((3, 1), [1.0; 2]));
    }
}

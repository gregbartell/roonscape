use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};

use gtk::cairo;
use roonscape_renderer::{
    ArtworkDimensions, ArtworkLayout, ArtworkReference, IdentityRowLayout,
    NowPlayingGradientLookup, NowPlayingLayout, NowPlayingPresentation, PalettePreference,
    PigmentCurrents, Presentation, PresentationIdentity, PresentationPalette,
    StatusIndicatorDecoration, StatusIndicatorLayout, StatusIndicatorSymbol, StatusScreen,
    StatusScreenLayout, TypographySelection, Viewport, metadata_layout,
    resolve_presentation_with_palette,
};

use crate::native_view::pigment_currents_motion::PigmentCurrentsSample;
use crate::qt_window::{
    Color, Graphic, GraphicGeometry, PigmentCurrentsFrame, Rect, Texture, Uploader,
};
use crate::text_preparation::{Face, PreparedText, PreparedWord, TextPreparation};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextRole {
    Primary,
    Secondary,
    Muted,
    IdentityName,
}

impl TextRole {
    pub fn color(self, palette: PresentationPalette) -> roonscape_renderer::Rgb {
        match self {
            Self::Primary => palette.primary_text,
            Self::Secondary => palette.secondary_text,
            Self::Muted => palette.muted_text,
            Self::IdentityName => palette.identity_name_text(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct TextAt<'window> {
    pub text: PreparedText<'window>,
    pub x: f32,
    pub y: f32,
    pub role: TextRole,
}

#[derive(Clone)]
pub(crate) struct PreparedStatus<'window> {
    pub label: PreparedText<'window>,
    pub glyph: Texture<'window>,
    pub circle: Option<Texture<'window>>,
    pub layout: StatusIndicatorLayout,
}

#[derive(Clone)]
pub(crate) struct PreparedIdentity<'window> {
    pub text: Vec<TextAt<'window>>,
    pub separator: Option<Rect>,
    pub height: f32,
}

#[derive(Clone)]
pub(crate) struct PreparedMetadata<'window> {
    pub ordinary: Vec<TextAt<'window>>,
    pub masthead: Vec<TextAt<'window>>,
    pub masthead_height: f32,
    pub movement: Vec<MetadataMovement<'window>>,
    pub album_index: Option<usize>,
    pub album_displacement: f32,
}

#[derive(Clone)]
pub(crate) struct MetadataMovement<'window> {
    pub ordinary: MetadataEndpoint<'window>,
    pub compact: MetadataEndpoint<'window>,
    pub role: TextRole,
    pub paths: Vec<MetadataWordPath<'window>>,
    pub normalized_extents: [f32; 2],
}

#[derive(Clone)]
pub(crate) struct MetadataEndpoint<'window> {
    pub words: Arc<[PreparedWord<'window>]>,
    pub size: f32,
    pub y: f32,
    pub width: f32,
}

impl MetadataEndpoint<'_> {
    fn normalized_extent(&self) -> f32 {
        self.words
            .iter()
            .map(|word| (word.text.bounds.x + word.text.bounds.width) / self.size)
            .fold(0.0, f32::max)
            // An unbroken token may be wider than the native endpoint's
            // clip. Hidden glyphs must not force a smaller moving size.
            .min((self.width + 2.0) / self.size)
    }
}

#[derive(Clone)]
pub(crate) struct MetadataWordPath<'window> {
    pub text: PreparedText<'window>,
    pub bounds: Rect,
    pub source: [f32; 2],
    pub destination: [f32; 2],
    pub visible: [bool; 2],
    pub clipping: Option<[Rect; 2]>,
    pub omitted_spread: [f32; 2],
}

impl<'window> MetadataMovement<'window> {
    fn new(
        ordinary: MetadataEndpoint<'window>,
        compact: MetadataEndpoint<'window>,
        role: TextRole,
    ) -> Self {
        let mut movement = Self {
            normalized_extents: [ordinary.normalized_extent(), compact.normalized_extent()],
            ordinary,
            compact,
            role,
            paths: Vec::new(),
        };
        movement.prepare_paths();
        movement
    }

    fn prepare_paths(&mut self) {
        let mut identities: Vec<_> = self
            .ordinary
            .words
            .iter()
            .chain(self.compact.words.iter())
            .map(|word| word.occurrence)
            .collect();
        identities.sort();
        identities.dedup();
        let source_ellipsis = self
            .ordinary
            .words
            .iter()
            .find(|word| word.occurrence.is_none())
            .or_else(|| self.ordinary.words.last());
        let destination_ellipsis = self
            .compact
            .words
            .iter()
            .find(|word| word.occurrence.is_none())
            .or_else(|| self.compact.words.last());
        let first_source_only = self.ordinary.words.iter().find(|word| {
            word.occurrence.is_some()
                && !self
                    .compact
                    .words
                    .iter()
                    .any(|other| other.occurrence == word.occurrence)
        });
        let first_destination_only = self.compact.words.iter().find(|word| {
            word.occurrence.is_some()
                && !self
                    .ordinary
                    .words
                    .iter()
                    .any(|other| other.occurrence == word.occurrence)
        });
        for identity in identities {
            let source = self
                .ordinary
                .words
                .iter()
                .find(|word| word.occurrence == identity);
            let destination = self
                .compact
                .words
                .iter()
                .find(|word| word.occurrence == identity);
            let (Some(a), Some(b)) = (
                source.or(source_ellipsis),
                destination.or(destination_ellipsis),
            ) else {
                continue;
            };
            let (word, native_size) = match (source, destination) {
                (Some(a), Some(b))
                    if b.visible_bytes > a.visible_bytes
                        || (b.visible_bytes == a.visible_bytes
                            && self.compact.size > self.ordinary.size) =>
                {
                    (b, self.compact.size)
                }
                (Some(a), _) => (a, self.ordinary.size),
                (_, Some(b)) => (b, self.compact.size),
                _ => continue,
            };
            let relative = |bounds: Rect| {
                Rect::new(
                    (bounds.x - word.x) / native_size,
                    (bounds.y - word.baseline) / native_size,
                    bounds.width / native_size,
                    bounds.height / native_size,
                )
            };
            let clipping = source
                .zip(destination)
                .filter(|(a, b)| a.visible_bytes != b.visible_bytes)
                .map(|(a, b)| {
                    [
                        relative(word.retained_bounds(a.visible_bytes)),
                        relative(word.retained_bounds(b.visible_bytes)),
                    ]
                });
            // Keep omitted words as an intact tail while they fade. They only
            // converge on the ellipsis after becoming invisible, avoiding a
            // pile of opaque words at the truncation point.
            let omitted_spread = match (source, destination) {
                (Some(word), None) if word.occurrence.is_some() => first_source_only.map(|first| {
                    [
                        (word.x - first.x) / self.ordinary.size,
                        (word.baseline - first.baseline) / self.ordinary.size,
                    ]
                }),
                (None, Some(word)) if word.occurrence.is_some() => {
                    first_destination_only.map(|first| {
                        [
                            (word.x - first.x) / self.compact.size,
                            (word.baseline - first.baseline) / self.compact.size,
                        ]
                    })
                }
                _ => None,
            }
            .unwrap_or([0.0; 2]);
            self.paths.push(MetadataWordPath {
                text: word.text.clone(),
                bounds: relative(word.text.bounds),
                source: [a.x / self.ordinary.size, self.ordinary.y + a.baseline],
                destination: [b.x / self.compact.size, self.compact.y + b.baseline],
                visible: [source.is_some(), destination.is_some()],
                omitted_spread,
                clipping,
            });
        }
    }
}

#[derive(Clone)]
pub(crate) struct PreparedReel<'window> {
    pub timeline_signature: u64,
    pub width: f32,
    pub cues: BTreeMap<usize, PreparedText<'window>>,
    pub blank: PreparedText<'window>,
    pub primary_y: f32,
    pub top: f32,
    pub bottom: f32,
    pub fade: f32,
    pub gap: f32,
}

#[derive(Clone)]
pub(crate) struct PreparedNowPlaying<'window> {
    pub metadata: PreparedMetadata<'window>,
    pub ordinary_identity: PreparedIdentity<'window>,
    pub lyric_identity: PreparedIdentity<'window>,
    pub statuses: Vec<(StatusIndicatorSymbol, PreparedStatus<'window>)>,
    pub digits: HashMap<char, PreparedText<'window>>,
    pub activity: Option<(PreparedText<'window>, PreparedText<'window>)>,
    pub reel: Option<PreparedReel<'window>>,
    pub time_height: f32,
}

#[derive(Clone)]
pub(crate) struct PreparedStatusScreen<'window> {
    pub text: Vec<TextAt<'window>>,
    pub statuses: Vec<(StatusIndicatorSymbol, PreparedStatus<'window>)>,
    pub identity: Option<PreparedIdentity<'window>>,
}

#[derive(Clone)]
pub(crate) enum PreparedContent<'window> {
    NowPlaying(Box<PreparedNowPlaying<'window>>),
    StatusScreen(PreparedStatusScreen<'window>),
}

#[derive(Clone)]
pub(crate) struct PreparedPresentation<'window> {
    pub presentation: Presentation,
    pub palette: PresentationPalette,
    palette_preference: PalettePreference,
    pub pigment_currents: Option<Arc<PigmentCurrents>>,
    pub artwork: Option<Texture<'window>>,
    pub artwork_dimensions: Option<ArtworkDimensions>,
    artwork_decoded_cap: u32,
    artwork_downscaled: bool,
    pub gradient: Option<Texture<'window>>,
    lazy_gradient: Arc<Mutex<Option<Texture<'window>>>>,
    gradient_cache: Arc<GradientCache<'window>>,
    physical_viewport: Viewport,
    pub gradient_steps: [u32; 3],
    pub noise: Texture<'window>,
    pub content: PreparedContent<'window>,
    pub diagnostics: Option<PreparedText<'window>>,
    pub viewport: Viewport,
}

impl<'window> PreparedPresentation<'window> {
    pub fn static_gradient(&self) -> Option<Texture<'window>> {
        if !matches!(self.presentation, Presentation::NowPlaying(_)) {
            return None;
        }
        if let Some(texture) = &self.gradient {
            return Some(texture.clone());
        }
        let mut cached = self.lazy_gradient.lock().unwrap_or_else(|e| e.into_inner());
        if cached.is_none() {
            *cached = self
                .gradient_cache
                .get_or_upload(self.palette, self.physical_viewport)
                .ok();
        }
        cached.clone()
    }

    pub fn graphic(
        &self,
        layout: Option<&NowPlayingLayout>,
        weight: f32,
        pigment_sample: Option<PigmentCurrentsSample>,
    ) -> Graphic<'window> {
        let palette = self.palette;
        let mut pigment_currents = None;
        let mut geometry = GraphicGeometry {
            background: Color::new(palette.background, 1.0),
            quiet: Color::new(palette.artwork_field, 1.0),
            muted: Color::new(palette.muted_text, 1.0),
            plate: Color::new(palette.accent, 1.0),
            origin: self.gradient_steps[0],
            step_x: self.gradient_steps[1],
            step_y: self.gradient_steps[2],
            weight,
            ..GraphicGeometry::default()
        };
        if let (Some(layout), Presentation::NowPlaying(presentation)) = (layout, &self.presentation)
        {
            if let (Some(currents), Some(sample)) = (&self.pigment_currents, pigment_sample) {
                pigment_currents = Some(PigmentCurrentsFrame::new(
                    currents,
                    palette,
                    self.palette_preference,
                    self.viewport,
                    presentation.layout_flip,
                    sample.animated_time,
                    sample.live,
                ));
            }
            let artwork = ArtworkLayout::for_presentation(presentation, self.artwork_dimensions);
            let reservation = ArtworkDimensions::new(
                layout.artwork_field_width_px,
                layout.artwork_field_height_px,
            );
            let footprint =
                artwork.visible_decoration_with_border(reservation, layout.artwork_border_width_px);
            let x =
                layout.artwork_left_viewport_x_px + (reservation.width_px - footprint.width_px) / 2;
            let y = (self.viewport.height_px - footprint.height_px) / 2;
            geometry.artwork_bounds = Rect::new(
                x as f32,
                y as f32,
                footprint.width_px as f32,
                footprint.height_px as f32,
            );
            geometry.plate_bounds = Rect::new(
                (x + layout.artwork_print_plate.offset_x_px) as f32,
                (y + layout.artwork_print_plate.offset_y_px) as f32,
                footprint.width_px as f32,
                footprint.height_px as f32,
            );
            geometry.border_width = layout.artwork_border_width_px as f32;
            geometry.border = if self.artwork.is_some() {
                Color::new(palette.primary_text, 0.16)
            } else {
                Color::new(palette.muted_text, 0.22)
            };
            geometry.shadow_radius = layout.artwork_shadow_blur_px as f32;
            geometry.shadow_y = layout.artwork_shadow_offset_px as f32;
            geometry.shadow_alpha = 0.38;
        }
        let gradient = if pigment_currents.is_some() {
            None
        } else {
            self.static_gradient()
        };
        Graphic {
            artwork: self.artwork.clone(),
            gradient,
            noise: Some(self.noise.clone()),
            geometry,
            pigment_currents,
        }
    }
}

const MIN_LIVE_ARTWORK_CAP_PX: u32 = 1814;

fn artwork_decode_cap(physical: Viewport, cap_enabled: bool) -> u32 {
    if !cap_enabled {
        return 0;
    }
    NowPlayingLayout::for_viewport(physical)
        .artwork_field_width_px
        .max(MIN_LIVE_ARTWORK_CAP_PX)
}

fn artwork_cap_satisfies(downscaled: bool, decoded_cap: u32, requested_cap: u32) -> bool {
    !downscaled || (requested_cap != 0 && decoded_cap >= requested_cap)
}

#[derive(Clone)]
struct PreparedArtwork<'window> {
    palette: PresentationPalette,
    pigment_currents: Arc<PigmentCurrents>,
    texture: Texture<'window>,
    size: Viewport,
    decoded_cap: u32,
    downscaled: bool,
}

struct PreparedGradient<'window> {
    palette: PresentationPalette,
    viewport: Viewport,
    texture: Texture<'window>,
}

struct GradientCache<'window> {
    uploader: Uploader<'window>,
    entries: Mutex<VecDeque<PreparedGradient<'window>>>,
}

impl<'window> GradientCache<'window> {
    fn new(uploader: Uploader<'window>) -> Self {
        Self {
            uploader,
            entries: Mutex::new(VecDeque::new()),
        }
    }

    fn take_cached(
        entries: &mut VecDeque<PreparedGradient<'window>>,
        palette: PresentationPalette,
        physical: Viewport,
    ) -> Option<Texture<'window>> {
        let index = entries
            .iter()
            .position(|previous| previous.palette == palette && previous.viewport == physical)?;
        let previous = entries.remove(index).unwrap();
        let texture = previous.texture.clone();
        entries.push_back(previous);
        Some(texture)
    }

    fn get_or_upload(
        &self,
        palette: PresentationPalette,
        physical: Viewport,
    ) -> Result<Texture<'window>, String> {
        {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(texture) = Self::take_cached(&mut entries, palette, physical) {
                return Ok(texture);
            }
        }
        let lookup = NowPlayingGradientLookup::new(palette, physical);
        let texture = self.uploader.lookup(&lookup.colors)?;
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = Self::take_cached(&mut entries, palette, physical) {
            return Ok(existing);
        }
        if entries.len() >= 4 {
            entries.pop_front();
        }
        entries.push_back(PreparedGradient {
            palette,
            viewport: physical,
            texture: texture.clone(),
        });
        Ok(texture)
    }
}

pub(crate) struct PresentationPreparation<'window> {
    uploader: Uploader<'window>,
    text: TextPreparation<'window>,
    noise: Texture<'window>,
    scale: f64,
    palette_preference: PalettePreference,
    cap_artwork: bool,
    max_artwork_dim: u32,
    recent: VecDeque<PreparedPresentation<'window>>,
    gradients: Arc<GradientCache<'window>>,
    statuses: RefCell<VecDeque<(String, PreparedStatus<'window>)>>,
    arriving_artwork: Option<(ArtworkReference, Result<PreparedArtwork<'window>, String>)>,
}

impl<'window> PresentationPreparation<'window> {
    pub fn new(
        uploader: Uploader<'window>,
        typography: TypographySelection,
        scale: f64,
        dark_palette_only: bool,
    ) -> Result<Self, String> {
        Ok(Self {
            uploader,
            text: TextPreparation::new(typography, uploader, scale),
            noise: uploader.noise(NowPlayingGradientLookup::noise())?,
            scale,
            palette_preference: if dark_palette_only {
                PalettePreference::DarkOnly
            } else {
                PalettePreference::Balanced
            },
            cap_artwork: true,
            max_artwork_dim: MIN_LIVE_ARTWORK_CAP_PX,
            recent: VecDeque::new(),
            gradients: Arc::new(GradientCache::new(uploader)),
            statuses: RefCell::new(VecDeque::new()),
            arriving_artwork: None,
        })
    }

    fn physical_viewport(&self, viewport: Viewport) -> Viewport {
        Viewport::new(
            (viewport.width_px as f64 * self.scale).round() as u32,
            (viewport.height_px as f64 * self.scale).round() as u32,
        )
    }

    #[allow(dead_code)]
    pub fn configure_artwork_cap(&mut self, enabled: bool, viewport: Viewport) {
        self.cap_artwork = enabled;
        self.max_artwork_dim = artwork_decode_cap(self.physical_viewport(viewport), enabled);
    }

    pub fn prepare_arriving_artwork(&mut self, artwork: ArtworkReference, repository: &Path) {
        let key = Some((artwork.path.as_str(), Some(artwork.revision)));
        let max_dim = self.max_artwork_dim;
        if self
            .arriving_artwork
            .as_ref()
            .is_some_and(|(previous, result)| {
                *previous == artwork
                    && result.as_ref().is_ok_and(|art| {
                        artwork_cap_satisfies(art.downscaled, art.decoded_cap, max_dim)
                    })
            })
            || self.recent.iter().any(|previous| {
                artwork_key(&previous.presentation) == key
                    && artwork_cap_satisfies(
                        previous.artwork_downscaled,
                        previous.artwork_decoded_cap,
                        max_dim,
                    )
            })
        {
            return;
        }
        let result = self.image(&repository.join(&artwork.path), max_dim);
        self.arriving_artwork = Some((artwork, result));
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn prepare(
        &mut self,
        presentation: &Presentation,
        viewport: Viewport,
        repository: &Path,
        strict_artwork: bool,
    ) -> Result<PreparedPresentation<'window>, String> {
        self.prepare_with_static_gradient(presentation, viewport, repository, strict_artwork, false)
    }

    pub fn prepare_with_static_gradient(
        &mut self,
        presentation: &Presentation,
        viewport: Viewport,
        repository: &Path,
        strict_artwork: bool,
        eager_static_gradient: bool,
    ) -> Result<PreparedPresentation<'window>, String> {
        let physical = self.physical_viewport(viewport);
        let max_dim = artwork_decode_cap(physical, self.cap_artwork && !strict_artwork);
        self.max_artwork_dim = max_dim;
        let previous_art = self.recent.iter().rev().find(|previous| {
            artwork_key(&previous.presentation) == artwork_key(presentation)
                && artwork_cap_satisfies(
                    previous.artwork_downscaled,
                    previous.artwork_decoded_cap,
                    max_dim,
                )
        });
        let mut artwork = None;
        let mut dimensions = None;
        let mut artwork_decoded_cap = 0;
        let mut artwork_downscaled = false;
        let mut artwork_palette = None;
        let mut pigment_currents = None;
        if let Presentation::NowPlaying(now_playing) = presentation
            && let Some(path) = &now_playing.artwork_path
        {
            let path = repository.join(path);
            let result = if let Some(previous) = previous_art {
                previous
                    .artwork
                    .clone()
                    .zip(previous.artwork_dimensions)
                    .zip(previous.pigment_currents.clone())
                    .map(|((texture, size), pigment_currents)| PreparedArtwork {
                        palette: previous.palette,
                        pigment_currents,
                        texture,
                        size: Viewport::new(size.width_px, size.height_px),
                        decoded_cap: previous.artwork_decoded_cap,
                        downscaled: previous.artwork_downscaled,
                    })
                    .ok_or_else(|| "Artwork could not be decoded".to_owned())
            } else if let Some((_, result)) =
                self.arriving_artwork
                    .as_ref()
                    .filter(|(reference, result)| {
                        artwork_key(presentation)
                            == Some((reference.path.as_str(), Some(reference.revision)))
                            && result.as_ref().is_ok_and(|art| {
                                artwork_cap_satisfies(art.downscaled, art.decoded_cap, max_dim)
                            })
                    })
            {
                result.clone()
            } else {
                self.image(&path, max_dim)
            };
            match result {
                Ok(PreparedArtwork {
                    palette,
                    pigment_currents: currents,
                    texture,
                    size,
                    decoded_cap,
                    downscaled,
                }) => {
                    artwork_palette = Some(palette);
                    pigment_currents = Some(currents);
                    artwork = Some(texture);
                    dimensions = Some(ArtworkDimensions::new(size.width_px, size.height_px));
                    artwork_decoded_cap = decoded_cap;
                    artwork_downscaled = downscaled;
                }
                Err(error) if strict_artwork => {
                    return Err(format!(
                        "could not decode or derive a palette from artwork at {}: {error}",
                        path.display()
                    ));
                }
                Err(_) => {}
            }
        }
        let resolved = resolve_presentation_with_palette(presentation, artwork_palette);
        let (gradient, gradient_steps) =
            if let Presentation::NowPlaying(value) = &resolved.presentation {
                let gradient = if pigment_currents.is_none() || eager_static_gradient {
                    Some(self.gradients.get_or_upload(resolved.palette, physical)?)
                } else {
                    None
                };
                (
                    gradient,
                    NowPlayingGradientLookup::position_steps(physical, value.layout_flip),
                )
            } else {
                (None, [0; 3])
            };

        let content_key = content_key(&resolved.presentation);
        let content = if let Some(previous) = self.recent.iter().rev().find(|previous| {
            previous.viewport == viewport
                && content_key == self::content_key(&previous.presentation)
        }) {
            previous.content.clone()
        } else {
            match &resolved.presentation {
                Presentation::NowPlaying(value) => {
                    PreparedContent::NowPlaying(Box::new(self.now_playing(value, viewport)?))
                }
                Presentation::StatusScreen(value) => {
                    PreparedContent::StatusScreen(self.status_screen(value, viewport)?)
                }
            }
        };

        let prepared = PreparedPresentation {
            presentation: resolved.presentation,
            palette: resolved.palette,
            palette_preference: self.palette_preference,
            pigment_currents,
            artwork,
            artwork_dimensions: dimensions,
            artwork_decoded_cap,
            artwork_downscaled,
            gradient,
            lazy_gradient: Arc::new(Mutex::new(None)),
            gradient_cache: self.gradients.clone(),
            physical_viewport: physical,
            gradient_steps,
            noise: self.noise.clone(),
            content,
            diagnostics: None,
            viewport,
        };
        if let Some(key) = artwork_key(&prepared.presentation)
            && let Some(index) = self
                .recent
                .iter()
                .position(|previous| artwork_key(&previous.presentation) == Some(key))
        {
            self.recent.remove(index);
        }
        if self.recent.len() >= 3 {
            self.recent.pop_front();
        }
        self.recent.push_back(prepared.clone());
        Ok(prepared)
    }

    pub fn diagnostics(&self, text: &str) -> Result<PreparedText<'window>, String> {
        self.text.rasterize(
            &self.text.layout(text, Face::StatusScreenUtility, 15, 0),
            1.0,
        )
    }

    fn image(&self, path: &Path, max_dim: u32) -> Result<PreparedArtwork<'window>, String> {
        crate::content_evidence::record(
            || serde_json::json!({"event":"artwork-started","path":path}),
        );
        let result = self.decode_image(path, max_dim);
        crate::content_evidence::record(
            || serde_json::json!({"event":"artwork-completed","path":path,"resource":result.as_ref().ok().map(|image|image.texture.identity()),"success":result.is_ok()}),
        );
        result
    }

    fn decode_image(&self, path: &Path, max_dim: u32) -> Result<PreparedArtwork<'window>, String> {
        if let Ok(image) = crate::qt_window::DecodedImage::open(path) {
            let intrinsic_size = image.intrinsic_size;
            let downscaled = image.exceeds_cap(max_dim);
            let analyze = |image: &crate::qt_window::DecodedImage| {
                let sample = image.palette_image()?;
                let has_alpha = sample.has_alpha;
                let stride = sample.stride;
                let pixbuf = gdk_pixbuf::Pixbuf::from_bytes(
                    &gtk::glib::Bytes::from_owned(sample),
                    gdk_pixbuf::Colorspace::Rgb,
                    has_alpha,
                    8,
                    image.size.width_px as i32,
                    image.size.height_px as i32,
                    stride as i32,
                );
                PigmentCurrents::prepare(&pixbuf, self.palette_preference)
                    .map_err(|e| e.to_string())
            };
            let ((palette, pigment_currents), texture) = if downscaled {
                let descriptor = analyze(&image)?;
                let image = image.fit(max_dim)?;
                (descriptor, self.uploader.start_image(&image)?.finish()?)
            } else {
                let pending = self.uploader.start_image(&image)?;
                (analyze(&image)?, pending.finish()?)
            };
            return Ok(PreparedArtwork {
                palette,
                pigment_currents: Arc::new(pigment_currents),
                texture,
                size: intrinsic_size,
                decoded_cap: max_dim,
                downscaled,
            });
        }
        // Fixture artwork includes vector formats supported by the existing
        // image loader even when a Qt image-format plugin is unavailable.
        let image = gdk_pixbuf::Pixbuf::from_file(path).map_err(|e| e.to_string())?;
        let viewport = Viewport::new(image.width() as u32, image.height() as u32);
        let (palette, pigment_currents) =
            PigmentCurrents::prepare(&image, self.palette_preference).map_err(|e| e.to_string())?;
        let longest = viewport.width_px.max(viewport.height_px);
        let downscaled = max_dim > 0 && longest > max_dim;
        let image = if downscaled {
            let dimension = |px| {
                (f64::from(px) * f64::from(max_dim) / f64::from(longest))
                    .round()
                    .max(1.0) as i32
            };
            image
                .scale_simple(
                    dimension(viewport.width_px),
                    dimension(viewport.height_px),
                    gdk_pixbuf::InterpType::Bilinear,
                )
                .ok_or("Cannot scale artwork for upload")?
        } else {
            image
        };
        let rgba = roonscape_renderer::pixbuf_rgba(&image);
        Ok(PreparedArtwork {
            palette,
            pigment_currents: Arc::new(pigment_currents),
            texture: self
                .uploader
                .rgba(image.width() as u32, image.height() as u32, &rgba)?,
            size: viewport,
            decoded_cap: max_dim,
            downscaled,
        })
    }

    fn now_playing(
        &mut self,
        presentation: &NowPlayingPresentation,
        viewport: Viewport,
    ) -> Result<PreparedNowPlaying<'window>, String> {
        let ordinary = NowPlayingLayout::for_composition_progress(presentation, viewport, 0.0);
        let lyrics = NowPlayingLayout::for_composition_progress(presentation, viewport, 1.0);
        let metadata = self.metadata(presentation, viewport, &ordinary, &lyrics)?;

        let ordinary_identity = self.identity(
            &presentation.tracked_output,
            Some(&presentation.tracked_zone),
            ordinary.identity_row,
            ordinary.typography.identity_px,
            false,
        )?;
        let lyric_identity = self.identity(
            &presentation.tracked_output,
            Some(&presentation.tracked_zone),
            lyrics.identity_row,
            lyrics.typography.identity_px,
            false,
        )?;

        let statuses = self.all_statuses(
            ordinary.status_indicator,
            ordinary.information.utility_width_px,
            false,
        )?;
        let mut digits = HashMap::new();
        for ch in "0123456789:-−".chars() {
            let layout =
                self.text
                    .layout(&ch.to_string(), Face::Time, ordinary.typography.time_px, 0);
            digits.insert(ch, self.text.rasterize(&layout, 1.0)?);
        }
        let time_height = digits[&'0'].height;
        let identity_height = ordinary_identity.height;
        let activity = if let Some(activity) = &presentation.activity {
            let width = ordinary.information.utility_width_px.saturating_sub(
                ordinary.activity_waveform_width_px + ordinary.activity_copy_gap_px,
            );
            Some((
                self.text.line(
                    activity.heading,
                    Face::UtilityStrong,
                    ordinary.typography.activity_heading_px,
                    width,
                    0,
                )?,
                self.text.line(
                    activity.detail,
                    Face::Utility,
                    ordinary.typography.activity_detail_px,
                    width,
                    0,
                )?,
            ))
        } else {
            None
        };

        let reel = if let Some(lyric_presentation) = &presentation.lyrics {
            let margin = (lyrics.typography.lyric_cue_px as f64 * 0.52).round() as f32;
            let upper_extent = metadata.masthead_height + margin;
            let primary_y = (lyrics.metadata_height_budget_px as f32 - upper_extent).max(0.0) / 3.0;
            let progress_height =
                (lyrics.progress_fill_height_px + lyrics.time_spacing_px) as f32 + time_height;
            let timing_height = lyrics.timing_height_px() as f32;
            let footer_top = lyrics.footer_anchor.bottom_viewport_y_px as f32
                - timing_height
                - lyrics.footer_gap_px as f32
                - identity_height;
            let progress_top = footer_top + (timing_height - progress_height) / 2.0;
            let top = lyrics.metadata_region_top_viewport_y_px as f32 + upper_extent;
            let bottom = progress_top - margin;
            let height = (bottom - top).max(1.0);
            let fade = (lyrics.typography.lyric_spacing_px as f32 * 0.65).min(height / 4.0);
            let available = (height - primary_y - fade).max(1.0) as f64;
            let blank = self.text.cue(
                "",
                lyrics.lyric_width_px,
                lyrics.typography.lyric_cue_px,
                available,
            )?;
            let gap = lyrics.typography.lyric_spacing_px as f32 * 0.42;
            let mut cues = BTreeMap::new();
            let current = lyric_presentation
                .current_index
                .min(lyric_presentation.timeline.len().saturating_sub(1));
            // Prepare enough complete cues on either side to cover two lyric
            // areas. Natural movement stays inside prepared context; seeks can
            // request a new neighborhood without rasterizing the entire song.
            for direction in [-1i32, 1] {
                let mut distance = 0.0;
                let mut index = current as i32 + if direction < 0 { -1 } else { 0 };
                while index >= 0
                    && (index as usize) < lyric_presentation.timeline.len()
                    && distance < height * 2.0
                {
                    let text = &lyric_presentation.timeline[index as usize];
                    let cue = if text.trim().is_empty() {
                        blank.clone()
                    } else {
                        self.text.cue(
                            text,
                            lyrics.lyric_width_px,
                            lyrics.typography.lyric_cue_px,
                            available,
                        )?
                    };
                    // LyricMotion collapses an entire blank run into one row.
                    if !text.trim().is_empty()
                        || index == current as i32
                        || (index > 0
                            && !lyric_presentation.timeline[index as usize - 1]
                                .trim()
                                .is_empty())
                    {
                        distance += cue.height + gap;
                    }
                    cues.insert(index as usize, cue);
                    index += direction;
                }
            }
            Some(PreparedReel {
                timeline_signature: lyric_presentation.timeline_signature,
                width: lyrics.lyric_width_px as f32,
                cues,
                blank,
                primary_y,
                top,
                bottom,
                fade,
                gap,
            })
        } else {
            None
        };

        Ok(PreparedNowPlaying {
            metadata,
            ordinary_identity,
            lyric_identity,
            statuses,
            digits,
            activity,
            reel,
            time_height,
        })
    }

    fn metadata(
        &mut self,
        presentation: &NowPlayingPresentation,
        viewport: Viewport,
        ordinary: &NowPlayingLayout,
        lyrics: &NowPlayingLayout,
    ) -> Result<PreparedMetadata<'window>, String> {
        let metadata = metadata_layout(presentation, viewport);
        let plan = metadata.fitting_group_plan(
            ordinary.information.musical_metadata_width_px,
            ordinary.metadata_height_budget_px,
            ordinary.metadata_fitting,
            |role, text, size| self.text.measure(role.into(), text, size),
        );
        let mut result = Vec::new();
        let mut ordinary_endpoints = Vec::new();
        let mut album_index = None;
        let mut top = (ordinary.metadata_region_top_viewport_y_px
            + ordinary.metadata_group_offset_px(plan.height_px)) as f32;
        let mut previous = None;
        for (line, face, role) in [
            (&plan.title, Face::Title, TextRole::Primary),
            (&plan.artist, Face::Artist, TextRole::Secondary),
            (&plan.album, Face::Album, TextRole::Secondary),
        ] {
            let Some(line) = line else {
                continue;
            };
            if let Some(previous) = previous {
                top += if previous == Face::Title {
                    plan.title_to_credit_gap_px
                } else {
                    plan.album_gap_px
                } as f32;
            }
            let native = self
                .text
                .layout(&line.lines.join("\n"), face, line.font_size_px, 0);
            let prepared = self.text.rasterize(&native, 1.0)?;
            if face == Face::Album {
                album_index = Some(result.len());
            } else {
                ordinary_endpoints.push((
                    role,
                    MetadataEndpoint {
                        words: self.text.words(&native, line.ellipsized)?,
                        size: line.font_size_px as f32,
                        y: top,
                        width: ordinary.information.musical_metadata_width_px as f32,
                    },
                ));
            }
            let height = prepared.height;
            result.push(TextAt {
                text: prepared,
                x: 0.0,
                y: top,
                role,
            });
            top += height;
            previous = Some(face);
        }
        let mut masthead = Vec::new();
        let mut movement = Vec::new();
        let mut top = 0.0;
        for (text, face, size, role) in [
            (
                &presentation.title,
                Face::Masthead,
                lyrics.typography.lyric_masthead_title_px,
                TextRole::Primary,
            ),
            (
                &presentation.artist,
                Face::Artist,
                lyrics.typography.lyric_masthead_artist_px,
                TextRole::Secondary,
            ),
        ] {
            if let Some(text) = text {
                if !masthead.is_empty() {
                    top +=
                        (lyrics.typography.lyric_masthead_artist_px as f64 * 0.25).round() as f32;
                }
                let native = self.text.layout(text, face, size, 0);
                let width = lyrics.information.musical_metadata_width_px;
                native.set_width(width.max(1) as i32 * gtk::pango::SCALE);
                native.set_single_paragraph_mode(true);
                native.set_ellipsize(gtk::pango::EllipsizeMode::End);
                let prepared = self.text.rasterize(&native, 1.0)?;
                let index = ordinary_endpoints
                    .iter()
                    .position(|(ordinary_role, _)| *ordinary_role == role)
                    .expect("ordinary metadata has the same Title and Artist roles");
                let (_, ordinary) = ordinary_endpoints.remove(index);
                movement.push(MetadataMovement::new(
                    ordinary,
                    MetadataEndpoint {
                        words: self.text.words(&native, false)?,
                        size: size as f32,
                        y: lyrics.metadata_region_top_viewport_y_px as f32 + top,
                        width: width as f32,
                    },
                    role,
                ));
                let height = prepared.height;
                masthead.push(TextAt {
                    text: prepared,
                    x: 0.0,
                    y: top,
                    role,
                });
                top += height;
            }
        }
        Ok(PreparedMetadata {
            ordinary: result,
            masthead,
            masthead_height: top,
            album_index,
            album_displacement: movement
                .last()
                .map_or(0.0, |movement| movement.compact.y - movement.ordinary.y),
            movement,
        })
    }

    fn identity(
        &self,
        output: &str,
        zone: Option<&str>,
        layout: IdentityRowLayout,
        size: u32,
        status_screen: bool,
    ) -> Result<PreparedIdentity<'window>, String> {
        let label_face = if status_screen {
            Face::StatusScreenStrong
        } else {
            Face::IdentityLabel
        };
        let name_face = if status_screen {
            Face::StatusScreenStrong
        } else {
            Face::IdentityName
        };
        let mut text = Vec::new();
        let mut x = 0.0;
        let mut height = 0.0f32;
        let mut separator = None;
        for (label, name, budget) in [
            ("OUTPUT", Some(output), layout.output_phrase_max_width_px),
            ("ZONE", zone, layout.zone_phrase_max_width_px),
        ] {
            let Some(name) = name else {
                continue;
            };
            if !text.is_empty() {
                x += layout.phrase_gap_px as f32;
                separator = Some(Rect::new(
                    x,
                    0.0,
                    layout.separator_size_px as f32,
                    layout.separator_size_px as f32,
                ));
                x += (layout.separator_size_px + layout.phrase_gap_px) as f32;
            }
            let label_layout = self.text.layout(
                label,
                label_face,
                layout.label_px,
                layout.label_letter_spacing_px,
            );
            let label = self.text.rasterize(&label_layout, 1.0)?;
            let name_width = budget
                .saturating_sub(label.width.ceil() as u32 + layout.label_gap_px)
                .max(1);
            let name = self.text.line(name, name_face, size, name_width, 0)?;
            let baseline = label.baseline.max(name.baseline);
            let label_y = baseline - label.baseline;
            let name_y = baseline - name.baseline;
            height = height.max(label_y + label.height).max(name_y + name.height);
            let name_x = x + label.width + layout.label_gap_px as f32;
            text.push(TextAt {
                text: label,
                x,
                y: label_y,
                role: TextRole::Muted,
            });
            x = name_x + name.width;
            text.push(TextAt {
                text: name,
                x: name_x,
                y: name_y,
                role: TextRole::IdentityName,
            });
        }
        if let Some(separator) = &mut separator {
            separator.y = (height - separator.height) / 2.0;
        }
        Ok(PreparedIdentity {
            text,
            separator,
            height,
        })
    }

    fn all_statuses(
        &self,
        layout: StatusIndicatorLayout,
        width: u32,
        status_screen: bool,
    ) -> Result<Vec<(StatusIndicatorSymbol, PreparedStatus<'window>)>, String> {
        let mut statuses = Vec::new();
        for (symbol, label) in [
            (StatusIndicatorSymbol::Playing, "PLAYING"),
            (StatusIndicatorSymbol::Paused, "PAUSED"),
            (StatusIndicatorSymbol::Starting, "STARTING"),
            (StatusIndicatorSymbol::Idle, "IDLE"),
            (
                StatusIndicatorSymbol::AuthorizationRequired,
                "AUTHORIZATION REQUIRED",
            ),
            (StatusIndicatorSymbol::Disconnected, "DISCONNECTED"),
            (
                StatusIndicatorSymbol::OutputUnavailable,
                "OUTPUT UNAVAILABLE",
            ),
        ] {
            statuses.push((
                symbol,
                self.status(symbol, label, layout, width, status_screen)?,
            ));
        }
        Ok(statuses)
    }

    fn status(
        &self,
        symbol: StatusIndicatorSymbol,
        label: &str,
        layout: StatusIndicatorLayout,
        width: u32,
        status_screen: bool,
    ) -> Result<PreparedStatus<'window>, String> {
        let key = format!("{symbol:?}|{label}|{layout:?}|{width}|{status_screen}");
        let mut statuses = self.statuses.borrow_mut();
        if let Some(index) = statuses.iter().position(|(cached, _)| cached == &key) {
            let entry = statuses.remove(index).unwrap();
            let result = entry.1.clone();
            statuses.push_back(entry);
            return Ok(result);
        }
        let face = if status_screen {
            Face::StatusScreenStatus
        } else {
            Face::Status
        };
        let label = self.text.line(
            label,
            face,
            layout.font_px,
            width.saturating_sub(layout.symbol_size_px + layout.symbol_gap_px),
            layout.letter_spacing_px,
        )?;
        let circular = layout.decoration == StatusIndicatorDecoration::Circle;
        let glyph = self.mask(layout.symbol_size_px, |context| {
            crate::status_glyph::paint_glyph(
                context,
                layout.symbol_size_px as i32,
                layout.symbol_size_px as i32,
                symbol,
                0.0,
                if circular { 0.44 } else { 1.0 },
            );
            Ok(())
        })?;
        let circle = if circular {
            Some(self.mask(layout.symbol_size_px, |context| {
                let size = layout.symbol_size_px as f64;
                context.arc(
                    size / 2.0,
                    size / 2.0,
                    size / 2.0 - 0.5,
                    0.0,
                    std::f64::consts::TAU,
                );
                context.set_source_rgba(1.0, 1.0, 1.0, 0.08);
                context.fill_preserve().map_err(|e| e.to_string())?;
                context.set_source_rgba(1.0, 1.0, 1.0, 0.48);
                context.set_line_width(1.0);
                context.stroke().map_err(|e| e.to_string())
            })?)
        } else {
            None
        };
        let prepared = PreparedStatus {
            label,
            glyph,
            circle,
            layout,
        };
        if statuses.len() >= 28 {
            statuses.pop_front();
        }
        statuses.push_back((key, prepared.clone()));
        Ok(prepared)
    }

    fn mask(
        &self,
        size: u32,
        paint: impl FnOnce(&cairo::Context) -> Result<(), String>,
    ) -> Result<Texture<'window>, String> {
        let pixels = (size as f64 * self.scale).ceil() as i32;
        let surface = cairo::ImageSurface::create(cairo::Format::A8, pixels, pixels)
            .map_err(|e| e.to_string())?;
        surface.set_device_scale(self.scale, self.scale);
        let context = cairo::Context::new(&surface).map_err(|e| e.to_string())?;
        context.set_source_rgba(1.0, 1.0, 1.0, 1.0);
        paint(&context)?;
        drop(context);
        let stride = surface.stride() as usize;
        let data = surface.take_data().map_err(|e| e.to_string())?;
        let mask: Vec<_> = data
            .chunks_exact(stride)
            .flat_map(|row| row[..pixels as usize].iter().copied())
            .collect();
        self.uploader.mask(pixels as u32, pixels as u32, &mask)
    }

    fn status_screen(
        &mut self,
        presentation: &StatusScreen,
        viewport: Viewport,
    ) -> Result<PreparedStatusScreen<'window>, String> {
        let layout = StatusScreenLayout::for_viewport(viewport);
        let mut text = Vec::new();
        for (value, face, sizes, slot, role) in [
            (
                Some(presentation.heading),
                Face::StatusScreenHeading,
                layout.heading_font,
                layout.heading_slot,
                TextRole::Primary,
            ),
            (
                presentation.explanation,
                Face::StatusScreenUtility,
                layout.explanation_font,
                layout.explanation_slot,
                TextRole::Muted,
            ),
        ] {
            if let Some(value) = value {
                let size = sizes.fitting_font_size(|size| {
                    self.text.measure(face, value, size).0 <= layout.text_width_px()
                });
                let prepared = self
                    .text
                    .line(value, face, size, layout.text_width_px(), 0)?;
                let top = slot.top_viewport_y_px as f32;
                text.push(TextAt {
                    text: prepared,
                    x: layout.text_left_viewport_x_px as f32,
                    y: top,
                    role,
                });
            }
        }
        let statuses = self.all_statuses(layout.status_indicator, layout.text_width_px(), true)?;
        let identity = if let Some(identity) = &presentation.identity {
            let (output, zone) = match identity {
                PresentationIdentity::OutputAndZone {
                    tracked_output,
                    tracked_zone,
                } => (tracked_output.as_str(), Some(tracked_zone.as_str())),
                PresentationIdentity::OutputOnly { tracked_output } => {
                    (tracked_output.as_str(), None)
                }
            };
            let label_px = (layout.identity_px as f64 * 0.84).round() as u32;
            let separator_size_px = IdentityRowLayout::separator_diameter_px(layout.identity_px);
            let gap = layout.identity_gap_px.div_ceil(2);
            let width = layout
                .identity_width_px
                .saturating_sub(separator_size_px + gap * 2)
                / 2;
            let row = IdentityRowLayout {
                output_phrase_max_width_px: if zone.is_some() {
                    width
                } else {
                    layout.identity_width_px
                },
                zone_phrase_max_width_px: width,
                phrase_gap_px: gap,
                label_px,
                label_letter_spacing_px: IdentityRowLayout::tracked_label_letter_spacing_px(
                    label_px,
                ),
                label_gap_px: label_px / 2,
                separator_size_px,
            };
            Some(self.identity(output, zone, row, layout.identity_px, true)?)
        } else {
            None
        };
        Ok(PreparedStatusScreen {
            text,
            statuses,
            identity,
        })
    }
}

fn artwork_key(presentation: &Presentation) -> Option<(&str, Option<u64>)> {
    match presentation {
        Presentation::NowPlaying(value) => value
            .artwork_path
            .as_deref()
            .map(|path| (path, value.artwork_revision)),
        Presentation::StatusScreen(_) => None,
    }
}

/// Only fields that require new text or geometry participate in preparation.
/// Live timing and status use already prepared numeric and status sprites.
pub(crate) fn content_key(presentation: &Presentation) -> Presentation {
    let mut key = presentation.clone();
    if let Presentation::NowPlaying(value) = &mut key {
        value.artwork_path = None;
        value.artwork_revision = None;
        value.progress = None;
        value.playback_position_seconds = None;
        value.timing_grace_active = false;
        value.status = roonscape_renderer::StatusIndicator {
            label: "PLAYING",
            symbol: StatusIndicatorSymbol::Playing,
            motion: roonscape_renderer::StatusIndicatorMotion::Static,
            emphasis: roonscape_renderer::StatusIndicatorEmphasis::FullAccent,
        };
        value.lyric_information = roonscape_renderer::LyricInformation::Pending;
        if let Some(lyrics) = &mut value.lyrics {
            lyrics.preparing = false;
            lyrics.handoff = None;
        }
    }
    key
}

pub(crate) fn preparation_key(presentation: &Presentation) -> Presentation {
    let mut key = content_key(presentation);
    if let (Presentation::NowPlaying(target), Presentation::NowPlaying(source)) =
        (&mut key, presentation)
    {
        target.artwork_path.clone_from(&source.artwork_path);
        target.artwork_revision = source.artwork_revision;
    }
    key
}

pub(crate) fn preparation_key_matches(key: &Presentation, incoming: &Presentation) -> bool {
    match (key, incoming) {
        (Presentation::StatusScreen(a), Presentation::StatusScreen(b)) => a == b,
        (Presentation::NowPlaying(a), Presentation::NowPlaying(b)) => {
            let NowPlayingPresentation {
                layout_flip,
                title,
                artist,
                album,
                tracked_output,
                tracked_zone,
                status: _,
                progress: _,
                playback_position_seconds: _,
                timing_grace_active: _,
                activity,
                artwork_revision,
                artwork_path,
                lyrics,
                lyric_information: _,
            } = b;
            a.layout_flip == *layout_flip
                && a.title == *title
                && a.artist == *artist
                && a.album == *album
                && a.tracked_output == *tracked_output
                && a.tracked_zone == *tracked_zone
                && a.activity == *activity
                && a.artwork_revision == *artwork_revision
                && a.artwork_path == *artwork_path
                && match (&a.lyrics, lyrics) {
                    (None, None) => true,
                    (Some(ka), Some(kb)) => {
                        ka.timeline_signature == kb.timeline_signature
                            && ka.current_index == kb.current_index
                            && (Arc::ptr_eq(&ka.timeline, &kb.timeline)
                                || ka.timeline == kb.timeline)
                    }
                    _ => false,
                }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lyric_presentation(position: f64) -> Presentation {
        let mut snapshot = roonscape_renderer::parse_snapshot(include_str!(
            "../../shared/fixtures/lyrics-reel-lift-tour.json"
        ))
        .unwrap();
        snapshot.playback = Some(roonscape_renderer::Playback::Paused);
        snapshot
            .timing
            .as_mut()
            .unwrap()
            .position
            .as_mut()
            .unwrap()
            .seconds = position;
        roonscape_renderer::presentation_from_snapshot(&snapshot).unwrap()
    }

    #[test]
    fn advancing_handoff_reuses_prepared_content_until_the_cue_neighborhood_changes() {
        let before = lyric_presentation(2.9);
        for position in [3.2, 3.4] {
            let approaching = lyric_presentation(position);
            assert_eq!(preparation_key(&before), preparation_key(&approaching));
            assert_eq!(content_key(&before), content_key(&approaching));
        }
        let next_cue = lyric_presentation(3.5);
        assert_ne!(preparation_key(&before), preparation_key(&next_cue));
    }
}

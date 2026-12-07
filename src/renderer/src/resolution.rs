use std::borrow::Cow;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::presentation::trackless_status_screen;
use crate::{PaletteError, Presentation, PresentationPalette, StatusIndicator};

#[derive(Debug)]
pub struct ArtworkResolutionError {
    path: PathBuf,
    source: PaletteError,
}

impl fmt::Display for ArtworkResolutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "could not decode or derive a palette from artwork at {}: {}",
            self.path.display(),
            self.source
        )
    }
}

impl Error for ArtworkResolutionError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.source)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedPresentation {
    pub presentation: Presentation,
    pub palette: PresentationPalette,
}

impl ResolvedPresentation {
    pub fn status(&self) -> &StatusIndicator {
        match &self.presentation {
            Presentation::NowPlaying(now_playing) => &now_playing.status,
            Presentation::StatusScreen(status_screen) => &status_screen.status,
        }
    }
}

pub fn resolve_presentation(
    presentation: &Presentation,
    repository_root: &Path,
) -> ResolvedPresentation {
    resolve_presentation_with_artwork(presentation, repository_root)
        .unwrap_or_else(|_| resolve_without_artwork_palette(presentation))
}

pub fn resolve_capture_presentation(
    presentation: &Presentation,
    repository_root: &Path,
) -> Result<ResolvedPresentation, ArtworkResolutionError> {
    resolve_presentation_with_artwork(presentation, repository_root)
}

fn resolve_presentation_with_artwork(
    presentation: &Presentation,
    repository_root: &Path,
) -> Result<ResolvedPresentation, ArtworkResolutionError> {
    let Presentation::NowPlaying(now_playing) = presentation else {
        return Ok(ResolvedPresentation {
            presentation: presentation.clone(),
            palette: PresentationPalette::fallback(),
        });
    };
    let Some(artwork_path) = now_playing.artwork_path.as_deref() else {
        return Ok(resolve_without_artwork_palette(presentation));
    };
    let artwork_path = repository_root.join(artwork_path);
    match PresentationPalette::from_artwork(&artwork_path) {
        Ok(palette) => Ok(ResolvedPresentation {
            presentation: presentation.clone(),
            palette,
        }),
        Err(source) => Err(ArtworkResolutionError {
            path: artwork_path,
            source,
        }),
    }
}

fn resolve_without_artwork_palette(presentation: &Presentation) -> ResolvedPresentation {
    resolve_presentation_with_palette(presentation, None)
}

/// Apply a prepared artwork palette to the latest content without cloning when
/// the presentation already satisfies the palette contract.
pub fn resolve_presentation_ref<'a>(
    presentation: &'a Presentation,
    palette: Option<PresentationPalette>,
) -> (Cow<'a, Presentation>, PresentationPalette) {
    if let Some(palette) = palette {
        return (Cow::Borrowed(presentation), palette);
    }
    let Presentation::NowPlaying(now_playing) = presentation else {
        return (Cow::Borrowed(presentation), PresentationPalette::fallback());
    };
    if !now_playing.has_usable_metadata() {
        return (
            Cow::Owned(Presentation::StatusScreen(trackless_status_screen(
                now_playing,
            ))),
            PresentationPalette::fallback(),
        );
    }
    if now_playing.artwork_revision.is_none() && now_playing.artwork_path.is_none() {
        return (Cow::Borrowed(presentation), PresentationPalette::fallback());
    }

    let mut now_playing = now_playing.clone();
    now_playing.artwork_revision = None;
    now_playing.artwork_path = None;

    (
        Cow::Owned(Presentation::NowPlaying(now_playing)),
        PresentationPalette::fallback(),
    )
}

/// Apply a prepared artwork palette to the latest content, retaining the
/// ordinary missing/unusable-artwork fallback contract.
pub fn resolve_presentation_with_palette(
    presentation: &Presentation,
    palette: Option<PresentationPalette>,
) -> ResolvedPresentation {
    let (presentation, palette) = resolve_presentation_ref(presentation, palette);
    ResolvedPresentation {
        presentation: presentation.into_owned(),
        palette,
    }
}

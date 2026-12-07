//! Qt owns windowing and display scheduling; Rust submits immutable scene data.
//! Uploads borrow the window so every preparation thread and texture must finish
//! before Qt tears down its shared graphics context.

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_void};
use std::marker::PhantomData;
use std::path::Path;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use roonscape_renderer::{
    LayoutFlip, LayoutOffset, NowPlayingLayout, PalettePreference, PigmentCurrents,
    PresentationPalette, Rgb, Viewport,
};

#[repr(C)]
struct NativeWindow {
    _opaque: [u8; 0],
}
#[repr(C)]
struct NativeTexture {
    _opaque: [u8; 0],
}

#[repr(C)]
struct NativeUpload {
    _opaque: [u8; 0],
}

#[repr(C)]
struct NativeImage {
    _opaque: [u8; 0],
}

pub(crate) struct DecodedImage {
    native: NonNull<NativeImage>,
    pub size: Viewport,
    pub intrinsic_size: Viewport,
    pub has_alpha: bool,
    pub stride: u32,
    pub channels: u32,
}

impl DecodedImage {
    #[allow(dead_code)]
    pub fn open(path: &Path) -> Result<Self, String> {
        use std::os::unix::ffi::OsStrExt;
        let path = CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        let (mut width, mut height) = (0, 0);
        let native =
            NonNull::new(unsafe { rs_image_decode(path.as_ptr(), &mut width, &mut height) })
                .ok_or_else(|| "Artwork could not be decoded".to_owned())?;
        Ok(Self {
            native,
            size: Viewport::new(width, height),
            intrinsic_size: Viewport::new(width, height),
            has_alpha: unsafe { rs_image_has_alpha(native.as_ptr()) },
            stride: unsafe { rs_image_stride(native.as_ptr()) },
            channels: unsafe { rs_image_channels(native.as_ptr()) },
        })
    }

    pub fn exceeds_cap(&self, max_dim: u32) -> bool {
        max_dim > 0 && self.size.width_px.max(self.size.height_px) > max_dim
    }

    pub fn fit(mut self, max_dim: u32) -> Result<Self, String> {
        if self.exceeds_cap(max_dim) {
            if !unsafe {
                rs_image_fit(
                    self.native.as_ptr(),
                    max_dim,
                    &mut self.size.width_px,
                    &mut self.size.height_px,
                )
            } {
                return Err("Cannot scale artwork for upload".into());
            }
            self.stride = unsafe { rs_image_stride(self.native.as_ptr()) };
        }
        Ok(self)
    }

    pub fn palette_image(&self) -> Result<Self, String> {
        let native = NonNull::new(unsafe { rs_image_palette(self.native.as_ptr()) })
            .ok_or("Cannot prepare artwork palette pixels")?;
        Ok(Self {
            native,
            size: self.size,
            intrinsic_size: self.intrinsic_size,
            has_alpha: self.has_alpha,
            stride: unsafe { rs_image_stride(native.as_ptr()) },
            channels: unsafe { rs_image_channels(native.as_ptr()) },
        })
    }

    pub fn pixels(&self) -> &[u8] {
        // The owned RGB/RGBA image is immutable, including initialized row padding.
        unsafe {
            std::slice::from_raw_parts(
                rs_image_pixels(self.native.as_ptr()),
                self.stride as usize * self.size.height_px as usize,
            )
        }
    }
}

// QImage owns immutable pixels and supports destruction on another thread.
unsafe impl Send for DecodedImage {}

impl AsRef<[u8]> for DecodedImage {
    fn as_ref(&self) -> &[u8] {
        self.pixels()
    }
}

impl Drop for DecodedImage {
    fn drop(&mut self) {
        unsafe { rs_image_delete(self.native.as_ptr()) };
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
#[repr(C)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn viewport(viewport: Viewport) -> Self {
        Self::new(
            0.0,
            0.0,
            viewport.width_px as f32,
            viewport.height_px as f32,
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
#[repr(C)]
pub(crate) struct Color {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
}

impl Color {
    pub fn new(rgb: Rgb, alpha: f32) -> Self {
        Self {
            red: f32::from(rgb.red) / 255.0,
            green: f32::from(rgb.green) / 255.0,
            blue: f32::from(rgb.blue) / 255.0,
            alpha,
        }
    }
}

#[derive(Clone, Copy, serde::Serialize)]
#[repr(C)]
pub(crate) struct GraphicGeometry {
    pub artwork_bounds: Rect,
    pub plate_bounds: Rect,
    pub background: Color,
    pub border: Color,
    pub plate: Color,
    pub quiet: Color,
    pub muted: Color,
    pub origin: u32,
    pub step_x: u32,
    pub step_y: u32,
    pub border_width: f32,
    pub shadow_radius: f32,
    pub shadow_y: f32,
    pub shadow_alpha: f32,
    pub weight: f32,
    pub artwork_opacity: f32,
}

impl Default for GraphicGeometry {
    fn default() -> Self {
        Self {
            artwork_bounds: Rect::default(),
            plate_bounds: Rect::default(),
            background: Color::default(),
            border: Color::default(),
            plate: Color::default(),
            quiet: Color::default(),
            muted: Color::default(),
            origin: 0,
            step_x: 0,
            step_y: 0,
            border_width: 0.0,
            shadow_radius: 0.0,
            shadow_y: 0.0,
            shadow_alpha: 0.0,
            weight: 0.0,
            artwork_opacity: 1.0,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Graphic<'window> {
    pub artwork: Option<Texture<'window>>,
    pub gradient: Option<Texture<'window>>,
    pub noise: Option<Texture<'window>>,
    pub geometry: GraphicGeometry,
    pub pigment_currents: Option<PigmentCurrentsFrame>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
struct RawPigmentCurrents {
    pool_motion: [[f32; 4]; 6],
    pool_color_radius: [[f32; 4]; 6],
    palette: [[f32; 3]; 3],
    flow_broad: [f32; 4],
    flow_detail: [f32; 4],
    rail_bounds: [f32; 2],
    contrast_luminance: f32,
    live: f32,
    mirrored: bool,
    light_palette: bool,
    dark_palette_only: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PigmentCurrentsFrame {
    raw: RawPigmentCurrents,
    pub seconds: f64,
    pub live: f32,
    pub mirrored: bool,
}

impl PigmentCurrentsFrame {
    pub(crate) fn new(
        currents: &PigmentCurrents,
        palette: PresentationPalette,
        preference: PalettePreference,
        viewport: Viewport,
        flip: LayoutFlip,
        time: Duration,
        live: f32,
    ) -> Self {
        let pools = currents.evaluate(
            time,
            viewport,
            NowPlayingLayout::ordinary_artwork_reservation_px(viewport),
        );
        let (flow_broad, flow_detail) = currents.flow_offsets(time);
        let rail = NowPlayingLayout::lyrics_rail_transition_px(viewport);
        let width = viewport.width_px as f32;
        let stops = [
            palette.artwork_field,
            palette.background,
            palette.metadata_field,
        ];
        let primary_luminance = palette.primary_text.relative_luminance();
        let secondary_luminance = palette.secondary_text.relative_luminance();
        let light_palette = primary_luminance < palette.background.relative_luminance();
        let dark_palette_only = matches!(preference, PalettePreference::DarkOnly);
        // Inset the WCAG bound for the half-float texture, sRGB interpolation,
        // and up to 1.5 sRGB LSBs from compositing dither and output rounding.
        let contrast_luminance = if light_palette {
            let minimum = (7.0 * (primary_luminance + 0.05) - 0.05)
                .max(3.5 * (secondary_luminance + 0.05) - 0.05);
            (minimum + 0.014).min(1.0)
        } else {
            let maximum = ((primary_luminance + 0.05) / 7.0 - 0.05)
                .min((secondary_luminance + 0.05) / 3.5 - 0.05);
            let ceiling = if dark_palette_only { 0.038 } else { 1.0 };
            (maximum - 0.004).clamp(0.0, ceiling)
        };
        let live = live.clamp(0.0, 1.0);
        let mirrored = flip == LayoutFlip::ArtworkRight;
        Self {
            raw: RawPigmentCurrents {
                pool_motion: pools.map(|pool| {
                    let [x, y] = pool.position;
                    let [dx, dy] = pool.tangent;
                    let scale = (std::f64::consts::LOG2_E.sqrt() / f64::from(pool.radius)) as f32;
                    [x, y, dx * scale, dy * scale]
                }),
                pool_color_radius: pools.map(|pool| {
                    let lab = pool.color;
                    [
                        lab.lightness as f32,
                        lab.a as f32,
                        lab.b as f32,
                        pool.radius,
                    ]
                }),
                palette: stops.map(|stop| stop.linear_rgb().map(|channel| channel as f32)),
                flow_broad,
                flow_detail,
                rail_bounds: [rail.start as f32 / width, rail.end as f32 / width],
                contrast_luminance: contrast_luminance as f32,
                live,
                mirrored,
                light_palette,
                dark_palette_only,
            },
            seconds: time.as_secs_f64(),
            live,
            mirrored,
        }
    }
}

impl Graphic<'_> {
    pub fn clear_artwork(&mut self) {
        self.artwork = None;
        self.geometry.artwork_bounds = Rect::default();
        self.geometry.plate_bounds = Rect::default();
        self.geometry.artwork_opacity = 0.0;
    }
}

// Numeric values are shared with the native sprite shader and evidence JSON.
#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[repr(u32)]
#[serde(into = "u32")]
pub(crate) enum SpriteKind {
    #[default]
    RoundedRect = 0,
    AlphaMask = 1,
    #[cfg(test)]
    Image = 2,
    TextWithForeground = 3,
    Progress = 4,
}

impl From<SpriteKind> for u32 {
    fn from(kind: SpriteKind) -> Self {
        kind as Self
    }
}

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize)]
#[repr(C)]
pub(crate) struct SpriteGeometry {
    pub bounds: Rect,
    pub uv: Rect,
    pub clip: Rect,
    pub color: Color,
    pub secondary: Color,
    pub radius: f32,
    pub angle: f32,
    pub fade_top: f32,
    pub fade_top_origin: f32,
    pub fade_bottom: f32,
    pub dimming: f32,
    pub kind: SpriteKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Field {
    Title,
    Artist,
    Album,
    Status,
    OutputLabel,
    Output,
    ZoneLabel,
    Zone,
    Separator,
}

impl Field {
    pub(crate) fn is_identity(self) -> bool {
        matches!(
            self,
            Self::OutputLabel | Self::Output | Self::ZoneLabel | Self::Zone | Self::Separator
        )
    }
}

#[derive(Clone, Default)]
pub(crate) struct Sprite<'window> {
    pub field: Option<Field>,
    pub texture: Option<Texture<'window>>,
    pub foreground: Option<Texture<'window>>,
    pub geometry: SpriteGeometry,
    pub tiles: Option<Arc<[TextTile<'window>]>>,
}

/// Tile bounds are fractions of the complete text raster. UVs exclude the
/// neighboring pixel gutter retained for linear filtering at tile boundaries.
#[derive(Clone)]
pub(crate) struct TextTile<'window> {
    pub texture: Texture<'window>,
    pub foreground: Option<Texture<'window>>,
    pub bounds: Rect,
    pub uv: Rect,
}

#[derive(Clone, Default)]
pub(crate) struct Scene<'window> {
    pub graphics: Vec<Graphic<'window>>,
    pub sprites: Vec<Sprite<'window>>,
}

impl Scene<'_> {
    pub fn fade_artwork(&mut self, opacity: f32) {
        if opacity == 1.0 {
            return;
        }
        for graphic in &mut self.graphics {
            if graphic.geometry.artwork_bounds.width == 0.0 {
                continue;
            }
            if opacity <= 0.0 {
                graphic.clear_artwork();
            } else {
                graphic.geometry.artwork_opacity *= opacity;
            }
        }
    }

    pub fn apply_oled_protection(
        &mut self,
        physical_offset: LayoutOffset,
        device_scale: f64,
        opacity: f32,
    ) {
        let x = (physical_offset.x / device_scale) as f32;
        let y = (physical_offset.y / device_scale) as f32;
        let translate = |rect: &mut Rect| {
            rect.x += x;
            rect.y += y;
        };
        for graphic in &mut self.graphics {
            if graphic.geometry.artwork_bounds.width > 0.0 {
                translate(&mut graphic.geometry.artwork_bounds);
                translate(&mut graphic.geometry.plate_bounds);
            }
            graphic.geometry.weight *= opacity;
        }
        for sprite in &mut self.sprites {
            translate(&mut sprite.geometry.bounds);
            translate(&mut sprite.geometry.clip);
            if sprite.geometry.fade_top_origin > 0.0 {
                sprite.geometry.fade_top_origin += y;
            }
            sprite.geometry.dimming = 1.0 - opacity;
        }
    }
}

#[repr(C)]
struct RawGraphic {
    artwork: *const NativeTexture,
    gradient: *const NativeTexture,
    noise: *const NativeTexture,
    geometry: GraphicGeometry,
    pigment_currents: RawPigmentCurrents,
    has_pigment_currents: bool,
}
#[repr(C)]
struct RawSprite {
    texture: *const NativeTexture,
    foreground: *const NativeTexture,
    geometry: SpriteGeometry,
}
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Callbacks {
    context: *mut c_void,
    update: Option<unsafe extern "C" fn(*mut c_void, i64, u32, u32, u32)>,
    input: Option<unsafe extern "C" fn(*mut c_void, i32)>,
    painted: Option<unsafe extern "C" fn(*mut c_void, u64, u64, i64)>,
    render: Option<unsafe extern "C" fn(*mut c_void, i64, u32, u32, u32, f64)>,
}

unsafe extern "C" {
    fn rs_window_new(
        width: u32,
        height: u32,
        fullscreen: bool,
        callbacks: Callbacks,
    ) -> *mut NativeWindow;
    fn rs_window_callbacks(window: *mut NativeWindow, callbacks: Callbacks);
    fn rs_window_run(window: *mut NativeWindow) -> i32;
    fn rs_window_delete(window: *mut NativeWindow);
    fn rs_window_quit(window: *mut NativeWindow);
    fn rs_window_wake(window: *mut NativeWindow);
    fn rs_window_animate(window: *mut NativeWindow, active: bool);
    fn rs_window_render_animate(window: *mut NativeWindow, active: bool);
    fn rs_window_render_wake_after(window: *mut NativeWindow, milliseconds: i32);
    fn rs_window_watch(window: *mut NativeWindow, fd: i32, event: i32);
    fn rs_window_size(window: *mut NativeWindow, width: *mut u32, height: *mut u32);
    fn rs_window_scale(window: *mut NativeWindow) -> f64;
    fn rs_window_icon(window: *mut NativeWindow, rgba: *const u8, width: u32, height: u32);
    fn rs_window_timer(window: *mut NativeWindow, milliseconds: u32, event: i32);
    fn rs_window_timer_once(window: *mut NativeWindow, milliseconds: u32, event: i32);
    #[cfg(test)]
    fn rs_window_resize(window: *mut NativeWindow, width: u32, height: u32);
    fn rs_texture_maximum_size(window: *mut NativeWindow) -> u32;
    fn rs_window_scene(
        window: *mut NativeWindow,
        graphics: *const RawGraphic,
        graphic_count: usize,
        sprites: *const RawSprite,
        sprite_count: usize,
        direct: bool,
        paint_notification: u8,
    ) -> u64;
    fn rs_clock_micros() -> i64;
    fn rs_texture_upload(
        window: *mut NativeWindow,
        width: u32,
        height: u32,
        format: u32,
        pixels: *const c_void,
    ) -> *mut NativeTexture;
    fn rs_texture_upload_start(
        window: *mut NativeWindow,
        width: u32,
        height: u32,
        format: u32,
        pixels: *const c_void,
    ) -> *mut NativeUpload;
    fn rs_texture_upload_finish(pending: *mut NativeUpload) -> *mut NativeTexture;
    fn rs_image_palette(image: *const NativeImage) -> *mut NativeImage;
    fn rs_image_channels(image: *const NativeImage) -> u32;
    fn rs_image_decode(path: *const c_char, width: *mut u32, height: *mut u32) -> *mut NativeImage;
    fn rs_image_fit(
        image: *mut NativeImage,
        max_dim: u32,
        width: *mut u32,
        height: *mut u32,
    ) -> bool;
    fn rs_image_stride(image: *const NativeImage) -> u32;
    fn rs_image_has_alpha(image: *const NativeImage) -> bool;
    fn rs_image_pixels(image: *const NativeImage) -> *const u8;
    fn rs_image_delete(image: *mut NativeImage);
    #[cfg(test)]
    fn rs_texture_size(texture: *const NativeTexture, width: *mut u32, height: *mut u32);
    fn rs_texture_delete(texture: *mut NativeTexture);
    fn rs_window_error(window: *mut NativeWindow) -> *const c_char;
    #[cfg(test)]
    fn rs_window_capture(window: *mut NativeWindow, output: *mut u8, length: usize) -> bool;
    #[cfg(test)]
    fn rs_window_request_capture(window: *mut NativeWindow);
}

pub(crate) fn clock_micros() -> i64 {
    unsafe { rs_clock_micros() }
}

#[derive(Clone, Copy)]
pub(crate) struct PaintedFrame {
    pub scene: u64,
    pub frame: u64,
    pub time_micros: i64,
}

pub(crate) trait WindowEvents: Send {
    fn render(&mut self, _frame: &RenderFrame<'_>) {}
    fn update(&mut self, window: &Window, now: i64, viewport: Viewport, refresh_millihertz: u32);
    fn input(&mut self, window: &Window, event: i32);
    fn painted(&mut self, window: &Window, frame: PaintedFrame);
}

pub(crate) struct Window {
    native: NonNull<NativeWindow>,
    _gui_thread: PhantomData<Rc<()>>,
}

impl Window {
    pub fn new(viewport: Viewport, fullscreen: bool) -> Result<Self, String> {
        let native = NonNull::new(unsafe {
            rs_window_new(
                viewport.width_px,
                viewport.height_px,
                fullscreen,
                Callbacks::default(),
            )
        })
        .ok_or("Cannot initialize the Renderer window")?;
        Ok(Self {
            native,
            _gui_thread: PhantomData,
        })
    }

    pub fn run(&self, events: &mut impl WindowEvents) -> Result<(), String> {
        struct Context<'a> {
            window: &'a Window,
            events: Mutex<&'a mut dyn WindowEvents>,
            panic: Mutex<Option<Box<dyn std::any::Any + Send>>>,
            native: NonNull<NativeWindow>,
            scratch: Mutex<RawSceneScratch>,
        }
        unsafe fn dispatch(
            pointer: *mut c_void,
            event: impl FnOnce(&mut dyn WindowEvents, &Window),
        ) {
            let context = unsafe { &*pointer.cast::<Context<'_>>() };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                event(
                    &mut **context.events.lock().unwrap_or_else(|e| e.into_inner()),
                    context.window,
                );
            }));
            if let Err(panic) = result {
                *context.panic.lock().unwrap_or_else(|e| e.into_inner()) = Some(panic);
                context.window.quit();
            }
        }
        unsafe extern "C" fn update(
            pointer: *mut c_void,
            now: i64,
            width: u32,
            height: u32,
            rate: u32,
        ) {
            if width == 0 || height == 0 {
                return;
            }
            unsafe {
                dispatch(pointer, |events, window| {
                    events.update(window, now, Viewport::new(width, height), rate)
                })
            }
        }
        unsafe extern "C" fn input(pointer: *mut c_void, event: i32) {
            unsafe { dispatch(pointer, |events, window| events.input(window, event)) }
        }
        unsafe extern "C" fn painted(
            pointer: *mut c_void,
            scene: u64,
            frame: u64,
            time_micros: i64,
        ) {
            unsafe {
                dispatch(pointer, |events, window| {
                    events.painted(
                        window,
                        PaintedFrame {
                            scene,
                            frame,
                            time_micros,
                        },
                    )
                })
            }
        }
        unsafe extern "C" fn render(
            pointer: *mut c_void,
            now: i64,
            width: u32,
            height: u32,
            rate: u32,
            scale: f64,
        ) {
            let context = unsafe { &*pointer.cast::<Context<'_>>() };
            let mut scratch = context.scratch.lock().unwrap_or_else(|e| e.into_inner());
            let frame = RenderFrame {
                native: context.native,
                now,
                viewport: Viewport::new(width, height),
                rate,
                scale,
                scratch: RefCell::new(&mut *scratch),
                _render_thread: PhantomData,
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                context
                    .events
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .render(&frame);
            }));
            if let Err(panic) = result {
                *context.panic.lock().unwrap_or_else(|e| e.into_inner()) = Some(panic);
                frame.quit();
            }
        }
        let mut context = Context {
            window: self,
            events: Mutex::new(events),
            panic: Mutex::new(None),
            native: self.native,
            scratch: Mutex::new(RawSceneScratch::default()),
        };
        let result = unsafe {
            rs_window_callbacks(
                self.native.as_ptr(),
                Callbacks {
                    context: (&mut context as *mut Context<'_>).cast(),
                    update: Some(update),
                    input: Some(input),
                    painted: Some(painted),
                    render: Some(render),
                },
            );
            let result = rs_window_run(self.native.as_ptr());
            rs_window_callbacks(self.native.as_ptr(), Callbacks::default());
            result
        };
        if let Some(panic) = context
            .panic
            .into_inner()
            .unwrap_or_else(|e| e.into_inner())
        {
            std::panic::resume_unwind(panic);
        }
        if result == 0 {
            Ok(())
        } else {
            Err(
                unsafe { CStr::from_ptr(rs_window_error(self.native.as_ptr())) }
                    .to_string_lossy()
                    .into_owned(),
            )
        }
    }

    pub fn quit(&self) {
        unsafe { rs_window_quit(self.native.as_ptr()) }
    }
    pub fn wake(&self) {
        unsafe { rs_window_wake(self.native.as_ptr()) }
    }
    pub fn animate(&self, active: bool) {
        unsafe { rs_window_animate(self.native.as_ptr(), active) }
    }
    pub fn watch(&self, fd: i32, event: i32) {
        unsafe { rs_window_watch(self.native.as_ptr(), fd, event) }
    }
    pub fn viewport(&self) -> Viewport {
        let (mut width, mut height) = (0, 0);
        unsafe {
            rs_window_size(self.native.as_ptr(), &mut width, &mut height);
        }
        Viewport::new(width, height)
    }
    pub fn scale(&self) -> f64 {
        unsafe { rs_window_scale(self.native.as_ptr()) }
    }
    pub fn icon(&self, path: &Path) -> Result<(), String> {
        let icon = gdk_pixbuf::Pixbuf::from_file_at_scale(path, 128, 128, true)
            .map_err(|e| e.to_string())?;
        let rgba = roonscape_renderer::pixbuf_rgba(&icon);
        unsafe {
            rs_window_icon(
                self.native.as_ptr(),
                rgba.as_ptr(),
                icon.width() as u32,
                icon.height() as u32,
            );
        }
        Ok(())
    }
    pub fn timer(&self, milliseconds: u32, event: i32) {
        unsafe { rs_window_timer(self.native.as_ptr(), milliseconds, event) }
    }
    pub fn timer_once(&self, delay: Duration, event: i32) {
        let milliseconds = delay.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as u32;
        unsafe { rs_window_timer_once(self.native.as_ptr(), milliseconds, event) }
    }
    #[cfg(test)]
    pub fn resize(&self, viewport: Viewport) {
        unsafe { rs_window_resize(self.native.as_ptr(), viewport.width_px, viewport.height_px) }
    }
    pub fn uploader(&self) -> Uploader<'_> {
        Uploader {
            native: self.native,
            _window: PhantomData,
        }
    }

    #[cfg(test)]
    pub fn submit(&self, scene: &Scene<'_>) -> u64 {
        let mut scratch = RawSceneScratch::default();
        submit_scene(
            self.native,
            scene,
            false,
            PaintNotification::Once,
            &mut scratch,
        )
    }

    #[cfg(test)]
    pub fn capture(&self, viewport: Viewport) -> Result<Vec<u8>, String> {
        let mut pixels = vec![0; viewport.width_px as usize * viewport.height_px as usize * 4];
        if unsafe { rs_window_capture(self.native.as_ptr(), pixels.as_mut_ptr(), pixels.len()) } {
            Ok(pixels)
        } else {
            Err("Cannot capture the Renderer window at the requested viewport".into())
        }
    }

    #[cfg(test)]
    pub fn request_capture(&self) {
        unsafe { rs_window_request_capture(self.native.as_ptr()) }
    }
}

#[derive(Default)]
struct RawSceneScratch {
    graphics: Vec<RawGraphic>,
    sprites: Vec<RawSprite>,
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaintNotification {
    None = 0,
    Once = 1,
    EverySwap = 2,
}

/// Available only for the duration of Qt's render callback. It exposes immutable
/// frame properties, immediate scene adoption, and queued GUI requests.
pub(crate) struct RenderFrame<'a> {
    native: NonNull<NativeWindow>,
    pub now: i64,
    pub viewport: Viewport,
    pub rate: u32,
    pub scale: f64,
    scratch: RefCell<&'a mut RawSceneScratch>,
    _render_thread: PhantomData<Rc<()>>,
}
impl RenderFrame<'_> {
    #[allow(dead_code)]
    pub fn submit(&self, scene: &Scene<'_>) -> u64 {
        self.submit_with_notify(scene, PaintNotification::Once)
    }
    pub fn submit_with_notify(&self, scene: &Scene<'_>, notification: PaintNotification) -> u64 {
        submit_scene(
            self.native,
            scene,
            true,
            notification,
            &mut self.scratch.borrow_mut(),
        )
    }
    pub fn animate(&self, active: bool) {
        unsafe { rs_window_render_animate(self.native.as_ptr(), active) };
    }
    pub fn wake_after(&self, delay: Option<std::time::Duration>) {
        let milliseconds = delay.map_or(-1, |delay| {
            delay.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as i32
        });
        unsafe { rs_window_render_wake_after(self.native.as_ptr(), milliseconds) };
    }
    pub fn quit(&self) {
        unsafe { rs_window_quit(self.native.as_ptr()) };
    }
}

fn submit_scene(
    native: NonNull<NativeWindow>,
    scene: &Scene<'_>,
    direct: bool,
    notification: PaintNotification,
    scratch: &mut RawSceneScratch,
) -> u64 {
    let pointer = |texture: &Option<Texture<'_>>| {
        texture
            .as_ref()
            .map_or(std::ptr::null(), |t| t.native.0.as_ptr())
    };
    scratch.graphics.clear();
    scratch.graphics.extend(scene.graphics.iter().map(|g| {
        RawGraphic {
            artwork: pointer(&g.artwork),
            gradient: pointer(&g.gradient),
            noise: pointer(&g.noise),
            geometry: g.geometry,
            pigment_currents: g
                .pigment_currents
                .map_or_else(RawPigmentCurrents::default, |frame| frame.raw),
            has_pigment_currents: g.pigment_currents.is_some(),
        }
    }));
    scratch.sprites.clear();
    for sprite in &scene.sprites {
        if let Some(tiles) = &sprite.tiles {
            for tile in tiles.iter() {
                let mut geometry = sprite.geometry;
                let bounds = geometry.bounds;
                geometry.bounds = Rect::new(
                    bounds.x + tile.bounds.x * bounds.width,
                    bounds.y + tile.bounds.y * bounds.height,
                    tile.bounds.width * bounds.width,
                    tile.bounds.height * bounds.height,
                );
                geometry.uv = tile.uv;
                geometry.kind = if tile.foreground.is_some() {
                    SpriteKind::TextWithForeground
                } else {
                    SpriteKind::AlphaMask
                };
                // Text has no rotation. Keep the original clip and fade origins
                // so tiling cannot reveal hidden glyphs or restart a lyric fade.
                if geometry.bounds.x >= geometry.clip.x + geometry.clip.width
                    || geometry.bounds.x + geometry.bounds.width <= geometry.clip.x
                    || geometry.bounds.y >= geometry.clip.y + geometry.clip.height
                    || geometry.bounds.y + geometry.bounds.height <= geometry.clip.y
                {
                    continue;
                }
                scratch.sprites.push(RawSprite {
                    texture: tile.texture.native.0.as_ptr(),
                    foreground: pointer(&tile.foreground),
                    geometry,
                });
            }
        } else {
            scratch.sprites.push(RawSprite {
                texture: pointer(&sprite.texture),
                foreground: pointer(&sprite.foreground),
                geometry: sprite.geometry,
            });
        }
    }
    unsafe {
        rs_window_scene(
            native.as_ptr(),
            scratch.graphics.as_ptr(),
            scratch.graphics.len(),
            scratch.sprites.as_ptr(),
            scratch.sprites.len(),
            direct,
            notification as u8,
        )
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe { rs_window_delete(self.native.as_ptr()) }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Uploader<'window> {
    native: NonNull<NativeWindow>,
    _window: PhantomData<&'window Window>,
}

// Only the native upload queue is accessed here. Borrowing Window bounds the
// queue's lifetime, while the native implementation serializes graphics work.
unsafe impl Send for Uploader<'_> {}
unsafe impl Sync for Uploader<'_> {}

#[derive(Clone)]
pub(crate) struct Texture<'window> {
    native: Arc<TextureHandle>,
    _window: PhantomData<&'window Window>,
}
struct TextureHandle(NonNull<NativeTexture>, u64);
// Pixels are immutable after upload. Native scene ownership and retirement
// fences protect the allocation independently of these reference counts.
unsafe impl Send for TextureHandle {}
unsafe impl Sync for TextureHandle {}
unsafe impl Send for Texture<'_> {}
unsafe impl Sync for Texture<'_> {}

static NEXT_TEXTURE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
impl Texture<'_> {
    #[cfg(test)]
    #[allow(dead_code)]
    pub fn size(&self) -> Viewport {
        let (mut width, mut height) = (0, 0);
        unsafe { rs_texture_size(self.native.0.as_ptr(), &mut width, &mut height) };
        Viewport::new(width, height)
    }

    pub fn identity(&self) -> u64 {
        self.native.1
    }
}

impl Drop for TextureHandle {
    fn drop(&mut self) {
        crate::content_evidence::record(
            || serde_json::json!({"event":"resource-released","resource":self.1}),
        );
        unsafe { rs_texture_delete(self.0.as_ptr()) }
    }
}

pub(crate) struct PendingTexture<'pixels, 'window> {
    native: Option<NonNull<NativeUpload>>,
    uploader: Uploader<'window>,
    _pixels: PhantomData<&'pixels DecodedImage>,
}
impl<'window> PendingTexture<'_, 'window> {
    pub fn finish(mut self) -> Result<Texture<'window>, String> {
        self.uploader
            .texture(unsafe { rs_texture_upload_finish(self.native.take().unwrap().as_ptr()) })
    }
}
impl Drop for PendingTexture<'_, '_> {
    fn drop(&mut self) {
        if let Some(native) = self.native.take() {
            let texture = unsafe { rs_texture_upload_finish(native.as_ptr()) };
            if !texture.is_null() {
                unsafe { rs_texture_delete(texture) };
            }
        }
    }
}

impl<'window> Uploader<'window> {
    pub fn maximum_texture_size(&self) -> u32 {
        unsafe { rs_texture_maximum_size(self.native.as_ptr()) }
    }

    fn texture(&self, pointer: *mut NativeTexture) -> Result<Texture<'window>, String> {
        let pointer = NonNull::new(pointer).ok_or("Cannot prepare a Renderer texture")?;
        let identity = NEXT_TEXTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        crate::content_evidence::record(
            || serde_json::json!({"event":"resource-created","resource":identity}),
        );
        Ok(Texture {
            native: Arc::new(TextureHandle(pointer, identity)),
            _window: PhantomData,
        })
    }

    fn upload(
        &self,
        width: u32,
        height: u32,
        format: u32,
        pixels: *const c_void,
    ) -> Result<Texture<'window>, String> {
        self.texture(unsafe {
            rs_texture_upload(self.native.as_ptr(), width, height, format, pixels)
        })
    }

    pub fn start_image<'pixels>(
        &self,
        image: &'pixels DecodedImage,
    ) -> Result<PendingTexture<'pixels, 'window>, String> {
        let native = NonNull::new(unsafe {
            rs_texture_upload_start(
                self.native.as_ptr(),
                image.size.width_px,
                image.size.height_px,
                if image.channels == 4 { 0 } else { 5 },
                image.pixels().as_ptr().cast(),
            )
        })
        .ok_or("Cannot start artwork upload")?;
        Ok(PendingTexture {
            native: Some(native),
            uploader: *self,
            _pixels: PhantomData,
        })
    }

    #[cfg(test)]
    pub fn image(&self, image: &DecodedImage) -> Result<Texture<'window>, String> {
        self.upload(
            image.size.width_px,
            image.size.height_px,
            if image.channels == 4 { 0 } else { 5 },
            image.pixels().as_ptr().cast(),
        )
    }

    pub fn rgba(&self, width: u32, height: u32, pixels: &[u8]) -> Result<Texture<'window>, String> {
        assert_eq!(pixels.len(), width as usize * height as usize * 4);
        self.upload(width, height, 0, pixels.as_ptr().cast())
    }

    pub fn mask(&self, width: u32, height: u32, pixels: &[u8]) -> Result<Texture<'window>, String> {
        assert_eq!(pixels.len(), width as usize * height as usize);
        self.upload(width, height, 2, pixels.as_ptr().cast())
    }

    pub fn lookup(&self, colors: &[[i32; 4]]) -> Result<Texture<'window>, String> {
        assert_eq!(colors.len(), 256 * 257);
        self.upload(256, 257, 3, colors.as_ptr().cast())
    }

    pub fn noise(&self, noise: &[[i16; 3]]) -> Result<Texture<'window>, String> {
        assert_eq!(noise.len(), 128 * 128);
        self.upload(128, 128, 4, noise.as_ptr().cast())
    }
}

#[cfg(test)]
#[test]
fn swap_cadence_distinguishes_sustained_lead_from_buffered_refreshes() {
    #[repr(C)]
    #[derive(Default)]
    struct Cadence {
        start_micros: i64,
        frames: i64,
    }
    unsafe extern "C" {
        fn rs_swaps_outpace_refresh(
            cadence: &mut Cadence,
            begin: i64,
            end: i64,
            refresh: u32,
        ) -> bool;
    }
    let outpaces_seq = |durations: &[i64]| {
        let mut cadence = Cadence::default();
        let mut end = 0;
        durations.iter().any(|duration| {
            let begin = end;
            end += duration;
            unsafe { rs_swaps_outpace_refresh(&mut cadence, begin, end, 60_000) }
        })
    };
    let outpaces = |durations: &[i64]| {
        let repeated: Vec<i64> = durations.iter().copied().cycle().take(4096).collect();
        outpaces_seq(&repeated)
    };
    for micros in [100, 9000, 11000, 14000, 15000] {
        assert!(outpaces(&[micros]), "{micros} us nonblocking swaps");
    }
    // Steady vsync, small positive crystal/EDID refresh offsets (+0.4% and +1.7%),
    // and periodic triple-buffered bursts must never falsely latch software pacing.
    assert!(!outpaces(&[16667, 16666, 16667]));
    assert!(!outpaces(&[16600]));
    assert!(!outpaces(&[16393]));
    assert!(!outpaces(&[100, 100, 49800]));
    // Triple-buffered startup queue fill followed by steady 60 Hz vsync.
    let mut triple_startup = vec![100, 100, 100, 8000];
    triple_startup.resize(256, 16667);
    assert!(!outpaces_seq(&triple_startup));
}

#[test]
fn pigment_contrast_bound_accounts_for_both_cue_colors_and_oled_protection() {
    let cover = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 64, 64).unwrap();
    cover.fill(0x916346ff);
    let (palette, currents) =
        PigmentCurrents::prepare(&cover, PalettePreference::Balanced).unwrap();
    let gray = |channel| Rgb {
        red: channel,
        green: channel,
        blue: channel,
    };
    for (background, primary, secondary, preference, expected) in [
        (235, 34, 55, PalettePreference::Balanced, 0.425974),
        (235, 34, 89, PalettePreference::Balanced, 0.488646),
        (30, 195, 180, PalettePreference::Balanced, 0.031103),
        (30, 229, 139, PalettePreference::Balanced, 0.034052),
        (30, 247, 176, PalettePreference::DarkOnly, 0.038000),
    ] {
        let frame = PigmentCurrentsFrame::new(
            &currents,
            PresentationPalette {
                background: gray(background),
                primary_text: gray(primary),
                secondary_text: gray(secondary),
                ..palette
            },
            preference,
            Viewport::new(1920, 1080),
            LayoutFlip::ArtworkLeft,
            Duration::ZERO,
            1.0,
        );
        let bound = frame.raw.contrast_luminance;
        assert!(
            (bound - expected).abs() < 0.000001,
            "cue colors {primary}, {secondary}: bound {bound:.6} should be {expected:.6}"
        );
    }
}

#[cfg(test)]
mod buffer_age_tests {
    use super::*;

    #[repr(C)]
    struct NativeBufferAgeTracker {
        _opaque: [u8; 0],
    }

    #[derive(Clone, Copy)]
    #[repr(C)]
    struct RawInnerArtKey {
        physical_w: i32,
        physical_h: i32,
        logical_w: i32,
        logical_h: i32,
        inner_x0: i32,
        inner_y0: i32,
        inner_x1: i32,
        inner_y1: i32,
        artwork_texture_id: u32,
        artwork_generation: u64,
        inside_x: f32,
        inside_y: f32,
        inside_w: f32,
        inside_h: f32,
        weight: f32,
        mirrored: bool,
    }

    unsafe extern "C" {
        fn rs_buffer_age_new() -> *mut NativeBufferAgeTracker;
        fn rs_buffer_age_delete(tracker: *mut NativeBufferAgeTracker);
        fn rs_buffer_age_invalidate(tracker: *mut NativeBufferAgeTracker);
        fn rs_buffer_age_can_skip(
            tracker: *const NativeBufferAgeTracker,
            buffer_age: u32,
            key: *const RawInnerArtKey,
            sprites: *const RawSprite,
            sprite_count: usize,
            is_capture: bool,
        ) -> bool;
        fn rs_buffer_age_record_clean(
            tracker: *mut NativeBufferAgeTracker,
            key: *const RawInnerArtKey,
        );
        fn rs_buffer_age_record_unclean(tracker: *mut NativeBufferAgeTracker);
    }

    struct Tracker(*mut NativeBufferAgeTracker);
    impl Tracker {
        fn new() -> Self {
            Self(unsafe { rs_buffer_age_new() })
        }
        fn invalidate(&mut self) {
            unsafe { rs_buffer_age_invalidate(self.0) };
        }
        fn can_skip(
            &self,
            age: u32,
            key: &RawInnerArtKey,
            sprites: &[RawSprite],
            is_capture: bool,
        ) -> bool {
            unsafe {
                rs_buffer_age_can_skip(
                    self.0,
                    age,
                    key,
                    sprites.as_ptr(),
                    sprites.len(),
                    is_capture,
                )
            }
        }
        fn record_clean(&mut self, key: &RawInnerArtKey) {
            unsafe { rs_buffer_age_record_clean(self.0, key) };
        }
        fn record_unclean(&mut self) {
            unsafe { rs_buffer_age_record_unclean(self.0) };
        }
    }
    impl Drop for Tracker {
        fn drop(&mut self) {
            unsafe { rs_buffer_age_delete(self.0) };
        }
    }

    fn base_key() -> RawInnerArtKey {
        RawInnerArtKey {
            physical_w: 3840,
            physical_h: 2160,
            logical_w: 3840,
            logical_h: 2160,
            inner_x0: 210,
            inner_y0: 175,
            inner_x1: 2020,
            inner_y1: 1985,
            artwork_texture_id: 42,
            artwork_generation: 7,
            inside_x: 208.0,
            inside_y: 173.0,
            inside_w: 1814.0,
            inside_h: 1814.0,
            weight: 1.0,
            mirrored: false,
        }
    }

    fn make_sprite(bounds: Rect, clip: Rect, alpha: f32, angle: f32) -> RawSprite {
        RawSprite {
            texture: std::ptr::null(),
            foreground: std::ptr::null(),
            geometry: SpriteGeometry {
                bounds,
                clip,
                color: Color {
                    red: 1.0,
                    green: 1.0,
                    blue: 1.0,
                    alpha,
                },
                angle,
                ..SpriteGeometry::default()
            },
        }
    }

    #[test]
    fn buffer_age_tracks_steady_triple_and_double_buffered_reuse() {
        let mut tracker = Tracker::new();
        let key = base_key();

        // age=0 never skips; history empty so age=1..3 also cannot skip.
        assert!(!tracker.can_skip(0, &key, &[], false));
        assert!(!tracker.can_skip(1, &key, &[], false));
        assert!(!tracker.can_skip(2, &key, &[], false));
        assert!(!tracker.can_skip(3, &key, &[], false));

        // Populate 3 swapchain backbuffers.
        tracker.record_clean(&key);
        assert!(tracker.can_skip(1, &key, &[], false));
        assert!(!tracker.can_skip(2, &key, &[], false));
        assert!(!tracker.can_skip(3, &key, &[], false));

        tracker.record_clean(&key);
        assert!(tracker.can_skip(1, &key, &[], false));
        assert!(tracker.can_skip(2, &key, &[], false));
        assert!(!tracker.can_skip(3, &key, &[], false));

        tracker.record_clean(&key);
        assert!(!tracker.can_skip(0, &key, &[], false));
        assert!(tracker.can_skip(1, &key, &[], false));
        assert!(tracker.can_skip(2, &key, &[], false));
        assert!(tracker.can_skip(3, &key, &[], false));
        assert!(!tracker.can_skip(4, &key, &[], false));
        assert!(!tracker.can_skip(7, &key, &[], false));
    }

    #[test]
    fn buffer_age_invalidates_on_resize_expose_and_capture() {
        let mut tracker = Tracker::new();
        let key = base_key();
        for _ in 0..3 {
            tracker.record_clean(&key);
        }
        assert!(tracker.can_skip(3, &key, &[], false));

        // Capture frame must never skip.
        assert!(!tracker.can_skip(3, &key, &[], true));

        // Explicit invalidation (expose, resize, capture, empty clear, GL reset).
        tracker.invalidate();
        assert!(!tracker.can_skip(1, &key, &[], false));
        assert!(!tracker.can_skip(2, &key, &[], false));
        assert!(!tracker.can_skip(3, &key, &[], false));

        // Dimension mismatch without explicit invalidate still cannot skip.
        for _ in 0..3 {
            tracker.record_clean(&key);
        }
        let mut resized = key;
        resized.physical_w = 1920;
        resized.physical_h = 1080;
        assert!(!tracker.can_skip(3, &resized, &[], false));
    }

    #[test]
    fn buffer_age_detects_pixel_shift_dimming_track_and_flip_changes() {
        let mut tracker = Tracker::new();
        let key = base_key();
        for _ in 0..3 {
            tracker.record_clean(&key);
        }

        // OLED pixel-shift change.
        let mut shifted = key;
        shifted.inside_x += 1.0;
        assert!(!tracker.can_skip(3, &shifted, &[], false));
        let mut shifted_rect = key;
        shifted_rect.inner_x0 += 1;
        shifted_rect.inner_x1 += 1;
        assert!(!tracker.can_skip(3, &shifted_rect, &[], false));

        // Inactivity dimming change.
        let mut dimmed = key;
        dimmed.weight = 0.35;
        assert!(!tracker.can_skip(3, &dimmed, &[], false));

        // Track change: new GL texture id or recycled GL id with new generation.
        let mut next_id = key;
        next_id.artwork_texture_id = 43;
        assert!(!tracker.can_skip(3, &next_id, &[], false));
        let mut recycled_id = key;
        recycled_id.artwork_generation = 8;
        assert!(!tracker.can_skip(3, &recycled_id, &[], false));

        // Layout Flip change.
        let mut flipped = key;
        flipped.mirrored = true;
        assert!(!tracker.can_skip(3, &flipped, &[], false));

        // Once 3 frames of the new shifted state render, triple-buffered skip resumes.
        for _ in 0..3 {
            assert!(!tracker.can_skip(3, &shifted, &[], false));
            tracker.record_clean(&shifted);
        }
        assert!(tracker.can_skip(3, &shifted, &[], false));
    }

    #[test]
    fn buffer_age_handles_sprite_overlap_and_unclean_intervening_frames() {
        let mut tracker = Tracker::new();
        let key = base_key();
        for _ in 0..3 {
            tracker.record_clean(&key);
        }
        let full_clip = Rect::new(0.0, 0.0, 3840.0, 2160.0);

        // Disjoint sprite in the metadata rail permits skip.
        let rail_bounds = Rect::new(2200.0, 400.0, 900.0, 80.0);
        assert!(tracker.can_skip(
            3,
            &key,
            &[make_sprite(rail_bounds, full_clip, 1.0, 0.0)],
            false,
        ));

        // Transparent or clipped-out sprite overlapping innerRect does not block skip.
        let invisible = make_sprite(Rect::new(500.0, 500.0, 100.0, 100.0), full_clip, 0.0, 0.0);
        let clipped_out = make_sprite(
            Rect::new(500.0, 500.0, 100.0, 100.0),
            Rect::new(2200.0, 0.0, 400.0, 400.0),
            1.0,
            0.0,
        );
        assert!(tracker.can_skip(3, &key, &[invisible, clipped_out], false));

        // Overlapping axis-aligned sprite blocks skip.
        let overlapping = make_sprite(Rect::new(1900.0, 500.0, 200.0, 40.0), full_clip, 0.8, 0.0);
        assert!(!tracker.can_skip(
            3,
            &key,
            &[make_sprite(rail_bounds, full_clip, 1.0, 0.0), overlapping],
            false,
        ));

        // Overlapping rotated sprite near innerRect corner blocks skip.
        let rotated = make_sprite(Rect::new(2015.0, 500.0, 40.0, 40.0), full_clip, 1.0, 0.78);
        assert!(!tracker.can_skip(3, &key, &[rotated], false));

        // An unclean frame on buffer B leaves buffer A (age=3) valid on next cycle,
        // while buffer B itself cannot skip when it returns at age=3.
        tracker.record_unclean();
        assert!(tracker.can_skip(3, &key, &[], false));
        tracker.record_clean(&key);
        assert!(tracker.can_skip(3, &key, &[], false));
        tracker.record_clean(&key);
        // Now the unclean frame is exactly 3 frames ago -> cannot skip!
        assert!(!tracker.can_skip(3, &key, &[], false));
    }
}

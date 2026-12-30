//! Native pointer animation and image composition. The manifest indices and pixel
//! hotspots retain the 0.99.28 contract. No .NET process or assembly is used here.
mod astra;
mod astra_drawing;
mod astra_schedule;
mod atlas;
mod desktop;
mod drawing;
pub(crate) mod fingerprint;
mod grab_geometry;
pub(crate) mod lens;
mod models;
mod morph;
mod music;
pub(crate) mod portal;
pub(crate) mod presenter;
mod settings;
mod surface;
mod toon;
pub(crate) mod trail;
pub(crate) mod typing;
mod wheel;
pub(crate) use presenter::PointerPresenter;
pub(crate) use settings::PointerSettings;

use atlas::{Atlas, Layer};
use models::{HandInteraction, MotionModel};
use serde_json::Value;
use std::{path::Path, sync::Arc};
use toon::ToonPlayer;

/// Values index persisted CustomCursorStyles / CustomCursorShapes; never reorder.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CursorKind {
    None,
    #[default]
    Normal,
    Busy,
    BackgroundBusy,
    Text,
    Cross,
    Help,
    No,
    UpArrow,
    ResizeNwSe,
    ResizeNeSw,
    ResizeWe,
    ResizeNs,
    SplitWe,
    SplitNs,
    Link,
    Move,
    Grab,
    Grabbing,
    CustomLink,
    WheelRest,
    WheelPanNorth,
    WheelPanNorthEast,
    WheelPanEast,
    WheelPanSouthEast,
    WheelPanSouth,
    WheelPanSouthWest,
    WheelPanWest,
    WheelPanNorthWest,
    Handwriting,
    LocationSelect,
    PersonSelect,
    Magnifier,
}

pub const KINDS: [CursorKind; 33] = [
    CursorKind::None,
    CursorKind::Normal,
    CursorKind::Busy,
    CursorKind::BackgroundBusy,
    CursorKind::Text,
    CursorKind::Cross,
    CursorKind::Help,
    CursorKind::No,
    CursorKind::UpArrow,
    CursorKind::ResizeNwSe,
    CursorKind::ResizeNeSw,
    CursorKind::ResizeWe,
    CursorKind::ResizeNs,
    CursorKind::SplitWe,
    CursorKind::SplitNs,
    CursorKind::Link,
    CursorKind::Move,
    CursorKind::Grab,
    CursorKind::Grabbing,
    CursorKind::CustomLink,
    CursorKind::WheelRest,
    CursorKind::WheelPanNorth,
    CursorKind::WheelPanNorthEast,
    CursorKind::WheelPanEast,
    CursorKind::WheelPanSouthEast,
    CursorKind::WheelPanSouth,
    CursorKind::WheelPanSouthWest,
    CursorKind::WheelPanWest,
    CursorKind::WheelPanNorthWest,
    CursorKind::Handwriting,
    CursorKind::LocationSelect,
    CursorKind::PersonSelect,
    CursorKind::Magnifier,
];

impl CursorKind {
    pub fn from_index(index: usize) -> Option<Self> {
        KINDS.get(index).copied()
    }
    pub fn name(self) -> &'static str {
        const NAMES: [&str; 33] = [
            "None",
            "Normal",
            "Busy",
            "BackgroundBusy",
            "Text",
            "Cross",
            "Help",
            "No",
            "UpArrow",
            "ResizeNwSe",
            "ResizeNeSw",
            "ResizeWe",
            "ResizeNs",
            "SplitWe",
            "SplitNs",
            "Link",
            "Move",
            "Grab",
            "Grabbing",
            "CustomLink",
            "WheelRest",
            "WheelPanNorth",
            "WheelPanNorthEast",
            "WheelPanEast",
            "WheelPanSouthEast",
            "WheelPanSouth",
            "WheelPanSouthWest",
            "WheelPanWest",
            "WheelPanNorthWest",
            "Handwriting",
            "LocationSelect",
            "PersonSelect",
            "Magnifier",
        ];
        NAMES[self as usize]
    }
    pub fn from_system_id(id: u32) -> Option<Self> {
        Some(match id {
            32512 => Self::Normal,
            32513 => Self::Text,
            32514 => Self::Busy,
            32515 => Self::Cross,
            32516 => Self::UpArrow,
            32642 => Self::ResizeNwSe,
            32643 => Self::ResizeNeSw,
            32644 => Self::ResizeWe,
            32645 => Self::ResizeNs,
            32646 => Self::Move,
            32648 => Self::No,
            32649 => Self::Link,
            32650 => Self::BackgroundBusy,
            32651 => Self::Help,
            32671 => Self::LocationSelect,
            32672 => Self::PersonSelect,
            _ => return None,
        })
    }
    /// The existing 48 x 48 fingerprint pipeline's Chromium / Edge pixel hashes.
    /// Only use with that pipeline; the value is not a cursor-handle hash.
    pub fn from_pixel_hash(hash: u64) -> Option<Self> {
        Some(match hash {
            17936139865887010671 => Self::Grab,
            12873312230304433094 => Self::Grabbing,
            7662340834366220697 | 8241598198823315609 | 10592790288425945369
            | 10701806851053284095 | 10492730061883963024 => Self::WheelRest,
            1557938234777629057 | 2925051742567417102 => Self::WheelPanNorth,
            16384276661826404460 | 9334158983076704884 => Self::WheelPanNorthEast,
            319934093053926993 | 484930096638941363 => Self::WheelPanEast,
            16423914764537008468 | 8489943432059565359 => Self::WheelPanSouthEast,
            12092650655090510993 | 13219173619923826143 => Self::WheelPanSouth,
            7544577729729606262 | 12359017450933651544 => Self::WheelPanSouthWest,
            16259632343896396953 | 1843423993711920518 => Self::WheelPanWest,
            2503210085641961334 | 15677533631292994485 => Self::WheelPanNorthWest,
            _ => return None,
        })
    }
    pub fn is_grab(self) -> bool {
        matches!(self, Self::Move | Self::Grab | Self::Grabbing)
    }
    pub fn is_link(self) -> bool {
        matches!(self, Self::Link | Self::CustomLink)
    }
    pub fn is_axis(self) -> bool {
        (9..=14).contains(&(self as u8))
    }
    pub fn is_loading(self) -> bool {
        matches!(self, Self::Busy | Self::BackgroundBusy)
    }
    pub fn is_wheel(self) -> bool {
        (20..=28).contains(&(self as u8))
    }
    pub fn responds_to_press(self) -> bool {
        self.is_link()
            || matches!(
                self,
                Self::Handwriting | Self::LocationSelect | Self::PersonSelect | Self::Magnifier
            )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PointerInput {
    pub x: i32,
    pub y: i32,
    pub dpi: u32,
    pub kind: CursorKind,
    pub primary_down: bool,
    pub primary_pressed: bool,
    pub typing: bool,
    pub typing_keys_per_second: f64,
    pub reveal_active: bool,
    pub animations_enabled: bool,
    pub visible: bool,
}
impl Default for PointerInput {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            dpi: 96,
            kind: CursorKind::Normal,
            primary_down: false,
            primary_pressed: false,
            typing: false,
            typing_keys_per_second: f64::NAN,
            reveal_active: false,
            animations_enabled: true,
            visible: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PointerFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub hotspot_x: i32,
    pub hotspot_y: i32,
}
pub(crate) fn rescale_system_frame(
    frame: &PointerFrame,
    scale: f64,
) -> Result<PointerFrame, String> {
    music::rescale(frame, scale)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorTheme {
    Standard,
    Black,
    CartoonHand,
    Custom,
    Astra,
}
impl CursorTheme {
    fn parse(v: &Value) -> Self {
        match v.as_str().map(str::to_ascii_lowercase).as_deref() {
            Some("standard") => Self::Standard,
            Some("black") => Self::Black,
            Some("cartoonhand") => Self::CartoonHand,
            Some("custom") => Self::Custom,
            Some("astra") => Self::Astra,
            _ => match v.as_i64() {
                Some(0) => Self::Standard,
                Some(2) => Self::CartoonHand,
                Some(3) => Self::Custom,
                Some(4) => Self::Astra,
                _ => Self::Black,
            },
        }
    }
    fn code(c: char) -> Option<Self> {
        match c {
            '0' => Some(Self::Standard),
            '1' => Some(Self::Black),
            '2' => Some(Self::CartoonHand),
            '4' => Some(Self::Astra),
            _ => None,
        }
    }
}
use crate::settings::get_ci as field;
fn string(v: &Value, key: &str) -> String {
    field(v, key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}
fn number(v: &Value, key: &str, default: f64) -> f64 {
    field(v, key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or(default)
}
fn boolean(v: &Value, key: &str, default: bool) -> bool {
    field(v, key).and_then(Value::as_bool).unwrap_or(default)
}
fn selected(settings: &Value, slot: CursorKind) -> (CursorTheme, CursorKind) {
    let theme = field(settings, "CursorTheme")
        .map(CursorTheme::parse)
        .unwrap_or(CursorTheme::Black);
    if theme != CursorTheme::Custom {
        return (theme, slot);
    }
    let style = string(settings, "CustomCursorStyles")
        .chars()
        .nth(slot as usize)
        .and_then(CursorTheme::code)
        .unwrap_or(CursorTheme::Standard);
    let shape = string(settings, "CustomCursorShapes")
        .chars()
        .nth(slot as usize)
        .and_then(|c| (c as usize).checked_sub('A' as usize))
        .and_then(CursorKind::from_index)
        .filter(|s| *s != CursorKind::None)
        .unwrap_or(slot);
    (style, shape)
}

#[derive(PartialEq)]
struct VectorFrameKey {
    settings: u64,
    dpi: u32,
    slot: CursorKind,
    kind: CursorKind,
    drawn_shape: CursorKind,
    theme: CursorTheme,
    draw_theme: CursorTheme,
    animations_enabled: bool,
    geometry: [u64; 8],
}

#[derive(PartialEq)]
enum RasterFrameKey {
    Vector(VectorFrameKey),
    Wheel {
        settings: u64,
        dpi: u32,
        theme: CursorTheme,
        state: wheel::Frame,
    },
    Toon {
        settings: u64,
        dpi: u32,
        layers: Vec<Layer>,
    },
}

pub struct PointerEngine {
    reference: Atlas,
    toon_atlas: Atlas,
    toon: ToonPlayer,
    toon_preview: ToonPlayer,
    motion: MotionModel,
    hand: HandInteraction,
    return_motion: models::ReturnMotionGate,
    shape: CursorKind,
    progress: f64,
    time: f64,
    morph: morph::Morph,
    morph_gate: morph::Gate,
    transition: f64,
    last_theme: CursorTheme,
    fade_frame: Option<Arc<PointerFrame>>,
    last_frame: Option<Arc<PointerFrame>>,
    raster_frame_key: Option<RasterFrameKey>,
    last_snapshot: Option<drawing::Snapshot>,
    grab_source: Option<drawing::GrabSource>,
    music_showing: bool,
    music_cache: Option<(u32, CursorKind, Value, PointerFrame)>,
    toon_current: Option<(CursorKind, Vec<Layer>)>,
    astra: astra::AstraModel,
    astra_painter: astra_drawing::AstraPainter,
    astra_preview: astra_drawing::AstraPainter,
    astra_schedule: astra_schedule::RasterSchedule,
    axis: f64,
    direct_fade: bool,
    astra_departure: Option<CursorKind>,
    wheel: wheel::Wheel,
    wheel_active: bool,
    wheel_fade: f64,
    wheel_source: Option<Arc<PointerFrame>>,
}
impl PointerEngine {
    pub fn new(assets_root: &Path) -> Result<Self, String> {
        let reference = Atlas::load(&assets_root.join("pointer"), "reference.json")?;
        let toon_atlas = Atlas::load(&assets_root.join("toonhand"), "toonhand.json")?;
        let toon = ToonPlayer::new(&toon_atlas)?;
        let toon_preview = ToonPlayer::new(&toon_atlas)?;
        Ok(Self {
            reference,
            toon_atlas,
            toon,
            toon_preview,
            motion: MotionModel::default(),
            hand: HandInteraction::default(),
            return_motion: models::ReturnMotionGate::default(),
            shape: CursorKind::Normal,
            progress: 0.0,
            time: 0.0,
            morph: morph::Morph::default(),
            morph_gate: morph::Gate::default(),
            transition: 1.0,
            last_theme: CursorTheme::Black,
            fade_frame: None,
            last_frame: None,
            raster_frame_key: None,
            last_snapshot: None,
            grab_source: None,
            music_showing: false,
            music_cache: None,
            toon_current: None,
            astra: astra::AstraModel::default(),
            astra_painter: astra_drawing::AstraPainter::new(assets_root),
            astra_preview: astra_drawing::AstraPainter::new(assets_root),
            astra_schedule: Default::default(),
            axis: 0.0,
            direct_fade: false,
            astra_departure: None,
            wheel: wheel::Wheel::default(),
            wheel_active: false,
            wheel_fade: 1.0,
            wheel_source: None,
        })
    }
    pub(crate) fn enable_async_sky(&mut self) {
        self.astra_painter.set_async_sky(true);
    }

    /// Pure input -> frame. None asks the native presenter to conceal its layer.
    pub fn update(
        &mut self,
        settings: &Value,
        input: PointerInput,
        dt: f64,
    ) -> Result<Option<PointerFrame>, String> {
        self.update_frame(settings, None, input, dt)
            .map(|frame| frame.map(|frame| (*frame).clone()))
    }

    pub(super) fn update_frame(
        &mut self,
        settings: &Value,
        settings_revision: Option<u64>,
        input: PointerInput,
        dt: f64,
    ) -> Result<Option<Arc<PointerFrame>>, String> {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        self.time += dt;
        if self
            .return_motion
            .reset_motion(input.kind, self.progress, dt)
        {
            self.motion.reset_position(input.x, input.y)
        } else {
            self.motion
                .update(input.x, input.y, input.primary_down, dt, false);
        }
        self.hand.update(
            input.kind,
            input.primary_down,
            input.primary_pressed,
            dt,
            input.animations_enabled,
        );
        if !input.visible || input.kind == CursorKind::None {
            self.astra_schedule.invalidate();
            self.raster_frame_key = None;
            return Ok(None);
        }
        let slot = self.hand.visual;
        if slot.is_wheel() {
            if !self.wheel_active {
                self.wheel.reset(slot);
                self.wheel_active = true;
                self.wheel_fade = 0.0;
                self.wheel_source = self.last_frame.clone();
            } else {
                self.wheel.update(slot, dt, input.animations_enabled);
            }
            self.wheel_fade = (self.wheel_fade + dt / 0.16).min(1.0);
        } else if self.wheel_active {
            self.wheel_active = false;
            self.fade_frame = self.last_frame.clone();
            self.morph.appearance(0.18);
            self.wheel_source = None;
        }
        let (theme, kind) = selected(settings, slot);
        let global_theme = field(settings, "CursorTheme")
            .map(CursorTheme::parse)
            .unwrap_or(CursorTheme::Black);
        let uses_astra = global_theme == CursorTheme::Astra
            || (global_theme == CursorTheme::Custom
                && string(settings, "CustomCursorStyles").contains('4'));
        self.astra_painter.prepare_background(settings, uses_astra);
        if uses_astra {
            self.astra.update(kind, &input, self.hand.closure, dt);
        }
        let target = self.morph_gate.resolve(slot, dt, input.animations_enabled);
        if input.animations_enabled && self.morph.should_direct(target) {
            let old = self.shape;
            self.grab_source = None;
            if selected(settings, target).1.is_grab()
                && matches!(self.last_theme, CursorTheme::Standard | CursorTheme::Black)
                && matches!(theme, CursorTheme::Standard | CursorTheme::Black)
                && palette(settings, self.last_theme) == palette(settings, theme)
                && !self.music_showing
            {
                if let Some(snapshot) = &self.last_snapshot {
                    self.grab_source = drawing::capture_grab(snapshot, self.hand.closure);
                }
            }
            self.astra_departure = if !self.music_showing
                && self.last_theme == CursorTheme::Astra
                && theme == CursorTheme::Astra
                && !old.is_loading()
                && !old.is_wheel()
                && self.transition >= 0.9999
                && (if old == CursorKind::Normal {
                    self.progress <= 0.0001
                } else {
                    self.progress >= 0.9999
                }) {
                Some(old)
            } else {
                None
            };
            self.fade_frame = self.last_frame.clone();
        }
        let old_shape = self.shape;
        self.morph
            .update(target, self.motion.angle, dt, input.animations_enabled);
        if theme != self.last_theme {
            self.fade_frame = self.last_frame.clone();
            self.astra_departure = None;
            self.grab_source = None;
            if input.animations_enabled {
                self.morph.appearance(0.26);
            }
        }
        if old_shape != self.morph.shape
            && input.animations_enabled
            && self.morph.direct >= 0.9999
            && self.morph.progress >= 0.9999
            && self.last_frame.is_some()
        {
            let prior_theme = selected(settings, old_shape).0;
            let next_theme = selected(settings, self.morph.shape).0;
            let raster = matches!(prior_theme, CursorTheme::Astra | CursorTheme::CartoonHand)
                || matches!(next_theme, CursorTheme::Astra | CursorTheme::CartoonHand);
            let palette_swap =
                !raster && palette(settings, prior_theme) != palette(settings, next_theme);
            let family = old_shape.is_loading() && self.morph.shape.is_loading()
                || old_shape.is_link() && self.morph.shape.is_link()
                || palette_swap
                    && (old_shape.is_grab() && self.morph.shape.is_grab()
                        || old_shape.is_axis() && self.morph.shape.is_axis());
            if (raster || palette_swap)
                && !(prior_theme == CursorTheme::CartoonHand
                    && next_theme == CursorTheme::CartoonHand)
                && family
            {
                self.fade_frame = self.last_frame.clone();
                self.astra_departure = None;
                self.grab_source = None;
                self.morph.appearance(0.14);
            }
        }
        self.last_theme = theme;
        self.shape = self.morph.shape;
        self.progress = self.morph.progress;
        self.axis = self.morph.axis;
        self.transition = self.morph.direct;
        self.direct_fade = self.transition < 0.9999;
        if !self.direct_fade {
            self.astra_departure = None;
            self.fade_frame = None;
            self.grab_source = None;
        }
        // Same 32-unit design width and scale-percent contract as the source. OS
        // pointer accessibility size is deliberately not multiplied a second time.
        let scale = input.dpi.max(48) as f64 / 96.0
            * (number(settings, "CursorScalePercent", 70.0).clamp(50.0, 200.0) / 100.0);
        let (draw_theme, _draw_kind) = if slot == CursorKind::Normal && self.progress > 0.0 {
            selected(settings, self.shape)
        } else {
            (theme, kind)
        };
        let direct = self.direct_fade && self.transition < 1.0;
        let blend = models::smooth(self.transition);
        let morphing = self.shape != CursorKind::Normal && self.progress < 0.9999 && !direct;
        let morph = if morphing {
            models::smooth(self.progress)
        } else {
            1.0
        };
        if theme == CursorTheme::CartoonHand {
            let layers = self
                .toon
                .update(&self.toon_atlas, kind, &input, self.hand.closure, dt)?;
            self.toon_current = Some((kind, layers));
        } else {
            self.toon_current = None;
        }
        let mut astra_composed = false;
        let arrow_theme = selected(settings, CursorKind::Normal).0;
        let cross_palette =
            morphing && palette(settings, draw_theme) != palette(settings, arrow_theme);
        let raster_morph = morphing
            && (cross_palette
                || draw_theme == CursorTheme::CartoonHand
                    && arrow_theme != CursorTheme::CartoonHand
                || arrow_theme == CursorTheme::CartoonHand
                    && draw_theme != CursorTheme::CartoonHand);
        let drawn_shape = if slot == CursorKind::Normal && self.progress > 0.0 {
            selected(settings, self.shape).1
        } else {
            kind
        };
        // Model state above still advances. Reuse only when the exact inputs
        // to the renderer match the previously rasterized frame.
        let mut raster_frame_key = settings_revision
            .filter(|_| {
                !self.music_showing
                    && !direct
                    && !raster_morph
                    && matches!(theme, CursorTheme::Standard | CursorTheme::Black)
                    && matches!(draw_theme, CursorTheme::Standard | CursorTheme::Black)
            })
            .and_then(|settings| {
                if slot.is_wheel() {
                    return (!input.animations_enabled || self.wheel_fade >= 0.9999).then(|| {
                        RasterFrameKey::Wheel {
                            settings,
                            dpi: input.dpi,
                            theme: draw_theme,
                            state: self.wheel.frame(),
                        }
                    });
                }
                Some(RasterFrameKey::Vector(VectorFrameKey {
                    settings,
                    dpi: input.dpi,
                    slot,
                    kind,
                    drawn_shape,
                    theme,
                    draw_theme,
                    animations_enabled: input.animations_enabled,
                    geometry: [
                        self.progress.to_bits(),
                        self.motion.angle.to_bits(),
                        self.morph.arrow.to_bits(),
                        self.axis.to_bits(),
                        self.morph.loading.to_bits(),
                        self.hand.closure.to_bits(),
                        self.hand.link_scale.to_bits(),
                        if drawn_shape.is_loading() && input.animations_enabled {
                            self.time.to_bits()
                        } else {
                            0
                        },
                    ],
                }))
            });
        let previous_key = self.raster_frame_key.take();
        if raster_frame_key.is_some() && previous_key == raster_frame_key {
            self.raster_frame_key = previous_key;
            return Ok(self.last_frame.clone());
        }
        // Models, interaction and background delivery still run at display cadence.
        // Only a settled, unmixed Astra bitmap may follow the source's ambient
        // raster clock; movement, settings, desktop delivery and input edges
        // invalidate it even when the next ambient frame is not due yet.
        let astra_cache_state = if draw_theme == CursorTheme::Astra
            && !morphing
            && !direct
            && !self.music_showing
            && (!slot.is_wheel() || self.wheel_fade >= 0.9999)
        {
            Some(astra_schedule::State::new(
                input,
                slot,
                self.shape,
                self.axis,
                self.hand.closure,
                self.hand.link_scale,
                self.progress,
                self.transition,
                self.astra_painter.background_revision(&input),
            ))
        } else {
            self.astra_schedule.invalidate();
            None
        };
        if let Some(state) = &astra_cache_state {
            if self.last_frame.is_some()
                && self.astra_schedule.may_reuse(
                    settings,
                    settings_revision,
                    state,
                    self.astra.animate,
                    self.astra.ambient_only,
                    self.astra.ambient_frame_due(self.astra_schedule.drawn_time),
                )
            {
                return Ok(self.last_frame.clone());
            }
        }
        let astra_native = if draw_theme == CursorTheme::Astra
            || morphing && arrow_theme == CursorTheme::Astra
            || raster_morph
        {
            let presence = if direct && self.astra_departure.is_some() {
                blend
            } else {
                morph
            };
            let target = self.themed_frame(
                settings,
                if slot.is_wheel() { slot } else { self.shape },
                input,
                scale,
                presence,
            )?;
            let result = if direct {
                if let Some(departing) = self.astra_departure {
                    let leaving =
                        self.themed_frame(settings, departing, input, scale, 1.0 - blend)?;
                    astra_composed = true;
                    atlas::blend(&leaving, &target, blend)
                } else {
                    target
                }
            } else if morphing {
                let arrow =
                    self.themed_frame(settings, CursorKind::Normal, input, scale, 1.0 - morph)?;
                atlas::blend(&arrow, &target, morph)
            } else {
                target
            };
            Some(result)
        } else {
            None
        };
        let colors = palette(settings, draw_theme);
        let direct_snapshot = self
            .grab_source
            .as_ref()
            .filter(|_| direct && drawn_shape.is_grab())
            .map(|source| drawing::direct_grab(source, blend, self.hand.closure));
        let vector_native = if let Some(snapshot) = &direct_snapshot {
            Some(drawing::render_snapshot(
                snapshot,
                true,
                blend,
                self.hand.closure,
                scale,
                colors,
            )?)
        } else if slot.is_wheel() && matches!(theme, CursorTheme::Black | CursorTheme::Standard) {
            Some(wheel::render(self.wheel.frame(), scale, colors)?)
        } else if matches!(draw_theme, CursorTheme::Black | CursorTheme::Standard) {
            drawing::native_vector(
                drawn_shape,
                self.progress,
                self.morph.arrow,
                if drawn_shape == slot {
                    self.axis
                } else {
                    axis_angle(drawn_shape)
                },
                self.morph.loading,
                self.hand.closure,
                self.hand.link_scale,
                scale,
                colors,
            )?
        } else {
            None
        };
        let raster_used = astra_native.is_some();
        let mut frame = if let Some(native) = astra_native {
            native
        } else if let Some(native) = vector_native {
            native
        } else if theme == CursorTheme::CartoonHand {
            let layers = self
                .toon_current
                .as_ref()
                .map(|(_, l)| l.clone())
                .unwrap_or_default();
            let layers = self.toon_atlas.live_layers(&layers, scale)?;
            let revision = settings_revision.filter(|_| !self.music_showing);
            if let Some(RasterFrameKey::Toon {
                settings,
                dpi,
                layers: previous,
            }) = &previous_key
            {
                if revision == Some(*settings) && input.dpi == *dpi && *previous == layers {
                    self.raster_frame_key = previous_key;
                    return Ok(self.last_frame.clone());
                }
            }
            let frame = self.toon_atlas.render(&layers, scale)?;
            raster_frame_key = revision.map(|settings| RasterFrameKey::Toon {
                settings,
                dpi: input.dpi,
                layers,
            });
            frame
        } else if kind == CursorKind::Normal
            && self.progress <= 0.0001
            && theme != CursorTheme::Astra
        {
            let palette = if theme == CursorTheme::Black {
                [0, 0xffffff, 0x336ab6]
            } else {
                [
                    number(settings, "CursorBodyRgb", 16777215.0) as u32,
                    number(settings, "CursorOutlineRgb", 0.0) as u32,
                    number(settings, "CursorAccentRgb", 0x336AB6 as f64) as u32,
                ]
            };
            drawing::native_arrow(self.motion.angle, scale, palette)?
        } else {
            let custom_colors = if theme == CursorTheme::Standard {
                Some([
                    number(settings, "CursorBodyRgb", 16777215.0) as u32,
                    number(settings, "CursorOutlineRgb", 0.0) as u32,
                    number(settings, "CursorAccentRgb", 0x336AB6 as f64) as u32,
                ])
            } else {
                None
            };
            let prefix = match theme {
                CursorTheme::Astra => "astra",
                CursorTheme::Black => "black",
                _ => "palette",
            };
            let mut layers = vec![];
            let shape = if slot == CursorKind::Normal && self.progress > 0.0 {
                selected(settings, self.shape).1
            } else {
                kind
            };
            if theme == CursorTheme::Astra {
                let id = format!("astra.rest.{}", shape as u8);
                let frame = self.reference.loop_position(&id, self.time);
                layers.push(Layer::sampled(id, frame, 0.0, 1.0, true));
            } else if shape == CursorKind::Normal {
                let a = self.motion.angle.rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU
                    * 144.0;
                layers.push(Layer::sampled(format!("{prefix}.arrow"), a, 0.0, 1.0, true));
            } else if self.progress < 0.9999 && !shape.is_wheel() {
                layers.push(Layer::sampled(
                    format!("{prefix}.morph.{}", shape as u8),
                    self.progress * 48.0,
                    0.0,
                    1.0,
                    false,
                ));
            } else if shape.is_grab() {
                layers.push(Layer::sampled(
                    format!("{prefix}.grab.{}", shape as u8),
                    self.hand.closure * 48.0,
                    0.0,
                    1.0,
                    false,
                ));
            } else if shape.is_loading() && input.animations_enabled {
                let id = format!("{prefix}.loop.{}", shape as u8);
                // C# loading clock makes one full revolution per 1.36 seconds.
                layers.push(Layer::sampled(
                    id,
                    (self.time / 1.36 * 120.0) % 120.0,
                    0.0,
                    1.0,
                    true,
                ));
            } else if shape.responds_to_press() {
                layers.push(Layer::sampled(
                    format!("{prefix}.press.{}", shape as u8),
                    (((self.hand.link_scale - 0.9) / 0.16) * 48.0).clamp(0.0, 48.0),
                    0.0,
                    1.0,
                    false,
                ));
            } else {
                layers.push(Layer::new(
                    format!("{prefix}.rest.{}", shape as u8),
                    0,
                    0.0,
                    1.0,
                ));
            }
            if !self.reference.prepare_live(&layers)? {
                return Ok(self.last_frame.clone());
            }
            self.reference
                .render_colored(&layers, scale, custom_colors)?
        };
        if direct_snapshot.is_none()
            && !astra_composed
            && theme != CursorTheme::CartoonHand
            && self.transition < 1.0
            && self.direct_fade
        {
            if let Some(source) = &self.fade_frame {
                frame = atlas::blend(source, &frame, models::smooth(self.transition));
            }
        }
        if slot.is_wheel()
            && theme != CursorTheme::CartoonHand
            && input.animations_enabled
            && self.wheel_fade < 0.9999
        {
            if let Some(source) = &self.wheel_source {
                frame = atlas::blend(source, &frame, models::smooth(self.wheel_fade));
            }
        } else {
            self.wheel_source = None;
        }
        self.last_snapshot = if self.music_showing || slot.is_wheel() || raster_used {
            None
        } else if let Some(snapshot) = direct_snapshot {
            Some(snapshot)
        } else if !self.direct_fade
            && matches!(draw_theme, CursorTheme::Standard | CursorTheme::Black)
        {
            drawing::snapshot(
                drawn_shape,
                self.progress,
                self.morph.arrow,
                if drawn_shape == self.shape {
                    self.axis
                } else {
                    axis_angle(drawn_shape)
                },
                self.morph.loading,
                self.hand.closure,
                self.hand.link_scale,
            )
        } else {
            None
        };
        if let Some(state) = astra_cache_state {
            self.astra_schedule
                .remember(settings, settings_revision, state, self.astra.time);
        }
        let frame = Arc::new(frame);
        self.raster_frame_key = raster_frame_key;
        self.last_frame = Some(Arc::clone(&frame));
        Ok(Some(frame))
    }
    fn themed_frame(
        &mut self,
        settings: &Value,
        slot: CursorKind,
        input: PointerInput,
        scale: f64,
        presence: f64,
    ) -> Result<PointerFrame, String> {
        let (theme, shape) = selected(settings, slot);
        let axis = if shape.is_axis() && slot == self.shape && shape == slot {
            self.axis
        } else {
            axis_angle(shape)
        };
        if theme == CursorTheme::Astra {
            return self
                .astra_painter
                .render(
                    &self.astra,
                    &input,
                    shape,
                    self.hand.closure,
                    scale,
                    settings,
                    axis,
                    presence,
                )?
                .ok_or_else(|| "Astra frame unavailable".into());
        }
        if theme == CursorTheme::CartoonHand {
            if let Some((kind, layers)) = &self.toon_current {
                if *kind == shape {
                    let layers = layers.clone();
                    let layers = self.toon_atlas.live_layers(&layers, scale)?;
                    return self.toon_atlas.render(&layers, scale);
                }
            }
            return self.preview(settings, slot, input.dpi);
        }
        if let Some(frame) = drawing::native_vector(
            shape,
            if shape == CursorKind::Normal { 0. } else { 1. },
            self.morph.arrow,
            axis,
            self.morph.loading,
            self.hand.closure,
            self.hand.link_scale,
            scale,
            palette(settings, theme),
        )? {
            return Ok(frame);
        }
        self.preview(settings, slot, input.dpi)
    }
    pub(super) fn set_music_showing(&mut self, showing: bool) {
        self.music_showing = showing;
    }
    /// Save a still render for independent visual inspection without OS input.
    pub fn render_music_shape(
        &mut self,
        settings: &Value,
        input: PointerInput,
        audio: &crate::audio::AudioSnapshot,
        shape: f32,
        time: f64,
    ) -> Result<PointerFrame, String> {
        music::render(self, settings, input, audio, shape, time)
    }
    pub fn shape_kind(&self) -> CursorKind {
        self.shape
    }
    pub fn lens_request(&self, dpi: u32, settings: &Value) -> Option<lens::LensRequest> {
        if selected(settings, self.astra.lens_kind).0 != CursorTheme::Astra {
            return None;
        }
        lens::LensRequest::new(
            self.astra.lens_kind,
            self.astra.lens_presence,
            self.astra.time,
            dpi.max(48) as f64 / 96.0
                * number(settings, "CursorScalePercent", 70.0).clamp(50.0, 200.0)
                / 100.0,
        )
    }
    pub fn preview(
        &mut self,
        settings: &Value,
        kind: CursorKind,
        dpi: u32,
    ) -> Result<PointerFrame, String> {
        if kind == CursorKind::None {
            return Err("Hidden cursor has no visible preview".into());
        }
        let (theme, shape) = selected(settings, kind);
        let scale = dpi.max(48) as f64 / 96.0
            * number(settings, "CursorScalePercent", 70.0).clamp(50.0, 200.0)
            / 100.0;
        let input = PointerInput {
            kind: shape,
            dpi,
            animations_enabled: false,
            ..Default::default()
        };
        if theme == CursorTheme::CartoonHand {
            let layers = self
                .toon_preview
                .update(&self.toon_atlas, shape, &input, 0.0, 0.0)?;
            return self.toon_atlas.render(&layers, scale);
        }
        if theme == CursorTheme::Astra {
            let isolated = astra::AstraModel::default();
            let closure = 0.0;
            let mut input = input;
            (input.x, input.y) = astra_drawing::preview_position();
            if let Some(native) = self.astra_preview.render(
                &isolated,
                &input,
                shape,
                closure,
                scale,
                settings,
                axis_angle(shape),
                1.0,
            )? {
                return Ok(native);
            }
            return self.reference.render(
                &[Layer::new(
                    format!("astra.rest.{}", shape as u8),
                    0,
                    0.0,
                    1.0,
                )],
                scale,
            );
        }
        let colors = if theme == CursorTheme::Black {
            [0, 0xffffff, 0x336ab6]
        } else {
            [
                number(settings, "CursorBodyRgb", 16777215.0) as u32,
                number(settings, "CursorOutlineRgb", 0.0) as u32,
                number(settings, "CursorAccentRgb", 0x336AB6 as f64) as u32,
            ]
        };
        if shape.is_wheel() {
            let mut wheel = wheel::Wheel::default();
            wheel.reset(shape);
            return wheel::render(wheel.frame(), scale, colors);
        }
        if let Some(native) = drawing::native_vector(
            shape,
            if shape == CursorKind::Normal {
                0.0
            } else {
                1.0
            },
            (-36.85_f64).atan2(-18.0),
            axis_angle(shape),
            0.0,
            if shape == CursorKind::Grabbing {
                1.0
            } else {
                0.0
            },
            1.0,
            scale,
            colors,
        )? {
            return Ok(native);
        }
        if shape == CursorKind::Normal {
            return drawing::native_arrow((-36.85_f64).atan2(-18.0), scale, colors);
        }
        let prefix = if theme == CursorTheme::Black {
            "black"
        } else {
            "palette"
        };
        self.reference.render_colored(
            &[Layer::new(
                format!("{prefix}.rest.{}", shape as u8),
                0,
                0.0,
                1.0,
            )],
            scale,
            if theme == CursorTheme::Black {
                None
            } else {
                Some(colors)
            },
        )
    }
}
fn palette(settings: &Value, theme: CursorTheme) -> [u32; 3] {
    if theme == CursorTheme::Black {
        [0, 0xffffff, 0x336ab6]
    } else {
        [
            number(settings, "CursorBodyRgb", 16777215.0) as u32,
            number(settings, "CursorOutlineRgb", 0.0) as u32,
            number(settings, "CursorAccentRgb", 0x336ab6 as f64) as u32,
        ]
    }
}
fn axis_angle(kind: CursorKind) -> f64 {
    match kind {
        CursorKind::ResizeNwSe => std::f64::consts::FRAC_PI_4,
        CursorKind::ResizeNeSw => -std::f64::consts::FRAC_PI_4,
        CursorKind::ResizeNs | CursorKind::SplitNs => std::f64::consts::FRAC_PI_2,
        _ => 0.0,
    }
}

#[cfg(test)]
mod astra_raster_tests {
    use super::*;
    fn engine() -> PointerEngine {
        PointerEngine::new(&Path::new(env!("CARGO_MANIFEST_DIR")).join("assets")).unwrap()
    }
    #[test]
    fn ambient_raster_runs_at_thirty_hz_while_the_model_keeps_120hz_ticks() {
        let mut e = engine();
        let settings = serde_json::json!({"cursorTheme":"Astra"});
        let input = PointerInput {
            kind: CursorKind::PersonSelect,
            ..Default::default()
        };
        for _ in 0..180 {
            e.update(&settings, input, 1. / 120.).unwrap();
        }
        assert!(e.astra.ambient_only);
        let before = e.astra_painter.rasterizations;
        let time = e.astra.time;
        for _ in 0..120 {
            e.update(&settings, input, 1. / 120.).unwrap();
        }
        assert!((e.astra.time - time - 1.).abs() < 0.0000001);
        assert_eq!(e.astra_painter.rasterizations - before, 30);
        let normal = PointerInput {
            kind: CursorKind::Normal,
            ..input
        };
        for _ in 0..120 {
            e.update(&settings, normal, 1. / 120.).unwrap();
        }
        assert!(!e.astra.animate);
        let before = e.astra_painter.rasterizations;
        let time = e.astra.time;
        for _ in 0..12 {
            e.update(&settings, normal, 1. / 120.).unwrap();
        }
        assert_eq!(e.astra_painter.rasterizations, before);
        assert!((e.astra.time - time - 0.1).abs() < 0.0000001);
    }
    #[test]
    fn astra_reuse_is_invalidated_by_input_photo_music_and_live_transition() {
        let mut e = engine();
        let mut settings = serde_json::json!({"cursorTheme":"Astra"});
        let mut input = PointerInput {
            kind: CursorKind::PersonSelect,
            ..Default::default()
        };
        for _ in 0..180 {
            e.update(&settings, input, 1. / 120.).unwrap();
        }
        let mut renders = e.astra_painter.rasterizations;
        input.x += 1;
        e.update(&settings, input, 0.).unwrap();
        assert_eq!(e.astra_painter.rasterizations, renders + 1);
        renders += 1;
        e.update(&settings, input, 0.).unwrap();
        assert_eq!(e.astra_painter.rasterizations, renders);
        input.dpi = 144;
        e.update(&settings, input, 0.).unwrap();
        assert_eq!(e.astra_painter.rasterizations, renders + 1);
        renders += 1;
        input.primary_down = true;
        input.primary_pressed = true;
        e.update(&settings, input, 0.).unwrap();
        assert_eq!(e.astra_painter.rasterizations, renders + 1);
        renders += 1;
        input.primary_down = false;
        input.primary_pressed = false;
        e.update(&settings, input, 0.).unwrap();
        assert_eq!(e.astra_painter.rasterizations, renders + 1);
        renders += 1;
        settings["astraBackground"] = serde_json::json!("Photo");
        settings["astraPhotoPath"] = serde_json::json!(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/astra/deep-sky.jpg")
        );
        e.update(&settings, input, 0.).unwrap();
        assert_eq!(e.astra_painter.rasterizations, renders + 1);
        renders += 1;
        e.set_music_showing(true);
        for _ in 0..2 {
            e.update(&settings, input, 0.).unwrap();
        }
        assert_eq!(e.astra_painter.rasterizations, renders + 2);
        renders += 2;
        e.set_music_showing(false);
        e.update(&settings, input, 0.).unwrap();
        assert_eq!(e.astra_painter.rasterizations, renders + 1);
        renders += 1;
        e.update(&settings, input, 0.).unwrap();
        assert_eq!(e.astra_painter.rasterizations, renders);
        input.kind = CursorKind::No;
        for _ in 0..2 {
            let before = e.astra_painter.rasterizations;
            e.update(&settings, input, 1. / 120.).unwrap();
            assert!(e.astra_painter.rasterizations > before);
        }
        assert!(e.direct_fade);
    }
    #[test]
    fn busy_and_displaced_comet_never_freeze_on_the_ambient_cache() {
        let mut e = engine();
        let settings = serde_json::json!({"cursorTheme":"Astra"});
        let mut input = PointerInput {
            kind: CursorKind::Busy,
            ..Default::default()
        };
        for _ in 0..180 {
            e.update(&settings, input, 1. / 120.).unwrap();
        }
        assert!(e.astra.animate && !e.astra.ambient_only);
        let before = e.astra_painter.rasterizations;
        for _ in 0..12 {
            e.update(&settings, input, 1. / 120.).unwrap();
        }
        assert_eq!(e.astra_painter.rasterizations - before, 12);
        input.kind = CursorKind::WheelRest;
        e.update(&settings, input, 1. / 120.).unwrap();
        input.x = 100;
        for _ in 0..180 {
            e.update(&settings, input, 1. / 120.).unwrap();
        }
        assert!(e.astra.comet_amount > 0.99 && e.astra.animate && !e.astra.ambient_only);
        let before = e.astra_painter.rasterizations;
        for _ in 0..12 {
            e.update(&settings, input, 1. / 120.).unwrap();
        }
        assert_eq!(e.astra_painter.rasterizations - before, 12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_pointer_reuses_only_matching_raster_inputs() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for (theme, kind) in [
            ("Black", CursorKind::Normal),
            ("Black", CursorKind::WheelRest),
            ("CartoonHand", CursorKind::Normal),
        ] {
            let settings = serde_json::json!({"cursorTheme":theme});
            let mut engine = PointerEngine::new(&assets).unwrap();
            let mut input = PointerInput {
                kind,
                animations_enabled: false,
                ..Default::default()
            };
            let first = engine
                .update_frame(&settings, Some(1), input, 0.01)
                .unwrap()
                .unwrap();
            let steady = engine
                .update_frame(&settings, Some(1), input, 0.01)
                .unwrap()
                .unwrap();
            assert!(Arc::ptr_eq(&first, &steady), "{theme} {kind:?}");
            input.dpi = 144;
            let scaled = engine
                .update_frame(&settings, Some(1), input, 0.01)
                .unwrap()
                .unwrap();
            assert!(!Arc::ptr_eq(&steady, &scaled));
            let revised = engine
                .update_frame(&settings, Some(2), input, 0.01)
                .unwrap()
                .unwrap();
            assert!(!Arc::ptr_eq(&scaled, &revised));
            input.visible = false;
            assert!(engine
                .update_frame(&settings, Some(2), input, 0.01)
                .unwrap()
                .is_none());
            input.visible = true;
            let visible = engine
                .update_frame(&settings, Some(2), input, 0.01)
                .unwrap()
                .unwrap();
            assert!(!Arc::ptr_eq(&revised, &visible));
        }
    }
    #[test]
    fn pointer_cache_survives_reveal_radius_and_widget_movement() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for (theme, kind) in [
            ("Black", CursorKind::Normal),
            ("Black", CursorKind::WheelRest),
            ("CartoonHand", CursorKind::Normal),
            ("Astra", CursorKind::PersonSelect),
        ] {
            let mut engine = PointerEngine::new(&assets).unwrap();
            let mut data = serde_json::json!({"cursorTheme":theme,"desktopRevealRadius":180});
            let settings = PointerSettings::new(&data);
            let input = PointerInput {
                kind,
                animations_enabled: theme == "Astra",
                ..Default::default()
            };
            let (revision, snapshot) = settings.snapshot();
            if theme == "Astra" {
                for _ in 0..180 {
                    engine
                        .update_frame(&snapshot, Some(revision), input, 1. / 120.)
                        .unwrap();
                }
            }
            let first = engine
                .update_frame(&snapshot, Some(revision), input, 0.)
                .unwrap()
                .unwrap();
            for (key, value) in [
                ("desktopRevealRadius", serde_json::json!(260)),
                ("desktopMusicWidget", serde_json::json!({"x":120,"y":40})),
            ] {
                data[key] = value;
                assert!(!settings.publish(&data), "{theme} {kind:?} {key}");
                assert!(settings.refresh(revision).is_none());
                let (revision, snapshot) = settings.snapshot();
                let next = engine
                    .update_frame(&snapshot, Some(revision), input, 0.)
                    .unwrap()
                    .unwrap();
                assert!(Arc::ptr_eq(&first, &next), "{theme} {kind:?} {key}");
            }

            data["cursorScalePercent"] = serde_json::json!(140);
            assert!(settings.publish(&data));
            let (revision, snapshot) = settings
                .refresh(revision)
                .expect("pointer settings changed");
            let resized = engine
                .update_frame(&snapshot, Some(revision), input, 0.)
                .unwrap()
                .unwrap();
            assert!(!Arc::ptr_eq(&first, &resized), "{theme} {kind:?}");
        }
    }
    #[test]
    fn persisted_slots_keep_original_indices() {
        assert_eq!(CursorKind::Handwriting as usize, 29);
        assert_eq!(CursorKind::Magnifier as usize, 32);
        assert_eq!(CursorKind::from_index(33), None);
    }
    #[test]
    fn mixed_settings_keep_shape_and_style_separate() {
        let v = serde_json::json!({"cursorTheme":"Custom","customCursorStyles":"-2","customCursorShapes":"-P"});
        let (theme, kind) = selected(&v, CursorKind::Normal);
        assert_eq!(theme, CursorTheme::CartoonHand);
        assert_eq!(kind, CursorKind::Link);
    }
    #[test]
    fn legacy_mix_punctuation_codes_keep_their_borrowed_artwork() {
        for (code, expected) in [
            ('\\', CursorKind::WheelPanWest),
            (']', CursorKind::WheelPanNorthWest),
            ('^', CursorKind::Handwriting),
            ('_', CursorKind::LocationSelect),
            ('`', CursorKind::PersonSelect),
            ('a', CursorKind::Magnifier),
        ] {
            let v = serde_json::json!({"cursorTheme":"Custom","customCursorStyles":"-2","customCursorShapes":format!("-{code}")});
            assert_eq!(
                selected(&v, CursorKind::Normal),
                (CursorTheme::CartoonHand, expected)
            );
        }
    }
    #[test]
    fn chromium_and_edge_wheel_hashes_match() {
        assert_eq!(
            CursorKind::from_pixel_hash(2925051742567417102),
            Some(CursorKind::WheelPanNorth)
        );
        assert_eq!(CursorKind::from_pixel_hash(0), None);
    }
    #[test]
    fn every_visible_slot_renders_from_real_assets() {
        let mut engine =
            PointerEngine::new(&Path::new(env!("CARGO_MANIFEST_DIR")).join("assets")).unwrap();
        for theme in ["Standard", "Black", "CartoonHand", "Astra"] {
            for kind in KINDS.into_iter().skip(1) {
                let frame = engine
                    .preview(
                        &serde_json::json!({"CursorTheme":theme,"CursorScalePercent":70}),
                        kind,
                        96,
                    )
                    .unwrap_or_else(|e| panic!("{theme} {}: {e}", kind.name()));
                assert_eq!(
                    frame.pixels.len(),
                    (frame.width * frame.height * 4) as usize
                );
                assert!(frame.hotspot_x >= 0 && frame.hotspot_x < frame.width as i32);
                assert!(frame.hotspot_y >= 0 && frame.hotspot_y < frame.height as i32);
            }
        }
    }
    #[test]
    fn native_contours_stay_close_to_original_offscreen_references() {
        let mut original = Atlas::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/pointer"),
            "reference.json",
        )
        .unwrap();
        for kind in [
            CursorKind::Text,
            CursorKind::Link,
            CursorKind::ResizeWe,
            CursorKind::ResizeNs,
            CursorKind::Busy,
            CursorKind::Grab,
            CursorKind::Grabbing,
        ] {
            let reference = original
                .render(
                    &[Layer::new(
                        format!("standard.rest.{}", kind as u8),
                        0,
                        0.0,
                        1.0,
                    )],
                    2.5,
                )
                .unwrap();
            let native = drawing::native_vector(
                kind,
                1.0,
                (-36.85_f64).atan2(-18.0),
                axis_angle(kind),
                0.0,
                if kind == CursorKind::Grabbing {
                    1.0
                } else {
                    0.0
                },
                1.0,
                2.5,
                [0xffffff, 0, 0x336ab6],
            )
            .unwrap()
            .unwrap();
            let mut difference = 0_u64;
            let mut pixels = 0_u64;
            let extent = reference.hotspot_x.max(native.hotspot_x);
            let read = |f: &PointerFrame, x: i32, y: i32| -> [u8; 4] {
                let x = x + f.hotspot_x;
                let y = y + f.hotspot_y;
                if x < 0 || y < 0 || x >= f.width as i32 || y >= f.height as i32 {
                    [0; 4]
                } else {
                    f.pixels[((y as u32 * f.width + x as u32) * 4) as usize..][..4]
                        .try_into()
                        .unwrap()
                }
            };
            for y in -extent..=extent {
                for x in -extent..=extent {
                    let a = read(&reference, x, y);
                    let b = read(&native, x, y);
                    if a[3] > 0 || b[3] > 0 {
                        pixels += 1;
                        for c in 0..4 {
                            difference += a[c].abs_diff(b[c]) as u64;
                        }
                    }
                }
            }
            let mean = difference as f64 / (pixels * 4) as f64;
            assert!(
                mean < 8.0,
                "{} native source reference average channel error {mean}",
                kind.name()
            );
        }
    }
}

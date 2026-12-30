//! Native layered widget frames and hit actions in the original 320-coordinate design.
use super::{lyrics::LyricsScroll, Artwork, MediaSnapshot};
use crate::{
    audio::{AudioSnapshot, MusicWaveTrail},
    platform::Canvas,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
#[path = "widget_drawing.rs"]
mod drawing;
#[path = "layout.rs"]
pub(crate) mod layout;
#[path = "scene.rs"]
mod scene;
use drawing::*;
pub(crate) use cluster_widget::CoverTile;
#[cfg(test)]
#[path = "click_transition_tests.rs"]
mod click_transition_tests;
#[path = "cluster_widget.rs"]
mod cluster_widget;
#[path = "cover_raster.rs"]
pub(crate) mod cover_raster;
#[cfg(test)]
#[path = "dense_profile.rs"]
mod dense_profile;
#[path = "note.rs"]
mod note;
#[path = "note_edit.rs"]
mod note_edit;
pub use note::NoteActivatableZones;
#[cfg(test)]
#[path = "widget_transition_probe.rs"]
mod transition_probe;

type DesktopGeometry = (u64, Vec<(WidgetKind, i32, i32, u32, u32)>);
static DESKTOP_GEOMETRY: std::sync::OnceLock<std::sync::Mutex<DesktopGeometry>> =
    std::sync::OnceLock::new();
static DESKTOP_SNAPSHOT: std::sync::OnceLock<std::sync::Mutex<Option<Vec<Arc<WidgetFrame>>>>> =
    std::sync::OnceLock::new();
static DESKTOP_REQUEST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn desktop_widget_geometry() -> DesktopGeometry {
    DESKTOP_GEOMETRY
        .get_or_init(|| std::sync::Mutex::new((0, vec![])))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}
pub fn request_desktop_widget_snapshot() {
    DESKTOP_REQUEST.store(true, std::sync::atomic::Ordering::Release);
}
pub fn desktop_widget_snapshot() -> Option<Vec<Arc<WidgetFrame>>> {
    DESKTOP_SNAPSHOT
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}
fn publish_desktop_widgets(frames: &[WidgetFrame]) {
    let geometry = frames
        .iter()
        .filter(|f| f.kind != WidgetKind::Standalone)
        .map(|f| (f.kind, f.x, f.y, f.width, f.height))
        .collect::<Vec<_>>();
    {
        let mut previous = DESKTOP_GEOMETRY
            .get_or_init(|| std::sync::Mutex::new((0, vec![])))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if previous.1 != geometry {
            previous.0 = previous.0.wrapping_add(1);
            previous.1 = geometry;
        }
    }
    if DESKTOP_REQUEST.swap(false, std::sync::atomic::Ordering::AcqRel) {
        let snapshot = frames
            .iter()
            .filter(|f| f.kind != WidgetKind::Standalone)
            .map(|f| Arc::new(f.clone()))
            .collect();
        *DESKTOP_SNAPSHOT
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(snapshot);
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidgetKind {
    MusicPlayer,
    CoverCluster,
    Note,
    Standalone,
}
#[derive(Clone, Debug)]
pub struct WidgetFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
    pub x: i32,
    pub y: i32,
    pub topmost: bool,
    pub reveal_only: bool,
    pub kind: WidgetKind,
}
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetAction {
    None,
    EditNote,
    AddNoteTodo,
    ToggleNoteItem(usize),
    NoteFontDelta(i32),
    Toggle,
    Previous,
    Next,
    ToggleFavorite(super::Favorite),
    ToggleLyrics,
    ToggleSpectrum,
    Pin,
    DesktopPin,
    Resize,
    ResizeHeight,
    ResizeWidth,
    Drag,
    PlayTrack { title: String, artist: String, netease_id: Option<i64> },
}

#[derive(PartialEq)]
enum CoverHover {
    Main(WidgetAction),
    Small(usize),
}
const COVER_HOVER_HOLD: f64 = 0.22;

#[derive(Clone, Debug)]
pub struct Placement {
    pub enabled: bool,
    pub x: i32,
    pub y: i32,
    pub size: u32,
    pub height: u32,
    pub display_mode: u32,
}
// Keep the eye in its original position. In Reveal the desktop pin sits to its left.
fn cover_pins(reveal: bool) -> &'static [(f32, bool)] {
    if reveal {
        &[(248.0, false), (284.0, true)]
    } else {
        &[(284.0, false)]
    }
}

impl Placement {
    fn read_display_mode(value: &Value) -> u32 {
        match value["displayMode"].as_u64() {
            Some(2) => 2,
            Some(3) => 3,
            _ => 0,
        }
    }

    fn pin_mode(reveal_active: bool) -> u32 {
        if reveal_active {
            3
        } else {
            2
        }
    }

    fn pin_icon(&self, reveal_active: bool) -> (&'static str, bool) {
        let selected = self.display_mode == Self::pin_mode(reveal_active);
        let icon = if reveal_active {
            "icon.open"
        } else if selected {
            "icon.pin"
        } else {
            "icon.pinOff"
        };
        (icon, selected)
    }

    fn from_value(v: &Value, size_key: &str, default_size: u32, min: u32, max: u32) -> Self {
        let w = unsafe { crate::platform::GetSystemMetrics(0) };
        let h = unsafe { crate::platform::GetSystemMetrics(1) };
        let size = v[size_key]
            .as_u64()
            .filter(|v| *v > 0)
            .unwrap_or(default_size as u64)
            .clamp(min as u64, max as u64) as u32;
        let pos = |key: &str, default: i32| {
            v[key]
                .as_i64()
                .filter(|v| *v != i32::MIN as i64)
                .map(|v| v as i32)
                .unwrap_or(default)
        };
        Self {
            enabled: v["enabled"].as_bool().unwrap_or(false),
            x: pos("x", w - size as i32 - 24),
            y: pos("y", h - size as i32 - 64),
            size,
            height: 0,
            display_mode: Self::read_display_mode(v),
        }
    }
}
pub struct Widgets {
    data: PathBuf,
    pub player: Placement,
    pub cluster: Placement,
    note: Placement,
    note_english: bool,
    note_frame: Option<WidgetFrame>,
    note_hover: Option<(f32, f32)>,
    note_scroll: f32,
    note_max_scroll: f32,
    note_todo_hits: Vec<note::TodoHit>,
    note_paper: Option<note::NotePaperCache>,
    note_layout: Option<note::NoteLayoutCache>,
    note_editor: note_edit::NoteEditorState,
    note_resizing: bool,
    note_caret_drawn: bool,
    note_dpi_override: Option<u32>,
    paper_kit: Option<crate::ui::PaperKit>,
    pub standalone: Placement,
    player_hover: Option<(f32, f32)>,
    cluster_hover: Option<(f32, f32)>,
    cluster_pressed: Option<(f32, f32)>,
    pressed_key: Option<String>,
    player_opacity: f32,
    cluster_opacity: f32,
    cluster_controls_opacity: f32,
    cluster_hover_until: f64,
    cluster_preview: Option<(String, String)>,
    wave: MusicWaveTrail,
    scroll: LyricsScroll,
    now: f64,
    slots: Vec<layout::Slot>,
    cluster_extent: (i32, i32, i32, i32),
    artwork: Option<Canvas>,
    artwork_source: Option<Arc<Artwork>>,
    known_artwork_cache: Option<(Arc<Artwork>, Canvas)>,
    remembered_artwork_cache: Option<(Arc<Artwork>, Canvas)>,
    history_art: HashMap<String, Canvas>,
    retained_history: std::collections::HashSet<String>,
    reveal_active: bool,
    shown: MediaSnapshot,
    settings: Value,
    effect: crate::audio::effects::EffectRenderer,
    scene: scene::Scene,
    opening: Vec<layout::Slot>,
    opening_profile: Vec<layout::Slot>,
    layout_keys: Vec<String>,
    layout_history: Vec<usize>,
    seed: u32,
    reflows: u32,
    arranged: bool,
    big_key: String,
    cluster_shadow: i32,
    lyric_raster: std::cell::RefCell<super::lyric_raster::LyricRaster>,
    assets_dir: Option<PathBuf>,
    standalone_pointer: Option<crate::pointer::PointerEngine>,
    standalone_presence: f32,
    standalone_time: f64,
    standalone_settled: bool,
    standalone_frame: Option<WidgetFrame>,
    standalone_hotspot: (i32, i32),
    last_standalone_pulse: Option<u64>,
    static_cluster: Option<Canvas>,
    static_cluster_key: String,
    retained_cluster: Vec<u8>,
    retained_cluster_key: String,
    player_frame: Option<WidgetFrame>,
    cluster_frame: Option<WidgetFrame>,
    pub(crate) cluster_tiles: Vec<CoverTile>,
    cluster_big_offset: (i32, i32),
    player_resizing: bool,
    cluster_resizing: bool,
    player_resize_source: Option<WidgetFrame>,
    cluster_resize_source: Option<WidgetFrame>,
    player_dirty: bool,
    cluster_dirty: bool,
    standalone_dirty: bool,
    last_player_paint: f64,
    last_cluster_paint: f64,
    last_standalone_paint: f64,
    last_wave_step: f64,
    cluster_buffer: Vec<u8>,
    tile_buffer: Vec<u8>,
    composite_background_cache: Option<((u64, u32, i32), crate::frontend::Image)>,
    frame_cache: Vec<WidgetFrame>,
    last_media_revision: u64,
    force_paint: bool,
    unseen: bool,
    player_surface: std::cell::RefCell<Option<crate::frontend::Surface>>,
    #[cfg(test)]
    reference_cluster_compositing: bool,
    #[cfg(test)]
    note_work_area_override: Option<crate::platform::Rect>,
    #[cfg(test)]
    standalone_animations_override: Option<bool>,
}
impl Widgets {
    pub fn new(data: &Path, settings: &Value) -> Self {
        // Like ShowCoverCluster in the source: the normalized settings seed
        // is a serialization default, not the arrangement of this opening.
        Self::new_with_seed(data, settings, layout::fresh_seed())
    }
    fn new_with_seed(data: &Path, settings: &Value, seed: u32) -> Self {
        let count = crate::settings::cluster_cover_count(settings);
        let opening_profile = layout::create_with_count(
            seed,
            if count > 8 {
                crate::settings::MAX_CLUSTER_COVERS
            } else {
                8
            },
        );
        let opening = opening_profile[..count + 1].to_vec();
        let slots = opening[..1].to_vec();
        let cluster_extent = layout::extent(&slots);
        Self {
            data: data.to_owned(),
            player: player_placement(settings),
            cluster: cluster_placement(settings, &opening),
            note: note::placement(settings, None),
            note_english: false,
            note_frame: None,
            note_hover: None,
            note_scroll: 0.0,
            note_max_scroll: 0.0,
            note_todo_hits: vec![],
            note_paper: None,
            note_layout: None,
            note_editor: note_edit::NoteEditorState::from_text(
                settings["desktopNote"]["text"].as_str().unwrap_or(""),
            ),
            note_resizing: false,
            note_caret_drawn: false,
            note_dpi_override: None,
            paper_kit: None,
            standalone: standalone_placement(&settings["standaloneMusic"]),
            player_hover: None,
            cluster_hover: None,
            cluster_pressed: None,
            pressed_key: None,
            player_opacity: 0.0,
            cluster_opacity: 0.0,
            cluster_controls_opacity: 0.0,
            cluster_hover_until: f64::NEG_INFINITY,
            cluster_preview: None,
            wave: MusicWaveTrail::default(),
            scroll: LyricsScroll::default(),
            now: 0.0,
            slots,
            cluster_extent,
            artwork: None,
            artwork_source: None,
            known_artwork_cache: None,
            remembered_artwork_cache: None,
            history_art: HashMap::new(),
            retained_history: Default::default(),
            reveal_active: false,
            shown: MediaSnapshot::default(),
            settings: settings.clone(),
            effect: Default::default(),
            scene: Default::default(),
            opening,
            opening_profile,
            layout_keys: vec![],
            layout_history: vec![],
            seed,
            reflows: 0,
            arranged: false,
            big_key: String::new(),
            cluster_shadow: 0,
            lyric_raster: Default::default(),
            assets_dir: None,
            standalone_pointer: None,
            standalone_presence: 0.0,
            standalone_time: 0.0,
            standalone_settled: false,
            standalone_frame: None,
            standalone_hotspot: (0, 0),
            last_standalone_pulse: None,
            static_cluster: None,
            static_cluster_key: String::new(),
            retained_cluster: Vec::new(),
            retained_cluster_key: String::new(),
            player_frame: None,
            cluster_frame: None,
            cluster_big_offset: (0, 0),
            cluster_tiles: Vec::new(),
            player_resizing: false,
            cluster_resizing: false,
            player_resize_source: None,
            cluster_resize_source: None,
            player_dirty: true,
            cluster_dirty: true,
            standalone_dirty: true,
            last_player_paint: f64::NEG_INFINITY,
            last_cluster_paint: f64::NEG_INFINITY,
            last_standalone_paint: f64::NEG_INFINITY,
            last_wave_step: f64::NEG_INFINITY,
            cluster_buffer: Vec::new(),
            tile_buffer: Vec::new(),
            composite_background_cache: None,
            frame_cache: vec![],
            last_media_revision: 0,
            force_paint: true,
            unseen: false,
            player_surface: Default::default(),
            #[cfg(test)]
            reference_cluster_compositing: false,
            #[cfg(test)]
            note_work_area_override: None,
            #[cfg(test)]
            standalone_animations_override: None,
        }
    }
    pub fn set_assets_directory(&mut self, assets: &Path) {
        self.assets_dir = Some(assets.to_path_buf());
        self.standalone_pointer = None;
        self.paper_kit = crate::ui::PaperKit::load(assets).ok();
        self.note_paper = None;
        self.note_frame = None;
        self.standalone_dirty = true;
        self.standalone_settled = false;
    }
    pub fn update_settings(&mut self, settings: &Value) {
        if settings["desktopNote"]["text"] != self.settings["desktopNote"]["text"] {
            self.note_editor
                .sync_from_text(settings["desktopNote"]["text"].as_str().unwrap_or(""));
            self.note_layout = None;
            self.note_frame = None;
        }
        if settings["desktopNote"]["fontSize"] != self.settings["desktopNote"]["fontSize"] {
            self.note_layout = None;
            self.note_frame = None;
        }
        let next_note = note::placement(settings, self.note_dpi_override);
        if next_note.size != self.note.size
            || next_note.height != self.note.height
            || next_note.display_mode != self.note.display_mode
        {
            self.note_frame = None;
        }
        if !next_note.enabled && self.note_editor.active {
            self.note_editor.end_edit();
        }
        self.note = next_note;
        let next_player = player_placement(settings);
        if next_player.enabled != self.player.enabled
            || next_player.size != self.player.size
            || next_player.display_mode != self.player.display_mode
        {
            self.player_dirty = true;
        }
        self.player = next_player;
        if !self.cluster.enabled
            && settings["desktopCoverCluster"]["enabled"]
                .as_bool()
                .unwrap_or(false)
        {
            self.seed = layout::fresh_seed();
            let count = crate::settings::cluster_cover_count(settings);
            self.opening_profile = layout::create_with_count(
                self.seed,
                if count > 8 {
                    crate::settings::MAX_CLUSTER_COVERS
                } else {
                    8
                },
            );
            self.opening = self.opening_profile[..count + 1].to_vec();
            self.slots = self.opening[..1].to_vec();
            self.layout_keys.clear();
            self.layout_history.clear();
            self.scene = scene::Scene::default();
            self.reflows = 0;
            self.arranged = false;
            self.static_cluster = None;
            self.static_cluster_key.clear();
            self.retained_cluster_key.clear();
            self.cluster_hover = None;
            self.cluster_pressed = None;
            self.pressed_key = None;
            self.cluster_opacity = 0.0;
            self.cluster_controls_opacity = 0.0;
            self.cluster_hover_until = f64::NEG_INFINITY;
            self.cluster_preview = None;
            self.cluster_frame = None;
            self.cluster_dirty = true;
        }
        if crate::settings::cluster_cover_count(settings)
            != crate::settings::cluster_cover_count(&self.settings)
        {
            let count = crate::settings::cluster_cover_count(settings);
            if self.opening_profile.len() <= count {
                self.opening_profile =
                    layout::create_with_count(self.seed, crate::settings::MAX_CLUSTER_COVERS);
            }
            self.opening = self.opening_profile[..count + 1].to_vec();
            self.slots = self.opening[..1].to_vec();
            self.layout_keys.clear();
            self.layout_history.clear();
            self.cluster_pressed = None;
            self.pressed_key = None;
            self.static_cluster_key.clear();
            self.retained_cluster_key.clear();
            self.cluster_dirty = true;
        }
        let next_cluster = cluster_placement(settings, &self.opening);
        if next_cluster.size != self.cluster.size {
            self.static_cluster_key.clear();
            self.retained_cluster_key.clear();
            self.cluster_dirty = true;
        }
        if next_cluster.enabled != self.cluster.enabled
            || next_cluster.display_mode != self.cluster.display_mode
            || settings["desktopWidgetMouseDodge"] != self.settings["desktopWidgetMouseDodge"]
            || settings["desktopCoverCluster"]["lyricsEnabled"]
                != self.settings["desktopCoverCluster"]["lyricsEnabled"]
            || settings["desktopCoverCluster"]["spectrumEnabled"]
                != self.settings["desktopCoverCluster"]["spectrumEnabled"]
        {
            self.cluster_dirty = true;
        }
        self.cluster = next_cluster;
        let next_standalone = standalone_placement(&settings["standaloneMusic"]);
        let standalone_visual_changed = next_standalone.enabled != self.standalone.enabled
            || (self.standalone.enabled
                && (crate::platform::dpi_at((next_standalone.x, next_standalone.y))
                    != crate::platform::dpi_at((self.standalone.x, self.standalone.y))
                    || self.standalone_astra_contour()))
            || [
                "musicEffect",
                "musicLooks",
                "musicScalePercent",
                "cursorScalePercent",
                "cursorTheme",
                "cursorBodyRgb",
                "cursorOutlineRgb",
                "cursorAccentRgb",
                "astraBackground",
                "astraPhotoPath",
                "customCursorStyles",
                "customCursorShapes",
            ]
            .iter()
            .any(|k| settings[*k] != self.settings[*k]);
        if standalone_visual_changed {
            self.standalone_dirty = true;
            self.standalone_settled = false;
        }
        self.standalone = next_standalone;
        self.settings = settings.clone();
    }
    pub fn set_unseen(&mut self, unseen: bool) {
        if self.unseen && !unseen {
            self.player_dirty = true;
            self.cluster_dirty = true;
            self.standalone_dirty = true;
            self.standalone_settled = false;
            self.arranged = false;
        }
        self.unseen = unseen;
    }
    pub fn set_note_language(&mut self, english: bool) {
        if self.note_english != english {
            self.note_english = english;
            self.note_frame = None;
        }
    }
    pub fn set_reveal_active(&mut self, active: bool) {
        if self.reveal_active != active {
            if self.player.enabled {
                self.player_dirty = true;
            }
            if self.cluster.enabled {
                self.cluster_dirty = true;
            }
            if self.note.enabled {
                self.note_frame = None;
            }
        }
        self.reveal_active = active;
    }
    pub fn placement(&self, kind: WidgetKind) -> &Placement {
        match kind {
            WidgetKind::MusicPlayer => &self.player,
            WidgetKind::Note => &self.note,
            WidgetKind::CoverCluster => &self.cluster,
            WidgetKind::Standalone => &self.standalone,
        }
    }
    pub fn set_hover(&mut self, kind: WidgetKind, pointer: Option<(f32, f32)>) {
        match kind {
            WidgetKind::MusicPlayer => {
                if self.player_hover != pointer {
                    self.player_dirty |= self.player_hover.map(|(x, y)| self.hit_test(kind, x, y))
                        != pointer.map(|(x, y)| self.hit_test(kind, x, y));
                    self.player_hover = pointer;
                }
            }
            WidgetKind::CoverCluster => {
                if self.cluster_hover != pointer {
                    let before = self.cluster_hover_zone(self.cluster_hover);
                    let after = self.cluster_hover_zone(pointer);
                    if before.is_some() && after.is_none() {
                        // Leaving a settled card still gets the gap between covers,
                        // even when motion on that card didn't require a repaint.
                        self.cluster_hover_until = self.now + COVER_HOVER_HOLD;
                    }
                    self.cluster_dirty |= before != after;
                    self.cluster_hover = pointer;
                }
            }
            WidgetKind::Note => {
                let scale = self.note_scale();
                let h = note::effective_height(&self.note, scale);
                let before = note::hover_zone(
                    self.note.size,
                    h,
                    scale,
                    &self.note_todo_hits,
                    self.note_hover,
                    self.reveal_active,
                );
                let after = note::hover_zone(
                    self.note.size,
                    h,
                    scale,
                    &self.note_todo_hits,
                    pointer,
                    self.reveal_active,
                );
                self.note_hover = pointer;
                if before != after {
                    self.note_frame = None;
                }
            }
            _ => {}
        }
    }
    pub fn set_pressed(&mut self, kind: WidgetKind, pointer: Option<(f32, f32)>) {
        if kind == WidgetKind::CoverCluster {
            if self.cluster_pressed != pointer {
                self.cluster_dirty = true;
            }
            self.cluster_pressed = pointer;
        }
    }
    /// The persisted X/Y of a cluster are the large cover's origin, not its transparent window origin.
    pub fn set_placement(
        &mut self,
        kind: WidgetKind,
        x: i32,
        y: i32,
        size: u32,
    ) -> (&'static str, Value) {
        let old_standalone_pos = (self.standalone.x, self.standalone.y);
        let astra_contour = self.standalone_astra_contour();
        let (key, placement, size_key, min) = match kind {
            WidgetKind::MusicPlayer => ("desktopMusicWidget", &mut self.player, "size", 192),
            WidgetKind::Note => ("desktopNote", &mut self.note, "size", 192),
            WidgetKind::CoverCluster => ("desktopCoverCluster", &mut self.cluster, "bigSize", 128),
            WidgetKind::Standalone => ("standaloneMusic", &mut self.standalone, "size", 96),
        };
        let next_size = if kind == WidgetKind::Standalone {
            placement.size
        } else {
            size.clamp(min, 568)
        };
        let size_changed = placement.size != next_size;
        placement.x = x;
        placement.y = y;
        placement.size = next_size;
        let enabled = placement.enabled;
        let display_mode = placement.display_mode;
        if size_changed {
            match kind {
                WidgetKind::MusicPlayer => self.player_dirty = true,
                WidgetKind::CoverCluster => {
                    self.static_cluster_key.clear();
                    self.retained_cluster_key.clear();
                    self.cluster_dirty = true;
                }
                WidgetKind::Note => self.note_frame = None,
                WidgetKind::Standalone => {}
            }
        } else if kind == WidgetKind::Standalone
            && old_standalone_pos != (x, y)
            && (astra_contour
                || crate::platform::dpi_at(old_standalone_pos) != crate::platform::dpi_at((x, y)))
        {
            self.standalone_dirty = true;
            self.standalone_settled = false;
        }
        let mut value = json!({"enabled":enabled,"x":x,"y":y,"displayMode":display_mode});
        if kind != WidgetKind::Standalone {
            value[size_key] = json!(next_size);
        }
        if kind == WidgetKind::Note {
            let scale = self.note_scale();
            let h = note::effective_height(&self.note, scale);
            value["height"] = json!(h);
            value["fontSize"] = json!(self.note_font_size().round() as i32);
            value["text"] = self.settings["desktopNote"]["text"].clone();
        }
        if kind == WidgetKind::CoverCluster {
            value["seed"] = json!(self.seed);
            value["floatingCount"] = json!(crate::settings::cluster_cover_count(&self.settings));
            for key in ["lyricsEnabled", "spectrumEnabled"] {
                value[key] = json!(self.settings["desktopCoverCluster"][key]
                    .as_bool()
                    .unwrap_or(true));
            }
        }
        (key, value)
    }
    #[cfg(test)]
    pub fn set_note_dpi_override(&mut self, dpi: Option<u32>) {
        if self.note_dpi_override != dpi {
            self.note_dpi_override = dpi;
            self.note = note::placement(&self.settings, dpi);
            self.note_paper = None;
            self.note_layout = None;
            self.note_frame = None;
        }
    }
    pub fn set_note_resizing(&mut self, resizing: bool) {
        if self.note_resizing != resizing {
            self.note_resizing = resizing;
            if !resizing {
                self.note_frame = None;
            }
        }
    }
    pub fn set_resizing(&mut self, kind: WidgetKind, resizing: bool) {
        match kind {
            WidgetKind::MusicPlayer => {
                if self.player_resizing == resizing {
                    return;
                }
                self.player_resizing = resizing;
                if resizing {
                    self.player_resize_source = self.player_frame.clone();
                } else {
                    self.player_resize_source = None;
                    self.player_dirty = true;
                }
            }
            WidgetKind::CoverCluster => {
                if self.cluster_resizing == resizing {
                    return;
                }
                self.cluster_resizing = resizing;
                if resizing {
                    self.cluster_resize_source = self.cluster_frame.clone();
                } else {
                    self.cluster_resize_source = None;
                    self.cluster_dirty = true;
                }
            }
            WidgetKind::Note => self.set_note_resizing(resizing),
            WidgetKind::Standalone => {}
        }
    }
    pub fn is_note_editing(&self) -> bool {
        self.note_editor.active
    }
    pub fn note_caret_pixel(&self) -> Option<(f32, f32, f32)> {
        self.note_editor.caret_pixel
    }
    pub fn note_activatable_zones(&self) -> NoteActivatableZones {
        let scale = self.note_scale();
        let width = self.note.size.max(note::min_width(scale));
        let height = note::effective_height(&self.note, scale);
        note::activatable_zones(width, height, scale, &self.note_todo_hits)
    }
    pub fn note_bounds(&self, anchor: (i32, i32)) -> (u32, u32, u32, u32) {
        let dpi = self
            .note_dpi_override
            .unwrap_or_else(|| crate::platform::dpi_at(anchor));
        let scale = note::scale_for_dpi(dpi);
        let work = crate::platform::work_area(anchor);
        #[cfg(test)]
        let work = self.note_work_area_override.unwrap_or(work);
        (
            note::min_width(scale),
            note::max_width(work, scale),
            note::min_height(scale),
            note::max_height(work, scale),
        )
    }
    pub fn scroll_note(&mut self, delta: i32) -> bool {
        if delta == 0 || self.note_max_scroll <= 0.0 {
            return false;
        }
        let scale = self.note_scale();
        let step = -(delta as f32 / 120.0) * 44.0 * scale;
        let next = (self.note_scroll + step).clamp(0.0, self.note_max_scroll);
        if (next - self.note_scroll).abs() < 0.25 {
            return false;
        }
        self.note_scroll = next;
        self.note_frame = None;
        true
    }
    pub fn adjust_note_font_size(&mut self, delta_dip: f32) -> Option<(&'static str, Value)> {
        let current = self.note_font_size().round() as i32;
        let next = (current + delta_dip.round() as i32)
            .clamp(note::MIN_FONT_SIZE as i32, note::MAX_FONT_SIZE as i32);
        if next == current {
            return None;
        }
        self.settings["desktopNote"]["fontSize"] = json!(next);
        self.note_layout = None;
        self.note_frame = None;
        Some((
            "/desktopNote/fontSize",
            self.settings["desktopNote"]["fontSize"].clone(),
        ))
    }
    pub fn reset_note_font_size(&mut self) -> Option<(&'static str, Value)> {
        let delta = note::DEFAULT_FONT_SIZE - self.note_font_size();
        self.adjust_note_font_size(delta)
    }
    fn commit_note_text(&mut self) -> (&'static str, Value) {
        let text = self.note_editor.serialize();
        self.settings["desktopNote"]["text"] = json!(text);
        self.note_frame = None;
        (
            "/desktopNote/text",
            self.settings["desktopNote"]["text"].clone(),
        )
    }
    pub fn begin_note_edit_at(&mut self, x: f32, y: f32, extend_selection: bool) {
        let cursor = self.note_cursor_from_point(x, y);
        self.note_editor.begin_at(cursor, extend_selection, self.now);
        self.note_frame = None;
    }
    pub fn select_note_word_at(&mut self, x: f32, y: f32) {
        let cursor = self.note_cursor_from_point(x, y);
        self.note_editor.select_word_at(cursor, self.now);
        self.note_frame = None;
    }
    pub fn select_note_line_at(&mut self, x: f32, y: f32) {
        let cursor = self.note_cursor_from_point(x, y);
        self.note_editor.select_line(cursor.line, self.now);
        self.note_frame = None;
    }
    pub fn drag_note_select_to(&mut self, x: f32, y: f32) {
        if !self.note_editor.active {
            return;
        }
        let cursor = self.note_cursor_from_point(x, y);
        if cursor != self.note_editor.caret {
            self.note_editor.drag_select_to(cursor, self.now);
            self.note_frame = None;
        }
    }
    pub fn focus_note_inline(&mut self) {
        self.note_editor.focus_end(self.now);
        self.note_frame = None;
    }
    pub fn end_note_edit(&mut self) -> bool {
        if self.note_editor.end_edit() {
            self.note_frame = None;
            true
        } else {
            false
        }
    }
    pub fn add_note_todo_inline(&mut self) -> (&'static str, Value) {
        self.note_editor.add_todo_and_focus(self.now);
        self.commit_note_text()
    }
    pub fn note_insert_text(&mut self, text: &str) -> Option<(&'static str, Value)> {
        if !self.note_editor.active {
            return None;
        }
        if self.note_editor.insert_text(text, self.now) {
            Some(self.commit_note_text())
        } else {
            None
        }
    }
    pub fn note_ime_preedit(&mut self, text: String, cursor: usize) {
        if !self.note_editor.active {
            return;
        }
        self.note_editor.set_ime_preedit(text, cursor, self.now);
        self.note_frame = None;
    }
    pub fn note_ime_commit(&mut self, text: &str) -> Option<(&'static str, Value)> {
        if !self.note_editor.active {
            return None;
        }
        if self.note_editor.insert_text(text, self.now) {
            Some(self.commit_note_text())
        } else {
            self.note_editor.clear_ime();
            self.note_frame = None;
            None
        }
    }
    pub fn note_ime_clear(&mut self) {
        if self.note_editor.clear_ime() {
            self.note_frame = None;
        }
    }
    pub fn note_key_down(
        &mut self,
        vk: u32,
        shift: bool,
        ctrl: bool,
    ) -> Option<(&'static str, Value)> {
        if !self.note_editor.active {
            return None;
        }
        if ctrl {
            match vk {
                0x41 => {
                    self.note_editor.select_all(self.now);
                    self.note_frame = None;
                    return None;
                }
                0x43 => {
                    if let Some(sel) = self.note_editor.selected_text() {
                        crate::native::copy_note_text(&sel);
                    }
                    return None;
                }
                0x58 => {
                    if self.note_editor.cut_selection(self.now, crate::native::copy_note_text) {
                        return Some(self.commit_note_text());
                    }
                    return None;
                }
                0x56 => {
                    if let Some(pasted) = crate::platform::clipboard_get_text() {
                        if self.note_editor.insert_text(&pasted, self.now) {
                            return Some(self.commit_note_text());
                        }
                    }
                    return None;
                }
                0x5A => {
                    let changed = if shift {
                        self.note_editor.redo(self.now)
                    } else {
                        self.note_editor.undo(self.now)
                    };
                    if changed {
                        return Some(self.commit_note_text());
                    }
                    return None;
                }
                0x59 => {
                    if self.note_editor.redo(self.now) {
                        return Some(self.commit_note_text());
                    }
                    return None;
                }
                0x25 => {
                    self.note_editor.move_left(shift, true, self.now);
                    self.note_frame = None;
                    return None;
                }
                0x27 => {
                    self.note_editor.move_right(shift, true, self.now);
                    self.note_frame = None;
                    return None;
                }
                0x24 => {
                    self.note_editor.move_home(shift, true, self.now);
                    self.note_frame = None;
                    return None;
                }
                0x23 => {
                    self.note_editor.move_end(shift, true, self.now);
                    self.note_frame = None;
                    return None;
                }
                0xBB | 0x6B => return self.adjust_note_font_size(note::FONT_SIZE_STEP),
                0xBD | 0x6D => return self.adjust_note_font_size(-note::FONT_SIZE_STEP),
                0x30 | 0x60 => return self.reset_note_font_size(),
                _ => return None,
            }
        }
        match vk {
            0x1B => {
                self.end_note_edit();
                None
            }
            0x08 => self
                .note_editor
                .backspace(self.now)
                .then(|| self.commit_note_text()),
            0x2E => self
                .note_editor
                .delete_forward(self.now)
                .then(|| self.commit_note_text()),
            0x0D => self
                .note_editor
                .enter(self.now)
                .then(|| self.commit_note_text()),
            0x09 => {
                let changed = if shift {
                    self.note_editor.outdent(self.now)
                } else {
                    self.note_editor.indent(self.now)
                };
                changed.then(|| self.commit_note_text())
            }
            0x25 => {
                self.note_editor.move_left(shift, false, self.now);
                self.note_frame = None;
                None
            }
            0x27 => {
                self.note_editor.move_right(shift, false, self.now);
                self.note_frame = None;
                None
            }
            0x26 => {
                self.note_move_vertical(-1, shift);
                self.note_frame = None;
                None
            }
            0x28 => {
                self.note_move_vertical(1, shift);
                self.note_frame = None;
                None
            }
            0x24 => {
                self.note_editor.move_home(shift, false, self.now);
                self.note_frame = None;
                None
            }
            0x23 => {
                self.note_editor.move_end(shift, false, self.now);
                self.note_frame = None;
                None
            }
            _ => None,
        }
    }
    pub fn set_note_placement(
        &mut self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> (&'static str, Value) {
        let (min_w, max_w, min_h, max_h) = self.note_bounds((x, y));
        let next_w = width.clamp(min_w, max_w);
        let next_h = height.clamp(min_h, max_h);
        if self.note.size != next_w || self.note.height != next_h {
            self.note_frame = None;
        }
        self.note.x = x;
        self.note.y = y;
        self.note.size = next_w;
        self.note.height = next_h;
        (
            "desktopNote",
            json!({
                "enabled": self.note.enabled,
                "x": x,
                "y": y,
                "size": next_w,
                "height": next_h,
                "fontSize": self.note_font_size().round() as i32,
                "displayMode": self.note.display_mode,
                "text": self.settings["desktopNote"]["text"].clone(),
            }),
        )
    }
    pub fn toggle_note_todo(&mut self, line_index: usize) -> Option<(&'static str, Value)> {
        let updated = self.note_editor.toggle_todo(line_index, self.now)?;
        self.settings["desktopNote"]["text"] = json!(updated);
        self.note_frame = None;
        Some((
            "/desktopNote/text",
            self.settings["desktopNote"]["text"].clone(),
        ))
    }
    pub fn cycle_display_mode(&mut self, kind: WidgetKind) -> (&'static str, Value) {
        self.toggle_pin(kind, self.reveal_active)
    }
    pub fn toggle_pin(&mut self, kind: WidgetKind, reveal_only: bool) -> (&'static str, Value) {
        let scale = self.note_scale();
        let p = match kind {
            WidgetKind::MusicPlayer => &mut self.player,
            WidgetKind::Note => &mut self.note,
            WidgetKind::CoverCluster => &mut self.cluster,
            WidgetKind::Standalone => &mut self.standalone,
        };
        p.display_mode = match kind {
            WidgetKind::MusicPlayer | WidgetKind::CoverCluster | WidgetKind::Note => {
                let target = Placement::pin_mode(reveal_only);
                if p.display_mode == target {
                    0
                } else {
                    target
                }
            }
            WidgetKind::Standalone => match p.display_mode {
                0 => 2,
                2 => 3,
                _ => 0,
            },
        };
        let (x, y, size, height) = (p.x, p.y, p.size, note::effective_height(p, scale));
        match kind {
            WidgetKind::MusicPlayer => self.player_dirty = true,
            WidgetKind::CoverCluster => self.cluster_dirty = true,
            WidgetKind::Note => {
                self.note_frame = None;
                return self.set_note_placement(x, y, size, height);
            }
            WidgetKind::Standalone => self.standalone_dirty = true,
        }
        self.set_placement(kind, x, y, size)
    }
    pub fn cluster_transitioning(&self) -> bool {
        self.scene.covers.values().any(|c| {
            [c.x, c.y, c.side, c.age, c.big, c.opacity, c.scale]
                .iter()
                .any(|t| !t.done(self.now))
                || c.fading.is_some()
                || c.leaving
        })
    }
    fn standalone_effect(&self) -> u32 {
        self.settings["musicEffect"].as_u64().unwrap_or(0) as u32
    }
    fn standalone_astra_contour(&self) -> bool {
        if self.standalone_effect() != 0 {
            return false;
        }
        let bg_default = self.settings["musicLooks"]
            .get("contourBackground")
            .is_none_or(|v| {
                v.as_u64() == Some(0)
                    || v.as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("Default"))
            });
        if !bg_default {
            return false;
        }
        let theme = self.settings["cursorTheme"].as_u64().unwrap_or(0);
        theme == 4
            || (theme == 3
                && self.settings["customCursorStyles"]
                    .as_str()
                    .and_then(|s| s.chars().nth(1))
                    == Some('4'))
    }
    fn cluster_has_lyrics(&self, media: &MediaSnapshot) -> bool {
        self.settings["desktopCoverCluster"]["lyricsEnabled"]
            .as_bool()
            .unwrap_or(true)
            && !media.state.nothing
            && !media.lyrics.lines.is_empty()
    }
    fn cluster_shows_spectrum(&self, media: &MediaSnapshot) -> bool {
        !self.cluster_has_lyrics(media)
            && self.settings["desktopCoverCluster"]["spectrumEnabled"]
                .as_bool()
                .unwrap_or(true)
    }
    fn opt_arc_eq<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
        match (a, b) {
            (Some(x), Some(y)) => Arc::ptr_eq(x, y),
            (None, None) => true,
            _ => false,
        }
    }
    fn media_changed(&self, media: &MediaSnapshot) -> bool {
        if media.revision != 0 && self.last_media_revision == media.revision {
            return false;
        }
        if self.shown.state != media.state
            || self.shown.favorite != media.favorite
            || self.shown.command_busy != media.command_busy
            || self.shown.artwork_trusted != media.artwork_trusted
            || (self.shown.artwork_age < 0.6) != (media.artwork_age < 0.6)
            || !Self::opt_arc_eq(&self.shown.artwork, &media.artwork)
            || !Self::opt_arc_eq(&self.shown.known_artwork, &media.known_artwork)
            || !Self::opt_arc_eq(&self.shown.remembered_artwork, &media.remembered_artwork)
            || self.shown.lyrics.track_key != media.lyrics.track_key
            || !Arc::ptr_eq(&self.shown.lyrics.lines, &media.lyrics.lines)
            || self.shown.clickable_history != media.clickable_history
            || self.shown.history.len() != media.history.len()
        {
            return true;
        }
        let same_track = |a: &super::CoverTrack, b: &super::CoverTrack| {
            a.title == b.title
                && a.artist == b.artist
                && a.source == b.source
                && a.cover_file == b.cover_file
                && a.netease_id == b.netease_id
                && a.cover_url == b.cover_url
        };
        match (&self.shown.remembered, &media.remembered) {
            (Some(a), Some(b)) if !same_track(a, b) => return true,
            (Some(_), None) | (None, Some(_)) => return true,
            _ => {}
        }
        self.shown
            .history
            .iter()
            .zip(&media.history)
            .any(|(a, b)| !same_track(a, b))
    }
    fn standalone_audio_live(&self, audio: &AudioSnapshot) -> bool {
        let has_new_pulse = self.last_standalone_pulse != Some(audio.pulse_revision)
            && (audio.pulse_revision != 0
                || audio.beat > 0.0
                || audio.onset > 0.0
                || audio.hits.iter().any(|&v| v > 0.0));
        audio.audible || audio.levels.iter().any(|&v| v > 0.0) || has_new_pulse
    }
    pub(crate) fn active_period(
        &self,
        media: &MediaSnapshot,
        audio: &AudioSnapshot,
    ) -> Option<std::time::Duration> {
        if self.unseen {
            return None;
        }
        let visible = |placement: &Placement| {
            placement.enabled && (placement.display_mode != 3 || self.reveal_active)
        };
        let mut hz_60 = false;
        let mut hz_30 = false;

        let standalone_audio_live = self.standalone_audio_live(audio);
        let standalone_target = if self.standalone.enabled { 1.0 } else { 0.0 };
        if self.standalone.enabled || self.standalone_presence > 0.0 {
            if self.force_paint
                || self.standalone_dirty
                || self.standalone_presence != standalone_target
                || standalone_audio_live
                || !self.standalone_settled
            {
                hz_60 = true;
            }
        }

        if visible(&self.cluster) {
            let (over_main, over_small_card) = self.cluster_hover_cards();
            let info_target = if over_main || over_small_card || self.now <= self.cluster_hover_until
            {
                1.0
            } else {
                0.0
            };
            let controls_target = if over_main { 1.0 } else { 0.0 };
            let hold_active =
                !over_main && !over_small_card && self.now <= self.cluster_hover_until;
            let opacity_moving = self.cluster_opacity != info_target
                || self.cluster_controls_opacity != controls_target
                || hold_active;
            if self.force_paint
                || self.cluster_dirty
                || opacity_moving
                || self.scene.covers.values().any(|c| c.moving(self.last_cluster_paint))
            {
                hz_60 = true;
            } else {
                let lyrics_changing = self.cluster_has_lyrics(media)
                    && (self.scroll.animating
                        || super::lyrics::current_line(
                            &media.lyrics.lines,
                            media.lyrics.position_seconds,
                        ) != self.scroll.current_index);
                let spectrum_moving = self.cluster_shows_spectrum(media)
                    && self.wave.is_animating(media.state.playing, &audio.levels);
                if lyrics_changing || spectrum_moving {
                    hz_30 = true;
                }
            }
        }

        if visible(&self.player) {
            let target_opacity = if self.player_hover.is_some() { 1.0 } else { 0.0 };
            if self.force_paint
                || self.player_dirty
                || self.player_opacity != target_opacity
                || self.wave.is_animating(media.state.playing, &audio.levels)
            {
                hz_30 = true;
            }
        }

        if visible(&self.note) && self.note_frame.is_none() {
            hz_30 = true;
        }

        if hz_60 {
            Some(std::time::Duration::from_nanos(16_666_667))
        } else if hz_30 {
            Some(std::time::Duration::from_nanos(33_333_333))
        } else if visible(&self.note) && self.note_editor.active {
            // Wake cleanly for steady caret blink (~530ms) without spinning CPU.
            Some(std::time::Duration::from_millis(240))
        } else {
            None
        }
    }
    pub fn tick(
        &mut self,
        media: &MediaSnapshot,
        audio: &AudioSnapshot,
        dt: f64,
    ) -> Vec<WidgetFrame> {
        if self.unseen {
            publish_desktop_widgets(&self.frame_cache);
            return self.frame_cache.clone();
        }
        let dt = dt.max(0.0);
        self.now += dt;
        let force = std::mem::take(&mut self.force_paint);
        let media_changed = self.media_changed(media);
        self.last_media_revision = media.revision;
        if media_changed {
            self.shown = media.clone();
            self.player_dirty = true;
            self.cluster_dirty = true;
        }
        if !Self::opt_arc_eq(&self.artwork_source, &media.artwork) {
            self.artwork_source = media.artwork.clone();
            self.artwork = media.artwork.as_ref().and_then(|a| art_canvas(a));
            self.player_dirty = true;
            self.cluster_dirty = true;
        }
        if !Self::opt_arc_eq(
            &self
                .known_artwork_cache
                .as_ref()
                .map(|(src, _)| src.clone()),
            &media.known_artwork,
        ) {
            self.known_artwork_cache = media
                .known_artwork
                .as_ref()
                .and_then(|a| art_canvas(a).map(|canvas| (a.clone(), canvas)));
            self.player_dirty = true;
            self.cluster_dirty = true;
        }
        if !Self::opt_arc_eq(
            &self
                .remembered_artwork_cache
                .as_ref()
                .map(|(src, _)| src.clone()),
            &media.remembered_artwork,
        ) {
            self.remembered_artwork_cache = media
                .remembered_artwork
                .as_ref()
                .and_then(|a| art_canvas(a).map(|canvas| (a.clone(), canvas)));
            self.player_dirty = true;
            self.cluster_dirty = true;
        }

        let visible = |placement: &Placement, reveal: bool| {
            placement.enabled && (placement.display_mode != 3 || reveal)
        };
        let note_visible = visible(&self.note, self.reveal_active);
        let player_visible = visible(&self.player, self.reveal_active);
        let cluster_visible = visible(&self.cluster, self.reveal_active);

        let wave_needed =
            player_visible || (cluster_visible && self.cluster_shows_spectrum(media));
        let mut wave_changed = false;
        if wave_needed
            && (force
                || media_changed
                || self.wave.is_animating(media.state.playing, &audio.levels))
            && (force || media_changed || self.now - self.last_wave_step >= 1.0 / 30.0 - 1e-9)
        {
            let wdt = if self.last_wave_step.is_finite() {
                self.now - self.last_wave_step
            } else {
                dt
            };
            self.last_wave_step = self.now;
            self.wave.advance(wdt, media.state.playing, &audio.levels);
            wave_changed = true;
        }

        let lyrics_changed = self.scroll.advance(&media.lyrics, self.now);

        let mut frames = Vec::with_capacity(4);
        if note_visible {
            if let Ok(frame) = self.note_frame() {
                frames.push(frame);
            }
        } else {
            self.note_frame = None;
        }

        if player_visible {
            let target_opacity = if self.player_hover.is_some() { 1.0 } else { 0.0 };
            let opacity_moving = self.player_opacity != target_opacity;
            let due = force
                || self.player_dirty
                || self.player_frame.is_none()
                || ((opacity_moving || wave_changed)
                    && self.now - self.last_player_paint >= 1.0 / 30.0 - 1e-9);
            if due {
                let pdt = if self.last_player_paint.is_finite() {
                    self.now - self.last_player_paint
                } else {
                    dt
                };
                self.last_player_paint = self.now;
                self.player_dirty = false;
                self.player_opacity = approach(
                    self.player_opacity,
                    target_opacity,
                    pdt.clamp(0.0, 0.1) as f32 / 0.2,
                );
                let pointer = self.player_hover.map(|(x, y)| {
                    (
                        x * 320.0 / self.player.size as f32,
                        y * 320.0 / self.player.size as f32,
                    )
                });
                let preview = self.player_resizing.then(|| {
                    self.player_resize_source.as_ref().and_then(|source| {
                        resize_frame_preview(
                            source,
                            self.player.size,
                            self.player.size,
                            self.player.x,
                            self.player.y,
                        )
                    })
                });
                if let Some(mut f) = preview.flatten() {
                    f.topmost = self.player.display_mode == 2;
                    f.reveal_only = self.player.display_mode == 3;
                    self.player_frame = Some(f.clone());
                    frames.push(f);
                } else if let Ok(canvas) = self.draw_player(
                    media,
                    self.player.size,
                    false,
                    self.player_opacity,
                    self.player_opacity,
                    false,
                    pointer,
                    None,
                    self.player_artwork(media).is_none(),
                ) {
                    let f = frame(
                        canvas,
                        &self.player,
                        WidgetKind::MusicPlayer,
                        self.player.x,
                        self.player.y,
                    );
                    self.player_frame = Some(f.clone());
                    frames.push(f);
                } else if let Some(mut cached) = self.player_frame.clone() {
                    cached.x = self.player.x;
                    cached.y = self.player.y;
                    frames.push(cached);
                }
            } else if let Some(cached) = &mut self.player_frame {
                cached.x = self.player.x;
                cached.y = self.player.y;
                cached.topmost = self.player.display_mode == 2;
                cached.reveal_only = self.player.display_mode == 3;
                frames.push(cached.clone());
            }
        } else {
            self.player_frame = None;
        }

        if cluster_visible {
            // A slow tick can cross the end of every tween. Paint the settled
            // frame once so both the desktop bitmap and its cover layers finish.
            let scene_moving = self.scene.covers.values().any(|c| c.moving(self.last_cluster_paint));
            let (over_main, over_small_card) = self.cluster_hover_cards();
            let info_target = if over_main || over_small_card || self.now <= self.cluster_hover_until
            {
                1.0
            } else {
                0.0
            };
            let controls_target = if over_main { 1.0 } else { 0.0 };
            let opacity_moving = self.cluster_frame.is_some()
                && (self.cluster_opacity != info_target
                    || self.cluster_controls_opacity != controls_target);
            let cluster_lyrics_active = self.cluster_has_lyrics(media)
                && self.cluster_opacity < 1.0
                && (lyrics_changed || self.scroll.animating);
            let cluster_wave_active = self.cluster_shows_spectrum(media) && wave_changed;
            let fast_60 = scene_moving || opacity_moving;
            let period = if fast_60 { 1.0 / 60.0 } else { 1.0 / 30.0 };
            let wants_step = fast_60 || cluster_lyrics_active || cluster_wave_active;
            let due = force
                || self.cluster_dirty
                || self.cluster_frame.is_none()
                || (wants_step && self.now - self.last_cluster_paint >= period - 1e-9);
            if due {
                let cdt = if self.last_cluster_paint.is_finite() {
                    self.now - self.last_cluster_paint
                } else {
                    dt
                };
                self.last_cluster_paint = self.now;
                self.cluster_dirty = false;
                let _timing = crate::diagnostics::Timing::start(crate::diagnostics::Metric::Covers);
                let preview = if self.cluster_resizing {
                    let (width, height, big_x, big_y) = self.cluster_preview_geometry();
                    self.cluster_resize_source.as_ref().and_then(|source| {
                        resize_frame_preview(
                            source,
                            width,
                            height,
                            self.cluster.x - big_x,
                            self.cluster.y - big_y,
                        )
                        .map(|mut frame| {
                            frame.topmost = self.cluster.display_mode == 2;
                            frame.reveal_only = self.cluster.display_mode == 3;
                            (frame, (big_x, big_y))
                        })
                    })
                } else {
                    None
                };
                if let Some((f, offset)) = preview {
                    self.cluster_big_offset = offset;
                    self.cluster_frame = Some(f.clone());
                    frames.push(f);
                } else if let Ok(f) = self.draw_cluster(media, cdt) {
                    self.cluster_big_offset = (self.cluster.x - f.x, self.cluster.y - f.y);
                    self.cluster_frame = Some(f.clone());
                    frames.push(f);
                } else if let Some(mut cached) = self.cluster_frame.clone() {
                    cached.x = self.cluster.x - self.cluster_big_offset.0;
                    cached.y = self.cluster.y - self.cluster_big_offset.1;
                    frames.push(cached);
                }
            } else if let Some(cached) = &mut self.cluster_frame {
                cached.x = self.cluster.x - self.cluster_big_offset.0;
                cached.y = self.cluster.y - self.cluster_big_offset.1;
                cached.topmost = self.cluster.display_mode == 2;
                cached.reveal_only = self.cluster.display_mode == 3;
                frames.push(cached.clone());
            }
        } else {
            self.cluster_frame = None;
            self.cluster_tiles.clear();
        }

        let active = self.standalone.enabled;
        let was_presence = self.standalone_presence;
        if active || was_presence > 0.0 {
            let effect = self.standalone_effect();
            let audio_live = self.standalone_audio_live(audio);
            if audio_live {
                self.standalone_settled = false;
            }
            let presence_target = if active { 1.0 } else { 0.0 };
            let presence_moving = self.standalone_presence != presence_target;
            let wants_step = presence_moving || audio_live || !self.standalone_settled;
            let due = force
                || self.standalone_dirty
                || (active && self.standalone_frame.is_none())
                || (wants_step && self.now - self.last_standalone_paint >= 1.0 / 60.0 - 1e-9);
            if due {
                let sdt = if self.last_standalone_paint.is_finite() {
                    self.now - self.last_standalone_paint
                } else {
                    dt
                };
                self.last_standalone_paint = self.now;
                self.standalone_dirty = false;
                let animate = crate::platform::animations_enabled();
                #[cfg(test)]
                let animate = self.standalone_animations_override.unwrap_or(animate);
                self.standalone_presence = if animate {
                    (self.standalone_presence
                        + if active {
                            (sdt.clamp(0.0, 0.1) / 0.45) as f32
                        } else {
                            -(sdt.clamp(0.0, 0.1) / 0.2) as f32
                        })
                    .clamp(0.0, 1.0)
                } else if active {
                    1.0
                } else {
                    0.0
                };
                if self.standalone_presence > 0.0 {
                    if animate {
                        self.standalone_time += sdt.clamp(0.0, 0.1);
                    }
                    let t = self.standalone_presence;
                    let b = t - 1.0;
                    let shape = if active {
                        1.0 + 2.70158 * b * b * b + 1.70158 * b * b
                    } else {
                        t * t
                    };
                    self.last_standalone_pulse = Some(audio.pulse_revision);
                    self.effect.advance(audio, self.standalone_time);
                    let contour = if effect == 0 {
                        if self.standalone_pointer.is_none() {
                            if let Some(assets) = self.assets_dir.as_deref() {
                                self.standalone_pointer =
                                    crate::pointer::PointerEngine::new(assets).ok();
                            }
                        }
                        self.standalone_pointer.as_mut().and_then(|pointer| {
                            pointer
                                .render_music_shape(
                                    &self.settings,
                                    crate::pointer::PointerInput {
                                        x: self.standalone.x,
                                        y: self.standalone.y,
                                        dpi: crate::platform::dpi_at((
                                            self.standalone.x,
                                            self.standalone.y,
                                        )),
                                        ..Default::default()
                                    },
                                    audio,
                                    shape,
                                    self.standalone_time,
                                )
                                .ok()
                        })
                    } else {
                        None
                    };
                    if let Some(mut contour) = contour {
                        let scale =
                            standalone_scale(&self.settings, self.standalone.x, self.standalone.y);
                        grab_core(
                            &mut contour.pixels,
                            contour.width,
                            contour.height,
                            contour.hotspot_x,
                            contour.hotspot_y,
                            13.0 * scale * shape.clamp(0.0, 1.0),
                        );
                        self.standalone.size = contour.width;
                        self.standalone_hotspot = (contour.hotspot_x, contour.hotspot_y);
                        let f = WidgetFrame {
                            width: contour.width,
                            height: contour.height,
                            pixels: Arc::new(contour.pixels),
                            x: self.standalone.x - contour.hotspot_x,
                            y: self.standalone.y - contour.hotspot_y,
                            topmost: true,
                            reveal_only: false,
                            kind: WidgetKind::Standalone,
                        };
                        self.standalone_frame = Some(f.clone());
                        frames.push(f);
                    } else {
                        let scale =
                            standalone_scale(&self.settings, self.standalone.x, self.standalone.y);
                        if let Ok(mut canvas) = self.effect.render_presence(
                            audio,
                            effect,
                            &self.settings["musicLooks"],
                            scale,
                            shape,
                            self.standalone_time,
                        ) {
                            canvas.flush();
                            self.standalone.size = canvas.width;
                            let hx = canvas.width as i32 / 2;
                            let hy = canvas.height as i32 / 2;
                            self.standalone_hotspot = (hx, hy);
                            grab_core(
                                &mut canvas.pixels,
                                canvas.width,
                                canvas.height,
                                hx,
                                hy,
                                13.0 * scale * shape.clamp(0.0, 1.0),
                            );
                            let mut f = frame(
                                canvas,
                                &self.standalone,
                                WidgetKind::Standalone,
                                self.standalone.x - hx,
                                self.standalone.y - hy,
                            );
                            f.topmost = true;
                            self.standalone_frame = Some(f.clone());
                            frames.push(f);
                        }
                    }
                    // With system animations off the simulation clock is frozen.
                    // The last silent frame is final even if grains are still airborne.
                    self.standalone_settled = active
                        && self.standalone_presence >= 1.0
                        && !audio.audible
                        && audio.levels.iter().all(|&v| v == 0.0)
                        && (!animate
                            || (!self.standalone_astra_contour() && self.effect.is_still(effect)));
                } else {
                    self.standalone_frame = None;
                    self.standalone_settled = true;
                    if was_presence > 0.0 {
                        self.effect.reset();
                    }
                }
            } else if let Some(cached) = &mut self.standalone_frame {
                cached.x = self.standalone.x - self.standalone_hotspot.0;
                cached.y = self.standalone.y - self.standalone_hotspot.1;
                frames.push(cached.clone());
            }
        } else {
            self.standalone_frame = None;
            self.standalone_settled = true;
        }

        publish_desktop_widgets(&frames);
        self.frame_cache = frames.clone();
        frames
    }
    fn cluster_hover_cards(&self) -> (bool, bool) {
        match self.cluster_hover_zone(self.cluster_hover) {
            Some(CoverHover::Main(_)) => (true, false),
            Some(CoverHover::Small(_)) => (false, true),
            None => (false, false),
        }
    }
    fn cluster_hover_zone(&self, point: Option<(f32, f32)>) -> Option<CoverHover> {
        let (px, py) = point?;
        let (big_x, big_y) = self.cluster_big_offset;
        let size = self.cluster.size as f32;
        if contains(px, py, big_x as f32, big_y as f32, size, size) {
            return Some(CoverHover::Main(self.cover_action(
                WidgetKind::CoverCluster,
                (px - big_x as f32) * 320.0 / size,
                (py - big_y as f32) * 320.0 / size,
            )));
        }
        let scale = self.cluster.size as f32 / layout::BIG_SIDE as f32;
        let lx = (px - self.cluster_shadow as f32) / scale + self.cluster_extent.0 as f32;
        let ly = (py - self.cluster_shadow as f32) / scale + self.cluster_extent.1 as f32;
        self.slots.iter().skip(1).find_map(|s| {
            let index = s.index as usize;
            if !contains(lx, ly, s.x as f32, s.y as f32, s.side as f32, s.side as f32) {
                return None;
            }
            self.shown.history.get(*self.layout_history.get(index)?)?;
            Some(CoverHover::Small(index))
        })
    }
    fn cluster_preview_geometry(&self) -> (u32, u32, i32, i32) {
        let scale = self.cluster.size as f32 / layout::BIG_SIDE as f32;
        let margin = (28.0 * scale).ceil() as i32;
        let width = ((self.cluster_extent.2 - self.cluster_extent.0) as f32 * scale).round()
            as u32
            + 2 * margin as u32;
        let height = ((self.cluster_extent.3 - self.cluster_extent.1) as f32 * scale).round()
            as u32
            + 2 * margin as u32;
        let big_x = margin + (-self.cluster_extent.0 as f32 * scale).round() as i32;
        let big_y = margin + (-self.cluster_extent.1 as f32 * scale).round() as i32;
        (width, height, big_x, big_y)
    }
    fn player_artwork(&self, media: &MediaSnapshot) -> Option<&Canvas> {
        if !media.state.nothing {
            let has_known = self.known_artwork_cache.is_some();
            if let Some(art) = self
                .artwork
                .as_ref()
                .filter(|_| media.artwork_trusted || (!has_known && media.artwork_age >= 0.6))
            {
                return Some(art);
            }
            if let Some((_, art)) = &self.known_artwork_cache {
                return Some(art);
            }
            self.artwork.as_ref()
        } else {
            self.artwork
                .as_ref()
                .or_else(|| self.remembered_artwork_cache.as_ref().map(|(_, c)| c))
        }
    }
    fn draw_player(
        &self,
        media: &MediaSnapshot,
        side: u32,
        cluster: bool,
        opacity: f32,
        controls_opacity: f32,
        preview_only: bool,
        pointer: Option<(f32, f32)>,
        override_art: Option<crate::frontend::Image>,
        show_record: bool,
    ) -> Result<Canvas, String> {
        let mut view = crate::frontend::Canvas::new(side, side)?;
        if let Some(background) = override_art {
            debug_assert_eq!((background.size().width, background.size().height), (side, side));
            view.begin_image(background);
        } else {
            let mut background = Canvas::new(side, side)?;
            blank(&mut background, [36, 66, 85], [7, 18, 29]);
            if let Some(art) = self.player_artwork(media) {
                let ratio = side as f32 / art.width.max(art.height) as f32;
                let w = art.width as f32 * ratio;
                let h = art.height as f32 * ratio;
                background.draw_image(
                    art,
                    ((side as f32 - w) / 2.0, (side as f32 - h) / 2.0, w, h),
                    None,
                    1.0,
                    7,
                    true,
                );
            }
            view.begin(&background);
        }
        let scale = side as f32 / 320.0;
        view.set_content_scale(scale);
        let mut c = view;
        if show_record {
            draw_icon(&mut c, "disc", 96.0, 96.0, 128.0, 1.0);
        }
        let lyrics_enabled = self.settings["desktopCoverCluster"]["lyricsEnabled"]
            .as_bool()
            .unwrap_or(true);
        let spectrum_enabled = !cluster
            || self.settings["desktopCoverCluster"]["spectrumEnabled"]
                .as_bool()
                .unwrap_or(true);
        let has_lyrics =
            cluster && lyrics_enabled && !media.state.nothing && !media.lyrics.lines.is_empty();
        if has_lyrics && opacity < 1.0 {
            let mut lyrics = Canvas::new(side, side)?;
            self.lyric_raster.borrow_mut().paint(
                &mut lyrics,
                &media.lyrics,
                &self.scroll,
                1.0 - opacity,
            );
            c.draw_image(&lyrics, (0.0, 0.0, 320.0, 320.0), None, 1.0, 7, false);
        }
        if (!has_lyrics && spectrum_enabled) || opacity > 0.0 {
            let shade = 64.0 + 171.0 * opacity;
            c.linear_gradient_rect(
                0.0,
                0.0,
                320.0,
                320.0,
                90.0,
                &[
                    0,
                    0,
                    alpha(
                        0x00050d,
                        shade / 255.0 * if has_lyrics { opacity } else { 1.0 },
                    ),
                ],
                &[0.0, 0.375, 1.0],
            );
            if !has_lyrics && spectrum_enabled && media.state.source == "#preview" {
                let points: Vec<_> = (0..161)
                    .map(|i| {
                        (
                            i as f32 * 2.0,
                            169.0
                                + (i as f32 * 0.12).sin()
                                    * (-((i as f32 - 100.0) / 35.0).powi(2)).exp()
                                    * 20.0,
                        )
                    })
                    .collect();
                draw_wave(&mut c, &points, 320.0);
            } else if !has_lyrics && spectrum_enabled {
                draw_wave(&mut c, &self.wave.points, self.wave.visible_right);
            }
        }
        if media.state.nothing {
            c.text_layout(
                20.0,
                if media.state.can_toggle { 178.0 } else { 230.0 },
                280.0,
                if media.state.can_toggle { 64.0 } else { 68.0 },
                &media.state.title,
                24.0,
                0xffffffff,
                true,
                font_family(&media.state.title, true),
                8192,
                0,
                2,
                3,
            );
        } else if opacity > 0.0 {
            let text_width = if preview_only && controls_opacity == 0.0 {
                280.0
            } else {
                134.0
            };
            let title_y = if preview_only && controls_opacity == 0.0 {
                212.0
            } else {
                178.0
            };
            let artist_y = if preview_only && controls_opacity == 0.0 {
                277.0
            } else {
                243.0
            };
            c.text_layout(
                20.0,
                title_y,
                text_width,
                64.0,
                &media.state.title,
                24.0,
                alpha(0xffffff, opacity),
                true,
                font_family(&media.state.title, true),
                8192,
                0,
                2,
                3,
            );
            let artist = if preview_only {
                media.state.artist.clone()
            } else if media.state.waiting {
                "等待播放器重新连接".into()
            } else if media.state.playing || !media.state.can_toggle {
                media.state.artist.clone()
            } else {
                format!("已暂停 · {}", media.state.artist)
            };
            if !artist.is_empty() {
                c.text_layout(
                    20.0,
                    artist_y,
                    text_width,
                    22.0,
                    &artist,
                    14.0,
                    alpha(0xffffff, 0.7 * opacity),
                    false,
                    font_family(&artist, false),
                    4096,
                    0,
                    0,
                    3,
                );
            }
        }
        let state = &media.state;
        for (allowed, name, x, y, size, boxx, boxy, boxw) in [
            (
                state.can_previous,
                "icon.prev",
                18.0,
                272.0,
                24.0,
                14.0,
                268.0,
                32.0,
            ),
            (
                state.can_toggle,
                if state.playing {
                    "icon.pause"
                } else {
                    "icon.play"
                },
                59.0,
                269.0,
                30.0,
                56.0,
                266.0,
                36.0,
            ),
            (
                state.can_next,
                "icon.next",
                106.0,
                272.0,
                24.0,
                102.0,
                268.0,
                32.0,
            ),
        ] {
            if allowed {
                if controls_opacity > 0.0
                    && pointer.is_some_and(|(px, py)| contains(px, py, boxx, boxy, boxw, boxw))
                {
                    c.ellipse(
                        boxx,
                        boxy,
                        boxw,
                        boxw,
                        alpha(0xffffff, 0.18 * controls_opacity),
                        None,
                    );
                }
                draw_icon(
                    &mut c,
                    name,
                    x,
                    y,
                    size,
                    if media.state.nothing && name == "icon.play" {
                        1.0
                    } else {
                        controls_opacity
                    },
                );
            }
        }
        if let Some(favorite) = &media.favorite {
            let x = favorite_x(cluster);
            if controls_opacity > 0.0 {
                if pointer.is_some_and(|(px, py)| contains(px, py, x, 268.0, 32.0, 32.0)) {
                    c.ellipse(
                        x,
                        268.0,
                        32.0,
                        32.0,
                        alpha(0xffffff, 0.18 * controls_opacity),
                        None,
                    );
                }
                c.path(
                    &HEART,
                    x + 4.0,
                    272.0,
                    1.0,
                    alpha(
                        match favorite.state {
                            super::FavoriteState::Known(true) => 0xff526d,
                            super::FavoriteState::Known(false) => 0xffffff,
                            super::FavoriteState::Unknown => 0xb8b8b8,
                        },
                        controls_opacity,
                    ),
                    if favorite.state == super::FavoriteState::Known(true) {
                        None
                    } else {
                        Some(1.8)
                    },
                );
            }
        }
        if cluster && controls_opacity > 0.0 {
            for (x, enabled, label) in [
                (146.0, lyrics_enabled, "歌词"),
                (190.0, spectrum_enabled, "频谱线"),
            ] {
                let hovered =
                    pointer.is_some_and(|(px, py)| contains(px, py, x, 268.0, 32.0, 32.0));
                if enabled || hovered {
                    c.ellipse(
                        x,
                        268.0,
                        32.0,
                        32.0,
                        alpha(0xffffff, controls_opacity * if hovered { 0.28 } else { 0.14 }),
                        None,
                    );
                }
                let ink = alpha(0xffffff, controls_opacity * if enabled { 1.0 } else { 0.4 });
                if label == "歌词" {
                    c.text_aligned(x, 268.0, 32.0, 32.0, "词", 18.0, ink, true, 1);
                } else {
                    for (offset, height) in [
                        (8.0, 8.0),
                        (12.0, 18.0),
                        (16.0, 12.0),
                        (20.0, 22.0),
                        (24.0, 10.0),
                    ] {
                        c.line(
                            x + offset,
                            284.0 - height / 2.0,
                            x + offset,
                            284.0 + height / 2.0,
                            ink,
                            2.0,
                        );
                    }
                }
            }
        }
        if media.state.nothing && media.state.can_toggle && !media.state.artist.is_empty() {
            c.text_layout(
                20.0,
                243.0,
                280.0,
                22.0,
                &media.state.artist,
                14.0,
                0xffffffff,
                false,
                font_family(&media.state.artist, false),
                4096,
                0,
                0,
                3,
            );
        }
        if controls_opacity > 0.0 {
            let placement = if cluster { &self.cluster } else { &self.player };
            for &(left, reveal_only) in cover_pins(self.reveal_active) {
                let (icon, selected) = placement.pin_icon(reveal_only);
                let hovered =
                    pointer.is_some_and(|(px, py)| contains(px, py, left, 6.0, 30.0, 30.0));
                let shade = if selected { 0.78 } else { 0.56 };
                c.ellipse(
                    left,
                    6.0,
                    30.0,
                    30.0,
                    alpha(
                        0x00050d,
                        controls_opacity * if hovered { shade + 0.09 } else { shade },
                    ),
                    None,
                );
                draw_icon(
                    &mut c,
                    icon,
                    left + 4.0,
                    10.0,
                    22.0,
                    controls_opacity * if selected || !self.reveal_active { 1.0 } else { 0.78 },
                );
            }
        }
        draw_icon(&mut c, "icon.grip", 292.0, 292.0, 22.0, controls_opacity * 0.88);
        c.finish_with(&mut self.player_surface.borrow_mut())?;
        let mut c = c.into_native();
        round_corners(&mut c, 24.0 * scale);
        Ok(c)
    }
    pub fn hit_test(&self, kind: WidgetKind, x: f32, y: f32) -> WidgetAction {
        if kind == WidgetKind::Note {
            let scale = self.note_scale();
            return note::hit_test(
                self.note.size,
                note::effective_height(&self.note, scale),
                scale,
                &self.note_todo_hits,
                x,
                y,
                self.reveal_active,
            );
        }
        if kind == WidgetKind::Standalone {
            return WidgetAction::Drag;
        }
        let (x, y) = if kind == WidgetKind::CoverCluster {
            let scale = self.cluster.size as f32 / layout::BIG_SIDE as f32;
            let lx = (x - self.cluster_shadow as f32) / scale + self.cluster_extent.0 as f32;
            let ly = (y - self.cluster_shadow as f32) / scale + self.cluster_extent.1 as f32;
            if !contains(lx, ly, 0.0, 0.0, 192.0, 192.0) {
                for slot in self.slots.iter().skip(1) {
                    if contains(
                        lx,
                        ly,
                        slot.x as f32,
                        slot.y as f32,
                        slot.side as f32,
                        slot.side as f32,
                    ) {
                    if let Some(&history_index) = self.layout_history.get(slot.index as usize) {
                        if self
                            .shown
                            .clickable_history
                            .get(history_index)
                            .copied()
                            .unwrap_or(false)
                        {
                            if let Some(track) = self.shown.history.get(history_index) {
                                return WidgetAction::PlayTrack {
                                    netease_id: track.netease_id,
                                    title: track.title.clone(),
                                    artist: track.artist.clone(),
                                };
                            }
                        }
                    }
                    }
                }
                return WidgetAction::None;
            }
            (lx * 320.0 / 192.0, ly * 320.0 / 192.0)
        } else {
            (
                x * 320.0 / self.player.size as f32,
                y * 320.0 / self.player.size as f32,
            )
        };
        self.cover_action(kind, x, y)
    }
    fn cover_action(&self, kind: WidgetKind, x: f32, y: f32) -> WidgetAction {
        if let Some(favorite) = &self.shown.favorite {
            if contains(
                x,
                y,
                favorite_x(kind == WidgetKind::CoverCluster),
                268.0,
                32.0,
                32.0,
            ) {
                return WidgetAction::ToggleFavorite(favorite.clone());
            }
        }
        for &(left, reveal_only) in cover_pins(self.reveal_active) {
            if contains(x, y, left, 6.0, 30.0, 30.0) {
                return if self.reveal_active && !reveal_only {
                    WidgetAction::DesktopPin
                } else {
                    WidgetAction::Pin
                };
            }
        }
        if contains(x, y, 302.0, 302.0, 18.0, 18.0) {
            WidgetAction::Resize
        } else if self.shown.state.can_previous && contains(x, y, 14.0, 268.0, 32.0, 32.0) {
            WidgetAction::Previous
        } else if self.shown.state.can_toggle && contains(x, y, 56.0, 266.0, 36.0, 36.0) {
            WidgetAction::Toggle
        } else if self.shown.state.can_next && contains(x, y, 102.0, 268.0, 32.0, 32.0) {
            WidgetAction::Next
        } else if kind == WidgetKind::CoverCluster && contains(x, y, 146.0, 268.0, 32.0, 32.0) {
            WidgetAction::ToggleLyrics
        } else if kind == WidgetKind::CoverCluster && contains(x, y, 190.0, 268.0, 32.0, 32.0) {
            WidgetAction::ToggleSpectrum
        } else {
            WidgetAction::Drag
        }
    }
}
// 24px heart using the same cubic path renderer as the transport icons.
const HEART: [f32; 32] = [
    0., 12., 21., 2., 9., 18., 2., 13., 2., 8., 2., 2., 2., 9., 1., 12., 6., 2., 15., 1., 22., 2.,
    22., 8., 2., 22., 13., 15., 18., 12., 21., 3.,
];
fn favorite_x(cluster: bool) -> f32 {
    if cluster {
        234.0
    } else {
        146.0
    }
}

fn frame(c: Canvas, p: &Placement, kind: WidgetKind, x: i32, y: i32) -> WidgetFrame {
    WidgetFrame {
        width: c.width,
        height: c.height,
        pixels: Arc::new(c.into_pixels()),
        x,
        y,
        topmost: p.display_mode == 2,
        reveal_only: p.display_mode == 3,
        kind,
    }
}
fn resize_pixels_nearest(source: &WidgetFrame, width: u32, height: u32) -> Option<Vec<u8>> {
    if source.width == 0 || source.height == 0 || width == 0 || height == 0 {
        return None;
    }
    let source_len = source.width as usize * source.height as usize * 4;
    let destination_len = width as usize * height as usize * 4;
    if source.pixels.len() != source_len {
        return None;
    }
    let mut x_map = Vec::with_capacity(width as usize);
    for x in 0..width as usize {
        x_map.push(x * source.width as usize / width as usize);
    }
    let mut pixels = vec![0; destination_len];
    let source_stride = source.width as usize * 4;
    let destination_stride = width as usize * 4;
    for y in 0..height as usize {
        let source_y = y * source.height as usize / height as usize;
        let source_row = &source.pixels[source_y * source_stride..(source_y + 1) * source_stride];
        let destination_row = &mut pixels[y * destination_stride..(y + 1) * destination_stride];
        for (x, &source_x) in x_map.iter().enumerate() {
            let source_pixel = &source_row[source_x * 4..source_x * 4 + 4];
            destination_row[x * 4..x * 4 + 4].copy_from_slice(source_pixel);
        }
    }
    Some(pixels)
}
fn resize_frame_preview(
    source: &WidgetFrame,
    width: u32,
    height: u32,
    x: i32,
    y: i32,
) -> Option<WidgetFrame> {
    Some(WidgetFrame {
        width,
        height,
        pixels: Arc::new(resize_pixels_nearest(source, width, height)?),
        x,
        y,
        topmost: source.topmost,
        reveal_only: source.reveal_only,
        kind: source.kind,
    })
}
fn art_canvas(art: &Artwork) -> Option<Canvas> {
    Canvas::from_rgba(&image::RgbaImage::from_raw(
        art.width,
        art.height,
        art.rgba.clone(),
    )?)
    .ok()
}
fn approach(value: f32, target: f32, step: f32) -> f32 {
    if target > value {
        (value + step).min(target)
    } else {
        (value - step).max(target)
    }
}
fn contains(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32) -> bool {
    px >= x && py >= y && px < x + w && py < y + h
}
fn alpha(rgb: u32, opacity: f32) -> u32 {
    ((opacity.clamp(0.0, 1.0) * 255.0) as u32) << 24 | rgb & 0xffffff
}
fn draw_icon<C: crate::frontend::PaperSurface>(
    c: &mut C,
    name: &str,
    x: f32,
    y: f32,
    size: f32,
    opacity: f32,
) {
    if opacity <= 0.0 {
        return;
    }
    let Some((width, paths)) = crate::bundled_assets::widget_icon(name) else {
        return;
    };
    let scale = size / width;
    for path in paths {
        c.kit_path(
            path.data,
            x,
            y,
            scale,
            alpha(0xffffff, opacity * path.opacity),
            path.stroke,
        );
    }
}
pub(super) fn font_family(text: &str, emphasis: bool) -> &'static str {
    if text.chars().any(|c| c > '\u{2e7f}') {
        "Microsoft YaHei UI"
    } else if emphasis {
        "Segoe UI Semibold"
    } else {
        "Segoe UI"
    }
}
pub(super) fn split_in_two(text: &str) -> String {
    let chars: Vec<_> = text.char_indices().collect();
    if chars.len() < 2 {
        return text.into();
    }
    let mut middle = chars[chars.len() / 2].0;
    if let Some((at, _)) = chars
        .iter()
        .filter(|(_, c)| c.is_whitespace())
        .min_by_key(|(at, _)| at.abs_diff(middle))
    {
        if at.abs_diff(middle) < text.len() / 4 {
            middle = *at;
        }
    }
    format!(
        "{}\n{}",
        text[..middle].trim_end(),
        text[middle..].trim_start()
    )
}
fn round_corners(c: &mut Canvas, r: f32) {
    c.flush();
    let (width, height) = (c.width, c.height);
    round_corners_pixels(&mut c.pixels, width, height, r);
}
pub(crate) fn round_corners_pixels(pixels: &mut [u8], width: u32, height: u32, r: f32) {
    let width = width as usize;
    let height = height as usize;
    if width == 0 || height == 0 || r <= 0.0 {
        return;
    }
    let rx = (r.ceil() as usize).min(width.div_ceil(2));
    let ry = (r.ceil() as usize).min(height.div_ceil(2));
    for y in 0..ry {
        for x in 0..rx {
            let dx = r - x as f32 - 0.5;
            let dy = r - y as f32 - 0.5;
            let coverage = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            if coverage >= 1.0 {
                continue;
            }
            for (mx, my) in [(false, false), (true, false), (false, true), (true, true)] {
                if (mx && width - 1 - x == x) || (my && height - 1 - y == y) {
                    continue;
                }
                let xx = if mx { width - 1 - x } else { x };
                let yy = if my { height - 1 - y } else { y };
                for v in &mut pixels[(yy * width + xx) * 4..(yy * width + xx) * 4 + 4] {
                    *v = (*v as f32 * coverage + 0.5) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod visual_fixture {
    use super::*;

    #[test]
    fn new_profile_music_widgets_open_pinned_to_the_desktop() {
        let mut data = crate::settings::defaults();
        let mut widgets = Widgets::new_with_seed(Path::new(""), &data, 42);
        for key in ["desktopMusicWidget", "desktopCoverCluster"] {
            data[key]["enabled"] = json!(true);
        }
        widgets.update_settings(&data);
        let frames = widgets.tick(&MediaSnapshot::default(), &AudioSnapshot::default(), 1.0);
        for kind in [WidgetKind::MusicPlayer, WidgetKind::CoverCluster] {
            let frame = frames.iter().find(|frame| frame.kind == kind).unwrap();
            assert!(frame.topmost && !frame.reveal_only);
        }
    }

    #[test]
    fn empty_and_missing_covers_show_the_record_until_real_artwork_arrives() {
        let settings = json!({
            "desktopMusicWidget":{"enabled":true,"size":320,"x":100,"y":100},
            "desktopCoverCluster":{"enabled":true,"bigSize":320,"x":500,"y":500}
        });
        let output =
            std::env::var_os("INTERESTING_MOUSE_RUST_WIDGET_PREVIEW_DIR").map(PathBuf::from);
        let check = |widgets: &Widgets, frames: &[WidgetFrame], case: &str, record: bool| {
            for f in frames {
                if let Some(dir) = &output {
                    std::fs::create_dir_all(dir).unwrap();
                    let mut image = Canvas::new(f.width, f.height).unwrap();
                    image.pixels.copy_from_slice(&f.pixels);
                    image
                        .save_png(&dir.join(format!("{case}-{:?}.png", f.kind)))
                        .unwrap();
                }
                let placement = widgets.placement(f.kind);
                let x = (placement.x - f.x) as usize;
                let y = (placement.y - f.y) as usize;
                // Only the record occupies this region; titles and controls sit below it.
                let ink = (96..164)
                    .flat_map(|row| (96..224).map(move |col| (x + col, y + row)))
                    .filter(|&(x, y)| {
                        let p = &f.pixels[(y * f.width as usize + x) * 4..][..4];
                        p.iter().all(|v| *v > 205)
                    })
                    .count();
                if record {
                    assert!(ink > 200, "{case} {:?}: record ink={ink}", f.kind);
                } else {
                    assert_eq!(ink, 0, "{case} {:?}: record covers real artwork", f.kind);
                }
            }
            assert_eq!(frames.len(), 2);
        };
        let check_preview = |widgets: &mut Widgets, media: &MediaSnapshot, record: bool| {
            let (player, cluster, _) = widgets.menu_previews(media).unwrap();
            for preview in [player, cluster] {
                preview.flush();
                let ink = (50..86)
                    .flat_map(|y| (50..118).map(move |x| (x, y)))
                    .filter(|&(x, y)| {
                        preview.pixels[(y * 168 + x) * 4..][..4]
                            .iter()
                            .all(|v| *v > 205)
                    })
                    .count();
                if record {
                    assert!(ink > 40, "menu preview lost its record: {ink}");
                } else {
                    assert_eq!(ink, 0, "menu preview covers real artwork");
                }
            }
        };
        for empty in [true, false] {
            let case = if empty { "empty" } else { "missing-cover" };
            let mut media = MediaSnapshot::default();
            if !empty {
                media.state.title = "没有封面的歌曲".into();
                media.state.nothing = false;
                media.state.playing = true;
                media.state.can_toggle = true;
            }
            let mut widgets = Widgets::new_with_seed(Path::new(""), &settings, 42);
            let frames = widgets.tick(&media, &AudioSnapshot::default(), 1.0);
            check(&widgets, &frames, case, true);
            check_preview(&mut widgets, &media, true);
            let cluster = frames
                .iter()
                .find(|f| f.kind == WidgetKind::CoverCluster)
                .unwrap();
            widgets.set_hover(WidgetKind::MusicPlayer, Some((160.0, 120.0)));
            widgets.set_hover(
                WidgetKind::CoverCluster,
                Some((
                    (widgets.cluster.x - cluster.x + 160) as f32,
                    (widgets.cluster.y - cluster.y + 120) as f32,
                )),
            );
            let frames = widgets.tick(&media, &AudioSnapshot::default(), 0.25);
            check(&widgets, &frames, &format!("{case}-hover"), true);
            widgets.set_hover(WidgetKind::MusicPlayer, None);
            widgets.set_hover(WidgetKind::CoverCluster, None);

            media.state.nothing = false;
            media.state.title = "封面已加载".into();
            media.artwork = Some(Arc::new(Artwork {
                width: 32,
                height: 32,
                rgba: [18, 80, 120, 255].repeat(32 * 32),
            }));
            media.artwork_trusted = true;
            let frames = widgets.tick(&media, &AudioSnapshot::default(), 1.0);
            check(&widgets, &frames, &format!("{case}-loaded"), false);
            check_preview(&mut widgets, &media, false);
        }
    }
    #[test]
    fn settled_covers_repaint_on_hover_target_changes_only() {
        let settings = json!({
            "desktopMusicWidget": {"enabled":true, "size":320},
            "desktopCoverCluster": {"enabled":true, "bigSize":320, "floatingCount":0}
        });
        let dir = std::env::temp_dir().join(format!("im-steady-hover-{}", std::process::id()));
        let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
        let media = MediaSnapshot::default();
        let quiet = AudioSnapshot::default();
        widgets.tick(&media, &quiet, 1.0);
        let (x, y) = widgets.cluster_big_offset;
        let hover = |widgets: &mut Widgets, px, py| {
            widgets.set_hover(WidgetKind::MusicPlayer, Some((px, py)));
            widgets.set_hover(WidgetKind::CoverCluster, Some((x as f32 + px, y as f32 + py)));
        };
        hover(&mut widgets, 120.0, 100.0);
        for _ in 0..15 {
            widgets.tick(&media, &quiet, 0.1);
        }
        let settled = widgets.tick(&media, &quiet, 0.1);
        assert_eq!(widgets.player_opacity, 1.0);
        assert_eq!(widgets.cluster_controls_opacity, 1.0);
        for i in 0..64 {
            hover(&mut widgets, 150.0 + i as f32, 110.0);
            assert!(!widgets.player_dirty && !widgets.cluster_dirty);
            let frames = widgets.tick(&media, &quiet, 1.0 / 160.0);
            for kind in [WidgetKind::MusicPlayer, WidgetKind::CoverCluster] {
                let before = settled.iter().find(|f| f.kind == kind).unwrap();
                let after = frames.iter().find(|f| f.kind == kind).unwrap();
                assert!(Arc::ptr_eq(&before.pixels, &after.pixels));
            }
        }
        hover(&mut widgets, 298.0, 20.0);
        assert!(widgets.player_dirty && widgets.cluster_dirty);
        widgets.tick(&media, &quiet, 0.01);
        hover(&mut widgets, 299.0, 21.0);
        assert!(!widgets.player_dirty && !widgets.cluster_dirty);
        hover(&mut widgets, 162.0, 284.0);
        assert!(widgets.player_dirty && widgets.cluster_dirty);
        widgets.tick(&media, &quiet, 0.01);
        hover(&mut widgets, 206.0, 284.0);
        assert!(widgets.cluster_dirty);
        widgets.set_hover(WidgetKind::CoverCluster, None);
        widgets.set_hover(WidgetKind::MusicPlayer, None);
        assert!(widgets.cluster_hover_until > widgets.now && widgets.player_dirty);
    }

    #[test]
    fn small_cover_hover_previews_track_on_main_cover_without_controls() {
        let dir = std::env::temp_dir().join(format!(
            "im-hover-crossfade-{}",
            std::process::id()
        ));
        let covers = dir.join("cover-cluster");
        std::fs::create_dir_all(&covers).unwrap();
        let tile = [60u8, 120, 190, 255].repeat(16 * 16);
        image::save_buffer(
            covers.join("tile.png"),
            &tile,
            16,
            16,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let settings =
            json!({"desktopCoverCluster":{"enabled":true,"bigSize":320,"x":500,"y":500}});
        let mut media =
            super::transition_probe::snapshot(9, &super::transition_probe::artwork(9), 1);
        for (i, track) in media.history.iter_mut().enumerate() {
            track.title = format!("预览曲目 {}", i + 1);
            track.artist = format!("预览歌手 {}", i + 1);
            track.cover_file = Some("tile.png".into());
        }
        media.lyrics = super::super::LyricsState {
            track_key: "hover-background".into(),
            lines: Arc::new(super::super::lyrics::parse_lrc(
                "[00:00]第一行歌词\n[00:03]鼠标进入时保持背景\n[00:06]最后一行",
            )),
            position_seconds: 3.5,
            playing: false,
        };
        let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
        widgets.tick(&media, &AudioSnapshot::default(), 1.0);
        widgets.tick(&media, &AudioSnapshot::default(), 1.0);
        let baseline = widgets.draw_cluster(&media, 0.0).unwrap();
        let big_x = (widgets.cluster.x - baseline.x) as f32;
        let big_y = (widgets.cluster.y - baseline.y) as f32;
        let origin = (widgets.cluster.x, widgets.cluster.y);
        let main_pixels = |frame: &WidgetFrame| {
            let x = (origin.0 - frame.x) as usize;
            let y = (origin.1 - frame.y) as usize;
            let mut pixels = vec![];
            for row in y..y + 320 {
                pixels.extend_from_slice(
                    &frame.pixels[(row * frame.width as usize + x) * 4
                        ..(row * frame.width as usize + x + 320) * 4],
                );
            }
            pixels
        };
        let rect_pixels = |frame: &WidgetFrame, rx: usize, ry: usize, rw: usize, rh: usize| {
            let x = (origin.0 - frame.x) as usize + rx;
            let y = (origin.1 - frame.y) as usize + ry;
            let mut pixels = vec![];
            for row in y..y + rh {
                pixels.extend_from_slice(
                    &frame.pixels
                        [(row * frame.width as usize + x) * 4..(row * frame.width as usize + x + rw) * 4],
                );
            }
            pixels
        };
        let render = |widgets: &mut Widgets, point, dt| {
            widgets.now += dt;
            widgets.set_hover(WidgetKind::CoverCluster, point);
            widgets.draw_cluster(&media, dt).unwrap()
        };
        // Entering transparent margins must not activate song information.
        for point in [Some((1.0, 1.0)), None] {
            let hovered = render(&mut widgets, point, 0.05);
            assert_eq!(
                (hovered.x, hovered.y, hovered.width, hovered.height),
                (baseline.x, baseline.y, baseline.width, baseline.height),
            );
            assert!(hovered.pixels == baseline.pixels);
            assert_eq!(widgets.cluster_opacity, 0.0);
            assert_eq!(widgets.cluster_controls_opacity, 0.0);
        }
        let main = Some((big_x + 160.0, big_y + 160.0));
        let middle = render(&mut widgets, main, 0.1);
        assert!((0.0..1.0).contains(&widgets.cluster_opacity));
        assert!((0.0..1.0).contains(&widgets.cluster_controls_opacity));
        assert!(main_pixels(&middle) != main_pixels(&baseline));
        let active = render(&mut widgets, main, 0.1);
        assert_eq!(widgets.cluster_opacity, 1.0);
        assert_eq!(widgets.cluster_controls_opacity, 1.0);

        let scale = widgets.cluster.size as f32 / 192.0;
        let smalls: Vec<_> = widgets
            .slots
            .iter()
            .skip(1)
            .take(2)
            .map(|slot| {
                (
                    slot.index as usize,
                    (
                        widgets.cluster_shadow as f32
                            + (slot.x as f32 + slot.side as f32 / 2.0
                                - widgets.cluster_extent.0 as f32)
                                * scale,
                        widgets.cluster_shadow as f32
                            + (slot.y as f32 + slot.side as f32 / 2.0
                                - widgets.cluster_extent.1 as f32)
                                * scale,
                    ),
                )
            })
            .collect();

        // Even an unclickable card has its own preview. Crossing into a
        // different card invalidates it, but motion on the same card does not.
        widgets.set_hover(WidgetKind::CoverCluster, Some(smalls[0].1));
        widgets.cluster_dirty = false;
        let (sx, sy) = smalls[0].1;
        widgets.set_hover(WidgetKind::CoverCluster, Some((sx + 1.0, sy)));
        assert!(!widgets.cluster_dirty);
        widgets.set_hover(WidgetKind::CoverCluster, Some(smalls[1].1));
        assert!(widgets.cluster_dirty);

        // Settle back to idle lyrics first.
        for _ in 0..6 {
            render(&mut widgets, None, 0.1);
        }
        assert_eq!(widgets.cluster_opacity, 0.0);
        assert_eq!(widgets.cluster_controls_opacity, 0.0);

        // Hovering small cover A shows its title & artist on the main cover without controls.
        render(&mut widgets, Some(smalls[0].1), 0.1);
        let small_a = render(&mut widgets, Some(smalls[0].1), 0.1);
        let idx_a = widgets.layout_history[smalls[0].0];
        assert_eq!(widgets.cluster_opacity, 1.0);
        assert_eq!(widgets.cluster_controls_opacity, 0.0);
        assert_eq!(
            widgets.cluster_preview,
            Some((
                media.history[idx_a].title.clone(),
                media.history[idx_a].artist.clone()
            ))
        );
        assert!(main_pixels(&small_a) != main_pixels(&baseline));
        // Pin button in top-right (284..314, 6..36) is drawn on active main hover, while on small-cover
        // hover the top-right keeps the exact unobscured artwork of a lyric-free idle frame.
        let mut no_lyrics = media.clone();
        no_lyrics.lyrics = Default::default();
        let raw_art = widgets.draw_cluster(&no_lyrics, 0.0).unwrap();
        assert_ne!(
            rect_pixels(&active, 284, 6, 30, 30),
            rect_pixels(&raw_art, 284, 6, 30, 30)
        );
        assert_eq!(
            rect_pixels(&small_a, 284, 6, 30, 30),
            rect_pixels(&raw_art, 284, 6, 30, 30),
            "top-right pin button must not appear when hovering a small cover"
        );

        // Crossing a transparent desktop gap for 80ms (< 220ms) keeps opacity at 1.0 and retains preview text.
        let bridge = render(&mut widgets, Some((1.0, 1.0)), 0.08);
        assert_eq!(widgets.cluster_opacity, 1.0);
        assert_eq!(widgets.cluster_controls_opacity, 0.0);
        assert_eq!(main_pixels(&bridge), main_pixels(&small_a));

        // Landing on small cover B switches the main cover text immediately without flashing lyrics.
        let small_b = render(&mut widgets, Some(smalls[1].1), 0.05);
        let idx_b = widgets.layout_history[smalls[1].0];
        assert_eq!(widgets.cluster_opacity, 1.0);
        assert_eq!(widgets.cluster_controls_opacity, 0.0);
        assert_eq!(
            widgets.cluster_preview,
            Some((
                media.history[idx_b].title.clone(),
                media.history[idx_b].artist.clone()
            ))
        );
        assert_ne!(main_pixels(&small_b), main_pixels(&small_a));

        // Moving from main cover directly onto small cover B fades out controls while keeping song info opacity at 1.0.
        render(&mut widgets, main, 0.1);
        let back_to_main = render(&mut widgets, main, 0.1);
        assert_eq!(main_pixels(&back_to_main), main_pixels(&active));
        let controls_fading = render(&mut widgets, Some(smalls[1].1), 0.1);
        assert_eq!(widgets.cluster_opacity, 1.0);
        assert!((0.0..1.0).contains(&widgets.cluster_controls_opacity));
        assert_ne!(main_pixels(&controls_fading), main_pixels(&small_b));
        let controls_gone = render(&mut widgets, Some(smalls[1].1), 0.1);
        assert_eq!(widgets.cluster_opacity, 1.0);
        assert_eq!(widgets.cluster_controls_opacity, 0.0);
        assert_eq!(main_pixels(&controls_gone), main_pixels(&small_b));

        // Leaving all covers: active_period stays awake during the 220ms hold + 200ms fade, then sleeps cleanly at None.
        let quiet = AudioSnapshot::default();
        widgets.set_hover(WidgetKind::CoverCluster, None);
        assert!(widgets.active_period(&media, &quiet).is_some());
        for _ in 0..45 {
            widgets.tick(&media, &quiet, 1.0 / 60.0);
        }
        assert_eq!(widgets.cluster_opacity, 0.0);
        assert_eq!(widgets.cluster_controls_opacity, 0.0);
        assert_eq!(widgets.cluster_preview, None);
        assert_eq!(widgets.active_period(&media, &quiet), None);
        let restored = widgets.draw_cluster(&media, 0.0).unwrap();
        assert_eq!(main_pixels(&restored), main_pixels(&baseline));

        // Without lyrics, the unobscured upper artwork must stay fixed while hovering small/main covers.
        media.lyrics = Default::default();
        let background = |frame: &WidgetFrame| rect_pixels(frame, 40, 40, 200, 70);
        let crop = background(&widgets.draw_cluster(&media, 0.0).unwrap());
        for point in [Some(smalls[0].1), main, None] {
            widgets.set_hover(WidgetKind::CoverCluster, point);
            widgets.now += 0.04;
            let next = background(&widgets.draw_cluster(&media, 0.04).unwrap());
            assert!(next == crop, "artwork moved during hover at {point:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn favorite_appearance_and_hit_area_follow_the_active_track() {
        use super::super::{favorite::Track, Favorite};
        let dir = std::env::temp_dir().join("interestingmouse-favorite-widget");
        let mut widgets = Widgets::new_with_seed(&dir, &json!({}), 17);
        let mut media = MediaSnapshot::default();
        media.state.nothing = false;
        media.state.title = "Song".into();
        media.state.source = "AppleMusic.exe".into();
        let track = Track::current(&media.state, None).unwrap();
        for cluster in [false, true] {
            let kind = if cluster {
                WidgetKind::CoverCluster
            } else {
                WidgetKind::MusicPlayer
            };
            let size = if cluster { 192 } else { 320 };
            widgets.set_placement(kind, 50, 50, size);
            widgets.cluster_extent = (0, 0, 192, 192);
            widgets.cluster_shadow = 0;
            let x = favorite_x(cluster) + 16.0;
            let scale = size as f32 / 320.0;
            let mut renders = vec![];
            use crate::media::FavoriteState::{Known, Unknown};
            for state in [None, Some(Known(false)), Some(Known(true)), Some(Unknown)] {
                media.favorite = state.map(|state| Favorite {
                    track: track.clone(),
                    state,
                });
                widgets.shown = media.clone();
                let canvas = widgets
                    .draw_player(&media, size, cluster, 1.0, 1.0, false, None, None, false)
                    .unwrap();
                canvas.flush();
                renders.push(canvas.pixels.clone());
                let action = media
                    .favorite
                    .clone()
                    .map(WidgetAction::ToggleFavorite)
                    .unwrap_or(WidgetAction::Drag);
                assert_eq!(widgets.hit_test(kind, x * scale, 284.0 * scale), action);
            }
            assert!(renders[0] != renders[1], "empty heart must be visible");
            assert!(
                renders[..3].iter().all(|r| r != &renders[3]),
                "unknown state must have its own visible heart"
            );
            assert!(
                renders[1] != renders[2],
                "filled heart must differ from empty"
            );
        }
    }

    #[test]
    #[ignore = "read-only NetEase lookup and bilingual widget capture"]
    fn netease_bilingual_widget_preview() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/bilingual-widget");
        let cache = dir.join("lyrics/netease");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(
            cache.join("3312417741.sync.lrc"),
            "[00:00]Legacy English lyric",
        )
        .unwrap();
        let lines = super::super::netease::NetEase::new(&dir).lyrics(3312417741);
        let translated = lines.iter().filter(|line| line.text.contains('\n')).count();
        let first = lines
            .iter()
            .position(|line| line.text.contains('\n'))
            .unwrap();
        println!("{} bilingual rows of {}", translated, lines.len());
        assert!(cache.join("3312417741.bilingual.json").is_file());
        let mut media =
            super::transition_probe::snapshot(9, &super::transition_probe::artwork(9), 1);
        media.lyrics.position_seconds = lines[first].seconds;
        media.lyrics.lines = Arc::new(lines);
        let mut widgets = Widgets::new_with_seed(&dir, &json!({}), 42);
        widgets.scroll.advance(&media.lyrics, 1.0);
        for side in [192, 320] {
            widgets
                .draw_player(&media, side, true, 0.0, 0.0, false, None, None, false)
                .unwrap()
                .save_png(&dir.join(format!("bilingual-{side}.png")))
                .unwrap();
        }
    }

    #[test]
    fn resizing_a_player_rebuilds_lyrics_at_the_new_pixel_size() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/widget-text");
        std::fs::create_dir_all(&dir).unwrap();
        let settings = json!({});
        let widgets = Widgets::new_with_seed(&dir, &settings, 42);
        let mut media =
            super::transition_probe::snapshot(9, &super::transition_probe::artwork(9), 1);
        media.state.title = "月光 Moonlight".into();
        media.state.artist = "小组件播放器".into();
        media.lyrics.lines = Arc::new(super::super::lyrics::parse_lrc(
            "[00:00]月光落在窗前 Moonlight",
        ));
        for side in [128, 192, 320, 394, 568, 192] {
            let render = |widgets: &Widgets, opacity| {
                widgets
                    .draw_player(&media, side, true, opacity, opacity, false, None, None, false)
                    .unwrap()
            };
            let lyrics = render(&widgets, 0.0);
            let fresh = render(&Widgets::new_with_seed(&dir, &settings, 42), 0.0);
            assert_eq!((lyrics.width, lyrics.height), (side, side));
            assert!(
                lyrics.into_pixels() == fresh.pixels,
                "stale lyric raster at {side}px"
            );
            fresh
                .save_png(&dir.join(format!("lyrics-{side}.png")))
                .unwrap();
            render(&widgets, 1.0)
                .save_png(&dir.join(format!("controls-{side}.png")))
                .unwrap();
        }
    }

    #[test]
    fn cluster_display_switches_preserve_priority_and_placement() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/cover-controls");
        std::fs::create_dir_all(&dir).unwrap();
        let mut media =
            super::transition_probe::snapshot(9, &super::transition_probe::artwork(9), 1);
        media.lyrics = super::super::LyricsState {
            track_key: "controls".into(),
            lines: Arc::new(super::super::lyrics::parse_lrc(
                "[00:00]第一行歌词\n[00:03]有歌词时优先显示歌词\n[00:06]最后一行",
            )),
            position_seconds: 3.5,
            playing: false,
        };
        let mut settings = json!({"desktopCoverCluster":{
            "enabled":true,"bigSize":320,"x":500,"y":500,"floatingCount":8
        }});
        let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
        widgets.tick(&media, &AudioSnapshot::default(), 1.0);
        widgets.wave.points = (0..161)
            .map(|i| (i as f32 * 2.0, 169.0 + (i as f32 * 0.15).sin() * 14.0))
            .collect();
        widgets.wave.visible_right = 320.0;
        let render = |widgets: &Widgets, media: &MediaSnapshot, opacity, pointer, name: &str| {
            let canvas = widgets
                .draw_player(media, 320, true, opacity, opacity, false, pointer, None, false)
                .unwrap();
            canvas.save_png(&dir.join(format!("{name}.png"))).unwrap();
            canvas.flush();
            canvas.pixels.clone()
        };
        let default = render(&widgets, &media, 0.0, None, "lyrics-default");
        let mut outputs = vec![];
        for (lyrics, spectrum) in [(true, true), (true, false), (false, true), (false, false)] {
            settings["desktopCoverCluster"]["lyricsEnabled"] = json!(lyrics);
            settings["desktopCoverCluster"]["spectrumEnabled"] = json!(spectrum);
            widgets.update_settings(&settings);
            outputs.push(render(
                &widgets,
                &media,
                0.0,
                None,
                &format!("lyrics-{lyrics}-spectrum-{spectrum}"),
            ));
            render(
                &widgets,
                &media,
                1.0,
                Some((162.0, 284.0)),
                &format!("controls-lyrics-{lyrics}-spectrum-{spectrum}"),
            );

            let (key, placement) = widgets.set_placement(WidgetKind::CoverCluster, 600, 650, 394);
            assert_eq!(placement["lyricsEnabled"], json!(lyrics));
            assert_eq!(placement["spectrumEnabled"], json!(spectrum));
            settings[key] = placement;
            widgets.update_settings(&settings);
            let (key, pinned) = widgets.cycle_display_mode(WidgetKind::CoverCluster);
            settings[key] = pinned;
            let mut saved =
                crate::settings::Settings::load(dir.join("settings-roundtrip")).unwrap();
            saved.data = settings.clone();
            saved.save().unwrap();
            let loaded = crate::settings::Settings::load(saved.directory).unwrap();
            assert_eq!(
                loaded.data["desktopCoverCluster"]["lyricsEnabled"],
                json!(lyrics)
            );
            assert_eq!(
                loaded.data["desktopCoverCluster"]["spectrumEnabled"],
                json!(spectrum)
            );
            assert_eq!(loaded.data["desktopCoverCluster"]["x"], json!(600));
            assert_eq!(loaded.data["desktopCoverCluster"]["bigSize"], json!(394));
        }
        assert!(default == outputs[0]);
        assert!(
            outputs[0] == outputs[1],
            "lyrics must take priority over spectrum"
        );
        assert!(outputs[0] != outputs[2]);
        assert!(
            outputs[2] != outputs[3],
            "switching spectrum off must remove its line"
        );
        settings["desktopCoverCluster"]["lyricsEnabled"] = json!(true);
        settings["desktopCoverCluster"]["spectrumEnabled"] = json!(true);
        widgets.update_settings(&settings);
        media.lyrics = Default::default();
        assert!(render(&widgets, &media, 0.0, None, "no-lyrics-fallback") == outputs[2]);

        for size in [128, 192, 394, 568] {
            widgets.set_placement(WidgetKind::CoverCluster, 600, 650, size);
            let frame = widgets.draw_cluster(&media, 0.0).unwrap();
            for (x, y, expected) in [
                (118.0, 284.0, WidgetAction::Next),
                (162.0, 284.0, WidgetAction::ToggleLyrics),
                (206.0, 284.0, WidgetAction::ToggleSpectrum),
                (299.0, 21.0, WidgetAction::Pin),
            ] {
                assert_eq!(
                    widgets.hit_test(
                        WidgetKind::CoverCluster,
                        (widgets.cluster.x - frame.x) as f32 + x * size as f32 / 320.0,
                        (widgets.cluster.y - frame.y) as f32 + y * size as f32 / 320.0
                    ),
                    expected,
                    "size={size}, x={x}"
                );
            }
        }
    }

    #[test]
    #[ignore]
    fn native_media_frames() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/media-visual");
        std::fs::create_dir_all(dir.join("cover-cluster")).unwrap();
        let art = |index: u32| {
            let image = image::RgbaImage::from_fn(120, 120, |x, y| {
                image::Rgba([
                    ((x + index * 25) % 120 * 2) as u8,
                    ((y + index * 47) % 120 * 2) as u8,
                    ((x + y + index * 31) % 120 * 2) as u8,
                    255,
                ])
            });
            Artwork {
                width: 120,
                height: 120,
                rgba: image.into_raw(),
            }
        };
        let mut media = MediaSnapshot::default();
        media.state = super::super::MusicState {
            title: "A very long song title 空间中的回声".into(),
            artist: "音乐人 / Artist".into(),
            playing: true,
            can_toggle: true,
            can_next: true,
            can_previous: true,
            nothing: false,
            ..Default::default()
        };
        media.artwork = Some(Arc::new(art(0)));
        media.artwork_trusted = true;
        for i in 1..=8 {
            let a = art(i);
            let file = format!("{i}.png");
            image::save_buffer(
                dir.join("cover-cluster").join(&file),
                &a.rgba,
                120,
                120,
                image::ColorType::Rgba8,
            )
            .unwrap();
            media.history.push(super::super::CoverTrack {
                title: format!("历史 {i}"),
                artist: "Artist".into(),
                source: "cloudmusic.exe".into(),
                cover_file: Some(file),
                ..Default::default()
            });
        }
        media.clickable_history = vec![true; 8];
        let settings = json!({"desktopMusicWidget":{"enabled":true,"size":320},"desktopCoverCluster":{"enabled":true,"bigSize":192,"x":500,"y":500,"seed":42}});
        let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
        widgets.set_hover(WidgetKind::MusicPlayer, Some((80.0, 200.0)));
        let mut audio = AudioSnapshot::default();
        audio.levels = std::array::from_fn(|i| (i as f32 * 0.2).sin().abs() * 0.6);
        let save = |frames: Vec<WidgetFrame>, name: &str| {
            for f in frames {
                let mut c = Canvas::new(f.width, f.height).unwrap();
                c.pixels.copy_from_slice(&f.pixels);
                assert!(c
                    .pixels
                    .chunks_exact(4)
                    .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
                c.save_png(&dir.join(format!("{name}-{:?}.png", f.kind)))
                    .unwrap();
            }
        };
        for _ in 0..4 {
            widgets.tick(&media, &audio, 0.05);
        }
        save(widgets.tick(&media, &audio, 0.0), "initial");
        media.history.pop();
        media.history.insert(
            0,
            super::super::CoverTrack {
                title: media.state.title.clone(),
                artist: media.state.artist.clone(),
                source: "cloudmusic.exe".into(),
                cover_file: Some("1.png".into()),
                ..Default::default()
            },
        );
        media.state.title = "下一首".into();
        media.artwork = Some(Arc::new(art(10)));
        save(widgets.tick(&media, &audio, 0.0), "transition-start");
        for _ in 0..3 {
            widgets.tick(&media, &audio, 0.08);
        }
        save(widgets.tick(&media, &audio, 0.04), "transition-middle");
        for _ in 0..10 {
            widgets.tick(&media, &audio, 0.08);
        }
        save(widgets.tick(&media, &audio, 0.0), "transition-end");
        media.lyrics = super::super::LyricsState {
            track_key: "lyrics".into(),
            lines: Arc::new(super::super::lyrics::parse_lrc(
                "[00:00]遥远的天际
[00:03]我们在星空之下轻声歌唱
[00:06]A rather long sentence beneath the stars
[00:09]再见
[00:12]明天",
            )),
            position_seconds: 6.5,
            playing: true,
        };
        widgets.set_hover(WidgetKind::CoverCluster, None);
        save(widgets.tick(&media, &audio, 0.01), "lyrics");
        let main_offset = (
            widgets.cluster_shadow as f32 - widgets.cluster_extent.0 as f32,
            widgets.cluster_shadow as f32 - widgets.cluster_extent.1 as f32,
        );
        widgets.set_hover(
            WidgetKind::CoverCluster,
            Some((main_offset.0 + 96.0, main_offset.1 + 96.0)),
        );
        save(widgets.tick(&media, &audio, 0.1), "hover-half");
        save(widgets.tick(&media, &audio, 0.1), "hover-song");
        if let Some(slot) = widgets.slots.get(1).copied() {
            widgets.set_hover(
                WidgetKind::CoverCluster,
                Some((
                    widgets.cluster_shadow as f32
                        + (slot.x - widgets.cluster_extent.0) as f32
                        + slot.side as f32 * 0.5,
                    widgets.cluster_shadow as f32
                        + (slot.y - widgets.cluster_extent.1) as f32
                        + slot.side as f32 * 0.5,
                )),
            );
            widgets.tick(&media, &audio, 0.1);
            save(widgets.tick(&media, &audio, 0.1), "hover-small");
        }
        widgets.set_hover(WidgetKind::CoverCluster, Some((1.0, 1.0)));
        save(widgets.tick(&media, &audio, 0.08), "hover-gap");
        widgets.set_hover(WidgetKind::CoverCluster, None);
        for _ in 0..5 {
            widgets.tick(&media, &audio, 0.1);
        }
        save(widgets.tick(&media, &audio, 0.04), "lyrics-restored");
        let (a, b, _) = widgets.menu_previews(&media).unwrap();
        a.save_png(&dir.join("menu-player.png")).unwrap();
        b.save_png(&dir.join("menu-cluster.png")).unwrap();
        let start = std::time::Instant::now();
        for _ in 0..12 {
            widgets.tick(&media, &audio, 1.0 / 30.0);
        }
        println!(
            "widget fixture mean frame {:.2} ms",
            start.elapsed().as_secs_f64() * 1000.0 / 12.0
        );
    }
}

#[cfg(test)]
mod opening_lifecycle_tests {
    use super::*;

    #[test]
    fn count_changes_limit_visible_cards_and_click_targets_including_zero() {
        let dir = std::env::temp_dir().join(format!(
            "im-count-changes-{}",
            std::process::id()
        ));
        let covers = dir.join("cover-cluster");
        std::fs::create_dir_all(&covers).unwrap();
        let tile = [90u8, 150, 210, 255].repeat(16 * 16);
        image::save_buffer(
            covers.join("tile.png"),
            &tile,
            16,
            16,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut settings = json!({"desktopCoverCluster":{"enabled":true,"bigSize":192,"x":500,"y":500,"floatingCount":24}});
        let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
        let media = MediaSnapshot {
            state: super::super::MusicState {
                title: "Current".into(),
                artist: "Artist".into(),
                source: "fixture".into(),
                nothing: false,
                ..Default::default()
            },
            history: (0..24)
                .map(|i| super::super::CoverTrack {
                    title: format!("Track{i}"),
                    netease_id: Some(i + 100),
                    artist: "Artist".into(),
                    source: "fixture".into(),
                    cover_file: Some("tile.png".into()),
                    ..Default::default()
                })
                .collect(),
            clickable_history: vec![true; 24],
            revision: 1,
            ..Default::default()
        };
        let audio = AudioSnapshot::default();
        widgets.tick(&media, &audio, 1.0);
        let mixed_frame = widgets.tick(&media, &audio, 1.0).remove(0);
        if let Some(dir) = std::env::var_os("INTERESTING_MOUSE_RUST_WIDGET_PREVIEW_DIR").map(PathBuf::from) {
            std::fs::create_dir_all(&dir).unwrap();
            let mut img = Canvas::new(mixed_frame.width, mixed_frame.height).unwrap();
            img.pixels.copy_from_slice(&mixed_frame.pixels);
            img.save_png(&dir.join("missing-covers-mixed.png")).unwrap();
        }
        assert_eq!(widgets.slots.len(), 25);
        let slot = widgets.slots.iter().find(|s| s.index == 23).unwrap();
        let x = widgets.cluster_shadow as f32 + slot.x as f32 + slot.side as f32 / 2.0
            - widgets.cluster_extent.0 as f32;
        let y = widgets.cluster_shadow as f32 + slot.y as f32 + slot.side as f32 / 2.0
            - widgets.cluster_extent.1 as f32;
        assert_eq!(
            widgets.hit_test(WidgetKind::CoverCluster, x, y),
            WidgetAction::PlayTrack {
                title: "Track23".into(),
                netease_id: Some(123),
                artist: "Artist".into()
            }
        );
        // Enabling dodge on an already cached cluster must also capture the small tiles.
        assert!(widgets.cluster_tiles.is_empty());
        settings["desktopWidgetMouseDodge"] = json!(true);
        settings["desktopCoverCluster"]["displayMode"] = json!(2);
        for count in [24, 0, 8, 24] {
            settings["desktopCoverCluster"]["floatingCount"] = json!(count);
            widgets.update_settings(&settings);
            widgets.tick(&media, &audio, 1.0);
            widgets.tick(&media, &audio, 1.0);
            assert_eq!(widgets.slots.len(), count + 1);
            assert_eq!(widgets.scene.covers.len(), count + 1);
            assert_eq!(widgets.cluster_tiles.len(), count + 1);
            let previous: Vec<_> = widgets.cluster_tiles.iter().take(count)
                .map(|t| t.pixels.clone()).collect();
            widgets.cluster_dirty = true;
            let frame = widgets.tick(&media, &audio, 1.0).remove(0);
            assert_eq!(widgets.cluster_tiles.len(), count + 1);
            for (tile, pixels) in widgets.cluster_tiles.iter().zip(previous) {
                assert!(Arc::ptr_eq(&tile.pixels, &pixels));
                assert_eq!(tile.pixels.len(), (tile.side * tile.side * 4) as usize);
            }
            let main = widgets.cluster_tiles.last().unwrap();
            assert_eq!((frame.x + main.x, frame.y + main.y), (500, 500));
            assert_eq!(main.key, widgets.big_key);
            let mut layer = vec![0; 248 * 248 * 4];
            main.paint_layer(&mut layer, 28, 1.0);
            let center = (124 * 248 + 124) * 4;
            let src = ((main.y as usize + 96) * frame.width as usize + main.x as usize + 96) * 4;
            assert_eq!(layer[center..center + 4], frame.pixels[src..src + 4]);
            if count == 0 {
                assert_eq!(widgets.cluster_extent, (0, 0, 192, 192));
            }
        }
        settings["desktopWidgetMouseDodge"] = json!(false);
        widgets.update_settings(&settings);
        widgets.tick(&media, &audio, 1.0);
        assert!(widgets.cluster_tiles.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_uses_a_fresh_seed_instead_of_the_settings_default() {
        let settings = json!({"desktopCoverCluster":{"enabled":true,"bigSize":192,"seed":0}});
        let widgets = Widgets::new(Path::new(""), &settings);
        assert!((1..1_000_000).contains(&widgets.seed));
    }

    #[test]
    fn settings_changes_keep_the_shape_until_the_cluster_reopens() {
        let mut settings = json!({"desktopCoverCluster":{"enabled":true,"bigSize":192,"seed":42}});
        let mut widgets = Widgets::new_with_seed(Path::new(""), &settings, 0);
        let opening = widgets.opening.clone();
        widgets.layout_keys = vec!["previous session".into()];
        widgets.reflows = 5;
        widgets.arranged = true;
        settings["musicScalePercent"] = json!(120);
        widgets.update_settings(&settings);
        assert_eq!(widgets.seed, 0);
        assert_eq!(widgets.opening, opening);
        assert_eq!(widgets.reflows, 5);
        settings["desktopCoverCluster"]["enabled"] = json!(false);
        widgets.update_settings(&settings);
        assert_eq!(widgets.seed, 0);
        settings["desktopCoverCluster"]["enabled"] = json!(true);
        widgets.update_settings(&settings);
        assert!((1..1_000_000).contains(&widgets.seed));
        assert!(widgets.layout_keys.is_empty());
        assert_eq!(widgets.reflows, 0);
        assert!(!widgets.arranged);
    }
}

#[cfg(test)]
mod opening_preview {
    use super::*;

    #[test]
    #[ignore = "offscreen layout preview from locally cached covers; no playback or settings writes"]
    fn cached_cover_opening_preview() {
        let data =
            PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("InterestingMouseRust");
        let covers = data.join("cover-cluster");
        let current: super::super::CoverTrack =
            serde_json::from_slice(&std::fs::read(covers.join("now.json")).unwrap()).unwrap();
        let art =
            Arc::new(Artwork::decode(&std::fs::read(covers.join("now.png")).unwrap()).unwrap());
        let history: Vec<super::super::CoverTrack> =
            serde_json::from_slice(&std::fs::read(covers.join("history.json")).unwrap()).unwrap();
        let history = history
            .into_iter()
            .filter(|t| {
                t.source == current.source
                    && !t.same_song(&current.title, &current.artist)
                    && t.cover_file.as_ref().is_some_and(|f| {
                        super::super::album_history::safe_file(f) && covers.join(f).is_file()
                    })
            })
            .collect();
        let history = super::super::album_history::Albums::default().select(&covers, history);
        let media = MediaSnapshot {
            state: super::super::MusicState {
                title: current.title,
                artist: current.artist,
                source: current.source,
                nothing: false,
                playing: true,
                ..Default::default()
            },
            artwork: Some(art),
            artwork_trusted: true,
            artwork_age: 2.0,
            revision: 1,
            history,
            ..Default::default()
        };
        let output = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/original-layout");
        std::fs::create_dir_all(&output).unwrap();
        let settings =
            json!({"desktopCoverCluster":{"enabled":true,"bigSize":394,"x":500,"y":500}});
        let mut reports = vec![];
        for (label, seed) in [
            ("fixed-42", 42),
            ("restored-original", layout::fresh_seed()),
        ] {
            let mut widgets = Widgets::new_with_seed(&data, &settings, seed);
            widgets.cluster.size = 394;
            widgets.tick(&media, &AudioSnapshot::default(), 1.0);
            let frames = widgets.tick(&media, &AudioSnapshot::default(), 1.0);
            let frame = frames
                .iter()
                .find(|f| f.kind == WidgetKind::CoverCluster)
                .unwrap();
            let mut image = Canvas::new(frame.width, frame.height).unwrap();
            image.pixels.copy_from_slice(&frame.pixels);
            image
                .save_png(&output.join(format!("{label}.png")))
                .unwrap();
            reports.push(json!({"label":label,"seed":seed,"historyCount":media.history.len(),"slots":widgets.slots.iter().map(|s|json!({"index":s.index,"x":s.x,"y":s.y,"side":s.side})).collect::<Vec<_>>() }));
        }
        std::fs::write(
            output.join("report.json"),
            serde_json::to_vec_pretty(&reports).unwrap(),
        )
        .unwrap();
        println!("preview {}", output.display());
    }
}

#[cfg(test)]
mod phase1_regression_tests {
    use super::*;

    #[test]
    fn standalone_sand_without_system_animations_sleeps_and_wakes_on_audio() {
        let settings = json!({
            "musicEffect": 4,
            "standaloneMusic": {"enabled": true, "x": 300, "y": 300}
        });
        let mut widgets = Widgets::new(&std::env::temp_dir(), &settings);
        widgets.standalone_animations_override = Some(false);
        let media = MediaSnapshot::default();
        let quiet = AudioSnapshot::default();
        let loud = AudioSnapshot {
            audible: true,
            levels: [0.5; crate::audio::BAND_COUNT],
            ..Default::default()
        };
        for _ in 0..2 {
            assert!(widgets.active_period(&media, &loud).is_some());
            let playing = widgets.tick(&media, &loud, 0.05);
            let stopped = widgets.tick(&media, &quiet, 0.05);
            assert_eq!(widgets.active_period(&media, &quiet), None);
            let cached = widgets.tick(&media, &quiet, 0.25);
            assert_eq!(widgets.standalone_time, 0.0);
            assert!(!Arc::ptr_eq(&playing[0].pixels, &stopped[0].pixels));
            assert!(Arc::ptr_eq(&stopped[0].pixels, &cached[0].pixels));
        }
    }

    #[test]
    fn standalone_and_cluster_converge_to_zero_redraws_when_quiet_or_between_lyrics() {
        let dir = std::env::temp_dir().join(format!("im-quiet-conv-{}", std::process::id()));
        let covers = dir.join("cover-cluster");
        std::fs::create_dir_all(&covers).unwrap();
        let tile = [110u8, 130, 180, 255].repeat(16 * 16);
        image::save_buffer(
            covers.join("tile.png"),
            &tile,
            16,
            16,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut media =
            super::transition_probe::snapshot(9, &super::transition_probe::artwork(9), 1);
        for track in &mut media.history {
            track.cover_file = Some("tile.png".into());
        }
        media.lyrics = super::super::LyricsState {
            track_key: "quiet-convergence".into(),
            lines: Arc::new(super::super::lyrics::parse_lrc(
                "[00:00]第一行静止歌词\n[00:10]下一行歌词",
            )),
            position_seconds: 1.0,
            playing: true,
        };
        let quiet = AudioSnapshot::default();
        let mut loud = AudioSnapshot::default();
        loud.audible = true;
        loud.pulse_revision = 1;
        loud.beat = 0.8;
        loud.onset = 0.7;
        loud.levels = std::array::from_fn(|i| 0.45 + 0.3 * (i as f32 * 0.25).sin());
        loud.hits = std::array::from_fn(|i| if i % 3 == 0 { 0.7 } else { 0.0 });

        for effect in 0..=4u32 {
            let settings = json!({
                "cursorTheme": 0,
                "musicEffect": effect,
                "standaloneMusic": {"enabled": true, "x": 400, "y": 400},
                "desktopCoverCluster": {"enabled": true, "bigSize": 192, "x": 700, "y": 500, "floatingCount": 8}
            });
            let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
            for _ in 0..10 {
                widgets.tick(&media, &loud, 1.0 / 60.0);
            }
            // Settle all cover tweens and audio effect envelopes under silence.
            for _ in 0..360 {
                widgets.tick(&media, &quiet, 1.0 / 60.0);
            }
            assert_eq!(
                widgets.active_period(&media, &quiet),
                None,
                "effect {effect} failed to converge to idle active_period"
            );
            let before = widgets.tick(&media, &quiet, 1.0 / 60.0);
            assert_eq!(before.len(), 2);
            // Advance playback position within the same lyric interval [0s, 10s).
            media.lyrics.position_seconds = 3.5;
            let after = widgets.tick(&media, &quiet, 0.1);
            assert_eq!(after.len(), 2);
            for (a, b) in before.iter().zip(&after) {
                assert_eq!(a.kind, b.kind);
                assert!(
                    Arc::ptr_eq(&a.pixels, &b.pixels),
                    "effect {effect} widget {:?} redrew while quiet and between lyric lines",
                    a.kind
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settled_cluster_partial_player_update_matches_fresh_full_render_and_drag_reuses_arc() {
        let dir = std::env::temp_dir().join(format!("im-partial-equiv-{}", std::process::id()));
        let covers = dir.join("cover-cluster");
        std::fs::create_dir_all(&covers).unwrap();
        let tile = [140u8, 110, 190, 255].repeat(16 * 16);
        image::save_buffer(
            covers.join("tile.png"),
            &tile,
            16,
            16,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let settings = json!({
            "desktopCoverCluster": {"enabled": true, "bigSize": 320, "x": 500, "y": 500, "floatingCount": 8}
        });
        let mut media =
            super::transition_probe::snapshot(9, &super::transition_probe::artwork(9), 1);
        for track in &mut media.history {
            track.cover_file = Some("tile.png".into());
        }
        media.lyrics = super::super::LyricsState {
            track_key: "partial-equivalence".into(),
            lines: Arc::new(super::super::lyrics::parse_lrc(
                "[00:00]第一句\n[00:03]第二句滚动中\n[00:09]第三句",
            )),
            position_seconds: 0.5,
            playing: true,
        };
        let quiet = AudioSnapshot::default();
        let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
        for _ in 0..120 {
            widgets.tick(&media, &quiet, 1.0 / 60.0);
        }
        let settled = widgets.tick(&media, &quiet, 0.1).remove(0);

        // Pure drag movement must update (x, y) in O(1) while reusing the exact Arc<Vec<u8>>.
        widgets.set_placement(WidgetKind::CoverCluster, 620, 540, 320);
        let dragged = widgets.tick(&media, &quiet, 1.0 / 60.0).remove(0);
        assert_eq!(dragged.x - settled.x, 120);
        assert_eq!(dragged.y - settled.y, 40);
        assert!(
            Arc::ptr_eq(&settled.pixels, &dragged.pixels),
            "dragging a settled cluster must reuse its pixel buffer without redrawing"
        );

        // Trigger a main-cover-only update (lyric scroll + main cover hover fade) and verify
        // byte-for-byte equivalence against a fresh full-cluster render with empty caches.
        media.lyrics.position_seconds = 3.2;
        widgets.scroll.advance(&media.lyrics, widgets.now + 0.15);
        let big_x = (widgets.cluster.x - dragged.x) as f32;
        let big_y = (widgets.cluster.y - dragged.y) as f32;
        widgets.set_hover(WidgetKind::CoverCluster, Some((big_x + 120.0, big_y + 120.0)));
        widgets.now += 0.08;
        let partial = widgets.draw_cluster(&media, 0.08).unwrap();
        assert!(!widgets.retained_cluster_key.is_empty());

        // Freeze cluster_opacity and compare against a completely cold static/retained render.
        let partial_steady = widgets.draw_cluster(&media, 0.0).unwrap();
        widgets.static_cluster = None;
        widgets.static_cluster_key.clear();
        widgets.retained_cluster.clear();
        widgets.retained_cluster_key.clear();
        for cover in widgets.scene.covers.values_mut() {
            cover.settled_tile = None;
        }
        let fresh = widgets.draw_cluster(&media, 0.0).unwrap();
        assert_eq!(partial.width, fresh.width);
        assert_eq!(partial.height, fresh.height);
        assert!(
            partial_steady.pixels == fresh.pixels,
            "partial main-cover update diverged from fresh full-cluster render"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resizing_uses_the_anchor_frame_until_release_then_renders_exactly() {
        let dir = std::env::temp_dir().join(format!("im-resize-preview-{}", std::process::id()));
        let settings = json!({
            "desktopMusicWidget": {"enabled": true, "size": 192, "x": 500, "y": 500},
            "desktopCoverCluster": {"enabled": true, "bigSize": 192, "x": 900, "y": 500, "floatingCount": 0}
        });
        let media = MediaSnapshot::default();
        let audio = AudioSnapshot::default();
        let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
        let initial = widgets.tick(&media, &audio, 1.0 / 60.0);
        let initial_player = initial
            .iter()
            .find(|frame| frame.kind == WidgetKind::MusicPlayer)
            .unwrap()
            .clone();
        let initial_cluster = initial
            .iter()
            .find(|frame| frame.kind == WidgetKind::CoverCluster)
            .unwrap()
            .clone();

        widgets.set_resizing(WidgetKind::MusicPlayer, true);
        widgets.set_placement(WidgetKind::MusicPlayer, 500, 500, 320);
        let player_preview = widgets
            .tick(&media, &audio, 1.0 / 60.0)
            .into_iter()
            .find(|frame| frame.kind == WidgetKind::MusicPlayer)
            .unwrap();
        assert_eq!((player_preview.width, player_preview.height), (320, 320));
        assert_eq!(
            player_preview.pixels,
            resize_frame_preview(&initial_player, 320, 320, 500, 500)
                .unwrap()
                .pixels
        );
        widgets.set_resizing(WidgetKind::MusicPlayer, false);
        let player_exact = widgets
            .tick(&media, &audio, 1.0 / 60.0)
            .into_iter()
            .find(|frame| frame.kind == WidgetKind::MusicPlayer)
            .unwrap();
        let mut expected_player = Widgets::new_with_seed(&dir, &settings, 42);
        expected_player.set_placement(WidgetKind::MusicPlayer, 500, 500, 320);
        let expected_player = expected_player
            .tick(&media, &audio, 1.0 / 60.0)
            .into_iter()
            .find(|frame| frame.kind == WidgetKind::MusicPlayer)
            .unwrap();
        assert_eq!(player_exact.pixels, expected_player.pixels);

        widgets.set_resizing(WidgetKind::CoverCluster, true);
        widgets.set_placement(WidgetKind::CoverCluster, 900, 500, 320);
        let (width, height, big_x, big_y) = widgets.cluster_preview_geometry();
        let cluster_preview = widgets
            .tick(&media, &audio, 1.0 / 60.0)
            .into_iter()
            .find(|frame| frame.kind == WidgetKind::CoverCluster)
            .unwrap();
        assert_eq!((cluster_preview.width, cluster_preview.height), (width, height));
        assert_eq!(
            cluster_preview.pixels,
            resize_frame_preview(
                &initial_cluster,
                width,
                height,
                widgets.cluster.x - big_x,
                widgets.cluster.y - big_y,
            )
            .unwrap()
            .pixels
        );
        widgets.set_resizing(WidgetKind::CoverCluster, false);
        let cluster_exact = widgets
            .tick(&media, &audio, 1.0 / 60.0)
            .into_iter()
            .find(|frame| frame.kind == WidgetKind::CoverCluster)
            .unwrap();
        let mut expected_cluster = Widgets::new_with_seed(&dir, &settings, 42);
        expected_cluster.set_placement(WidgetKind::CoverCluster, 900, 500, 320);
        let expected_cluster = expected_cluster
            .tick(&media, &audio, 1.0 / 60.0)
            .into_iter()
            .find(|frame| frame.kind == WidgetKind::CoverCluster)
            .unwrap();
        assert_eq!(cluster_exact.pixels, expected_cluster.pixels);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hovered_cluster_wave_updates_do_not_whiten_translucent_toggle_buttons() {
        let dir = std::env::temp_dir().join(format!("im-wave-toggle-{}", std::process::id()));
        let covers = dir.join("cover-cluster");
        std::fs::create_dir_all(&covers).unwrap();
        let tile = [170u8, 120, 90, 255].repeat(16 * 16);
        image::save_buffer(
            covers.join("tile.png"),
            &tile,
            16,
            16,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let settings = json!({
            "desktopCoverCluster": {
                "enabled": true,
                "bigSize": 320,
                "x": 500,
                "y": 500,
                "floatingCount": 8,
                "lyricsEnabled": true,
                "spectrumEnabled": true
            }
        });
        let mut media =
            super::transition_probe::snapshot(9, &super::transition_probe::artwork(9), 1);
        for track in &mut media.history {
            track.cover_file = Some("tile.png".into());
        }
        media.lyrics.lines = Arc::new(Vec::new());
        let quiet = AudioSnapshot::default();
        let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
        for _ in 0..120 {
            widgets.tick(&media, &quiet, 1.0 / 60.0);
        }
        let settled = widgets.tick(&media, &quiet, 1.0 / 60.0).remove(0);
        let big_x = (widgets.cluster.x - settled.x) as f32;
        let big_y = (widgets.cluster.y - settled.y) as f32;
        widgets.set_hover(WidgetKind::CoverCluster, Some((big_x + 120.0, big_y + 120.0)));
        for _ in 0..20 {
            widgets.tick(&media, &quiet, 1.0 / 30.0);
        }
        assert_eq!(widgets.cluster_opacity, 1.0);

        // Animate 45 spectrum wave frames while the cached cover image and bottom
        // translucent toggle circles ("词" and spectrum bars) stay unchanged.
        for step in 0..45 {
            let mut loud = AudioSnapshot::default();
            loud.audible = true;
            loud.levels =
                std::array::from_fn(|i| 0.25 + 0.65 * ((i as f32 * 0.3 + step as f32 * 0.4).sin()).abs());
            widgets.tick(&media, &loud, 1.0 / 30.0);
        }
        let reused_frame = widgets.draw_cluster(&media, 0.0).unwrap();

        *widgets.player_surface.borrow_mut() = None;
        widgets.composite_background_cache = None;
        widgets.static_cluster = None;
        widgets.static_cluster_key.clear();
        widgets.retained_cluster.clear();
        widgets.retained_cluster_key.clear();
        let fresh_frame = widgets.draw_cluster(&media, 0.0).unwrap();
        assert!(
            reused_frame.pixels == fresh_frame.pixels,
            "repeated wave partial repaints corrupted translucent controls outside the wave clip"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_small_covers_are_omitted_while_big_cover_remains_visible() {
        let dir = std::env::temp_dir().join(format!("im-missing-covers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let covers = dir.join("cover-cluster");
        std::fs::create_dir_all(&covers).unwrap();
        let red = [220u8, 60, 60, 255].repeat(32 * 32);
        let green = [50u8, 200, 90, 255].repeat(32 * 32);
        image::save_buffer(
            covers.join("red.png"),
            &red,
            32,
            32,
            image::ColorType::Rgba8,
        )
        .unwrap();
        image::save_buffer(
            covers.join("green.png"),
            &green,
            32,
            32,
            image::ColorType::Rgba8,
        )
        .unwrap();
        std::fs::write(covers.join("corrupt.png"), b"not-a-valid-image").unwrap();

        let settings = json!({
            "desktopCoverCluster": {
                "enabled": true,
                "bigSize": 192,
                "x": 500,
                "y": 500,
                "floatingCount": 2
            }
        });
        let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
        let audio = AudioSnapshot::default();

        // Mixed history: missing / corrupt / unsafe paths are skipped and do not consume floatingCount.
        let media = MediaSnapshot {
            state: super::super::MusicState {
                title: "BigMissingArt".into(),
                artist: "Artist".into(),
                source: "cloudmusic.exe".into(),
                nothing: false,
                playing: true,
                ..Default::default()
            },
            artwork: None,
            history: vec![
                super::super::CoverTrack {
                    title: "NoFile".into(),
                    artist: "Artist".into(),
                    source: "cloudmusic.exe".into(),
                    cover_file: None,
                    ..Default::default()
                },
                super::super::CoverTrack {
                    title: "MissingFile".into(),
                    artist: "Artist".into(),
                    source: "cloudmusic.exe".into(),
                    cover_file: Some("absent.png".into()),
                    ..Default::default()
                },
                super::super::CoverTrack {
                    title: "ValidOne".into(),
                    artist: "Artist".into(),
                    source: "cloudmusic.exe".into(),
                    cover_file: Some("red.png".into()),
                    ..Default::default()
                },
                super::super::CoverTrack {
                    title: "CorruptFile".into(),
                    artist: "Artist".into(),
                    source: "cloudmusic.exe".into(),
                    cover_file: Some("corrupt.png".into()),
                    ..Default::default()
                },
                super::super::CoverTrack {
                    title: "UnsafePath".into(),
                    artist: "Artist".into(),
                    source: "cloudmusic.exe".into(),
                    cover_file: Some("../red.png".into()),
                    ..Default::default()
                },
                super::super::CoverTrack {
                    title: "ValidTwo".into(),
                    artist: "Artist".into(),
                    source: "cloudmusic.exe".into(),
                    cover_file: Some("green.png".into()),
                    ..Default::default()
                },
            ],
            clickable_history: vec![true, true, true, true, true, true],
            revision: 1,
            ..Default::default()
        };
        widgets.tick(&media, &audio, 1.0);
        let mixed_frame = widgets.tick(&media, &audio, 1.0).remove(0);
        if let Some(dir) = std::env::var_os("INTERESTING_MOUSE_RUST_WIDGET_PREVIEW_DIR").map(PathBuf::from) {
            std::fs::create_dir_all(&dir).unwrap();
            let mut img = Canvas::new(mixed_frame.width, mixed_frame.height).unwrap();
            img.pixels.copy_from_slice(&mixed_frame.pixels);
            img.save_png(&dir.join("missing-covers-mixed.png")).unwrap();
        }

        // Big cover + 2 valid small covers only.
        assert_eq!(widgets.slots.len(), 3);
        assert_eq!(widgets.layout_history, vec![2, 5]);
        for (slot_index, expected_title) in [(0, "ValidOne"), (1, "ValidTwo")] {
            let slot = widgets
                .slots
                .iter()
                .find(|s| s.index == slot_index)
                .unwrap();
            let x = widgets.cluster_shadow as f32 + slot.x as f32 + slot.side as f32 / 2.0
                - widgets.cluster_extent.0 as f32;
            let y = widgets.cluster_shadow as f32 + slot.y as f32 + slot.side as f32 / 2.0
                - widgets.cluster_extent.1 as f32;
            assert_eq!(
                widgets.hit_test(WidgetKind::CoverCluster, x, y),
                WidgetAction::PlayTrack {
                    title: expected_title.into(),
                    netease_id: None,
                    artist: "Artist".into(),
                }
            );
        }

        // When no history track has artwork, only the center big cover stays visible (with its record).
        let mut all_missing = media.clone();
        all_missing.history.retain(|t| t.title != "ValidOne" && t.title != "ValidTwo");
        all_missing.clickable_history = vec![true; all_missing.history.len()];
        all_missing.revision += 1;
        for _ in 0..90 {
            widgets.tick(&all_missing, &audio, 1.0 / 60.0);
        }
        let frame = widgets.tick(&all_missing, &audio, 1.0).remove(0);
        if let Some(dir) = std::env::var_os("INTERESTING_MOUSE_RUST_WIDGET_PREVIEW_DIR").map(PathBuf::from) {
            std::fs::create_dir_all(&dir).unwrap();
            let mut img = Canvas::new(frame.width, frame.height).unwrap();
            img.pixels.copy_from_slice(&frame.pixels);
            img.save_png(&dir.join("missing-covers-big-only.png")).unwrap();
        }
        assert_eq!(widgets.slots.len(), 1);
        assert_eq!(widgets.cluster_extent, (0, 0, 192, 192));
        assert!(widgets.layout_keys.is_empty());
        assert!(widgets.layout_history.is_empty());
        // Big cover still renders opaque pixels in the center even with artwork == None.
        let cx = (widgets.cluster.x - frame.x + 96) as usize;
        let cy = (widgets.cluster.y - frame.y + 96) as usize;
        assert_eq!(frame.pixels[(cy * frame.width as usize + cx) * 4 + 3], 255);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corner_pin_switches_by_context_on_both_white_covers() {
        let mut settings = json!({
            "desktopMusicWidget": {"enabled": true, "size": 320, "x": 100, "y": 100, "displayMode": 2},
            "desktopCoverCluster": {"enabled": true, "bigSize": 320, "x": 500, "y": 500, "displayMode": 2, "floatingCount": 0}
        });
        let mut widgets = Widgets::new_with_seed(Path::new(""), &settings, 42);
        let kinds = [WidgetKind::MusicPlayer, WidgetKind::CoverCluster];
        assert_eq!(widgets.player.display_mode, 2);
        assert_eq!(widgets.cluster.display_mode, 2);

        let mut media = MediaSnapshot::default();
        media.state.nothing = false;
        media.state.title = "白色唱片".into();
        media.state.artist = "封面测试".into();
        media.state.playing = true;
        media.state.can_toggle = true;
        media.artwork = Some(Arc::new(Artwork {
            width: 32,
            height: 32,
            rgba: vec![255; 32 * 32 * 4],
        }));
        media.artwork_trusted = true;
        let audio = AudioSnapshot::default();

        let corner_pixels = |frame: &WidgetFrame, origin_x: i32, origin_y: i32| {
            let ox = (origin_x - frame.x) as usize;
            let oy = (origin_y - frame.y) as usize;
            let mut out = Vec::new();
            for row in oy + 6..oy + 36 {
                out.extend_from_slice(
                    &frame.pixels
                        [(row * frame.width as usize + ox + 284) * 4..(row * frame.width as usize + ox + 314) * 4],
                );
            }
            out
        };

        // Non-reveal mode: hover both widgets so controls are at full opacity.
        let initial = widgets.tick(&media, &audio, 1.0);
        assert_eq!(initial.len(), 2);
        let cluster_frame = initial
            .iter()
            .find(|f| f.kind == WidgetKind::CoverCluster)
            .unwrap();
        let big_x = (widgets.cluster.x - cluster_frame.x) as f32;
        let big_y = (widgets.cluster.y - cluster_frame.y) as f32;
        assert!(initial.iter().all(|f| f.topmost && !f.reveal_only));
        widgets.set_hover(WidgetKind::MusicPlayer, Some((299.0, 21.0)));
        widgets.set_hover(WidgetKind::CoverCluster, Some((big_x + 299.0, big_y + 21.0)));
        widgets.tick(&media, &audio, 0.1);
        let pinned = widgets.tick(&media, &audio, 0.1);
        assert_eq!(widgets.player_opacity, 1.0);
        assert_eq!(widgets.cluster_opacity, 1.0);
        let save_preview = |frames: &[WidgetFrame], label: &str| {
            if let Some(dir) =
                std::env::var_os("INTERESTING_MOUSE_RUST_WIDGET_PREVIEW_DIR").map(PathBuf::from)
            {
                std::fs::create_dir_all(&dir).unwrap();
                for f in frames {
                    let mut img = Canvas::new(f.width, f.height).unwrap();
                    img.pixels.copy_from_slice(&f.pixels);
                    img.save_png(&dir.join(format!("{label}-{:?}.png", f.kind)))
                        .unwrap();
                }
            }
        };
        save_preview(&initial, "desktop-idle");
        save_preview(&pinned, "desktop-on");

        assert_eq!(
            widgets.hit_test(WidgetKind::MusicPlayer, 299.0, 21.0),
            WidgetAction::Pin
        );
        assert_eq!(
            widgets.hit_test(WidgetKind::CoverCluster, big_x + 299.0, big_y + 21.0),
            WidgetAction::Pin
        );
        for kind in kinds {
            let (key, value) = widgets.cycle_display_mode(kind);
            assert_eq!(value["displayMode"], json!(0));
            settings[key] = value;
        }
        widgets.update_settings(&settings);
        let non_reveal = widgets.tick(&media, &audio, 0.1);
        save_preview(&non_reveal, "desktop-off");
        for frame in &non_reveal {
            assert!(!frame.topmost && !frame.reveal_only);
            let p = widgets.placement(frame.kind);
            let corner = corner_pixels(frame, p.x, p.y);
            let prev = pinned.iter().find(|f| f.kind == frame.kind).unwrap();
            assert_ne!(corner, corner_pixels(prev, p.x, p.y));
            let idle = initial.iter().find(|f| f.kind == frame.kind).unwrap();
            let clear = corner_pixels(idle, p.x, p.y);
            // Behind the button, a white album should darken only while controls appear.
            let sample = (15 * 30 + 1) * 4;
            assert!(clear[sample] > 240 && corner[sample] < 155, "{:?}", frame.kind);
            assert!(corner.chunks_exact(4).enumerate().any(|(i, p)| {
                (i % 30).abs_diff(15) < 7 && (i / 30).abs_diff(15) < 7 && p[0] > 225
            }));
            // Beyond the antialiased circle the album must remain untouched.
            for y in 0..120 {
                for x in 200..320 {
                    let dx = x as f32 + 0.5 - 299.0;
                    let dy = y as f32 + 0.5 - 21.0;
                    if dx * dx + dy * dy > 16.0 * 16.0 {
                        let i = (((p.y - frame.y + y) * frame.width as i32 + p.x - frame.x + x)
                            * 4) as usize;
                        assert_eq!(&frame.pixels[i..i + 4], &idle.pixels[i..i + 4], "({x},{y})");
                    }
                }
            }
        }
        let non_reveal_player_corner = corner_pixels(
            non_reveal.iter().find(|f| f.kind == WidgetKind::MusicPlayer).unwrap(),
            widgets.player.x,
            widgets.player.y,
        );
        let non_reveal_cluster_corner = corner_pixels(
            non_reveal.iter().find(|f| f.kind == WidgetKind::CoverCluster).unwrap(),
            widgets.cluster.x,
            widgets.cluster.y,
        );

        // Enter and leave Reveal without clicking. The desktop pin must survive.
        for kind in kinds {
            let (key, value) = widgets.cycle_display_mode(kind);
            assert_eq!(value["displayMode"], json!(2));
            settings[key] = value;
        }
        widgets.update_settings(&settings);
        widgets.set_reveal_active(true);
        let from_topmost = widgets.tick(&media, &audio, 0.1);
        save_preview(&from_topmost, "reveal-desktop-pin");
        widgets.set_reveal_active(false);
        let retained = widgets.tick(&media, &audio, 0.1);
        assert!(retained.iter().all(|f| f.topmost && !f.reveal_only));
        for kind in kinds {
            let (_, value) = widgets.cycle_display_mode(kind);
            assert_eq!(value["displayMode"], json!(0));
        }
        widgets.set_reveal_active(true);
        let reveal_off = widgets.tick(&media, &audio, 0.1);
        save_preview(&reveal_off, "reveal-off");
        assert_eq!(reveal_off.len(), 2);
        for frame in &reveal_off {
            let p = widgets.placement(frame.kind);
            let prev = from_topmost.iter().find(|f| f.kind == frame.kind).unwrap();
            assert_eq!(corner_pixels(frame, p.x, p.y), corner_pixels(prev, p.x, p.y));
        }
        assert_eq!(
            widgets.hit_test(WidgetKind::MusicPlayer, 299.0, 21.0),
            WidgetAction::Pin
        );
        assert_eq!(
            widgets.hit_test(WidgetKind::CoverCluster, big_x + 299.0, big_y + 21.0),
            WidgetAction::Pin
        );
        let reveal_off_player_corner = corner_pixels(
            reveal_off.iter().find(|f| f.kind == WidgetKind::MusicPlayer).unwrap(),
            widgets.player.x,
            widgets.player.y,
        );
        let reveal_off_cluster_corner = corner_pixels(
            reveal_off.iter().find(|f| f.kind == WidgetKind::CoverCluster).unwrap(),
            widgets.cluster.x,
            widgets.cluster.y,
        );
        assert_ne!(
            non_reveal_player_corner, reveal_off_player_corner,
            "MusicPlayer must switch icons when entering Reveal"
        );
        assert_ne!(
            non_reveal_cluster_corner, reveal_off_cluster_corner,
            "CoverCluster must switch icons when entering Reveal"
        );

        assert_eq!(widgets.hit_test(WidgetKind::MusicPlayer, 263.0, 21.0), WidgetAction::DesktopPin);
        assert_eq!(widgets.hit_test(WidgetKind::CoverCluster, big_x + 263.0, big_y + 21.0), WidgetAction::DesktopPin);
        for kind in kinds {
            assert_eq!(widgets.toggle_pin(kind, false).1["displayMode"], json!(2));
            assert_eq!(widgets.toggle_pin(kind, false).1["displayMode"], json!(0));
        }
        // The eye still toggles 0 -> 3 (reveal-only).
        let (_, player_val) = widgets.cycle_display_mode(WidgetKind::MusicPlayer);
        let (_, cluster_val) = widgets.cycle_display_mode(WidgetKind::CoverCluster);
        assert_eq!(player_val["displayMode"], json!(3));
        assert_eq!(cluster_val["displayMode"], json!(3));
        let reveal_on = widgets.tick(&media, &audio, 0.1);
        save_preview(&reveal_on, "reveal-on");
        assert_eq!(reveal_on.len(), 2);
        for f in &reveal_on {
            assert!(f.reveal_only);
            assert!(!f.topmost);
        }
        let reveal_on_player_corner = corner_pixels(
            reveal_on.iter().find(|f| f.kind == WidgetKind::MusicPlayer).unwrap(),
            widgets.player.x,
            widgets.player.y,
        );
        let reveal_on_cluster_corner = corner_pixels(
            reveal_on.iter().find(|f| f.kind == WidgetKind::CoverCluster).unwrap(),
            widgets.cluster.x,
            widgets.cluster.y,
        );
        assert_ne!(
            reveal_off_player_corner, reveal_on_player_corner,
            "MusicPlayer button must visually distinguish reveal-only ON vs OFF"
        );
        assert_ne!(
            reveal_off_cluster_corner, reveal_on_cluster_corner,
            "CoverCluster button must visually distinguish reveal-only ON vs OFF"
        );

        // Leaving reveal hides both reveal-only widgets completely.
        widgets.set_reveal_active(false);
        assert!(widgets.tick(&media, &audio, 0.1).is_empty());

        // Re-entering reveal shows both again; clicking toggles 3 -> 0 (desktop).
        widgets.set_reveal_active(true);
        assert_eq!(widgets.tick(&media, &audio, 0.1).len(), 2);
        for kind in kinds {
            let (key, value) = widgets.toggle_pin(kind, false);
            assert_eq!(value["displayMode"], json!(2));
            settings[key] = value;
        }
        let restored = Widgets::new_with_seed(Path::new(""), &settings, 42);
        for kind in kinds {
            assert_eq!(restored.placement(kind).display_mode, 2);
            assert_eq!(widgets.cycle_display_mode(kind).1["displayMode"], json!(3));
        }
        let (_, player_val) = widgets.cycle_display_mode(WidgetKind::MusicPlayer);
        let (_, cluster_val) = widgets.cycle_display_mode(WidgetKind::CoverCluster);
        assert_eq!(player_val["displayMode"], json!(0));
        assert_eq!(cluster_val["displayMode"], json!(0));

        // Leaving Reveal restores the desktop pin without moving the pointer.
        widgets.set_reveal_active(false);
        let back_to_desktop = widgets.tick(&media, &audio, 0.1);
        assert_eq!(back_to_desktop.len(), 2);
        assert_eq!(
            corner_pixels(
                back_to_desktop.iter().find(|f| f.kind == WidgetKind::MusicPlayer).unwrap(),
                widgets.player.x,
                widgets.player.y,
            ),
            non_reveal_player_corner
        );
        assert_eq!(
            corner_pixels(
                back_to_desktop.iter().find(|f| f.kind == WidgetKind::CoverCluster).unwrap(),
                widgets.cluster.x,
                widgets.cluster.y,
            ),
            non_reveal_cluster_corner
        );
        for kind in kinds {
            widgets.set_hover(kind, None);
        }
        widgets.tick(&media, &audio, 0.1);
        let idle = widgets.tick(&media, &audio, 0.1);
        for frame in &idle {
            let p = widgets.placement(frame.kind);
            let prev = initial.iter().find(|f| f.kind == frame.kind).unwrap();
            assert_eq!(corner_pixels(frame, p.x, p.y), corner_pixels(prev, p.x, p.y));
        }
        for size in [192, 320, 394, 568] {
            widgets.set_placement(WidgetKind::MusicPlayer, 100, 100, size);
            let scale = size as f32 / 320.0;
            widgets.set_reveal_active(false);
            assert_eq!(widgets.hit_test(WidgetKind::MusicPlayer, 263.0 * scale, 21.0 * scale), WidgetAction::Drag);
            widgets.set_reveal_active(true);
            assert_eq!(widgets.hit_test(WidgetKind::MusicPlayer, 263.0 * scale, 21.0 * scale), WidgetAction::DesktopPin);
            assert_eq!(
                widgets.hit_test(WidgetKind::MusicPlayer, 299.0 * scale, 21.0 * scale),
                WidgetAction::Pin
            );
        }
    }

    #[test]
    fn long_bilingual_lyrics_missing_lyrics_and_reveal_pin_circle_isolation() {
        let out_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/lyrics-and-pins");
        std::fs::create_dir_all(&out_dir).unwrap();
        let settings = json!({
            "desktopCoverCluster": {
                "enabled": true,
                "bigSize": 320,
                "x": 300,
                "y": 300,
                "displayMode": 2,
                "floatingCount": 0,
                "lyricsEnabled": true,
                "spectrumEnabled": true
            }
        });
        let mut widgets = Widgets::new_with_seed(&out_dir, &settings, 42);
        let solid_rgba = [64u8, 128, 196, 255].repeat(64 * 64);
        let mut media = MediaSnapshot::default();
        media.state.nothing = false;
        media.state.title = "穿过漫长黑夜的星光 Across the Endless Night Sky".into();
        media.state.artist = "测试乐团 · Symphony Ensemble".into();
        media.state.playing = true;
        media.state.can_toggle = true;
        media.state.can_previous = true;
        media.state.can_next = true;
        media.artwork = Some(Arc::new(Artwork {
            width: 64,
            height: 64,
            rgba: solid_rgba,
        }));
        media.artwork_trusted = true;
        media.artwork_revision = 1;

        // 1. Long bilingual lyrics (triggers two-line split + 2x raster + blur on surrounding rows).
        media.lyrics = super::super::LyricsState {
            track_key: "bilingual-long".into(),
            lines: Arc::new(super::super::lyrics::parse_lrc(
                "[00:00]前奏渐起，微风拂过寂静的海岸线 Whispers along the quiet shoreline\n\
                 [00:03]当万千星辰在黎明前最后一次闪烁 When ten thousand stars shimmer one last time before the dawn breaks\n\
                 [00:07]我们仍在歌声里追寻未曾褪色的远方 Still chasing the unvanished horizon\n\
                 [00:11]尾声回响 Echoes remain",
            )),
            position_seconds: 3.6,
            playing: true,
        };
        let audio = AudioSnapshot::default();
        widgets.tick(&media, &audio, 0.5);
        let lyric_card = widgets
            .draw_player(&media, 320, true, 0.0, 0.0, false, None, None, false)
            .unwrap();
        lyric_card
            .save_png(&out_dir.join("long-bilingual-lyrics-320.png"))
            .unwrap();
        // Ensure centered active lyric ink exists and stays well inside horizontal margins (no edge clipping).
        let center_bright = (40..280)
            .filter(|&x| {
                (135..195).any(|y| {
                    let p = &lyric_card.pixels[(y * 320 + x) * 4..(y * 320 + x) * 4 + 4];
                    p[0] > 180 && p[1] > 180 && p[2] > 180
                })
            })
            .count();
        assert!(center_bright > 80, "expected active bilingual lyric glyphs");

        // 2. Missing lyrics fallback (empty lines -> wave/shade without lyrics overlay).
        let mut no_lyric_media = media.clone();
        no_lyric_media.lyrics.lines = Arc::new(Vec::new());
        let missing_lyric_card = widgets
            .draw_player(&no_lyric_media, 320, true, 0.0, 0.0, false, None, None, false)
            .unwrap();
        missing_lyric_card
            .save_png(&out_dir.join("missing-lyrics-fallback-320.png"))
            .unwrap();

        // 3. Pin button circle isolation in normal desktop vs reveal mode:
        // Compare opacity=0.0 (no pin buttons, top of card untouched by bottom gradient) vs opacity=1.0.
        for (reveal, filename) in [
            (false, "pin-normal-desktop-320.png"),
            (true, "pin-reveal-two-buttons-320.png"),
        ] {
            widgets.set_reveal_active(reveal);
            let base = widgets
                .draw_player(&no_lyric_media, 320, true, 0.0, 0.0, false, None, None, false)
                .unwrap();
            let shown = widgets
                .draw_player(&no_lyric_media, 320, true, 1.0, 1.0, false, None, None, false)
                .unwrap();
            shown.save_png(&out_dir.join(filename)).unwrap();
            // Outside the 30x30 pin button circle(s) in top band y in 2..40, x in 180..316,
            // cover pixels must remain untouched (no extra gradient or rectangular mask).
            let centers: &[(f32, f32)] = if reveal {
                &[(263.0, 21.0), (299.0, 21.0)]
            } else {
                &[(299.0, 21.0)]
            };
            for y in 4..40usize {
                for x in 180..308usize {
                    let near_circle = centers.iter().any(|&(cx, cy)| {
                        let dx = x as f32 + 0.5 - cx;
                        let dy = y as f32 + 0.5 - cy;
                        (dx * dx + dy * dy).sqrt() <= 17.0
                    });
                    if !near_circle {
                        let idx = (y * 320 + x) * 4;
                        assert_eq!(
                            &shown.pixels[idx..idx + 4],
                            &base.pixels[idx..idx + 4],
                            "unexpected mask outside pin circle at ({x},{y}), reveal={reveal}"
                        );
                    }
                }
            }
        }
    }
}

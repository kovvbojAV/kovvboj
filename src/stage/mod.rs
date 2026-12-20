//! Stage — surfaces, outputs, and projection mapping state.
//!
//! Delegates to `rustjay-projection` for warp, edge-blend, and dome.
//! See VARDA_PORT.md Phase 7–8.

use serde::{Deserialize, Serialize};

#[cfg(feature = "projection")]
use bytemuck;

/// How a surface maps its source texture onto its geometry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum ContentMapping {
    /// Source texture is scaled to fill the surface independently.
    #[default]
    Fill,
    /// Surface position on the stage canvas determines the UV crop.
    /// Multiple surfaces on the same canvas tile a single render.
    Mapped,
}

impl ContentMapping {
    pub fn label(&self) -> &'static str {
        match self {
            ContentMapping::Fill => "Fill",
            ContentMapping::Mapped => "Mapped",
        }
    }
}

/// Which graph output a surface samples from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum SurfaceSource {
    /// The master mix (post-crossfader composite).
    #[default]
    Master,
    /// A specific mixer channel by UUID.
    Channel(String),
    /// A specific deck inside a channel.
    Deck {
        channel_uuid: String,
        deck_uuid: String,
    },
    /// Domemaster fisheye output.
    Domemaster,
}

impl SurfaceSource {
    pub fn label(&self) -> String {
        match self {
            SurfaceSource::Master => "Master".to_string(),
            SurfaceSource::Channel(uuid) => format!("Channel {}", &uuid[..uuid.len().min(6)]),
            SurfaceSource::Deck {
                channel_uuid: _,
                deck_uuid,
            } => {
                format!("Deck {}", &deck_uuid[..deck_uuid.len().min(6)])
            }
            SurfaceSource::Domemaster => "Domemaster".to_string(),
        }
    }
}

/// One surface on the stage: a polygonal or circular region with a source
/// and a warp transform.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KovvbojSurface {
    /// Display name.
    pub name: String,
    /// Stable identity.
    pub uuid: String,
    /// Vertices in normalized stage coordinates [0..1].
    /// For circles, this is a single vertex at the center + a radius stored
    /// in the first vertex's z (unused; we use `is_circular` + a separate
    /// radius field instead).
    pub vertices: Vec<[f32; 2]>,
    /// True if this surface is a circle (first vertex = center).
    pub is_circular: bool,
    /// Radius for circular surfaces (normalized stage units).
    pub radius: f32,
    /// What this surface displays.
    pub source: SurfaceSource,
    /// How the source texture is mapped onto the surface geometry.
    #[serde(default)]
    pub content_mapping: ContentMapping,
    /// Additional contour outlines (e.g. cutouts, frames) that are rendered
    /// as dashed lines but not part of the primary warp geometry.
    #[serde(default)]
    pub extra_contours: Vec<Vec<[f32; 2]>>,
    /// UV crop rectangle `[min_u, min_v, max_u, max_v]` in normalized source
    /// texture space. Edited by corner handles on the stage canvas.
    #[serde(default = "full_uv_crop")]
    pub uv_crop_rect: [f32; 4],
    /// Warp mode (corner-pin or mesh).
    #[cfg(feature = "projection")]
    pub warp: rustjay_projection::WarpMode,
    #[cfg(not(feature = "projection"))]
    pub warp: (),
}

/// Default UV crop covering the full texture.
fn full_uv_crop() -> [f32; 4] {
    [0.0, 0.0, 1.0, 1.0]
}

impl KovvbojSurface {
    /// Create a default rectangular surface covering the full stage.
    pub fn full_frame(name: impl Into<String>, uuid: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            uuid: uuid.into(),
            vertices: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            is_circular: false,
            radius: 0.0,
            source: SurfaceSource::Master,
            content_mapping: ContentMapping::Mapped,
            extra_contours: Vec::new(),
            uv_crop_rect: full_uv_crop(),
            #[cfg(feature = "projection")]
            warp: rustjay_projection::WarpMode::identity(),
            #[cfg(not(feature = "projection"))]
            warp: (),
        }
    }

    /// Create a circular surface.
    pub fn circle(
        name: impl Into<String>,
        uuid: impl Into<String>,
        center: [f32; 2],
        radius: f32,
    ) -> Self {
        Self {
            name: name.into(),
            uuid: uuid.into(),
            vertices: vec![center],
            is_circular: true,
            radius,
            source: SurfaceSource::Master,
            content_mapping: ContentMapping::Mapped,
            extra_contours: Vec::new(),
            uv_crop_rect: full_uv_crop(),
            #[cfg(feature = "projection")]
            warp: rustjay_projection::WarpMode::identity(),
            #[cfg(not(feature = "projection"))]
            warp: (),
        }
    }

    /// Axis-aligned bounding box of the surface in normalized stage space.
    /// Unions over the primary contour and all extra contours.
    ///
    /// `aspect` is the stage canvas `width / height`. A circle's [`radius`] is
    /// normalized against the canvas *width*, so its vertical extent has to be
    /// scaled by the aspect or the box is wrong in y on any non-square canvas —
    /// which is what made circles hit-test and crop off-centre at 16:9.
    ///
    /// [`radius`]: Self::radius
    pub fn bounding_box(&self, aspect: f32) -> [f32; 4] {
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;

        let mut has_geometry = false;

        if self.is_circular && !self.vertices.is_empty() {
            let c = self.vertices[0];
            let ry = self.radius * aspect;
            min_x = min_x.min(c[0] - self.radius);
            min_y = min_y.min(c[1] - ry);
            max_x = max_x.max(c[0] + self.radius);
            max_y = max_y.max(c[1] + ry);
            has_geometry = true;
        } else {
            for v in &self.vertices {
                min_x = min_x.min(v[0]);
                min_y = min_y.min(v[1]);
                max_x = max_x.max(v[0]);
                max_y = max_y.max(v[1]);
                has_geometry = true;
            }
        }

        for contour in &self.extra_contours {
            for v in contour {
                min_x = min_x.min(v[0]);
                min_y = min_y.min(v[1]);
                max_x = max_x.max(v[0]);
                max_y = max_y.max(v[1]);
                has_geometry = true;
            }
        }

        if has_geometry {
            [min_x, min_y, max_x, max_y]
        } else {
            [0.0, 0.0, 1.0, 1.0]
        }
    }

    /// Move the whole surface by `(dx, dy)` in normalized stage units.
    ///
    /// The shift is clamped so the surface's box stays on the canvas: that box
    /// *is* the crop region over the master, so off-canvas is not a view any
    /// output could show. Vertices, extra contours and the crop rect all move
    /// together — leaving the crop behind would slide the content out from
    /// under the geometry.
    pub fn translate(&mut self, dx: f32, dy: f32, aspect: f32) {
        let [min_x, min_y, max_x, max_y] = self.bounding_box(aspect);
        // A surface wider than the canvas has no legal room; clamp to no-op
        // rather than letting the bounds invert.
        let dx = dx.clamp((-min_x).min(0.0), (1.0 - max_x).max(0.0));
        let dy = dy.clamp((-min_y).min(0.0), (1.0 - max_y).max(0.0));

        for v in self.vertices.iter_mut() {
            v[0] += dx;
            v[1] += dy;
        }
        for contour in self.extra_contours.iter_mut() {
            for v in contour.iter_mut() {
                v[0] += dx;
                v[1] += dy;
            }
        }
        self.uv_crop_rect[0] += dx;
        self.uv_crop_rect[1] += dy;
        self.uv_crop_rect[2] += dx;
        self.uv_crop_rect[3] += dy;
    }

    /// UV crop rect `[min_u, min_v, max_u, max_v]`.
    /// For Fill mode returns the full `[0,1]` rect unless an explicit
    /// `uv_crop_rect` has been edited.
    pub fn uv_crop(&self) -> [f32; 4] {
        match self.content_mapping {
            ContentMapping::Fill => self.uv_crop_rect,
            ContentMapping::Mapped => self.uv_crop_rect,
        }
    }
}

/// A placeable freeform-LED surface: a recovered `ledmap.json` positioned on the
/// stage canvas via a quad (`[TL, TR, BR, BL]` in `[0,1]`), and sent by the
/// [`LightingOutput`] that carries it (`led_map`). Unlike segments, the sample
/// positions are the LEDs' own recovered `(u,v)` (mapped through the quad),
/// not a `cols×rows` grid, and each LED keeps the address in its map.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedSurface {
    /// Path to the `ledmap.json`.
    pub path: String,
    /// Placement quad on the stage canvas: `[TL, TR, BR, BL]`, normalized.
    pub quad: [[f32; 2]; 4],
    /// Legacy: the old LED output's switch and sACN priority, from before a
    /// lighting output carried the strip. Read once on load, to move a lit
    /// strip onto an output (see [`KovvbojStage::migrate_legacy_segments`]).
    #[serde(default, skip_serializing)]
    pub enabled: bool,
    #[serde(default = "led_priority_default", skip_serializing)]
    pub priority: u8,
    /// Runtime cache of each LED's `(u,v)` loaded from `path`, for drawing.
    #[serde(skip)]
    pub points: Vec<[f32; 2]>,
}

impl LedSurface {
    /// Read the LEDs' positions from the map at `path`, for drawing. Empty if
    /// it won't load, and says why.
    pub fn load_points(&mut self) {
        self.points = match rustjay_ledmap::LedMap::load(&self.path) {
            Ok(map) => map.leds.iter().map(|l| [l.u, l.v]).collect(),
            Err(e) => {
                log::warn!("[LED] could not load {}: {e:#}", self.path);
                Vec::new()
            }
        };
    }
}

/// Whether a normalized canvas point falls inside a placement quad.
///
/// A real point-in-polygon test rather than a bounding box: placement quads are
/// explicitly warpable, and on a steeply keystoned one the box covers a lot of
/// canvas the thing itself is nowhere near.
pub fn quad_contains(quad: &[[f32; 2]; 4], p: [f32; 2]) -> bool {
    let mut inside = false;
    let mut j = 3;
    for i in 0..4 {
        let (a, b) = (quad[i], quad[j]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Move a placement quad, clamped to stay on the canvas.
pub fn quad_translate(quad: &mut [[f32; 2]; 4], dx: f32, dy: f32) {
    let min_x = quad.iter().fold(f32::MAX, |m, c| m.min(c[0]));
    let min_y = quad.iter().fold(f32::MAX, |m, c| m.min(c[1]));
    let max_x = quad.iter().fold(f32::MIN, |m, c| m.max(c[0]));
    let max_y = quad.iter().fold(f32::MIN, |m, c| m.max(c[1]));
    // A quad already spanning the canvas has no legal room; clamp to a no-op
    // rather than letting the bounds invert.
    let dx = dx.clamp((-min_x).min(0.0), (1.0 - max_x).max(0.0));
    let dy = dy.clamp((-min_y).min(0.0), (1.0 - max_y).max(0.0));
    for c in quad.iter_mut() {
        c[0] += dx;
        c[1] += dy;
    }
}

impl LedSurface {
    pub fn contains(&self, p: [f32; 2]) -> bool {
        quad_contains(&self.quad, p)
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        quad_translate(&mut self.quad, dx, dy);
    }
}

/// Where a laser's scan field sits on the stage canvas.
///
/// Purely a placement marker: a laser generates vector paths and streams them
/// to a DAC, so nothing here enters the raster pipeline. It exists so the beam
/// can be seen against the surfaces it plays over, which is the one thing the
/// three output domains genuinely share — where they point.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaserPlacement {
    /// Placement quad on the stage canvas: `[TL, TR, BR, BL]`, normalized.
    pub quad: [[f32; 2]; 4],
    /// Draw the live path inside the quad, not just its outline.
    #[serde(default = "yes")]
    pub show_path: bool,
}

fn yes() -> bool {
    true
}

/// The uncorrected scan field, matching `rustjay_laser::geometry::FULL_FIELD`.
fn full_scan_field() -> [[f32; 2]; 4] {
    [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
}

impl Default for LaserPlacement {
    fn default() -> Self {
        Self {
            // A middling rectangle rather than the whole canvas: a laser almost
            // never covers the same area as the video, and a full-canvas default
            // reads as "already placed" when it has not been.
            quad: [[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]],
            show_path: true,
        }
    }
}

/// Map a point in a laser's -1..1 scan field onto a canvas quad.
///
/// Bilinear is right here and projective is not: this is a preview of roughly
/// where the beam lands, and the quad's corners are dragged by eye rather than
/// solved from a measurement. The projective map lives in `rustjay-laser`,
/// where it corrects the beam itself.
pub fn quad_map(quad: &[[f32; 2]; 4], x: f32, y: f32) -> [f32; 2] {
    let (u, v) = ((x + 1.0) * 0.5, (y + 1.0) * 0.5);
    let top = [
        quad[0][0] + (quad[1][0] - quad[0][0]) * u,
        quad[0][1] + (quad[1][1] - quad[0][1]) * u,
    ];
    let bottom = [
        quad[3][0] + (quad[2][0] - quad[3][0]) * u,
        quad[3][1] + (quad[2][1] - quad[3][1]) * u,
    ];
    [
        top[0] + (bottom[0] - top[0]) * v,
        top[1] + (bottom[1] - top[1]) * v,
    ]
}

impl LaserPlacement {
    pub fn contains(&self, p: [f32; 2]) -> bool {
        quad_contains(&self.quad, p)
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        quad_translate(&mut self.quad, dx, dy);
    }
}

fn led_priority_default() -> u8 {
    100
}

impl Default for LedSurface {
    fn default() -> Self {
        Self {
            path: "ledmap.json".to_string(),
            // Full canvas by default — the LED layout maps across the whole
            // output; drag the corners in to confine it to a sub-region.
            quad: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            enabled: false,
            priority: 100,
            points: Vec::new(),
        }
    }
}

/// STAGE's 3D layer, as saved: plain settings. The running scene is `crate::
/// spatial` (`spatial` feature only), so a set reads the same in every build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpatialConfig {
    /// A `.gltf` / `.glb` whose `LED_*` nodes are the fixtures; empty for none.
    pub model_path: String,
    /// What the rig samples, projected through 3D space.
    pub source: SpatialSource,
    /// With `Projectors`, only this one: a field, so older versions still load.
    pub projector: Option<String>,
    pub camera: OrbitCamera,
    /// Mark each pixel in the colour it is sending.
    pub probe_preview: bool,
    /// Each virtual projector's nudge, by its STAGE projector's name.
    pub projectors: std::collections::BTreeMap<String, ProjectorNudge>,
    /// Hold the rig still: no render, no projector capture, no DMX from it,
    /// even while its view is open or a lighting device carries it.
    pub bypass: bool,
}

impl Default for SpatialConfig {
    fn default() -> Self {
        Self {
            model_path: String::new(),
            source: SpatialSource::Master,
            projector: None,
            camera: OrbitCamera::default(),
            probe_preview: true,
            projectors: Default::default(),
            bypass: false,
        }
    }
}

/// What a 3D rig samples.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpatialSource {
    /// The finished mix.
    #[default]
    Master,
    /// Deck A (0) or B (1), before the crossfader.
    Deck(usize),
    /// One layer, by uuid.
    Layer(String),
    /// What a STAGE surface shows, by uuid: its source, cropped to it.
    Surface(String),
    /// The STAGE projectors' light, added where beams overlap.
    Projectors,
}

/// How a virtual projector is nudged from where it starts: moved in metres,
/// turned about its own up (yaw) and right (pitch) axes, its lens widened (°).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectorNudge {
    pub offset: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
}

/// The 3D view's camera, orbiting `target`: yaw about Y and pitch above the
/// ground, in radians, at `distance` metres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: [f32; 3],
}

impl Default for OrbitCamera {
    /// Where the scene's own camera starts: (5, 4, 7) looking at the origin.
    fn default() -> Self {
        Self {
            yaw: 5.0_f32.atan2(7.0),
            pitch: (4.0 / 90.0_f32.sqrt()).asin(),
            distance: 90.0_f32.sqrt(),
            target: [0.0; 3],
        }
    }
}

impl OrbitCamera {
    /// The camera's position, in Spatial Coordinates (metres, Y up).
    pub fn eye(&self) -> [f32; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        [
            self.target[0] + self.distance * cp * sy,
            self.target[1] + self.distance * sp,
            self.target[2] + self.distance * cp * cy,
        ]
    }
}

/// Where a lighting device patches the 3D rig, and how: its bars pack one
/// after another from here, each pixel in `profile`'s channels.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SpatialPatch {
    pub start_universe: u16,
    /// 1–512.
    pub start_channel: u16,
    /// A [`FixtureProfile`] id, as on a segment.
    #[serde(default = "default_rig_profile")]
    pub profile: String,
    /// Trims after gamma, as a segment's.
    #[serde(default)]
    pub color: SegmentColor,
}

fn default_rig_profile() -> String {
    "rgb".to_string()
}

/// The stage holds all surfaces, projector configs, and headless output configs.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KovvbojStage {
    pub surfaces: Vec<KovvbojSurface>,
    /// Stage canvas size in pixels (logical design resolution).
    pub canvas_size: [u32; 2],
    /// Projector output windows.
    pub projectors: Vec<KovvbojProjector>,
    /// Headless (offscreen) outputs.
    pub headless_outputs: Vec<KovvbojHeadlessConfig>,
    /// Pixel-mapped DMX lighting outputs (sACN / Art-Net).
    #[serde(default)]
    pub lighting_outputs: Vec<LightingOutput>,
    /// Optional placeable freeform-LED surface (CV-mapped strip → sACN).
    #[serde(default)]
    pub led_surface: Option<LedSurface>,
    /// Where the laser's scan field sits on the canvas, when it is placed.
    #[serde(default)]
    pub laser_placement: Option<LaserPlacement>,
    /// Corner-pin over the laser's scan field, in scan-field units (-1..1),
    /// TL/TR/BR/BL. Owned here rather than on the deck because this is what
    /// gets saved: a deck is rebuilt from a shader file every session, and a
    /// hard-won calibration must outlive it.
    #[serde(default = "full_scan_field")]
    pub laser_field: [[f32; 2]; 4],
    /// Fixture profile library. Built-in profiles are injected on load if missing.
    #[serde(default)]
    pub fixture_profiles: Vec<FixtureProfile>,
    /// STAGE's 3D layer: a glTF rig of LED fixtures, what it samples, the view
    /// and the DMX output. Saved whether or not this build can run it.
    #[serde(default)]
    pub spatial: SpatialConfig,
    /// Index of the currently selected surface in the UI (not serialized).
    #[serde(skip)]
    pub selected_surface_index: usize,
    /// Cached channel/deck source options for the Geometry tab source selector.
    /// Updated when the mixer lock is successfully acquired; used as fallback
    /// when the mixer is contended during render.
    #[serde(skip)]
    pub cached_source_options: Vec<(String, SurfaceSource)>,
    /// Per-headless-output warp and crop state, the single-surface pipeline
    /// projectors used before [`KovvbojSurfacesStage`]. A headless output ran an `IdentityStage` and got no
    /// geometry published to it, so a surface assigned to one was stored,
    /// saved, and then ignored — the output emitted the raw master.
    #[cfg(feature = "projection")]
    #[serde(skip)]
    pub headless_warp_syncs: Vec<std::sync::Arc<std::sync::Mutex<WarpSync>>>,
    #[cfg(feature = "projection")]
    #[serde(skip)]
    pub headless_source_syncs: Vec<std::sync::Arc<std::sync::Mutex<SourceSync>>>,
    /// Shared dome state, read by [`KovvbojDomeStage`]. Injected by the plugin.
    #[cfg(feature = "projection")]
    #[serde(skip)]
    pub dome_sync: Option<std::sync::Arc<std::sync::Mutex<DomeSync>>>,
    /// Shared edge-blend state, read by [`KovvbojEdgeBlendStage`]. Injected by the plugin.
    #[cfg(feature = "projection")]
    #[serde(skip)]
    pub edge_blend_sync: Option<std::sync::Arc<std::sync::Mutex<EdgeBlendSync>>>,
    /// Per-projector surface layers, read by each projector's
    /// [`KovvbojSurfacesStage`] and rebuilt by `prepare` every frame. Injected by
    /// the plugin; grown/shrunk with projectors.
    #[cfg(feature = "projection")]
    #[serde(skip)]
    pub source_syncs: Vec<std::sync::Arc<std::sync::Mutex<SourceSync>>>,
    /// Per-projector output rotation. Each projector's [`RotationStage`] reads
    /// the rotation value from here. Grown/shrunk with projectors.
    #[cfg(feature = "projection")]
    #[serde(skip)]
    pub rotation_syncs: Vec<std::sync::Arc<std::sync::Mutex<rustjay_projection::RotationSync>>>,
}

impl KovvbojStage {
    pub fn new() -> Self {
        Self {
            surfaces: Vec::new(),
            canvas_size: [1920, 1080],
            projectors: Vec::new(),
            headless_outputs: Vec::new(),
            lighting_outputs: Vec::new(),
            led_surface: None,
            laser_placement: None,
            laser_field: full_scan_field(),
            fixture_profiles: builtin_fixture_profiles(),
            spatial: SpatialConfig::default(),
            selected_surface_index: 0,
            cached_source_options: Vec::new(),
            #[cfg(feature = "projection")]
            #[cfg(feature = "projection")]
            headless_warp_syncs: Vec::new(),
            #[cfg(feature = "projection")]
            headless_source_syncs: Vec::new(),
            #[cfg(feature = "projection")]
            dome_sync: None,
            #[cfg(feature = "projection")]
            edge_blend_sync: None,
            #[cfg(feature = "projection")]
            source_syncs: Vec::new(),
            #[cfg(feature = "projection")]
            rotation_syncs: Vec::new(),
        }
    }

    /// Remove a surface and repoint every output that referenced one.
    ///
    /// `surface_index` is positional, so a bare `Vec::remove` silently slides
    /// every output below the deleted surface onto its neighbour — a projector
    /// changing content mid-show because someone tidied the list. Outputs that
    /// pointed at the deleted surface are detached rather than guessed at.
    pub fn remove_surface(&mut self, idx: usize) {
        if idx >= self.surfaces.len() {
            return;
        }
        self.surfaces.remove(idx);

        let remap = |slot: &mut Option<usize>| match *slot {
            Some(i) if i == idx => *slot = None,
            Some(i) if i > idx => *slot = Some(i - 1),
            _ => {}
        };
        for proj in &mut self.projectors {
            proj.surfaces.retain(|&i| i != idx);
            for i in &mut proj.surfaces {
                if *i > idx {
                    *i -= 1;
                }
            }
        }
        for hl in &mut self.headless_outputs {
            remap(&mut hl.surface_index);
        }

        if self.selected_surface_index >= self.surfaces.len() {
            self.selected_surface_index = self.surfaces.len().saturating_sub(1);
        }
    }

    /// The lowest `n` for which `"<prefix> n"` is unused.
    ///
    /// Numbering off `surfaces.len()` collided: delete "Surface 2" from three
    /// surfaces and the next add is named "Surface 3" alongside the existing one.
    pub fn next_surface_number(&self, prefix: &str) -> usize {
        (1..)
            .find(|n| {
                let candidate = format!("{prefix} {n}");
                !self.surfaces.iter().any(|s| s.name == candidate)
            })
            .expect("1.. is unbounded")
    }

    pub fn with_default_surface() -> Self {
        let mut stage = Self::new();
        stage
            .surfaces
            .push(KovvbojSurface::full_frame("Main", "main"));
        // One default projector
        stage.projectors.push(KovvbojProjector::default());
        stage.selected_surface_index = 0;
        stage.cached_source_options = Vec::new();
        stage.fixture_profiles = builtin_fixture_profiles();
        stage
    }

    /// Ensure the built-in fixture profiles are present in the library. Call after
    /// loading a scene so custom profiles are preserved and built-ins are restored.
    pub fn ensure_builtin_fixture_profiles(&mut self) {
        let builtins = builtin_fixture_profiles();
        for builtin in builtins {
            if !self.fixture_profiles.iter().any(|p| p.id == builtin.id) {
                self.fixture_profiles.push(builtin);
            }
        }
    }

    /// Migrate pre-M3 single-segment lighting outputs into the multi-segment
    /// `segments` table. Idempotent.
    pub fn migrate_legacy_segments(&mut self) {
        // A strip that was on keeps going out, now from an output of its own
        // that sends what the old LED output did: sACN multicast.
        if let Some(led) = self.led_surface.as_mut()
            && std::mem::take(&mut led.enabled)
            && !self.lighting_outputs.iter().any(|o| o.led_map)
        {
            self.lighting_outputs.push(LightingOutput {
                name: "LED".to_string(),
                enabled: true,
                output_type: OutputType::Sacn,
                transport: LightingTransport {
                    priority: led.priority,
                    ..LightingTransport::default()
                },
                segments: Vec::new(),
                led_map: true,
                ..LightingOutput::default()
            });
        }
        for output in &mut self.lighting_outputs {
            output.migrate_legacy_segment();
        }
    }

    /// Push dome config into the shared [`DomeSync`] so the projector's
    /// [`KovvbojDomeStage`] picks it up on the next frame.
    #[cfg(feature = "projection")]
    pub fn publish_dome(
        &self,
        enabled: bool,
        config: rustjay_projection::DomemasterConfig,
        rotation: [f32; 3],
    ) {
        if let Some(sync) = &self.dome_sync
            && let Ok(mut g) = sync.lock()
        {
            g.enabled = enabled;
            g.config = config;
            g.content_rotation = rotation;
            g.version = g.version.wrapping_add(1);
        }
    }

    /// Push edge-blend config into the shared [`EdgeBlendSync`] so the projector's
    /// [`KovvbojEdgeBlendStage`] picks it up on the next frame.
    #[cfg(feature = "projection")]
    pub fn publish_edge_blend(&self, config: rustjay_projection::EdgeBlendConfig) {
        if let Some(sync) = &self.edge_blend_sync
            && let Ok(mut g) = sync.lock()
        {
            g.config = config;
            g.version = g.version.wrapping_add(1);
        }
    }

    /// The surfaces a projector draws, in order. Indices that no longer
    /// resolve are skipped; a projector left with none draws the first surface,
    /// and a stage with no surfaces yields none (the projector shows the master).
    pub fn surfaces_for(&self, proj: &KovvbojProjector) -> Vec<&KovvbojSurface> {
        let assigned: Vec<_> = proj
            .surfaces
            .iter()
            .filter_map(|&i| self.surfaces.get(i))
            .collect();
        if assigned.is_empty() {
            self.surfaces.first().into_iter().collect()
        } else {
            assigned
        }
    }

    /// Push each headless output's surface warp into its [`WarpSync`] so its
    /// [`KovvbojWarpStage`] picks it up on the next frame. Bumps the version so
    /// the stage only re-applies on an actual edit. Call after the GUI mutates a
    /// surface's warp. Projectors don't need this: `prepare` rebuilds their
    /// surface layers every frame.
    #[cfg(feature = "projection")]
    pub fn publish_warp(&self) {
        // Headless outputs carry a `surface_index` too, and until now nothing
        // read it: they rendered the master untouched however the surface was
        // warped.
        for (i, hl) in self.headless_outputs.iter().enumerate() {
            let Some(sync) = self.headless_warp_syncs.get(i) else {
                continue;
            };
            let mode = self.warp_for(hl.surface_index);
            if let Ok(mut g) = sync.lock() {
                g.mode = mode;
                g.version = g.version.wrapping_add(1);
            }
        }
    }

    /// The warp an output should show: its assigned surface, else the first
    /// surface, else identity.
    ///
    /// The identity fallback is the point. Leaving the sync untouched when no
    /// surface resolves kept a deleted surface's corner-pin live on the
    /// projector for the rest of the session — the geometry outlived the thing
    /// that owned it, and no edit could reach it any more.
    #[cfg(feature = "projection")]
    fn warp_for(&self, surface_index: Option<usize>) -> rustjay_projection::WarpMode {
        surface_index
            .and_then(|idx| self.surfaces.get(idx))
            .or_else(|| self.surfaces.first())
            .map(|s| s.warp.clone())
            .unwrap_or_else(rustjay_projection::WarpMode::identity)
    }
}

/// A projector showed one optional surface before it could show several; a
/// set saved then carries `null` or a single index, which read as a list.
fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<usize>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(Option<usize>),
        Many(Vec<usize>),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(one) => one.into_iter().collect(),
        OneOrMany::Many(many) => many,
    })
}

/// Configuration for one projector output window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KovvbojProjector {
    pub name: String,
    pub enabled: bool,
    pub width: u32,
    pub height: u32,
    /// `None` = windowed; `Some(index)` = fullscreen on monitor N.
    pub fullscreen_monitor: Option<usize>,
    /// Surfaces this projector draws, by index, later ones on top. Empty draws
    /// the first surface. Reads the single `surface_index` of older sets.
    #[serde(default, alias = "surface_index", deserialize_with = "one_or_many")]
    pub surfaces: Vec<usize>,
    /// Runtime window ID for live management (not persisted).
    #[serde(skip)]
    pub window_id: Option<winit::window::WindowId>,
    /// Output rotation for physically mounted projectors.
    #[serde(default)]
    pub rotation: OutputRotation,
    /// How this output delivers frames.
    #[serde(default)]
    pub output_type: OutputType,
    /// Whether a `Recording` output is actually rolling. Deliberately not
    /// persisted: reloading a set restores where the pixels go, it does not
    /// press record. NDI and Syphon resume on load because publishing a name
    /// is free and idempotent; a recording creates a file and fills a disk.
    #[serde(skip)]
    pub recording: bool,
    /// Which `v4l2loopback` node an `OutputType::V4l2` output writes to.
    /// Empty = the default in `v4l2_device_path`. Kept on every platform, not
    /// behind `cfg(linux)`, so a set saved on Linux round-trips through macOS
    /// and Windows with the path intact.
    #[serde(default)]
    pub v4l2_device: String,
    /// Use the global warp/dome/edge-blend syncs, or per-projector overrides.
    pub use_global_warp: bool,
    pub use_global_dome: bool,
    pub use_global_edge_blend: bool,
    /// Per-projector overrides (only used when `use_global_*` is false).
    #[cfg(feature = "projection")]
    #[serde(default)]
    pub warp_mode: Option<rustjay_projection::WarpMode>,
    #[cfg(not(feature = "projection"))]
    #[serde(skip)]
    pub warp_mode: Option<()>,
    pub dome_enabled: Option<bool>,
    #[cfg(feature = "projection")]
    #[serde(default)]
    pub edge_blend_config: Option<rustjay_projection::EdgeBlendConfig>,
    #[cfg(not(feature = "projection"))]
    #[serde(skip)]
    pub edge_blend_config: Option<()>,
}

impl Default for KovvbojProjector {
    fn default() -> Self {
        Self {
            name: "Projector".to_string(),
            // Projectors default to enabled because a typical venue has at
            // least one output window that should appear at startup.
            enabled: true,
            width: 1920,
            height: 1080,
            fullscreen_monitor: None,
            surfaces: vec![0],
            window_id: None,
            rotation: OutputRotation::default(),
            output_type: OutputType::Display,
            recording: false,
            v4l2_device: String::new(),
            use_global_warp: true,
            use_global_dome: true,
            use_global_edge_blend: true,
            #[cfg(feature = "projection")]
            warp_mode: None,
            #[cfg(not(feature = "projection"))]
            warp_mode: None,
            dome_enabled: None,
            #[cfg(feature = "projection")]
            edge_blend_config: None,
            #[cfg(not(feature = "projection"))]
            edge_blend_config: None,
        }
    }
}

/// Output rotation for physically mounted projectors.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum OutputRotation {
    /// No rotation (default).
    #[default]
    Deg0,
    /// 90° clockwise.
    Deg90,
    /// 180°.
    Deg180,
    /// 270° clockwise.
    Deg270,
}

impl OutputRotation {
    /// All rotation variants for UI dropdowns.
    pub const ALL: [OutputRotation; 4] = [
        OutputRotation::Deg0,
        OutputRotation::Deg90,
        OutputRotation::Deg180,
        OutputRotation::Deg270,
    ];

    /// GPU-side index (0–3) for the shader uniform.
    pub fn index(&self) -> u32 {
        match self {
            OutputRotation::Deg0 => 0,
            OutputRotation::Deg90 => 1,
            OutputRotation::Deg180 => 2,
            OutputRotation::Deg270 => 3,
        }
    }

    /// Human-readable label for UI display.
    pub fn label(&self) -> &'static str {
        match self {
            OutputRotation::Deg0 => "0°",
            OutputRotation::Deg90 => "90°",
            OutputRotation::Deg180 => "180°",
            OutputRotation::Deg270 => "270°",
        }
    }
}

/// How a projector or headless output delivers its rendered frames.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum OutputType {
    /// Render to a display window (default).
    #[default]
    Display,
    /// Send frames over NDI (requires `ndi` feature).
    Ndi,
    /// Record to disk (requires recording backend).
    Recording,
    /// Stream pixel-mapped colour as DMX over sACN (E1.31). Cross-platform.
    Sacn,
    /// Stream pixel-mapped colour as DMX over Art-Net. Cross-platform.
    ArtNet,
    /// Publish frames via Syphon (macOS only).
    #[cfg(target_os = "macos")]
    Syphon,
    /// Publish frames via Spout (Windows only).
    #[cfg(target_os = "windows")]
    Spout,
    /// Publish frames to a V4L2 loopback device (Linux only).
    #[cfg(target_os = "linux")]
    V4l2,
}

impl OutputType {
    pub fn label(&self) -> &'static str {
        match self {
            OutputType::Display => "Display",
            OutputType::Ndi => "NDI",
            OutputType::Recording => "Recording",
            OutputType::Sacn => "sACN",
            OutputType::ArtNet => "Art-Net",
            #[cfg(target_os = "macos")]
            OutputType::Syphon => "Syphon",
            #[cfg(target_os = "windows")]
            OutputType::Spout => "Spout",
            #[cfg(target_os = "linux")]
            OutputType::V4l2 => "V4L2",
        }
    }
}

/// Resolve which `v4l2loopback` node an output writes to.
///
/// The devices themselves are created out-of-band (`modprobe v4l2loopback`),
/// so all this does is honour an explicit path and otherwise hand back a
/// default that does not collide with the other outputs.
pub fn v4l2_device_path(configured: &str, default_index: usize) -> String {
    match configured.trim() {
        "" => format!("/dev/video{default_index}"),
        path => path.to_string(),
    }
}

/// Configuration for a headless (offscreen) output.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KovvbojHeadlessConfig {
    pub name: String,
    pub enabled: bool,
    pub width: u32,
    pub height: u32,
    /// Which surface this output displays (`None` = first surface).
    pub surface_index: Option<usize>,
    /// How this output delivers frames.
    #[serde(default)]
    pub output_type: OutputType,
    /// Whether a `Recording` output is actually rolling. Deliberately not
    /// persisted: reloading a set restores where the pixels go, it does not
    /// press record. NDI and Syphon resume on load because publishing a name
    /// is free and idempotent; a recording creates a file and fills a disk.
    #[serde(skip)]
    pub recording: bool,
    /// Whether a `Recording` output takes in the audio window's input too.
    #[serde(default)]
    pub record_audio: bool,
    /// Which `v4l2loopback` node an `OutputType::V4l2` output writes to.
    /// Empty = the default in `v4l2_device_path`. Kept on every platform, not
    /// behind `cfg(linux)`, so a set saved on Linux round-trips through macOS
    /// and Windows with the path intact.
    #[serde(default)]
    pub v4l2_device: String,
    /// Whether this headless output has already been pushed to the
    /// projection subsystem. Not serialized — reset on app restart.
    #[serde(skip)]
    pub pushed: bool,
}

impl Default for KovvbojHeadlessConfig {
    fn default() -> Self {
        Self {
            name: "Headless".to_string(),
            // Headless outputs default to disabled because they consume GPU
            // memory and CPU readback bandwidth; they are opt-in per use-case.
            enabled: false,
            width: 1920,
            height: 1080,
            surface_index: None,
            output_type: OutputType::Display,
            recording: false,
            record_audio: false,
            v4l2_device: String::new(),
            pushed: false,
        }
    }
}

/// A pixel-mapped DMX lighting output (sACN / Art-Net).
///
/// The master composite is sampled into one or more segments, each mapped to its
/// own DMX start address, and streamed over the network.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightingOutput {
    pub name: String,
    pub enabled: bool,
    /// Wire protocol: [`OutputType::Sacn`] or [`OutputType::ArtNet`].
    #[serde(default)]
    pub output_type: OutputType,
    /// Network / transport settings.
    #[serde(default)]
    pub transport: LightingTransport,
    /// Output-level gamma encode: sRGB display value → linear LED intensity.
    #[serde(default = "default_gamma")]
    pub gamma: f32,
    /// Per-output segment patch table.
    #[serde(default)]
    pub segments: Vec<LightingSegment>,
    /// Deprecated single segment, kept for backward-compatible scene loading.
    /// Use [`LightingOutput::segments`] instead.
    #[serde(default, rename = "segment")]
    pub legacy_segment: Option<LightingSegment>,
    /// The 3D rig, when this device sends it: merged with the segments into
    /// one stream, so they can share universes.
    #[serde(default)]
    pub spatial: Option<SpatialPatch>,
    /// Whether this device sends the LED surface, at its map's own addresses.
    #[serde(default)]
    pub led_map: bool,
    /// Runtime sampler id for this output. Not serialized; rebuilt by reconcile.
    #[cfg(feature = "projection")]
    #[serde(skip)]
    pub sampler_id: Option<rustjay_projection::SamplerId>,
}

impl LightingOutput {
    /// Migrate the pre-M3 single `segment` field into `segments` if needed.
    pub fn migrate_legacy_segment(&mut self) {
        if self.segments.is_empty()
            && let Some(seg) = self.legacy_segment.take()
        {
            self.segments.push(seg);
        }
        // A device carrying the rig or the LED map may have no segments.
        if self.segments.is_empty() && self.spatial.is_none() && !self.led_map {
            self.segments.push(LightingSegment::default());
        }
    }
}

impl Default for LightingOutput {
    fn default() -> Self {
        Self {
            name: "Lighting".to_string(),
            enabled: false,
            output_type: OutputType::Sacn,
            transport: LightingTransport::default(),
            gamma: default_gamma(),
            segments: vec![LightingSegment::default()],
            legacy_segment: None,
            spatial: None,
            led_map: false,
            #[cfg(feature = "projection")]
            sampler_id: None,
        }
    }
}

fn default_gamma() -> f32 {
    2.2
}

/// Network/transport settings for a [`LightingOutput`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightingTransport {
    /// sACN priority (0–200; ignored by Art-Net).
    pub priority: u8,
    /// Output refresh rate in Hz (DMX practical ceiling ≈ 44).
    pub fps: f32,
    /// Unicast destination IPv4; empty = protocol default (sACN multicast /
    /// Art-Net broadcast).
    pub dest_ip: String,
}

impl Default for LightingTransport {
    fn default() -> Self {
        Self {
            priority: 100,
            fps: 44.0,
            dest_ip: String::new(),
        }
    }
}

/// Sampling quality for a [`LightingSegment`].
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum SampleMode {
    /// Nearest-pixel sample (fast, may alias).
    #[default]
    Point,
    // /// Area-average downsample (deferred to M5).
    // Box,
}

impl SampleMode {
    pub fn label(&self) -> &'static str {
        match self {
            SampleMode::Point => "Point",
        }
    }
}

/// Re-export scan-order types from `rustjay_lighting` so kovvboj's scene format and
/// the lighting crate share one source of truth.
pub use rustjay_lighting::{Axis, Corner, ScanOrder};

/// One sampling + patch segment: a fixture grid sampled from the master and
/// patched to a DMX start address.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightingSegment {
    /// Display name for this segment.
    #[serde(default = "default_segment_name")]
    pub name: String,
    /// Whether this segment contributes to the output.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Surface to pull pixel data from (by `KovvbojSurface::uuid`). When set, the
    /// sampled region follows that surface's `uv_crop_rect` and `region` is
    /// ignored. `None` = sample the master composite using `region` directly.
    #[serde(default)]
    pub source_surface: Option<String>,
    /// Normalized source region `[u0, v0, u1, v1]` to sample from the master.
    /// Used only when `source_surface` is `None`.
    #[serde(default = "full_region")]
    pub region: [f32; 4],
    /// Fixture grid `[cols, rows]`; total fixtures = `cols * rows`.
    pub grid: [u16; 2],
    /// How to walk the fixture grid into on-wire order.
    #[serde(default)]
    pub scan: ScanOrder,
    /// Sampling mode (point/box). Box is deferred to M5.
    #[serde(default)]
    pub sample_mode: SampleMode,
    /// Fixture profile id. Built-in ids: `"rgb"`, `"grb"`, `"bgr"`, `"rgbw"`,
    /// `"rgb_dimmer"`, `"dim_rgb"`. The profile determines the channel layout /
    /// footprint.
    #[serde(default = "default_profile_id")]
    pub profile: String,
    /// Deprecated; kept for backward-compatible scene loading. Footprint is now
    /// derived from the referenced [`FixtureProfile`].
    #[serde(default)]
    pub footprint: u8,
    /// DMX start universe. Art-Net allows 0–32767; sACN starts at 1.
    pub start_universe: u16,
    /// 1-based DMX start channel within the start universe.
    pub start_channel: u16,
    /// Per-segment colour adjustments applied after output gamma.
    #[serde(default)]
    pub color: SegmentColor,
}

impl Default for LightingSegment {
    fn default() -> Self {
        Self {
            name: default_segment_name(),
            enabled: true,
            source_surface: None,
            region: full_region(),
            grid: [18, 1],
            scan: ScanOrder::default(),
            sample_mode: SampleMode::default(),
            profile: default_profile_id(),
            footprint: 3,
            start_universe: 1,
            start_channel: 1,
            color: SegmentColor::default(),
        }
    }
}

fn default_segment_name() -> String {
    "Segment".to_string()
}

fn default_true() -> bool {
    true
}

fn full_region() -> [f32; 4] {
    [0.0, 0.0, 1.0, 1.0]
}

fn default_profile_id() -> String {
    "rgb".to_string()
}

/// Patch spans for the selected wire protocol. The shared lighting helper is
/// sACN-oriented and clamps universe 0 to 1; Art-Net's PortAddress includes 0.
pub fn lighting_segment_spans(
    output_type: &OutputType,
    owner: impl Into<String>,
    detail: impl Into<String>,
    start_universe: u16,
    start_channel: u16,
    footprint: usize,
    fixture_count: usize,
) -> Vec<rustjay_lighting::PatchSpan> {
    let artnet_zero = *output_type == OutputType::ArtNet && start_universe == 0;
    let mut spans = rustjay_lighting::segment_spans(
        owner,
        detail,
        start_universe.max(1),
        start_channel,
        footprint,
        fixture_count,
    );
    if artnet_zero {
        for span in &mut spans {
            span.universe = span.universe.wrapping_sub(1);
        }
    }
    spans
}

/// The channels a lighting device's enabled segments take.
pub fn device_segment_spans(
    output: &LightingOutput,
    profiles: &[FixtureProfile],
) -> Vec<rustjay_lighting::PatchSpan> {
    output
        .segments
        .iter()
        .filter(|s| s.enabled)
        .flat_map(|seg| {
            let profile = profiles.iter().find(|p| p.id == seg.profile);
            lighting_segment_spans(
                &output.output_type,
                output.name.clone(),
                seg.name.clone(),
                seg.start_universe,
                seg.start_channel,
                profile.map(|p| p.channels.len()).unwrap_or(3),
                seg.grid[0] as usize * seg.grid[1] as usize,
            )
        })
        .collect()
}

/// The channels an LED map's LEDs take, at their own addresses. Neighbours on
/// consecutive channels join into one span, so a strip is a span a universe.
pub fn led_map_spans(
    map: &rustjay_ledmap::LedMap,
    owner: &str,
) -> Vec<rustjay_lighting::PatchSpan> {
    let mut spans: Vec<rustjay_lighting::PatchSpan> = Vec::new();
    for led in &map.leds {
        // The sampler writes only these letters, and nothing past ch 512.
        let count = led
            .order
            .chars()
            .filter(|c| "RGBW".contains(c.to_ascii_uppercase()))
            .count();
        let start = led.channel.max(1);
        if count == 0 || start > 512 {
            continue;
        }
        let end = (start as usize + count - 1).min(512) as u16;
        match spans.last_mut() {
            Some(last) if last.universe == led.universe && last.end + 1 == start => last.end = end,
            _ => spans.push(rustjay_lighting::PatchSpan {
                owner: owner.to_string(),
                detail: "LED map".to_string(),
                universe: led.universe,
                start,
                end,
            }),
        }
    }
    spans
}

/// Write `src`'s channels in `spans` over `frame`, a lighting device's, so
/// the device's own channels stay as they are.
pub fn overlay(
    frame: &mut rustjay_lighting::DmxFrame,
    src: &rustjay_lighting::DmxFrame,
    spans: &[rustjay_lighting::PatchSpan],
) {
    for span in spans {
        let Some(data) = src.get(span.universe) else {
            continue;
        };
        let channels = span.start as usize - 1..span.end as usize;
        frame.universe_mut(span.universe)[channels.clone()].copy_from_slice(&data[channels]);
    }
}

/// Where a lighting device sends, as far as two devices can collide: its
/// protocol, and its unicast address (blank, or anything that is not an
/// address, sends to the protocol's broadcast or multicast).
pub fn lighting_destination(output: &LightingOutput) -> (OutputType, String) {
    let ip = output.transport.dest_ip.trim();
    let ip = if ip.parse::<std::net::Ipv4Addr>().is_ok() {
        ip
    } else {
        ""
    };
    (output.output_type.clone(), ip.to_string())
}

/// Patch problems across the lighting devices, worded for the OUTPUT tab.
/// `devices` are (name, destination, patched spans). Inside a device, two
/// things on one channel. Between devices sending to the same destination,
/// any shared universe: each sends the whole universe, so they flicker.
// ponytail: a broadcast and a unicast to a node on the same network collide
// too, and so may Art-Net and sACN on one node; add when that bites.
pub fn patch_warnings(
    devices: &[(
        String,
        (OutputType, String),
        Vec<rustjay_lighting::PatchSpan>,
    )],
) -> Vec<String> {
    let mut warnings = Vec::new();
    for (name, _, spans) in devices {
        for o in rustjay_lighting::find_overlaps(spans) {
            warnings.push(format!(
                "{name}: U{} ch{}–{} is patched to both {} and {}",
                o.universe, o.start, o.end, o.a.detail, o.b.detail
            ));
        }
    }
    for (i, (a, to, a_spans)) in devices.iter().enumerate() {
        for (b, _, b_spans) in devices[i + 1..].iter().filter(|(_, other, _)| other == to) {
            let shared: std::collections::BTreeSet<u16> = a_spans
                .iter()
                .map(|s| s.universe)
                .filter(|u| b_spans.iter().any(|s| s.universe == *u))
                .collect();
            for u in shared {
                warnings.push(format!(
                    "U{u}: {a} and {b} both send it to the same place, so it will flicker"
                ));
            }
        }
    }
    warnings
}

/// Re-export lighting vocabulary that is serde-compatible and shared with
/// [`rustjay_lighting`]. Keeping one source of truth for fixture/channel types.
pub use rustjay_lighting::{ChannelRole, FixtureProfile, SegmentColor, WhiteMode};

/// Built-in fixture profiles shipped with kovvboj.
pub fn builtin_fixture_profiles() -> Vec<FixtureProfile> {
    rustjay_lighting::builtin_profiles()
}

/// Live warp state shared between the GUI (writer) and the projector's
/// [`KovvbojWarpStage`] (reader). `version` is bumped on each edit so the reader
/// re-applies only on change, not every frame.
#[cfg(feature = "projection")]
#[derive(Debug, Clone)]
pub struct WarpSync {
    pub mode: rustjay_projection::WarpMode,
    pub version: u64,
}

#[cfg(feature = "projection")]
impl Default for WarpSync {
    fn default() -> Self {
        Self {
            mode: rustjay_projection::WarpMode::identity(),
            version: 0,
        }
    }
}

/// Per-projector source texture override. The projector's [`KovvbojSourceStage`]
/// reads this to determine which texture to sample.
#[cfg(feature = "projection")]
#[derive(Debug, Clone)]
pub struct SourceSync {
    /// `None` = use the default input (master mix).
    /// `Some(view)` = sample from this texture view instead.
    pub override_view: Option<std::sync::Arc<wgpu::TextureView>>,
    /// A key representing the current source (e.g. "master", "channel:<uuid>").
    /// Used to detect source changes without bumping version every frame.
    pub source_key: Option<String>,
    /// Generation of the source texture the cached `override_view` was built from.
    /// A channel/deck output ping-pongs between two physical buffers as its FX
    /// chain parity changes, so the view must be rebuilt when this changes —
    /// otherwise the surface samples a stale buffer (FX appear/disappear).
    pub output_generation: Option<u64>,
    pub version: u64,
    /// UV scale for sampling a sub-rect of the source texture.
    /// Default `[1.0, 1.0]` = full texture.
    pub uv_scale: [f32; 2],
    /// UV offset for sampling a sub-rect of the source texture.
    /// Default `[0.0, 0.0]` = full texture.
    pub uv_offset: [f32; 2],
    /// UV crop rectangle `[min_u, min_v, max_u, max_v]` applied after scale/offset.
    /// Default `[0.0, 0.0, 1.0, 1.0]` = no crop.
    pub uv_crop: [f32; 4],
    /// Projectors only: every surface the projector draws, in order, read by
    /// [`KovvbojSurfacesStage`]. Headless outputs use the single-source fields
    /// above. `version` is bumped when this changes.
    pub layers: Vec<SurfaceLayer>,
}

#[cfg(feature = "projection")]
impl Default for SourceSync {
    fn default() -> Self {
        Self {
            override_view: None,
            source_key: None,
            output_generation: None,
            version: 0,
            uv_scale: [1.0, 1.0],
            uv_offset: [0.0, 0.0],
            uv_crop: [0.0, 0.0, 1.0, 1.0],
            layers: Vec::new(),
        }
    }
}

/// A [`rustjay_projection::WarpStage`] kept in step with a live-edited
/// [`rustjay_projection::WarpMode`]: a corner-pin drag or a same-size mesh edit
/// updates buffers in place; a mode switch or a mesh resize rebuilds.
#[cfg(feature = "projection")]
pub struct LiveWarp {
    pub inner: rustjay_projection::WarpStage,
    format: wgpu::TextureFormat,
    inner_is_corner_pin: bool,
    last_mesh_cols: u32,
    last_mesh_rows: u32,
}

#[cfg(feature = "projection")]
impl LiveWarp {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        mode: &rustjay_projection::WarpMode,
    ) -> Self {
        let (last_mesh_cols, last_mesh_rows) = match mode {
            rustjay_projection::WarpMode::Mesh(mesh) => (mesh.cols, mesh.rows),
            _ => (0, 0),
        };
        Self {
            inner: rustjay_projection::WarpStage::from_mode(device, format, mode),
            format,
            inner_is_corner_pin: matches!(mode, rustjay_projection::WarpMode::CornerPin { .. }),
            last_mesh_cols,
            last_mesh_rows,
        }
    }

    pub fn apply(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mode: &rustjay_projection::WarpMode,
    ) {
        match mode {
            // Same mode family → cheap homography update (no rebuild on drag).
            rustjay_projection::WarpMode::CornerPin { corners } if self.inner_is_corner_pin => {
                let src = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
                let h = rustjay_projection::compute_forward_homography(&src, corners);
                self.inner.set_homography(queue, &h);
            }
            // Same mesh dimensions → cheap vertex buffer update (no rebuild on drag).
            rustjay_projection::WarpMode::Mesh(mesh)
                if !self.inner_is_corner_pin
                    && mesh.cols == self.last_mesh_cols
                    && mesh.rows == self.last_mesh_rows =>
            {
                self.inner.set_mesh(queue, mesh);
            }
            // Mode switch or mesh dimension change → rebuild the warp stage.
            _ => *self = Self::new(device, self.format, mode),
        }
    }
}

/// A projector stage that warps the incoming composite using the live
/// [`WarpSync`] state. Corner-pin edits update the homography in place (cheap);
/// a mode switch or mesh edit rebuilds the inner [`rustjay_projection::WarpStage`].
#[cfg(feature = "projection")]
pub struct KovvbojWarpStage {
    warp: LiveWarp,
    sync: std::sync::Arc<std::sync::Mutex<WarpSync>>,
    last_version: u64,
}

#[cfg(feature = "projection")]
impl KovvbojWarpStage {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sync: std::sync::Arc<std::sync::Mutex<WarpSync>>,
    ) -> Self {
        let (mode, version) = {
            let g = sync.lock().unwrap_or_else(|e| e.into_inner());
            (g.mode.clone(), g.version)
        };
        Self {
            warp: LiveWarp::new(device, format, &mode),
            sync,
            last_version: version,
        }
    }
}

#[cfg(feature = "projection")]
impl rustjay_projection::ProjectionStage for KovvbojWarpStage {
    fn label(&self) -> &str {
        "kovvboj-warp"
    }

    /// An identity corner-pin or mesh changes nothing, so the pass is skipped
    /// and the engine feeds the previous stage's output straight through —
    /// a full-resolution draw saved per output per frame, which is every
    /// output that has not been warped. The source stage stays active, so
    /// something still copies the input to the surface. A version bump while
    /// inactive is picked up by the next `render`, which compares versions.
    fn is_active(&self) -> bool {
        !self
            .sync
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mode
            .is_identity()
    }

    fn render(
        &mut self,
        ctx: &mut rustjay_core::RenderCtx<'_>,
        input: &wgpu::TextureView,
        input_texture: Option<&wgpu::Texture>,
        output: &wgpu::TextureView,
        output_size: [u32; 2],
    ) {
        let (mode, version) = {
            let g = self.sync.lock().unwrap_or_else(|e| e.into_inner());
            (g.mode.clone(), g.version)
        };
        if version != self.last_version {
            self.last_version = version;
            self.warp.apply(ctx.device, ctx.queue, &mode);
        }
        self.warp
            .inner
            .render(ctx, input, input_texture, output, output_size);
    }

    fn on_input_changed(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        self.warp.inner.on_input_changed(device, size);
    }
}

/// One surface a projector draws: which texture, which part of it, and where
/// it lands in the projector's frame.
#[cfg(feature = "projection")]
#[derive(Debug, Clone)]
pub struct SurfaceLayer {
    /// `None` = the stage's input (master mix).
    pub view: Option<std::sync::Arc<wgpu::TextureView>>,
    /// See [`SourceSync::source_key`].
    pub source_key: Option<String>,
    /// See [`SourceSync::output_generation`].
    pub output_generation: Option<u64>,
    pub uv_crop: [f32; 4],
    pub warp: rustjay_projection::WarpMode,
}

#[cfg(feature = "projection")]
impl Default for SurfaceLayer {
    fn default() -> Self {
        Self {
            view: None,
            source_key: None,
            output_generation: None,
            uv_crop: [0.0, 0.0, 1.0, 1.0],
            warp: rustjay_projection::WarpMode::identity(),
        }
    }
}

#[cfg(feature = "projection")]
impl PartialEq for SurfaceLayer {
    /// Views compare by identity: a rebuilt view is a change even when it
    /// points at the same texture, because the stage caches bind groups by it.
    fn eq(&self, other: &Self) -> bool {
        let same_view = match (&self.view, &other.view) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same_view
            && self.source_key == other.source_key
            && self.output_generation == other.output_generation
            && self.uv_crop == other.uv_crop
            && self.warp == other.warp
    }
}

/// Draws every surface assigned to a projector into one frame, each with its
/// own source, crop and warp, in surface order — later surfaces on top.
///
/// Replaces the source + warp pair for projectors. Edge blend runs after it, on
/// the projector's own raster, where the physical overlap is.
#[cfg(feature = "projection")]
pub struct KovvbojSurfacesStage {
    format: wgpu::TextureFormat,
    sync: std::sync::Arc<std::sync::Mutex<SourceSync>>,
    last_version: Option<u64>,
    slots: Vec<(LiveWarp, Option<std::sync::Arc<wgpu::TextureView>>)>,
}

#[cfg(feature = "projection")]
impl KovvbojSurfacesStage {
    pub fn new(
        format: wgpu::TextureFormat,
        sync: std::sync::Arc<std::sync::Mutex<SourceSync>>,
    ) -> Self {
        Self {
            format,
            sync,
            last_version: None,
            slots: Vec::new(),
        }
    }
}

#[cfg(feature = "projection")]
impl rustjay_projection::ProjectionStage for KovvbojSurfacesStage {
    fn label(&self) -> &str {
        "kovvboj-surfaces"
    }

    fn render(
        &mut self,
        ctx: &mut rustjay_core::RenderCtx<'_>,
        input: &wgpu::TextureView,
        input_texture: Option<&wgpu::Texture>,
        output: &wgpu::TextureView,
        output_size: [u32; 2],
    ) {
        {
            let g = self.sync.lock().unwrap_or_else(|e| e.into_inner());
            if self.last_version != Some(g.version) {
                self.last_version = Some(g.version);
                // Nothing published yet (the first frames) draws the master.
                let fallback = [SurfaceLayer::default()];
                let layers = if g.layers.is_empty() {
                    &fallback[..]
                } else {
                    &g.layers[..]
                };
                self.slots.truncate(layers.len());
                for (i, layer) in layers.iter().enumerate() {
                    match self.slots.get_mut(i) {
                        Some((warp, view)) => {
                            warp.apply(ctx.device, ctx.queue, &layer.warp);
                            *view = layer.view.clone();
                        }
                        None => self.slots.push((
                            LiveWarp::new(ctx.device, self.format, &layer.warp),
                            layer.view.clone(),
                        )),
                    }
                    self.slots[i].0.inner.set_uv_crop(ctx.queue, &layer.uv_crop);
                }
            }
        }

        for (i, (warp, view)) in self.slots.iter_mut().enumerate() {
            let source = view.as_deref().unwrap_or(input);
            if i == 0 {
                warp.inner
                    .render(ctx, source, input_texture, output, output_size);
            } else {
                warp.inner.render_over(ctx, source, output);
            }
        }
    }

    fn on_input_changed(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        for (warp, _) in &mut self.slots {
            warp.inner.on_input_changed(device, size);
        }
    }
}

/// The stage chain every projector window runs.
#[cfg(feature = "projection")]
pub fn projector_stages(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    source: &std::sync::Arc<std::sync::Mutex<SourceSync>>,
    dome: &std::sync::Arc<std::sync::Mutex<DomeSync>>,
    edge_blend: &std::sync::Arc<std::sync::Mutex<EdgeBlendSync>>,
    rotation: &std::sync::Arc<std::sync::Mutex<rustjay_projection::RotationSync>>,
) -> Vec<Box<dyn rustjay_projection::ProjectionStage>> {
    vec![
        // Dome reprojects the master; surfaces then sample it like any input.
        Box::new(KovvbojDomeStage::new(device, format, dome.clone())),
        Box::new(KovvbojSurfacesStage::new(format, source.clone())),
        Box::new(KovvbojEdgeBlendStage::new(
            device,
            format,
            edge_blend.clone(),
        )),
        Box::new(rustjay_projection::RotationStage::new(
            device,
            format,
            rotation.clone(),
        )),
    ]
}

// ═════════════════════════════════════════════════════════════════════════════
// Source stage — per-projector texture override
// ═════════════════════════════════════════════════════════════════════════════

#[cfg(feature = "projection")]
pub struct KovvbojSourceStage {
    blit: rustjay_projection::identity::BlitPipeline,
    vertex_buffer: wgpu::Buffer,
    cached_bind_group: Option<wgpu::BindGroup>,
    sync: std::sync::Arc<std::sync::Mutex<SourceSync>>,
    last_version: u64,
}

#[cfg(feature = "projection")]
impl KovvbojSourceStage {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sync: std::sync::Arc<std::sync::Mutex<SourceSync>>,
    ) -> Self {
        use wgpu::util::DeviceExt;
        let blit = rustjay_projection::identity::BlitPipeline::new(device, format);
        let vertices: &[rustjay_projection::identity::BlitVertex] = &[
            rustjay_projection::identity::BlitVertex {
                position: [-1.0, -1.0],
                texcoord: [0.0, 1.0],
            },
            rustjay_projection::identity::BlitVertex {
                position: [1.0, -1.0],
                texcoord: [1.0, 1.0],
            },
            rustjay_projection::identity::BlitVertex {
                position: [-1.0, 1.0],
                texcoord: [0.0, 0.0],
            },
            rustjay_projection::identity::BlitVertex {
                position: [-1.0, 1.0],
                texcoord: [0.0, 0.0],
            },
            rustjay_projection::identity::BlitVertex {
                position: [1.0, -1.0],
                texcoord: [1.0, 1.0],
            },
            rustjay_projection::identity::BlitVertex {
                position: [1.0, 1.0],
                texcoord: [1.0, 0.0],
            },
        ];
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Kovvboj Source Stage VB"),
            contents: bytemuck::cast_slice(vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        Self {
            blit,
            vertex_buffer,
            cached_bind_group: None,
            sync,
            last_version: 0,
        }
    }
}

#[cfg(feature = "projection")]
impl rustjay_projection::ProjectionStage for KovvbojSourceStage {
    fn label(&self) -> &str {
        "kovvboj-source"
    }

    fn render(
        &mut self,
        ctx: &mut rustjay_core::RenderCtx<'_>,
        input: &wgpu::TextureView,
        _input_texture: Option<&wgpu::Texture>,
        output: &wgpu::TextureView,
        _output_size: [u32; 2],
    ) {
        let (override_view, version, uv_scale, uv_offset, uv_crop) = {
            let g = self.sync.lock().unwrap_or_else(|e| e.into_inner());
            (
                g.override_view.clone(),
                g.version,
                g.uv_scale,
                g.uv_offset,
                g.uv_crop,
            )
        };

        let source = override_view.as_ref().map(|a| a.as_ref()).unwrap_or(input);

        if self.last_version != version || self.cached_bind_group.is_none() {
            self.last_version = version;
            self.cached_bind_group = Some(self.blit.create_bind_group(ctx.device, source));
            self.blit
                .set_uv_transform(ctx.queue, uv_scale, uv_offset, uv_crop);
        }

        let bind_group = self.cached_bind_group.as_ref().unwrap();
        self.blit
            .blit(ctx.encoder, bind_group, output, &self.vertex_buffer);
    }

    fn on_input_changed(&mut self, _device: &wgpu::Device, _size: [u32; 2]) {
        self.cached_bind_group = None;
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// Dome stage wrapper — follows the WarpSync bridge pattern
// ═════════════════════════════════════════════════════════════════════════════

#[cfg(feature = "projection")]
#[derive(Debug, Clone)]
pub struct DomeSync {
    pub enabled: bool,
    pub config: rustjay_projection::DomemasterConfig,
    pub content_rotation: [f32; 3],
    pub version: u64,
}

#[cfg(feature = "projection")]
impl Default for DomeSync {
    fn default() -> Self {
        Self {
            enabled: false,
            config: rustjay_projection::DomemasterConfig::default(),
            content_rotation: [0.0; 3],
            version: 0,
        }
    }
}

#[cfg(feature = "projection")]
pub struct KovvbojDomeStage {
    inner: rustjay_projection::DomeStage,
    bypass: rustjay_projection::IdentityStage,
    sync: std::sync::Arc<std::sync::Mutex<DomeSync>>,
    last_version: u64,
}

#[cfg(feature = "projection")]
impl KovvbojDomeStage {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sync: std::sync::Arc<std::sync::Mutex<DomeSync>>,
    ) -> Self {
        let config = {
            let g = sync.lock().unwrap_or_else(|e| e.into_inner());
            g.config.clone()
        };
        let inner = rustjay_projection::DomeStage::new(device, format, config);
        let bypass = rustjay_projection::IdentityStage::new(device, format);
        Self {
            inner,
            bypass,
            sync,
            last_version: 0,
        }
    }
}

#[cfg(feature = "projection")]
impl rustjay_projection::ProjectionStage for KovvbojDomeStage {
    fn label(&self) -> &str {
        "kovvboj-dome"
    }

    fn render(
        &mut self,
        ctx: &mut rustjay_core::RenderCtx<'_>,
        input: &wgpu::TextureView,
        input_texture: Option<&wgpu::Texture>,
        output: &wgpu::TextureView,
        output_size: [u32; 2],
    ) {
        let (enabled, config, rotation, version) = {
            let g = self.sync.lock().unwrap_or_else(|e| e.into_inner());
            (g.enabled, g.config.clone(), g.content_rotation, g.version)
        };

        if version != self.last_version {
            self.last_version = version;
            self.inner.config = config;
            self.inner.content_rotation = rotation;
        }

        if enabled {
            self.inner
                .render(ctx, input, input_texture, output, output_size);
        } else {
            self.bypass
                .render(ctx, input, input_texture, output, output_size);
        }
    }

    fn on_input_changed(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        self.inner.on_input_changed(device, size);
    }

    fn is_active(&self) -> bool {
        let g = self.sync.lock().unwrap_or_else(|e| e.into_inner());
        g.enabled
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// Edge-blend stage wrapper — follows the WarpSync bridge pattern
// ═════════════════════════════════════════════════════════════════════════════

#[cfg(feature = "projection")]
#[derive(Debug, Clone, Default)]
pub struct EdgeBlendSync {
    pub config: rustjay_projection::EdgeBlendConfig,
    pub version: u64,
}

#[cfg(feature = "projection")]
pub struct KovvbojEdgeBlendStage {
    inner: rustjay_projection::EdgeBlendStage,
    bypass: rustjay_projection::IdentityStage,
    sync: std::sync::Arc<std::sync::Mutex<EdgeBlendSync>>,
    last_version: u64,
}

#[cfg(feature = "projection")]
impl KovvbojEdgeBlendStage {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sync: std::sync::Arc<std::sync::Mutex<EdgeBlendSync>>,
    ) -> Self {
        let inner = rustjay_projection::EdgeBlendStage::new(device, format);
        let bypass = rustjay_projection::IdentityStage::new(device, format);
        Self {
            inner,
            bypass,
            sync,
            last_version: 0,
        }
    }
}

#[cfg(feature = "projection")]
impl rustjay_projection::ProjectionStage for KovvbojEdgeBlendStage {
    fn label(&self) -> &str {
        "kovvboj-edge-blend"
    }

    fn is_active(&self) -> bool {
        self.inner.config.any_enabled()
    }

    fn render(
        &mut self,
        ctx: &mut rustjay_core::RenderCtx<'_>,
        input: &wgpu::TextureView,
        input_texture: Option<&wgpu::Texture>,
        output: &wgpu::TextureView,
        output_size: [u32; 2],
    ) {
        let (config, version) = {
            let g = self.sync.lock().unwrap_or_else(|e| e.into_inner());
            (g.config, g.version)
        };

        if version != self.last_version {
            self.last_version = version;
            self.inner.config = config;
        }

        if self.inner.config.any_enabled() {
            self.inner
                .render(ctx, input, input_texture, output, output_size);
        } else {
            self.bypass
                .render(ctx, input, input_texture, output, output_size);
        }
    }

    fn on_input_changed(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        self.inner.on_input_changed(device, size);
    }
}

/// One deck's image in its own window: what a click on a deck preview beside
/// the crossfader opens.
///
/// It ignores the projection input (the master) and samples the deck's own
/// texture through a [`crate::thumbs::DeckSlot`]. The blit is the downscale to
/// the small window, so a pop-out costs one draw a frame and no texture.
#[cfg(all(feature = "projection", feature = "mixer"))]
pub struct DeckPopoutStage {
    blit: rustjay_mixer::blit::BlitPipeline,
    quad: wgpu::Buffer,
    source: crate::thumbs::DeckSlot,
}

#[cfg(all(feature = "projection", feature = "mixer"))]
impl DeckPopoutStage {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        source: crate::thumbs::DeckSlot,
    ) -> Self {
        let quad = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("Deck pop-out quad"),
                contents: bytemuck::cast_slice(&rustjay_core::Vertex::quad_vertices()),
                usage: wgpu::BufferUsages::VERTEX,
            },
        );
        Self {
            blit: rustjay_mixer::blit::BlitPipeline::new(device, format),
            quad,
            source,
        }
    }
}

#[cfg(all(feature = "projection", feature = "mixer"))]
impl rustjay_projection::ProjectionStage for DeckPopoutStage {
    fn label(&self) -> &str {
        "deck-popout"
    }

    fn render(
        &mut self,
        ctx: &mut rustjay_core::RenderCtx<'_>,
        _input: &wgpu::TextureView,
        _input_texture: Option<&wgpu::Texture>,
        output: &wgpu::TextureView,
        _output_size: [u32; 2],
    ) {
        let source = self
            .source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        match source {
            Some(view) => self
                .blit
                .blit(ctx.device, ctx.encoder, &view, output, &self.quad),
            // A deck with nothing rendering shows black, not whatever the
            // surface last held.
            None => {
                let _pass = ctx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Deck pop-out clear"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: output,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An LED strip packs into one span a universe; overlaying writes only
    /// the spans, so a device's other channels survive in a shared universe.
    #[test]
    fn led_map_spans_join_and_overlay_keeps_other_channels() {
        let led = |i, universe, channel| rustjay_ledmap::Led {
            i,
            u: 0.0,
            v: 0.0,
            w: None,
            universe,
            channel,
            order: "GRB".into(),
            conf: 1.0,
        };
        let map = rustjay_ledmap::LedMap {
            version: rustjay_ledmap::LEDMAP_VERSION,
            space: rustjay_ledmap::Space::Canvas2d,
            source: rustjay_ledmap::Source {
                tool: "test".into(),
                captured: String::new(),
                image_wh: [1, 1],
            },
            leds: vec![led(0, 1, 1), led(1, 1, 4), led(2, 1, 7), led(3, 2, 1)],
        };
        let spans = led_map_spans(&map, "LED");
        let ranges: Vec<_> = spans.iter().map(|s| (s.universe, s.start, s.end)).collect();
        assert_eq!(ranges, [(1, 1, 9), (2, 1, 3)]);

        let mut src = rustjay_lighting::DmxFrame::new();
        src.universe_mut(1)[..9].copy_from_slice(&[7; 9]);
        src.universe_mut(2)[..3].copy_from_slice(&[8; 3]);
        let mut frame = rustjay_lighting::DmxFrame::new();
        frame.universe_mut(1)[9..12].copy_from_slice(&[5, 5, 5]);
        overlay(&mut frame, &src, &spans);
        assert_eq!(
            &frame.get(1).unwrap()[..12],
            &[7, 7, 7, 7, 7, 7, 7, 7, 7, 5, 5, 5]
        );
        assert_eq!(&frame.get(2).unwrap()[..4], &[8, 8, 8, 0]);
    }

    /// A set saved with the LED output on gets an output that carries the
    /// strip, at the old priority, and no default segment on it.
    #[test]
    fn a_lit_strip_moves_onto_a_lighting_output() {
        let mut stage: KovvbojStage = serde_json::from_value(serde_json::json!({
            "surfaces": [], "canvas_size": [1920, 1080], "projectors": [],
            "headless_outputs": [], "lighting_outputs": [],
            "led_surface": {"path": "ledmap.json", "quad": [[0,0],[1,0],[1,1],[0,1]],
                            "enabled": true, "priority": 150}
        }))
        .unwrap();
        stage.migrate_legacy_segments();
        stage.migrate_legacy_segments();
        let [led] = stage.lighting_outputs.as_slice() else {
            panic!("one output, got {}", stage.lighting_outputs.len());
        };
        assert!(led.led_map && led.enabled && led.segments.is_empty());
        assert_eq!(
            (led.output_type.clone(), led.transport.priority),
            (OutputType::Sacn, 150)
        );
        assert!(!stage.led_surface.unwrap().enabled);
    }

    /// Inside a device, a shared channel is flagged; between devices, a shared
    /// universe is flagged only when they send to the same place.
    #[test]
    fn patch_warnings_flag_shared_channels_and_shared_universes() {
        let span = |detail: &str, universe, start, end| rustjay_lighting::PatchSpan {
            owner: String::new(),
            detail: detail.into(),
            universe,
            start,
            end,
        };
        let broadcast = (OutputType::ArtNet, String::new());
        let node = (OutputType::ArtNet, "10.0.0.7".to_string());
        let warnings = patch_warnings(&[
            (
                "A".into(),
                broadcast.clone(),
                vec![span("Truss", 1, 1, 90), span("3D LED_00", 1, 80, 170)],
            ),
            ("B".into(), broadcast, vec![span("Floor", 1, 300, 400)]),
            ("C".into(), node, vec![span("Wall", 1, 1, 90)]),
        ]);
        assert_eq!(
            warnings,
            [
                "A: U1 ch80–90 is patched to both Truss and 3D LED_00",
                "U1: A and B both send it to the same place, so it will flicker",
            ]
        );
    }

    /// A circle is round in pixels, not in normalized space. On a 16:9 canvas
    /// its bounding box must therefore be square in pixels — the version that
    /// used `radius` directly on both axes made it 56% as tall as it was wide,
    /// which put clicks and crop rects off-centre.
    #[test]
    fn circle_bounding_box_is_square_in_pixels() {
        let (cw, ch) = (1920.0_f32, 1080.0_f32);
        let surf = KovvbojSurface::circle("c", "c", [0.5, 0.5], 0.1);

        let [min_x, min_y, max_x, max_y] = surf.bounding_box(cw / ch);
        let w_px = (max_x - min_x) * cw;
        let h_px = (max_y - min_y) * ch;

        assert!((w_px - h_px).abs() < 0.01, "{w_px}px wide vs {h_px}px tall");
        assert!((w_px - 384.0).abs() < 0.01, "expected 384px, got {w_px}");
    }

    #[test]
    fn artnet_patch_display_starts_at_universe_zero_and_wraps_to_one() {
        let spans = lighting_segment_spans(&OutputType::ArtNet, "bar", "segment", 0, 510, 3, 2);
        assert_eq!(spans.len(), 2);
        assert_eq!(
            (spans[0].universe, spans[0].start, spans[0].end),
            (0, 510, 512)
        );
        assert_eq!((spans[1].universe, spans[1].start, spans[1].end), (1, 1, 3));
    }

    /// The default orbit puts the camera where the scene's own starts, and
    /// orbiting keeps it at its distance from the target.
    #[test]
    fn orbit_camera_starts_at_the_scene_camera_and_keeps_its_distance() {
        let cam = OrbitCamera::default();
        let eye = cam.eye();
        for (got, want) in eye.iter().zip([5.0, 4.0, 7.0]) {
            assert!((got - want).abs() < 1e-4, "default eye {eye:?}");
        }
        let turned = OrbitCamera {
            yaw: 2.0,
            pitch: -0.3,
            target: [1.0, 2.0, 3.0],
            ..cam
        };
        let e = turned.eye();
        let d = ((e[0] - 1.0).powi(2) + (e[1] - 2.0).powi(2) + (e[2] - 3.0).powi(2)).sqrt();
        assert!(
            (d - cam.distance).abs() < 1e-4,
            "distance {d} vs {}",
            cam.distance
        );
    }

    fn stage_with(n: usize) -> KovvbojStage {
        let mut stage = KovvbojStage::new();
        for i in 1..=n {
            stage.surfaces.push(KovvbojSurface::full_frame(
                format!("Surface {i}"),
                format!("s{i}"),
            ));
        }
        stage
    }

    /// Deleting a surface must not slide the outputs below it onto a different
    /// one, and must detach whoever pointed at the deleted surface.
    #[test]
    fn remove_surface_repoints_outputs() {
        let mut stage = stage_with(3);
        for surfaces in [vec![0], vec![1], vec![2], vec![], vec![0, 1, 2]] {
            stage.projectors.push(KovvbojProjector {
                surfaces,
                ..Default::default()
            });
        }
        stage.headless_outputs.push(KovvbojHeadlessConfig {
            surface_index: Some(2),
            ..Default::default()
        });

        stage.remove_surface(1);

        let got: Vec<_> = stage
            .projectors
            .iter()
            .map(|p| p.surfaces.clone())
            .collect();
        assert_eq!(got, vec![vec![0], vec![], vec![1], vec![], vec![0, 1]]);
        assert_eq!(stage.headless_outputs[0].surface_index, Some(1));
        assert_eq!(stage.surfaces.len(), 2);
    }

    /// Deleting the last surface must hand the output identity, not leave the
    /// dead surface's warp live on it.
    #[cfg(feature = "projection")]
    #[test]
    fn publish_warp_falls_back_to_identity() {
        let mut stage = stage_with(1);
        stage.surfaces[0].warp = rustjay_projection::WarpMode::corner_pin([
            [0.2, 0.2],
            [0.8, 0.1],
            [0.9, 0.9],
            [0.1, 0.8],
        ]);
        stage.headless_outputs.push(KovvbojHeadlessConfig {
            surface_index: Some(0),
            ..Default::default()
        });
        let sync = std::sync::Arc::new(std::sync::Mutex::new(WarpSync::default()));
        stage.headless_warp_syncs.push(sync.clone());

        stage.publish_warp();
        assert!(!sync.lock().unwrap().mode.is_identity());

        stage.remove_surface(0);
        stage.publish_warp();
        assert!(sync.lock().unwrap().mode.is_identity());
    }

    /// A projector draws what it lists, skips what no longer exists, and falls
    /// back to the first surface rather than to nothing.
    #[test]
    fn projector_surfaces_resolve_in_order() {
        let stage = stage_with(3);
        let names = |surfaces: Vec<usize>| -> Vec<String> {
            let proj = KovvbojProjector {
                surfaces,
                ..Default::default()
            };
            stage
                .surfaces_for(&proj)
                .iter()
                .map(|s| s.name.clone())
                .collect()
        };
        assert_eq!(names(vec![2, 0]), ["Surface 3", "Surface 1"]);
        assert_eq!(names(vec![7, 1]), ["Surface 2"]);
        assert_eq!(names(vec![]), ["Surface 1"]);
        assert!(
            KovvbojStage::new()
                .surfaces_for(&KovvbojProjector::default())
                .is_empty()
        );
    }

    /// Sets saved when a projector had one optional surface still load.
    #[test]
    fn projector_reads_legacy_surface_index() {
        let base = serde_json::to_value(KovvbojProjector::default()).unwrap();
        let with = |key: &str, v: serde_json::Value| -> Vec<usize> {
            let mut obj = base.clone();
            let map = obj.as_object_mut().unwrap();
            map.remove("surfaces");
            map.insert(key.into(), v);
            serde_json::from_value::<KovvbojProjector>(obj)
                .unwrap()
                .surfaces
        };
        assert_eq!(with("surface_index", serde_json::json!(2)), [2]);
        assert!(with("surface_index", serde_json::Value::Null).is_empty());
        assert_eq!(with("surfaces", serde_json::json!([1, 0])), [1, 0]);
    }

    /// Numbering off `len()` hands out a name that is already taken.
    #[test]
    fn next_surface_number_skips_taken_names() {
        let mut stage = stage_with(3);
        assert_eq!(stage.next_surface_number("Surface"), 4);

        stage.remove_surface(1); // leaves "Surface 1", "Surface 3"
        assert_eq!(stage.next_surface_number("Surface"), 2);
    }

    /// Dragging a surface moves its geometry and its crop rect as one.
    #[test]
    fn translate_moves_geometry_and_crop_together() {
        let mut surf = KovvbojSurface::full_frame("s", "s");
        surf.vertices = vec![[0.1, 0.1], [0.3, 0.1], [0.3, 0.4], [0.1, 0.4]];
        surf.uv_crop_rect = [0.1, 0.1, 0.3, 0.4];

        surf.translate(0.2, 0.1, 16.0 / 9.0);

        assert_eq!(surf.vertices[0], [0.3, 0.2]);
        assert_eq!(surf.uv_crop_rect, [0.3, 0.2, 0.5, 0.5]);
    }

    /// A drag past the edge stops at it rather than pushing the crop region
    /// off the master, where no output could show it.
    #[test]
    fn translate_stops_at_the_canvas_edge() {
        let mut surf = KovvbojSurface::full_frame("s", "s");
        surf.vertices = vec![[0.8, 0.0], [1.0, 0.0], [1.0, 0.2], [0.8, 0.2]];
        surf.uv_crop_rect = [0.8, 0.0, 1.0, 0.2];

        surf.translate(0.5, -0.5, 16.0 / 9.0);

        let [min_x, min_y, max_x, max_y] = surf.bounding_box(16.0 / 9.0);
        assert!(min_x >= 0.0 && max_x <= 1.0, "x escaped: {min_x}..{max_x}");
        assert!(min_y >= 0.0 && max_y <= 1.0, "y escaped: {min_y}..{max_y}");
        // Already flush against both edges, so neither axis moves at all.
        assert_eq!(surf.vertices[1], [1.0, 0.0]);
    }

    /// The LED quad is warpable, so its hit test has to follow the shape and
    /// not its bounding box — a keystoned quad leaves big corners of that box
    /// nowhere near the strip.
    #[test]
    fn led_quad_hit_test_follows_the_warp() {
        let mut led = LedSurface {
            // Steeply keystoned: narrow at the top, wide at the bottom.
            quad: [[0.4, 0.0], [0.6, 0.0], [1.0, 1.0], [0.0, 1.0]],
            ..Default::default()
        };

        assert!(led.contains([0.5, 0.5]), "centre should be inside");
        assert!(
            !led.contains([0.05, 0.05]),
            "top-left of the box is outside"
        );

        led.translate(0.0, -0.5); // already flush at the top
        assert_eq!(led.quad[0], [0.4, 0.0]);

        led.translate(-0.5, 0.0); // already flush at the left
        assert_eq!(led.quad[3], [0.0, 1.0]);
    }

    #[test]
    fn v4l2_path_defaults_only_when_blank() {
        assert_eq!(super::v4l2_device_path("", 10), "/dev/video10");
        assert_eq!(super::v4l2_device_path("   ", 20), "/dev/video20");
        assert_eq!(super::v4l2_device_path("/dev/video3", 10), "/dev/video3");
        assert_eq!(super::v4l2_device_path("  /dev/video3 ", 10), "/dev/video3");
    }
}

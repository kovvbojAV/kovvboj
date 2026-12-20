//! STAGE's 3D layer, as saved: the rig's settings, split from `stage/mod.rs`
//! by concern. The running scene is `crate::spatial`.

use serde::{Deserialize, Serialize};

use super::SegmentColor;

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
    /// Hold the rig still, even while its view is open or a lighting device
    /// carries it: no render or projector capture, and its DMX holds the last
    /// look.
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

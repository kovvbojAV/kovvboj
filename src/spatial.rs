//! The running rig behind STAGE's 3D layer.
//!
//! `stage.spatial` says what the rig is (a glTF of `LED_*` fixtures and
//! `SURFACE_<name>` meshes), what it samples, how the view looks at it and
//! where its DMX goes. This builds a `rustjay_spatial::SpatialScene` from that,
//! feeds it the chosen source each frame, shows each STAGE surface on the
//! model's surface of the same name, and renders its camera into a texture the
//! STAGE canvas shows. The rig sends nothing itself: the OUTPUT lighting device
//! that carries it patches it and merges its pixels into its own stream.
//!
//! Everything that touches the scene runs on the render thread, from the root
//! plugin's `prepare` and `render`; the UI only edits `stage.spatial`.

use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use rustjay_lighting::{DmxFrame, FixtureProfile, PatchSpan, SegmentColor};
use rustjay_spatial::{
    ProjectorAdjust, SceneOptions, SpatialScene,
    model::SpatialModel,
    probe::{FULL_CROP, ProbeOptions, display_bgra},
};

use crate::stage::{
    KovvbojStage, KovvbojSurface, OrbitCamera, OutputType, SpatialPatch, SpatialSource,
    SurfaceSource,
};

/// Size of the STAGE 3D view.
const VIEW: [u32; 2] = [1280, 720];
/// The view's key with the egui host. Layer thumbnails count up from 1.
const VIEW_KEY: u64 = u64::MAX - 1;

type Gpu = (wgpu::Instance, wgpu::Adapter, wgpu::Device, wgpu::Queue);

/// The engine's GPU, kept from init so a rig loaded later can be built on it.
/// ponytail: process-global, as the engine makes one device per process; a
/// field carried from the plugin into the state if that ever changes.
static GPU: OnceLock<Gpu> = OnceLock::new();

/// Keep the engine's GPU handles. Called once, from the root plugin's init.
pub fn remember_gpu(ctx: &rustjay_core::GpuContext<'_>) {
    let _ = GPU.set((
        ctx.instance.clone(),
        ctx.adapter.clone(),
        ctx.device.clone(),
        ctx.queue.clone(),
    ));
}

/// One fixture of the loaded rig, for the 3D layer's list.
#[derive(Debug, Clone)]
pub struct FixtureRow {
    pub name: String,
    pub pixels: usize,
    pub universe: u16,
    pub channel: u16,
    /// Channels a pixel, from the patch's profile.
    pub footprint: usize,
}

/// A STAGE projector's captured frame, as a virtual projector throws it.
struct Picture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    generation: u64,
}

/// Generations for captured frames: a new number for each new texture.
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// The scene and what it was last told. Not saved: rebuilt from
/// `stage.spatial` whenever a set loads.
#[derive(Default)]
pub struct SpatialRuntime {
    /// Bevy's world is `Send` but not `Sync`; the app state has to be both.
    scene: Option<Mutex<SpatialScene>>,
    /// The model path the scene was built from: a different one rebuilds it.
    loaded: String,
    /// The projectors it was built with, which the Source chooses: a change
    /// rebuilds it, as the engine places them at build.
    /// ponytail: a rebuild hitches the 3D view; choosing a source is set-up,
    /// not show time. Toggle projectors in place if that changes.
    loaded_projectors: Vec<String>,
    /// What the scene was last told, so it is told again only on a change.
    camera: Option<OrbitCamera>,
    preview: Option<bool>,
    /// The patch the fixture rows were laid out for, and its footprint.
    patch: Option<(SpatialPatch, usize)>,
    view: Option<(wgpu::Texture, wgpu::TextureView)>,
    registered: bool,
    /// The 3D view's egui texture, once the host has registered it.
    pub view_id: Option<egui::TextureId>,
    /// Why the rig would not load.
    pub error: Option<String>,
    /// The loaded rig's fixtures, in patch order, at their current patch.
    pub fixtures: Vec<FixtureRow>,
    /// The loaded model's surfaces, by name, in file order.
    pub surfaces: Vec<String>,
    /// The virtual projectors, by name: those the Source chose, in its order,
    /// each placed by the model's `PROJECTOR_<name>` or else at a stand-in spot.
    pub projectors: Vec<String>,
    /// What each virtual projector throws: the newest frame of the STAGE
    /// projector of its name, or `None` while there is none.
    pictures: Vec<Option<Picture>>,
    /// Engine projector windows kept capturing for a virtual projector.
    capturing: Vec<usize>,
    sampler: Option<wgpu::Sampler>,
    /// Whether the chosen source had a picture this frame.
    pub source_live: bool,
    /// When the STAGE 3D view was last drawn. The UI stamps it.
    pub view_seen: Option<Instant>,
    /// Whether the rig steps and renders this frame. See [`in_use`]. Its DMX
    /// goes out regardless: held still, the probes hold the last look. A rig
    /// that just loaded also steps, unrendered, while it warms (see [`steps`]).
    active: bool,
    /// Whether the picture bound is the master, which the mixer has dimmed.
    from_master: bool,
    /// The Master Dim already in the look the probes hold: the dim it was
    /// sampled at from the master, or none (1) from a deck, a layer or the
    /// generated fallback. See [`SpatialRuntime::dim_factor`].
    look_dim: Option<f32>,
    /// Since when a rig that just loaded has been stepping until it's ready.
    warming: Option<Instant>,
}

/// How long the 3D view counts as on screen after it was last drawn. The UI
/// draws it at its own rate, slower than the render loop, so a frame-exact
/// check would stall the rig every other frame.
const VIEW_GRACE: Duration = Duration::from_millis(500);

/// Whether anything consumes the rig: its view is on screen, or an enabled
/// lighting device sends its pixels. Bypass overrides both.
fn in_use(stage: &KovvbojStage, view_seen: Option<Instant>, now: Instant) -> bool {
    !stage.spatial.bypass
        && (view_seen.is_some_and(|t| now.duration_since(t) < VIEW_GRACE)
            || stage
                .lighting_outputs
                .iter()
                .any(|o| o.enabled && o.spatial.is_some()))
}

impl SpatialRuntime {
    /// Whether a rig is loaded.
    pub fn is_loaded(&self) -> bool {
        self.scene.is_some()
    }

    /// Hand the view texture to the egui host, and pick up its id. Called by
    /// the shell, which holds the host, every frame.
    pub fn sync(&mut self, host: &mut rustjay_gui::EguiControlGui) {
        if let Some((_, view)) = &self.view
            && !self.registered
        {
            host.pending_textures.push((VIEW_KEY, view.clone()));
            self.registered = true;
        }
        self.view_id = host.registered_textures.get(&VIEW_KEY).copied();
    }

    /// What to scale the rig's DMX by for Master Dim `dim`: the part of it
    /// not already in the look it holds (#38). The mixer dims the master, but
    /// not a deck, a layer or the fallback, and a held look (bypassed, or
    /// resting) keeps the dim it was sampled at, whatever the source is now.
    pub fn dim_factor(&self, dim: f32) -> f32 {
        match self.look_dim {
            Some(baked) if baked > 0.0 => dim.max(0.0) / baked,
            // Sampled at Dim 0 the look is black; no factor brings it back.
            _ => 0.0,
        }
    }

    /// Where the rig's one lit virtual projector throws its picture on each
    /// LED, in probe order, to flatten the rig for a kovvito box: only the
    /// running scene knows where its projectors are. See [`beam_of`].
    pub fn beam(&self, stage: &KovvbojStage) -> Result<crate::kovvito::Beam, String> {
        let scene = self
            .scene
            .as_ref()
            .ok_or("it isn't loaded: set its model in STAGE's 3D layer")?;
        let scene = scene.lock().unwrap_or_else(|e| e.into_inner());
        let layout = &scene.probes().layout;
        let lit = self
            .projectors
            .iter()
            .zip(&self.pictures)
            .filter(|(_, p)| p.is_some())
            .map(|(name, _)| {
                let uv = layout.positions.iter();
                let uv = uv.map(|p| scene.projector_uv(name, [p[0], p[1], p[2]]));
                (name.clone(), uv.collect())
            })
            .collect();
        let bars = layout.fixtures.iter();
        let bars = bars.map(|f| (f.name.clone(), f.probe_count)).collect();
        beam_of(stage, lit, bars)
    }

    /// The channels the rig takes at its current patch, for a lighting
    /// device's overlap check.
    pub fn spans(&self, owner: &str, output_type: &OutputType) -> Vec<PatchSpan> {
        self.fixtures
            .iter()
            .flat_map(|f| {
                crate::stage::lighting_segment_spans(
                    output_type,
                    owner,
                    format!("3D {}", f.name),
                    f.universe,
                    f.channel,
                    f.footprint,
                    f.pixels,
                )
            })
            .collect()
    }

    /// Write the rig's newest colours into `frame`, a lighting device's, at
    /// its patch: each pixel through the device's gamma, the patch's trims and
    /// profile, as a segment's are. Only the rig's channels are touched.
    pub fn write_dmx(
        &self,
        frame: &mut DmxFrame,
        profile: &FixtureProfile,
        gamma: f32,
        color: &SegmentColor,
    ) {
        let Some(scene) = &self.scene else {
            return;
        };
        let scene = scene.lock().unwrap_or_else(|e| e.into_inner());
        let colors = scene.probes().latest_colors();
        let mut first = 0;
        for row in &self.fixtures {
            // Nothing evaluated yet: no colours to send.
            let Some(pixels) = colors.get(first..first + row.pixels) else {
                return;
            };
            first += row.pixels;
            let data: Vec<u8> = pixels
                .iter()
                .flat_map(|c| {
                    rustjay_lighting::color_pipeline(display_bgra(*c), gamma, color, profile)
                })
                .collect();
            rustjay_lighting::pack_fixtures(frame, row.footprint, &data, row.universe, row.channel);
        }
    }
}

/// The beam a rig is flattened through, from its lit virtual projectors'
/// points on each LED (`SpatialScene::projector_uv`, in probe order) and its
/// bars. One projector's beam may reach the rig: where beams overlap the light
/// adds up. Its picture must be the master, as a STAGE projector shows it on a
/// stage with no surfaces, unrotated, with no dome or edge blend on.
pub(crate) fn beam_of(
    stage: &KovvbojStage,
    lit: Vec<(String, Vec<Option<[f32; 2]>>)>,
    bars: Vec<(String, usize)>,
) -> Result<crate::kovvito::Beam, String> {
    let reaching: Vec<_> = lit
        .into_iter()
        .filter(|(_, uv)| uv.iter().any(Option::is_some))
        .collect();
    let (projector, uv) = match <[_; 1]>::try_from(reaching) {
        Ok([one]) => one,
        Err(v) if v.is_empty() => {
            return Err(
                "no projector's beam reaches it: it needs its STAGE projector's \
                        picture, so keep an output that carries it switched on, and aim the \
                        projector at it"
                    .into(),
            );
        }
        Err(v) => {
            return Err(format!(
                "{} projectors' beams reach it, and where beams overlap the light adds up: \
                 there's no one picture to flatten it to",
                v.len()
            ));
        }
    };
    let name = &projector;
    match stage.projectors.iter().find(|p| &p.name == name) {
        None => return Err(format!("there's no STAGE projector {name}")),
        Some(p) if !stage.surfaces_for(p).is_empty() => {
            return Err(format!(
                "the stage has surfaces and projector {name} draws them (one with none of its \
                 own draws the first), and flattening through their warps isn't built: it shows \
                 the master only on a stage with no surfaces"
            ));
        }
        Some(p) if p.rotation != crate::stage::OutputRotation::Deg0 => {
            return Err(format!("projector {name} is rotated"));
        }
        Some(_) => {}
    }
    let dome = stage.dome_sync.as_ref();
    if dome.is_some_and(|d| d.lock().unwrap_or_else(|e| e.into_inner()).enabled) {
        return Err("the dome is on, so the projectors throw the master reprojected".into());
    }
    let blend = stage.edge_blend_sync.as_ref();
    if blend.is_some_and(|b| {
        b.lock()
            .unwrap_or_else(|e| e.into_inner())
            .config
            .any_enabled()
    }) {
        return Err("edge blending is on, so the projectors dim the master's edges".into());
    }
    Ok(crate::kovvito::Beam {
        projector,
        uv,
        bars,
    })
}

/// Patch the rig's bars from `start` (universe, channel), `footprint`
/// channels a pixel, back to back. A bar that fits in a universe is never
/// split; a longer one runs on into the next a whole pixel at a time, as
/// `pack_fixtures` writes it. A bar on another port than the one before it
/// (the model's `port`) starts a fresh universe.
pub(crate) fn patch_rows(
    bars: &[(String, usize, Option<String>)],
    start: (u16, u16),
    footprint: usize,
) -> Vec<FixtureRow> {
    let footprint = footprint.clamp(1, 512);
    let mut universe = start.0;
    // The next free channel, 1-based.
    let mut next = start.1.clamp(1, 512) as usize;
    let mut port = None;
    bars.iter()
        .map(|(name, pixels, bar_port)| {
            let total = pixels * footprint;
            let fits_here = next + total - 1 <= 512;
            let first_pixel_fits = next + footprint - 1 <= 512;
            // A bar always leaves `next` past its last pixel, never at 1, so a
            // new port always moves on.
            let new_port = port.is_some_and(|p| p != bar_port);
            port = Some(bar_port);
            if new_port || (!fits_here && (total <= 512 || !first_pixel_fits)) {
                universe = universe.wrapping_add(1);
                next = 1;
            }
            let row = FixtureRow {
                name: name.clone(),
                pixels: *pixels,
                universe,
                channel: next as u16,
                footprint,
            };
            for _ in 0..*pixels {
                if next + footprint - 1 > 512 {
                    universe = universe.wrapping_add(1);
                    next = 1;
                }
                next += footprint;
            }
            row
        })
        .collect()
}

/// Build, rebuild or drop the scene to match the stage, tell it what changed,
/// and step it. From the root plugin's `prepare`, before the lighting devices
/// send, so they merge the newest pixels.
pub fn prepare(
    rt: &mut SpatialRuntime,
    stage: &KovvbojStage,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    show_time_seconds: f64,
    dim: f32,
) {
    let config = &stage.spatial;
    let projectors = scene_projectors(stage);
    let loaded = match reload(
        &rt.loaded,
        &rt.loaded_projectors,
        &config.model_path,
        &projectors,
    ) {
        Reload::None => false,
        Reload::Rename if rename(rt, &projectors) => false,
        Reload::Rename | Reload::Rebuild => {
            load(rt, &config.model_path, projectors);
            true
        }
    };
    rt.active = rt.scene.is_some() && in_use(stage, rt.view_seen, Instant::now());
    let Some(scene) = rt.scene.as_mut() else {
        return;
    };
    let scene = scene.get_mut().unwrap_or_else(|e| e.into_inner());
    if rt.camera != Some(config.camera) {
        scene.look_at(config.camera.eye(), config.camera.target);
        rt.camera = Some(config.camera);
    }
    if rt.preview != Some(config.probe_preview) {
        scene.set_probe_preview(config.probe_preview);
        rt.preview = Some(config.probe_preview);
    }
    // ponytail: the first device carrying the rig patches it; the OUTPUT card
    // offers the rig only to one device at a time. With none, the rows show
    // the default patch, marked "not sent" in the 3D layer.
    let patch = stage
        .lighting_outputs
        .iter()
        .find_map(|o| o.spatial.clone())
        .unwrap_or_default();
    let footprint = stage
        .fixture_profiles
        .iter()
        .find(|p| p.id == patch.profile)
        .or(stage.fixture_profiles.first())
        .map_or(3, |p| p.footprint());
    let wanted = (patch, footprint);
    if rt.patch.as_ref() != Some(&wanted) {
        let bars: Vec<_> = scene
            .probes()
            .layout
            .fixtures
            .iter()
            .map(|f| (f.name.clone(), f.probe_count, f.port.clone()))
            .collect();
        let start = (wanted.0.start_universe, wanted.0.start_channel);
        rt.fixtures = patch_rows(&bars, start, footprint);
        rt.patch = Some(wanted);
    }
    if loaded {
        rt.warming = Some(Instant::now());
    }
    if steps(rt.active, rt.warming.is_some(), config.bypass) {
        scene.update(device, queue, show_time_seconds);
        rt.look_dim = Some(if rt.from_master { dim } else { 1.0 });
    }
    if rt
        .warming
        .is_some_and(|since| warmed(scene.ready(), since.elapsed()))
    {
        rt.warming = None;
    }
}

/// Whether a rig that just loaded can rest. Idle, Bevy and its task-pool
/// threads cost ~half the app's CPU for a picture nobody sees, so the rig rests
/// until something uses it. But Bevy loads the model in the background and
/// compiles each pipeline the first time it draws: a rig loaded at rest and
/// first looked at mid-show stalled every output for that compile, 90 ms to
/// 1.8 s on the sample LED cube (#51). So it steps as it loads, a frame at a
/// time, until the scene is `ready`.
/// ponytail: gives up after `WARM_LIMIT`, so a model that never settles rests
/// anyway; its compile is then left to first use, as before.
fn warmed(ready: bool, warming_for: Duration) -> bool {
    ready || warming_for > WARM_LIMIT
}

/// Whether the scene steps this frame: in use, or warming and not bypassed.
/// Bypass holds the rig still, so a bypassed rig that loads waits to warm
/// until it's let go; until then it has no look, and sends nothing.
fn steps(active: bool, warming: bool, bypass: bool) -> bool {
    active || (warming && !bypass)
}

const WARM_LIMIT: Duration = Duration::from_secs(20);

/// What a change to the model or to the scene's projectors asks of it.
#[derive(Debug, PartialEq)]
enum Reload {
    None,
    /// The same projectors under new names, as when one is being renamed.
    Rename,
    /// A new model, or a projector added or removed.
    Rebuild,
}

fn reload(loaded: &str, loaded_projectors: &[String], path: &str, projectors: &[String]) -> Reload {
    if path != loaded || projectors.len() != loaded_projectors.len() {
        Reload::Rebuild
    } else if projectors == loaded_projectors {
        Reload::None
    } else {
        Reload::Rename
    }
}

/// Follow renamed projectors in the running scene, in place: no rebuild, so
/// typing a name doesn't stall the outputs. `false` when there is no scene, or
/// the names make a different set (two now share one) and it must rebuild.
fn rename(rt: &mut SpatialRuntime, projectors: &[String]) -> bool {
    let Some(scene) = rt.scene.as_mut() else {
        return false;
    };
    let scene = scene.get_mut().unwrap_or_else(|e| e.into_inner());
    if !scene.rename_projectors(projectors) {
        return false;
    }
    rt.projectors = scene.projectors().map(str::to_owned).collect();
    rt.loaded_projectors = projectors.to_vec();
    true
}

/// The projectors in the scene: only those the Source names.
/// ponytail: held by name, as the nudges are, so renaming the STAGE projector
/// leaves a chosen one "(gone)" until it is picked again. Key both by the
/// projector's uuid if renaming mid-set turns out to matter.
fn scene_projectors(stage: &KovvbojStage) -> Vec<String> {
    match (&stage.spatial.source, &stage.spatial.projector) {
        (SpatialSource::Projectors, Some(name)) => vec![name.clone()],
        (SpatialSource::Projectors, None) => {
            stage.projectors.iter().map(|p| p.name.clone()).collect()
        }
        _ => Vec::new(),
    }
}

fn load(rt: &mut SpatialRuntime, path: &str, projectors: Vec<String>) {
    rt.loaded = path.to_string();
    rt.loaded_projectors = projectors.clone();
    rt.scene = None;
    rt.fixtures.clear();
    rt.surfaces.clear();
    rt.projectors.clear();
    rt.pictures.clear();
    rt.camera = None;
    rt.preview = None;
    rt.patch = None;
    rt.error = None;
    // A new scene's look is yet to be sampled, from nothing bound yet.
    (rt.from_master, rt.look_dim) = (false, None);
    if path.trim().is_empty() {
        return;
    }
    let Some((instance, adapter, device, queue)) = GPU.get() else {
        rt.error = Some("the GPU is not ready yet".into());
        return;
    };
    let context = rustjay_core::GpuContext {
        instance,
        adapter,
        device,
        queue,
    };
    let options = SceneOptions {
        probes: ProbeOptions {
            projected_only: true,
            ..Default::default()
        },
        probe_preview: true,
        size: VIEW,
        projectors,
    };
    match SpatialModel::load(path)
        .and_then(|model| SpatialScene::new(context, 0, Some(model), options))
    {
        Ok(scene) => {
            rt.surfaces = scene.surfaces().map(str::to_owned).collect();
            rt.projectors = scene.projectors().map(str::to_owned).collect();
            rt.scene = Some(Mutex::new(scene));
        }
        Err(e) => {
            log::warn!("[3D] could not load {path}: {e:#}");
            rt.error = Some(format!("{e:#}"));
        }
    }
}

/// What a STAGE surface shows: its layer, or else the master (Master,
/// Domemaster and, for now, Deck show the master, as on STAGE).
fn surface_texture<'m>(
    surface: &KovvbojSurface,
    mixer: &'m rustjay_mixer::Mixer,
) -> Option<&'m rustjay_render::Texture> {
    match &surface.source {
        SurfaceSource::Channel(uuid) => mixer.channel_texture(uuid),
        _ => mixer.master_output(),
    }
}

fn input(texture: &rustjay_render::Texture) -> rustjay_core::EffectInput<'_> {
    rustjay_core::EffectInput {
        view: &texture.view,
        sampler: &texture.sampler,
        generation: texture.generation,
        texture: Some(&texture.texture),
    }
}

/// Keep each STAGE projector a virtual projector is named after capturing,
/// pick up its newest frame, and let the rest stop. From the root plugin's
/// `prepare`, which holds the projection subsystem.
pub fn capture_projectors(
    rt: &mut SpatialRuntime,
    stage: &KovvbojStage,
    sub: &mut rustjay_engine::ProjectionSubsystem,
) {
    // The engine has a window for each enabled STAGE projector, in order.
    let windows: Vec<&str> = stage
        .projectors
        .iter()
        .filter(|p| p.enabled)
        .map(|p| p.name.as_str())
        .collect();
    let wanted: Vec<Option<usize>> = rt
        .projectors
        .iter()
        // Idle, nothing captures: each capture copies a whole projector frame.
        .map(|name| windows.iter().position(|w| w == name).filter(|_| rt.active))
        .collect();
    for index in std::mem::take(&mut rt.capturing) {
        if !wanted.contains(&Some(index)) {
            sub.set_projector_capture(index, false);
        }
    }
    let mut old = std::mem::take(&mut rt.pictures);
    old.resize_with(wanted.len(), || None);
    rt.pictures = wanted
        .iter()
        .zip(old)
        .map(|(index, old)| {
            let index = (*index)?;
            sub.set_projector_capture(index, true);
            rt.capturing.push(index);
            let texture = sub.projector_capture(index)?;
            // The same texture keeps its view and generation; a new one (the
            // window resized) is a new picture.
            match old {
                Some(old) if old.texture == *texture => Some(old),
                _ => Some(Picture {
                    texture: texture.clone(),
                    view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
                    generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
                }),
            }
        })
        .collect();
}

/// Feed the scene this frame's source and STAGE surfaces, and render its
/// camera into the view. From the root plugin's `render`, after the mixer has
/// drawn.
#[allow(clippy::too_many_arguments)]
pub fn render(
    rt: &mut SpatialRuntime,
    stage: &KovvbojStage,
    mixer: &rustjay_mixer::Mixer,
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    queue: &wgpu::Queue,
    vertex_buffer: &wgpu::Buffer,
    show_time_seconds: f32,
) {
    if !rt.active {
        return;
    }
    let config = &stage.spatial;
    let SpatialRuntime {
        scene,
        view,
        source_live,
        surfaces,
        projectors,
        pictures,
        sampler,
        from_master,
        ..
    } = rt;
    let Some(scene) = scene.as_mut() else {
        return;
    };
    let scene = scene.get_mut().unwrap_or_else(|e| e.into_inner());
    let (source, crop) = match &config.source {
        SpatialSource::Master => (mixer.master_output(), FULL_CROP),
        SpatialSource::Deck(deck) => (
            [crate::DECK_A, crate::DECK_B]
                .get(*deck)
                .and_then(|uuid| mixer.group_output(uuid)),
            FULL_CROP,
        ),
        SpatialSource::Layer(uuid) => (mixer.channel_texture(uuid), FULL_CROP),
        SpatialSource::Surface(uuid) => match stage.surfaces.iter().find(|s| &s.uuid == uuid) {
            Some(s) => (surface_texture(s, mixer), s.uv_crop_rect),
            None => (None, FULL_CROP),
        },
        // The probes take the projectors' light; nothing to bind for them.
        SpatialSource::Projectors => (None, FULL_CROP),
    };
    let use_projectors = config.source == SpatialSource::Projectors;
    // The projectors' light counts as the master's: a projector's surfaces
    // are dimmed on the way out, a layer's by its gain (#60).
    *from_master = use_projectors
        || (source.zip(mixer.master_output())).is_some_and(|(s, m)| std::ptr::eq(s, m));
    scene.use_projectors(use_projectors);
    let sampler = sampler.get_or_insert_with(|| {
        device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Virtual projector"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        })
    });
    for (name, picture) in projectors.iter().zip(pictures.iter()) {
        let nudge = config.projectors.get(name).copied().unwrap_or_default();
        scene.adjust_projector(
            name,
            ProjectorAdjust {
                offset: nudge.offset,
                yaw: nudge.yaw,
                pitch: nudge.pitch,
                fov: nudge.fov,
            },
        );
        let input = picture.as_ref().map(|p| rustjay_core::EffectInput {
            view: &p.view,
            sampler,
            generation: p.generation,
            texture: Some(&p.texture),
        });
        scene.bind_projector(device, name, input);
    }
    *source_live = if use_projectors {
        pictures.iter().any(Option::is_some)
    } else {
        source.is_some()
    };
    scene.crop_input(crop);
    match source {
        // A texture's generation is unique across textures, so switching
        // sources always rebinds.
        Some(texture) => scene.bind_live_input(device, input(texture)),
        None => scene.show_fallback(device, encoder, queue, show_time_seconds),
    }
    for name in surfaces.iter() {
        let surface = stage.surfaces.iter().find(|s| &s.name == name);
        let texture = surface.and_then(|s| surface_texture(s, mixer));
        let crop = surface.map_or(FULL_CROP, |s| s.uv_crop_rect);
        scene.bind_surface(name, texture.map(input), crop);
    }
    let (_, target) = view.get_or_insert_with(|| {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("STAGE 3D view"),
            size: wgpu::Extent3d {
                width: VIEW[0],
                height: VIEW[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: rustjay_core::working_format(),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (texture, view)
    });
    scene.present(device, encoder, target, vertex_buffer, false);
}

/// Aspect of the 3D view, for the canvas to fit it.
pub const VIEW_ASPECT: f32 = VIEW[0] as f32 / VIEW[1] as f32;

#[cfg(test)]
mod tests {
    use super::*;

    fn beam(
        stage: &KovvbojStage,
        lit: &[(&str, &[Option<[f32; 2]>])],
    ) -> Result<crate::kovvito::Beam, String> {
        let lit = lit
            .iter()
            .map(|(n, uv)| (n.to_string(), uv.to_vec()))
            .collect();
        beam_of(stage, lit, vec![("LED_00".into(), 2)])
    }

    /// A rig flattens through the one projector whose beam reaches it,
    /// throwing the master; anything else is refused, with the reason.
    #[test]
    fn a_rig_flattens_through_one_beam_that_throws_the_master() {
        use crate::stage::{KovvbojProjector, KovvbojSurface, OutputRotation};
        use std::sync::Arc;
        let mut stage = KovvbojStage::new();
        let named = |name: &str| KovvbojProjector {
            name: name.into(),
            ..Default::default()
        };
        stage.projectors = vec![named("A"), named("B")];
        let (hits, misses): (&[_], &[_]) = (&[Some([0.5, 0.5]), None], &[None, None]);
        let ok = beam(&stage, &[("A", hits), ("B", misses)]).unwrap();
        assert_eq!(
            (ok.projector.as_str(), ok.uv.as_slice()),
            ("A", hits),
            "B's beam misses it"
        );

        let refused = |stage: &KovvbojStage, lit: &[(&str, &[Option<[f32; 2]>])], why: &str| {
            let e = beam(stage, lit).unwrap_err();
            assert!(e.contains(why), "{e}");
        };
        refused(&stage, &[], "no projector's beam reaches it");
        refused(&stage, &[("A", misses)], "no projector's beam reaches it");
        refused(
            &stage,
            &[("A", hits), ("B", hits)],
            "2 projectors' beams reach it",
        );
        refused(&stage, &[("C", hits)], "no STAGE projector C");
        let mut surfaced = stage.clone();
        surfaced
            .surfaces
            .push(KovvbojSurface::full_frame("S", "s1"));
        refused(&surfaced, &[("A", hits)], "the stage has surfaces");
        let mut turned = stage.clone();
        turned.projectors[0].rotation = OutputRotation::Deg90;
        refused(&turned, &[("A", hits)], "is rotated");
        let mut domed = stage.clone();
        let dome = crate::stage::DomeSync {
            enabled: true,
            ..Default::default()
        };
        domed.dome_sync = Some(Arc::new(Mutex::new(dome)));
        refused(&domed, &[("A", hits)], "the dome is on");
        let mut blended = stage.clone();
        let mut blend = crate::stage::EdgeBlendSync::default();
        blend.config.left.enabled = true;
        blended.edge_blend_sync = Some(Arc::new(Mutex::new(blend)));
        refused(&blended, &[("A", hits)], "edge blending is on");
    }

    /// The bug (#51): a rig loaded at rest took its first steps, and with them
    /// every pipeline compile, the first time it was used mid-show. It now
    /// steps as it loads until the scene is ready, at rest throughout, then
    /// rests. GPU test: opt in with `RUSTJAY_GPU_TESTS=1`, as the engine's are.
    #[test]
    fn a_rig_loaded_at_rest_is_ready_before_it_is_used() {
        if std::env::var("RUSTJAY_GPU_TESTS").as_deref() != Ok("1") {
            eprintln!("RUSTJAY_GPU_TESTS != 1, skipping the rig GPU test");
            return;
        }
        fn now<F: std::future::Future>(f: F) -> F::Output {
            let mut f = std::pin::pin!(f);
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            loop {
                if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                    return v;
                }
            }
        }
        let instance = wgpu::Instance::default();
        let adapter = now(instance.request_adapter(&Default::default())).expect("an adapter");
        let (device, queue) = now(adapter.request_device(&Default::default())).expect("a device");
        remember_gpu(&rustjay_core::GpuContext {
            instance: &instance,
            adapter: &adapter,
            device: &device,
            queue: &queue,
        });
        let mut stage = KovvbojStage::default();
        stage.spatial.model_path =
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/led-cube.gltf").into();
        let mut rt = SpatialRuntime::default();
        let frames = (1..=600).find(|_| {
            prepare(&mut rt, &stage, &device, &queue, 0.0, 1.0);
            assert!(!rt.active, "at rest throughout");
            rt.warming.is_none()
        });
        assert!(frames.is_some(), "warmed within 600 frames at rest");
        let scene = rt.scene.as_mut().expect("loaded").get_mut().unwrap();
        assert!(scene.ready(), "ready, not given up on");
        // Then it rests: the probes, which a step evaluates, stand still.
        let evaluated = scene.probes().completed_frame();
        for _ in 0..10 {
            prepare(&mut rt, &stage, &device, &queue, 0.0, 1.0);
        }
        let scene = rt.scene.as_mut().unwrap().get_mut().unwrap();
        assert_eq!(
            scene.probes().completed_frame(),
            evaluated,
            "at rest, it rests"
        );
    }

    /// The policy #51's GPU test exercises, checked where there's no GPU: a
    /// rig that loads steps until warm, in use or not, unless it's bypassed.
    #[test]
    fn a_rig_warms_as_it_loads_unless_bypassed() {
        assert!(steps(false, true, false), "warming at rest steps");
        assert!(!steps(false, true, true), "bypass holds it still");
        assert!(steps(true, false, false), "in use steps");
        assert!(!steps(false, false, false), "warm and unused rests");
        assert!(!warmed(false, Duration::from_secs(1)));
        assert!(warmed(true, Duration::ZERO));
        assert!(
            warmed(false, WARM_LIMIT + Duration::from_secs(1)),
            "gives up"
        );
    }

    /// The bug (#38): Master Dim scales only what mixes into the master, so a
    /// rig on a deck, a layer or the fallback stayed lit at Dim 0. Its DMX is
    /// now scaled by the dim not already in its look, so a held look (the rig
    /// bypassed) follows Dim too, and nothing is dimmed twice.
    #[test]
    fn master_dim_reaches_a_rig_once_whatever_it_holds() {
        let held = |look_dim| SpatialRuntime {
            look_dim,
            ..Default::default()
        };
        // A layer's look has no dim in it: Dim 0 is dark, Dim 1 as it is.
        assert_eq!(held(Some(1.0)).dim_factor(0.0), 0.0);
        assert_eq!(held(Some(1.0)).dim_factor(1.0), 1.0);
        // The master's, sampled at Dim 0.5, isn't dimmed again at 0.5…
        assert_eq!(held(Some(0.5)).dim_factor(0.5), 1.0);
        // …and held there (bypassed) it still goes dark at Dim 0.
        assert_eq!(held(Some(0.5)).dim_factor(0.0), 0.0);
        // Sampled at Dim 0 it's black, and nothing has been sampled yet.
        assert_eq!(held(Some(0.0)).dim_factor(1.0), 0.0);
        assert_eq!(held(None).dim_factor(1.0), 0.0);
        // At Dim 0, every light channel of every profile is dark.
        let color = crate::dmx::dimmed(&SegmentColor::default(), 0.0, 2.2);
        for profile in crate::stage::builtin_fixture_profiles() {
            let bytes = rustjay_lighting::color_pipeline([255; 4], 2.2, &color, &profile);
            for (role, byte) in profile.channels.iter().zip(bytes) {
                use rustjay_lighting::ChannelRole::*;
                if matches!(role, Red | Green | Blue | White) {
                    assert_eq!(byte, 0, "{} {role:?}", profile.name);
                }
            }
        }
    }

    /// Bars pack back to back and never split while they fit in a universe;
    /// a bar longer than a universe starts where its first pixel fits and
    /// runs on a pixel at a time.
    #[test]
    fn patch_rows_pack_bars_whole_and_run_long_ones_on() {
        let bar = |n| ("LED".to_string(), n, None);
        let at = |rows: Vec<FixtureRow>| {
            rows.iter()
                .map(|r| (r.universe, r.channel))
                .collect::<Vec<_>>()
        };
        // Four 30-pixel RGBW bars (120 ch) fill universe 1; the fifth moves on.
        let rgbw = at(patch_rows(
            &[bar(30), bar(30), bar(30), bar(30), bar(30)],
            (1, 1),
            4,
        ));
        assert_eq!(rgbw, [(1, 1), (1, 121), (1, 241), (1, 361), (2, 1)]);
        // An RGB bar that will not fit in what is left starts the next one.
        assert_eq!(at(patch_rows(&[bar(30)], (2, 500), 3)), [(3, 1)]);
        // 170 RGBW pixels: 2 fit from ch 505, 128 fill U6, 40 end U7 at ch 160.
        let long = at(patch_rows(&[bar(170), bar(1)], (5, 505), 4));
        assert_eq!(long, [(5, 505), (7, 161)]);
        // Each port starts a fresh universe; one that fills its last universe
        // exactly (128 RGBW pixels) moves on once, not twice.
        let port = |n, p: &str| ("LED".to_string(), n, Some(p.to_string()));
        let ports = [
            port(24, "P1"),
            port(24, "P1"),
            port(24, "P2"),
            port(170, "P3"),
            port(24, "P4"),
        ];
        assert_eq!(
            at(patch_rows(&ports, (1, 1), 3)),
            [(1, 1), (1, 73), (2, 1), (3, 1), (4, 1)]
        );
        assert_eq!(
            at(patch_rows(&[port(128, "A"), port(1, "B")], (1, 1), 4)),
            [(1, 1), (2, 1)]
        );
    }

    /// Typing a projector's name changes the scene's projectors on every
    /// keystroke. That is a rename, which the running scene follows in place;
    /// only a new model or a projector added or removed rebuilds it (#50).
    #[test]
    fn renaming_a_projector_is_a_rename_not_a_rebuild() {
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let ab = names(&["A", "B"]);
        assert_eq!(reload("rig.glb", &ab, "rig.glb", &ab), Reload::None);
        assert_eq!(
            reload("rig.glb", &ab, "rig.glb", &names(&["A", "Bx"])),
            Reload::Rename
        );
        assert_eq!(
            reload("rig.glb", &ab, "rig.glb", &names(&["A", "B", "C"])),
            Reload::Rebuild
        );
        assert_eq!(
            reload("rig.glb", &ab, "rig.glb", &names(&["A"])),
            Reload::Rebuild
        );
        assert_eq!(reload("rig.glb", &ab, "set.glb", &ab), Reload::Rebuild);
    }

    /// The rig steps only while its view is on screen or an enabled device
    /// sends it, and never while bypassed: idle, it was half the app's CPU.
    #[test]
    fn rig_runs_only_while_seen_or_sent_and_never_bypassed() {
        let now = Instant::now();
        let mut stage = KovvbojStage::default();
        assert!(!in_use(&stage, None, now), "nothing consumes it");
        assert!(in_use(&stage, Some(now), now), "its view is on screen");
        assert!(
            !in_use(&stage, Some(now), now + VIEW_GRACE),
            "its view closed"
        );
        stage.lighting_outputs.push(crate::stage::LightingOutput {
            enabled: true,
            spatial: Some(SpatialPatch::default()),
            ..Default::default()
        });
        assert!(in_use(&stage, None, now), "a device sends it");
        stage.lighting_outputs[0].enabled = false;
        assert!(!in_use(&stage, None, now), "that device is off");
        stage.lighting_outputs[0].enabled = true;
        stage.spatial.bypass = true;
        assert!(
            !in_use(&stage, Some(now), now),
            "bypass beats view and device"
        );
        let old: crate::stage::SpatialConfig = serde_json::from_str("{}").unwrap();
        assert!(!old.bypass, "a set from before runs as it did");
    }

    /// Only the projectors the Source names are in the scene, and a chosen
    /// one that's gone stays chosen rather than rebuilding every frame.
    #[test]
    fn the_source_names_the_scene_s_projectors() {
        let mut stage = KovvbojStage::default();
        for name in ["Left", "Right"] {
            stage.projectors.push(crate::stage::KovvbojProjector {
                name: name.into(),
                ..Default::default()
            });
        }
        assert!(scene_projectors(&stage).is_empty(), "Master: none");
        stage.spatial.source = SpatialSource::Projectors;
        assert_eq!(scene_projectors(&stage), ["Left", "Right"]);
        stage.spatial.projector = Some("Right".into());
        assert_eq!(scene_projectors(&stage), ["Right"]);
        stage.spatial.projector = Some("Gone".into());
        assert_eq!(scene_projectors(&stage), ["Gone"], "stable, a stand-in");
    }

    /// One projector is saved beside `"Projectors"`, not as a new variant: a
    /// KOVVBOJ that predates it must still load the set, or it would fall
    /// back to an empty stage and save over the user's.
    #[test]
    fn one_projector_saves_in_a_form_older_versions_read() {
        let config = crate::stage::SpatialConfig {
            source: SpatialSource::Projectors,
            projector: Some("Left".into()),
            ..Default::default()
        };
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["source"], "Projectors", "a variant 0.3.1 knows");
        assert_eq!(json["projector"], "Left");
        let old: crate::stage::SpatialConfig =
            serde_json::from_str(r#"{"source":"Projectors"}"#).unwrap();
        assert_eq!(
            old.projector, None,
            "a set from before reads as all of them"
        );
    }
}

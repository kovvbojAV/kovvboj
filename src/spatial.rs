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

use std::sync::{Mutex, OnceLock};

use rustjay_lighting::{DmxFrame, PatchSpan};
use rustjay_spatial::{
    SceneOptions, SpatialScene,
    model::SpatialModel,
    probe::{FULL_CROP, ProbeOptions},
};

use crate::stage::{
    KovvbojStage, KovvbojSurface, OrbitCamera, SpatialPatch, SpatialSource, SurfaceSource,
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
    /// Its footprint: RGB per pixel, and a dimmer.
    pub channels: usize,
}

/// The scene and what it was last told. Not saved: rebuilt from
/// `stage.spatial` whenever a set loads.
#[derive(Default)]
pub struct SpatialRuntime {
    /// Bevy's world is `Send` but not `Sync`; the app state has to be both.
    scene: Option<Mutex<SpatialScene>>,
    /// The model path the scene was built from: a different one rebuilds it.
    loaded: String,
    /// What the scene was last told, so it is told again only on a change.
    camera: Option<OrbitCamera>,
    preview: Option<bool>,
    patch: Option<SpatialPatch>,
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
    /// Whether the chosen source had a picture this frame.
    pub source_live: bool,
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

    /// The channels the rig takes at its current patch, for a lighting
    /// device's overlap check.
    pub fn spans(&self, owner: &str) -> Vec<PatchSpan> {
        self.fixtures
            .iter()
            .map(|f| PatchSpan {
                owner: owner.to_string(),
                detail: format!("3D {}", f.name),
                universe: f.universe,
                start: f.channel,
                end: f.channel + f.channels as u16 - 1,
            })
            .collect()
    }

    /// Write the rig's newest DMX over `frame`, a lighting device's: only its
    /// fixtures' channels, so the device's segments keep theirs.
    pub fn overlay(&self, frame: &mut DmxFrame) {
        let Some(scene) = &self.scene else {
            return;
        };
        let scene = scene.lock().unwrap_or_else(|e| e.into_inner());
        overlay(frame, scene.probes().latest_frame(), &self.fixtures);
    }
}

fn overlay(frame: &mut DmxFrame, rig: &DmxFrame, fixtures: &[FixtureRow]) {
    for f in fixtures {
        let Some(data) = rig.get(f.universe) else {
            continue;
        };
        // A fixture is never split across universes, so this stays in range.
        let span = f.channel as usize - 1..f.channel as usize - 1 + f.channels;
        frame.universe_mut(f.universe)[span.clone()].copy_from_slice(&data[span]);
    }
}

fn rows(scene: &SpatialScene) -> Vec<FixtureRow> {
    scene
        .probes()
        .layout
        .fixtures
        .iter()
        .map(|f| FixtureRow {
            name: f.name.clone(),
            pixels: f.probe_count,
            universe: f.start_universe,
            channel: f.start_channel,
            channels: f.channel_count(),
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
) {
    let config = &stage.spatial;
    if config.model_path != rt.loaded {
        load(rt, &config.model_path);
    }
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
    // offers the rig only to one device at a time.
    let patch = stage.lighting_outputs.iter().find_map(|o| o.spatial);
    if let Some(p) = patch
        && rt.patch != patch
    {
        scene.set_patch_start(p.start_universe, p.start_channel);
        rt.fixtures = rows(scene);
        rt.patch = patch;
    }
    scene.update(device, queue, show_time_seconds);
}

fn load(rt: &mut SpatialRuntime, path: &str) {
    rt.loaded = path.to_string();
    rt.scene = None;
    rt.fixtures.clear();
    rt.surfaces.clear();
    rt.camera = None;
    rt.preview = None;
    rt.patch = None;
    rt.error = None;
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
    };
    match SpatialModel::load(path).and_then(|model| SpatialScene::new(context, 0, Some(model), options)) {
        Ok(scene) => {
            rt.fixtures = rows(&scene);
            rt.surfaces = scene.surfaces().map(str::to_owned).collect();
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
    let config = &stage.spatial;
    let SpatialRuntime {
        scene,
        view,
        source_live,
        surfaces,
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
    };
    *source_live = source.is_some();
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

    /// The rig's fixtures land on their own channels and leave the device's
    /// segments alone, even in a universe they share.
    #[test]
    fn overlay_writes_only_the_rigs_channels() {
        let row = |universe, channel| FixtureRow {
            name: "LED".into(),
            pixels: 1,
            universe,
            channel,
            channels: 4,
        };
        let mut rig = DmxFrame::new();
        rig.universe_mut(1)[9..13].copy_from_slice(&[1, 2, 3, 255]);
        rig.universe_mut(2)[..4].copy_from_slice(&[4, 5, 6, 255]);
        let mut frame = DmxFrame::new();
        frame.universe_mut(1)[..3].copy_from_slice(&[9, 9, 9]);
        overlay(&mut frame, &rig, &[row(1, 10), row(2, 1)]);
        let one = frame.get(1).unwrap();
        assert_eq!(&one[..3], &[9, 9, 9]);
        assert_eq!(&one[9..13], &[1, 2, 3, 255]);
        assert_eq!(&frame.get(2).unwrap()[..4], &[4, 5, 6, 255]);
    }
}

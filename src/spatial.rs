//! The running rig behind STAGE's 3D layer.
//!
//! `stage.spatial` says what the rig is (a glTF of `LED_*` fixtures), what it
//! samples, how the view looks at it and where its DMX goes. This builds a
//! `rustjay_spatial::SpatialScene` from that, feeds it the chosen source each
//! frame, renders its camera into a texture the STAGE canvas shows, and sends
//! the evaluated pixels out when OUTPUT's 3D card says so.
//!
//! Everything that touches the scene runs on the render thread, from the root
//! plugin's `prepare` and `render`; the UI only edits `stage.spatial`.

use std::sync::{Mutex, OnceLock};

use rustjay_spatial::{
    Dest, SceneOptions, SpatialScene, model::SpatialModel, probe::ProbeOptions,
};

use crate::stage::{OrbitCamera, OutputType, SpatialConfig, SpatialOutput, SpatialSource};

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
    output: Option<(SpatialOutput, bool)>,
    view: Option<(wgpu::Texture, wgpu::TextureView)>,
    registered: bool,
    /// The 3D view's egui texture, once the host has registered it.
    pub view_id: Option<egui::TextureId>,
    /// Why the rig would not load, or its DMX would not start.
    pub error: Option<String>,
    /// The loaded rig's fixtures, in patch order.
    pub fixtures: Vec<FixtureRow>,
    /// Whether DMX is going out, for the OUTPUT card's light.
    pub sending: bool,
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
}

/// The probe options `output` asks for. The radial and noise fields are the
/// engine example's demonstration content, so KOVVBOJ shows only the source.
fn probe_options(output: &SpatialOutput) -> Result<ProbeOptions, String> {
    let mut options = ProbeOptions {
        projected_only: true,
        ..Default::default()
    };
    if !output.enabled {
        return Ok(options);
    }
    let art_net = output.output_type == OutputType::ArtNet;
    let ip = output.dest_ip.trim();
    let dest = if ip.is_empty() {
        if art_net { Dest::Broadcast } else { Dest::Multicast }
    } else {
        Dest::Unicast(
            ip.parse()
                .map_err(|_| format!("{ip:?} is not an IPv4 address"))?,
        )
    };
    if art_net {
        options.artnet = Some(dest);
    } else {
        options.sacn = Some(dest);
    }
    Ok(options)
}

/// Build, rebuild or drop the scene to match `config`, tell it what changed,
/// and step it. From the root plugin's `prepare`.
pub fn prepare(
    rt: &mut SpatialRuntime,
    config: &SpatialConfig,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    show_time_seconds: f64,
) {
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
    let wanted = (config.output.clone(), config.probe_preview);
    if rt.output.as_ref() != Some(&wanted) {
        scene.set_probe_preview(config.probe_preview);
        let applied = probe_options(&config.output)
            .and_then(|options| scene.set_probe_options(options).map_err(|e| format!("{e:#}")));
        match applied {
            Ok(()) => {
                rt.error = None;
                rt.sending = config.output.enabled;
            }
            // A bad destination leaves the previous one sending, so a half-typed
            // address does not drop the rig's output; say which it is.
            Err(e) if rt.sending => {
                rt.error = Some(format!("DMX: {e}; still sending to the last good address"))
            }
            Err(e) => rt.error = Some(format!("DMX: {e}; not sending")),
        }
        rt.output = Some(wanted);
    }
    scene.update(device, queue, show_time_seconds);
}

fn load(rt: &mut SpatialRuntime, path: &str) {
    rt.loaded = path.to_string();
    rt.scene = None;
    rt.fixtures.clear();
    rt.camera = None;
    rt.output = None;
    rt.sending = false;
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
    };
    match SpatialModel::load(path).and_then(|model| SpatialScene::new(context, 0, Some(model), options)) {
        Ok(scene) => {
            rt.fixtures = scene
                .probes()
                .layout
                .fixtures
                .iter()
                .map(|f| FixtureRow {
                    name: f.name.clone(),
                    pixels: f.probe_count,
                    universe: f.start_universe,
                    channel: f.start_channel,
                })
                .collect();
            rt.scene = Some(Mutex::new(scene));
        }
        Err(e) => {
            log::warn!("[3D] could not load {path}: {e:#}");
            rt.error = Some(format!("{e:#}"));
        }
    }
}

/// Feed the scene this frame's source and render its camera into the view.
/// From the root plugin's `render`, after the mixer has drawn.
#[allow(clippy::too_many_arguments)]
pub fn render(
    rt: &mut SpatialRuntime,
    config: &SpatialConfig,
    mixer: &rustjay_mixer::Mixer,
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    queue: &wgpu::Queue,
    vertex_buffer: &wgpu::Buffer,
    show_time_seconds: f32,
) {
    let SpatialRuntime {
        scene,
        view,
        source_live,
        ..
    } = rt;
    let Some(scene) = scene.as_mut() else {
        return;
    };
    let scene = scene.get_mut().unwrap_or_else(|e| e.into_inner());
    let source = match &config.source {
        SpatialSource::Master => mixer.master_output(),
        SpatialSource::Deck(deck) => [crate::DECK_A, crate::DECK_B]
            .get(*deck)
            .and_then(|uuid| mixer.group_output(uuid)),
        SpatialSource::Layer(uuid) => mixer.channel_texture(uuid),
    };
    *source_live = source.is_some();
    match source {
        // A texture's generation is unique across textures, so switching
        // sources always rebinds.
        Some(texture) => scene.bind_live_input(
            device,
            rustjay_core::EffectInput {
                view: &texture.view,
                sampler: &texture.sampler,
                generation: texture.generation,
                texture: Some(&texture.texture),
            },
        ),
        None => scene.show_fallback(device, encoder, queue, show_time_seconds),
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

    /// Off sends nothing; on picks the protocol's default destination when
    /// blank, a unicast address when given, and refuses anything else.
    #[test]
    fn output_settings_become_probe_options() {
        let mut out = SpatialOutput::default();
        let off = probe_options(&out).unwrap();
        assert!(off.artnet.is_none() && off.sacn.is_none() && off.projected_only);

        out.enabled = true;
        let blank = probe_options(&out).unwrap();
        assert!(matches!(blank.artnet, Some(Dest::Broadcast)) && blank.sacn.is_none());

        out.output_type = OutputType::Sacn;
        out.dest_ip = "10.0.0.7".into();
        let sacn = probe_options(&out).unwrap();
        assert!(sacn.artnet.is_none());
        assert!(matches!(sacn.sacn, Some(Dest::Unicast(ip)) if ip == std::net::Ipv4Addr::new(10, 0, 0, 7)));

        out.dest_ip = "10.0.0.x".into();
        assert!(probe_options(&out).is_err());
    }
}

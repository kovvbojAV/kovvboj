//! The projection stages KOVVBOJ wraps around the engine's, each reading its
//! settings from a sync the UI writes: a headless output's source, the dome,
//! edge blending, and a deck's pop-out window.

use super::SourceSync;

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
        let (override_view, version, uv_scale, uv_offset, uv_crop, dim) = {
            let g = self.sync.lock().unwrap_or_else(|e| e.into_inner());
            (
                g.override_view.clone(),
                g.version,
                g.uv_scale,
                g.uv_offset,
                g.uv_crop,
                g.dim,
            )
        };
        // A layer's own texture is drawn before the mixer's Master Dim, so the
        // dim is applied here; the master already carries it (#69).
        self.blit
            .set_gain(if override_view.is_some() { dim } else { 1.0 });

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
    use super::super::{KovvbojSurfacesStage, SourceSync, SurfaceLayer};
    use super::KovvbojSourceStage;
    use std::sync::{Arc, Mutex};

    fn now<F: std::future::Future>(f: F) -> F::Output {
        let mut f = std::pin::pin!(f);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        loop {
            if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    /// An 8×8 texture of one BGRA colour, and a view of it.
    fn solid(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        bgra: [u8; 4],
    ) -> (wgpu::Texture, Arc<wgpu::TextureView>) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 8,
                height: 8,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &bgra.repeat(64),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(32),
                rows_per_image: None,
            },
            texture.size(),
        );
        let view = Arc::new(texture.create_view(&Default::default()));
        (texture, view)
    }

    /// The bug (#69): a headless output fed from a layer draws that layer's
    /// own texture, before the mixer's Master Dim, so it stayed lit at Dim 0
    /// (on NDI, Syphon, Spout). It's dimmed (colour and alpha) on its way out
    /// now, and one fed from the master, dimmed already, isn't dimmed twice.
    /// GPU test: opt in with `RUSTJAY_GPU_TESTS=1`.
    #[test]
    fn master_dim_reaches_a_headless_output_on_a_layer_once() {
        if std::env::var("RUSTJAY_GPU_TESTS").as_deref() != Ok("1") {
            eprintln!("RUSTJAY_GPU_TESTS != 1, skipping the headless dim GPU test");
            return;
        }
        let instance = wgpu::Instance::default();
        let adapter = now(instance.request_adapter(&Default::default())).expect("an adapter");
        let (device, queue) = now(adapter.request_device(&Default::default())).expect("a device");
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let (master_texture, master) = solid(&device, &queue, format, [100, 100, 100, 255]);
        let (_layer_texture, layer) = solid(&device, &queue, format, [200, 150, 100, 255]);
        let draw = |view: Option<Arc<wgpu::TextureView>>, dim: f32| {
            let sync = SourceSync {
                override_view: view,
                dim,
                ..Default::default()
            };
            let stage = KovvbojSourceStage::new(&device, format, Arc::new(Mutex::new(sync)));
            let mut out =
                rustjay_projection::HeadlessOutput::new(&device, 8, 8, vec![Box::new(stage)]);
            out.render(&device, &queue, &master, Some(&master_texture), [8, 8]);
            let start = std::time::Instant::now();
            while out.latest_frame().is_none() && start.elapsed().as_secs() < 5 {
                out.poll_readback(&device);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let px = out.latest_frame().expect("a readback");
            [px[0], px[1], px[2], px[3]]
        };
        let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1);
        let dark = draw(Some(layer.clone()), 0.0);
        assert_eq!(
            dark,
            [0, 0, 0, 0],
            "a headless output on a layer is lit at Dim 0"
        );
        let master_px = draw(None, 0.0);
        assert!(
            near(master_px, [100, 100, 100, 255]),
            "the master was dimmed twice: {master_px:?}"
        );
    }

    /// The bug (#60): Master Dim scales what mixes into the master, but a
    /// projector surface on a layer draws that layer's own texture, so it
    /// stayed lit at Dim 0. It's dimmed on its way out now, and a surface on
    /// the master, which the mixer has dimmed already, isn't dimmed twice.
    /// GPU test: opt in with `RUSTJAY_GPU_TESTS=1`, as the engine's are.
    #[test]
    fn master_dim_reaches_a_projector_surface_on_a_layer_once() {
        if std::env::var("RUSTJAY_GPU_TESTS").as_deref() != Ok("1") {
            eprintln!("RUSTJAY_GPU_TESTS != 1, skipping the surface dim GPU test");
            return;
        }
        let instance = wgpu::Instance::default();
        let adapter = now(instance.request_adapter(&Default::default())).expect("an adapter");
        let (device, queue) = now(adapter.request_device(&Default::default())).expect("a device");
        // The headless output's own format, whatever the working one is.
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let (master_texture, master) = solid(&device, &queue, format, [100, 100, 100, 255]);
        let (_layer_texture, layer) = solid(&device, &queue, format, [200, 150, 100, 255]);
        let draw = |view: Option<Arc<wgpu::TextureView>>, dim: f32| {
            let sync = SourceSync {
                layers: vec![SurfaceLayer {
                    view,
                    ..Default::default()
                }],
                dim,
                ..Default::default()
            };
            let stage = KovvbojSurfacesStage::new(format, Arc::new(Mutex::new(sync)));
            let mut out =
                rustjay_projection::HeadlessOutput::new(&device, 8, 8, vec![Box::new(stage)]);
            out.render(&device, &queue, &master, Some(&master_texture), [8, 8]);
            let start = std::time::Instant::now();
            while out.latest_frame().is_none() && start.elapsed().as_secs() < 5 {
                out.poll_readback(&device);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let px = out.latest_frame().expect("a readback");
            [px[0], px[1], px[2], px[3]]
        };
        let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1);
        let dark = draw(Some(layer.clone()), 0.0);
        assert_eq!(
            dark,
            [0, 0, 0, 255],
            "a surface on a layer is dark at Dim 0"
        );
        let half = draw(Some(layer.clone()), 0.5);
        assert!(
            near(half, [100, 75, 50, 255]),
            "and half at Dim 0.5: {half:?}"
        );
        let master = draw(None, 0.0);
        assert_eq!(
            master,
            [100, 100, 100, 255],
            "the master's isn't dimmed twice"
        );
    }
}

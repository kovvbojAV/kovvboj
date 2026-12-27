//! Syphon source — receives frames from a Syphon server (macOS).
//!
//! Wraps `rustjay_io::SyphonInputReceiver` as an `EffectInstance` for use in a deck.

use rustjay_core::{EffectInput, EffectInstance, EngineState, RenderCtx, RenderTarget};
use rustjay_mixer::BlitPipeline;

/// Renders live Syphon frames to the target.
pub struct SyphonSource {
    receiver: rustjay_io::SyphonInputReceiver,
    server_name: String,
    server_uuid: String,
    /// Connected and still connected: false until the first connect, and
    /// again once the publisher quits or restarts, which retries by name.
    initialized: bool,
    /// When to try connecting again. Retrying every frame costs ~4% of a core
    /// and floods the log at 60 lines a second while the publisher is down.
    next_attempt: std::time::Instant,
    /// When the last new frame arrived, and when to next look for the
    /// server in the directory: see `prepare`.
    last_frame: std::time::Instant,
    next_listing: std::time::Instant,
    pipeline: BlitPipeline,
}

/// How long to wait between connection attempts while the server is absent.
const RETRY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);

/// How long without a new frame before checking the server is still there.
/// A publisher that sends only on change can go quiet for longer, which is
/// fine: a listed server is left alone.
const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(2);

impl SyphonSource {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        server_name: impl Into<String>,
        server_uuid: impl Into<String>,
    ) -> Self {
        let server_name = server_name.into();
        let server_uuid = server_uuid.into();
        let mut receiver = rustjay_io::SyphonInputReceiver::new();
        receiver.initialize(device, queue);
        let pipeline = BlitPipeline::new(device, rustjay_core::working_format());
        Self {
            receiver,
            server_name,
            server_uuid,
            initialized: false,
            next_attempt: std::time::Instant::now(),
            last_frame: std::time::Instant::now(),
            next_listing: std::time::Instant::now(),
            pipeline,
        }
    }
}

impl EffectInstance for SyphonSource {
    fn prepare(&mut self, _engine: &EngineState, device: &wgpu::Device, queue: &wgpu::Queue) {
        // The publisher quit or restarted: reconnect. `connect_by_uuid` falls
        // back to the name, as a restarted publisher has a new UUID.
        if self.initialized && !self.receiver.is_connected() {
            log::warn!(
                "[SyphonSource] '{}' went away — reconnecting",
                self.server_name
            );
            self.initialized = false;
            self.next_attempt = std::time::Instant::now() + RETRY_INTERVAL;
        }
        if !self.initialized && std::time::Instant::now() >= self.next_attempt {
            match self
                .receiver
                .connect_by_uuid(&self.server_uuid, &self.server_name)
            {
                Err(e) => {
                    self.next_attempt = std::time::Instant::now() + RETRY_INTERVAL;
                    log::warn!("[SyphonSource] Failed to connect: {}", e);
                }
                _ => {
                    self.initialized = true;
                    self.last_frame = std::time::Instant::now();
                    log::info!("[SyphonSource] Connected to '{}'", self.server_name);
                }
            }
        }
        let now = std::time::Instant::now();
        if self.receiver.try_receive_texture(device, queue) {
            self.last_frame = now;
        }
        // A publisher that crashed or was force-quit never retires its server,
        // so the client stays "valid" and the layer froze for good (#48).
        // After a while with no frame, look for the server once a second: gone
        // from the directory means gone, so reconnect.
        if self.initialized
            && now.duration_since(self.last_frame) > STALE_AFTER
            && now >= self.next_listing
        {
            self.next_listing = now + RETRY_INTERVAL;
            let listed = self.receiver.connected_uuid().is_none_or(|uuid| {
                let servers = rustjay_io::SyphonDiscovery::new().discover_servers();
                servers.iter().any(|s| s.uuid == uuid)
            });
            if !listed {
                log::warn!(
                    "[SyphonSource] '{}' left the directory without retiring — reconnecting",
                    self.server_name
                );
                self.initialized = false;
                self.next_attempt = now;
            }
        }
    }

    fn render_to(
        &mut self,
        ctx: &mut RenderCtx<'_>,
        _inputs: &[EffectInput<'_>],
        target: RenderTarget<'_>,
        _engine: &EngineState,
    ) {
        // Not gated on `initialized`: while reconnecting, the last frame stays up.
        if let Some(tex) = self.receiver.output_texture() {
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            // Opaque: a Syphon publisher that writes only RGB leaves alpha at
            // the shared surface's initial zero, which composites to nothing.
            self.pipeline.blit_opaque(
                ctx.device,
                ctx.encoder,
                &view,
                target.view,
                ctx.vertex_buffer,
            );
        }
    }
}

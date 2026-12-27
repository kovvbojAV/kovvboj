//! Publishing what each projector and headless output draws, frame by
//! frame: their [`crate::stage::SourceSync`]s, read by the stage chains.

use rustjay_mixer::Mixer;

/// Publish the layers a projector's [`crate::stage::KovvbojSurfacesStage`] draws, one
/// per assigned surface. A layer whose source and generation are unchanged
/// keeps its texture view, so the stage's bind groups survive; the version is
/// bumped only when something actually moved.
pub(crate) fn sync_surface_layers(
    sync: &std::sync::Arc<std::sync::Mutex<crate::stage::SourceSync>>,
    surfaces: &[&crate::stage::KovvbojSurface],
    mixer: &Mixer,
) {
    use crate::stage::{SurfaceLayer, SurfaceSource};
    let Ok(mut g) = sync.lock() else { return };
    // Read every frame, not part of `version`: a surface on a layer draws it
    // before the mixer's dim, so the stage applies it (#60).
    g.dim = mixer.master_dim.clamp(0.0, 1.0);
    let layers: Vec<SurfaceLayer> = surfaces
        .iter()
        .enumerate()
        .map(|(i, surf)| {
            let source_key = Some(surf.source.label());
            let output_generation = match &surf.source {
                SurfaceSource::Channel(uuid) => mixer.channel_texture(uuid).map(|t| t.generation),
                _ => None,
            };
            let view = match g.layers.get(i) {
                Some(prev)
                    if prev.source_key == source_key
                        && prev.output_generation == output_generation =>
                {
                    prev.view.clone()
                }
                // Master, Domemaster and (for now) Deck sample the stage input.
                _ => match &surf.source {
                    SurfaceSource::Channel(uuid) => mixer.channel_texture(uuid).map(|tex| {
                        std::sync::Arc::new(
                            tex.texture
                                .create_view(&wgpu::TextureViewDescriptor::default()),
                        )
                    }),
                    _ => None,
                },
            };
            SurfaceLayer {
                view,
                source_key,
                output_generation,
                uv_crop: surf.uv_crop_rect,
                warp: surf.warp.clone(),
            }
        })
        .collect();
    if g.layers != layers {
        g.layers = layers;
        g.version = g.version.wrapping_add(1);
    }
}

/// Point a headless output's source stage at the surface assigned to it.
///
/// Projectors used this too before they could draw several surfaces — see
/// [`sync_surface_layers`]. Until it was factored out only projectors consumed
/// their `surface_index`, so a surface assigned to a headless output was
/// stored, saved, and then ignored while the output emitted the raw master.
fn sync_surface_source(
    sync: &std::sync::Arc<std::sync::Mutex<crate::stage::SourceSync>>,
    surface: Option<&crate::stage::KovvbojSurface>,
    mixer: &Mixer,
) {
    use crate::stage::SurfaceSource;

    let source_key = surface.map(|s| s.source.label());
    // Cropping is driven solely by the surface's `uv_crop_rect`
    // (its position/size box over the master, kept in sync with
    // the surface rectangle in the Stage tab). The cropped region
    // fills the output quad, matching the Stage-tab canvas.
    let uv_scale = [1.0, 1.0];
    let uv_offset = [0.0, 0.0];
    let uv_crop = surface
        .map(|s| s.uv_crop_rect)
        .unwrap_or([0.0, 0.0, 1.0, 1.0]);
    // Current generation of the routed source texture. A channel's
    // output ping-pongs between two physical buffers as its FX-chain
    // parity changes, so the cached view must be rebuilt when this
    // moves — otherwise the surface samples a stale buffer and the
    // FX appear to toggle at random.
    let current_gen = surface.and_then(|surf| match &surf.source {
        SurfaceSource::Channel(uuid) => mixer.channel_texture(uuid).map(|t| t.generation),
        _ => None,
    });
    let (needs_update, override_view) = if let Ok(g) = sync.lock() {
        let source_changed = g.source_key.as_ref() != source_key.as_ref();
        let uv_changed = g.uv_scale != uv_scale || g.uv_offset != uv_offset || g.uv_crop != uv_crop;
        let gen_changed = g.output_generation != current_gen;
        if !source_changed && !uv_changed && !gen_changed {
            // Nothing changed — keep current state.
            (false, g.override_view.clone())
        } else {
            // Source or UV changed — compute new view.
            let view = match surface {
                Some(surf) => match &surf.source {
                    SurfaceSource::Master => None,
                    SurfaceSource::Channel(uuid) => mixer.channel_texture(uuid).map(|tex| {
                        std::sync::Arc::new(
                            tex.texture
                                .create_view(&wgpu::TextureViewDescriptor::default()),
                        )
                    }),
                    SurfaceSource::Deck { .. } => {
                        log::warn!(
                            "Deck source routing not yet implemented, falling back to Master"
                        );
                        None
                    }
                    SurfaceSource::Domemaster => None,
                },
                None => None,
            };
            (true, view)
        }
    } else {
        (false, None)
    };
    if needs_update && let Ok(mut g) = sync.lock() {
        g.source_key = source_key;
        g.override_view = override_view;
        g.output_generation = current_gen;
        g.uv_scale = uv_scale;
        g.uv_offset = uv_offset;
        g.uv_crop = uv_crop;
        g.version = g.version.wrapping_add(1);
    }
}

/// Publish what each headless output draws: its assigned surface, routed the
/// same way as a projector's, now that they run a real stage chain rather than
/// a passthrough; and Master Dim, for one drawing a layer's own texture (#69),
/// on every sync, not only the enabled ones the routing indexes, so none is
/// left holding an old dim.
pub(crate) fn sync_headless_sources(stage: &crate::stage::KovvbojStage, mixer: &Mixer) {
    let dim = mixer.master_dim.clamp(0.0, 1.0);
    for sync in &stage.headless_source_syncs {
        sync.lock().map(|mut g| g.dim = dim).ok();
    }
    let enabled = stage
        .headless_outputs
        .iter()
        .filter(|hl| hl.enabled && hl.pushed);
    for (hl, sync) in enabled.zip(&stage.headless_source_syncs) {
        let surface = hl
            .surface_index
            .and_then(|i| stage.surfaces.get(i))
            .or_else(|| stage.surfaces.first());
        sync_surface_source(sync, surface, mixer);
    }
}

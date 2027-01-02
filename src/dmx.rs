//! A lighting output's DMX: the atlas its segments are sampled through, and
//! the bytes each sampled pixel becomes.

/// `color` scaled by `factor` of Master Dim, for pixels the mixer hasn't
/// dimmed: a deck's, a layer's or the fallback's (#38). Through `brightness`,
/// so it darkens every profile, not just one with a Dimmer channel. Raised to
/// the output's `gamma`, as the mixer's dim of the master is before the
/// gamma, so both follow the same curve.
pub(crate) fn dimmed(
    color: &rustjay_lighting::SegmentColor,
    factor: f32,
    gamma: f32,
) -> rustjay_lighting::SegmentColor {
    rustjay_lighting::SegmentColor {
        brightness: color.brightness * factor.max(0.0).powf(gamma),
        ..*color
    }
}

/// Resolve the normalized region a segment samples: the referenced surface's
/// `uv_crop_rect` when `source_surface` is set (and found), otherwise the
/// segment's own `region`.
pub(crate) fn segment_region(
    seg: &crate::stage::LightingSegment,
    surfaces: &[crate::stage::KovvbojSurface],
) -> [f32; 4] {
    match &seg.source_surface {
        Some(uuid) => surfaces
            .iter()
            .find(|s| &s.uuid == uuid)
            .map(|s| s.uv_crop_rect)
            .unwrap_or(seg.region),
        None => seg.region,
    }
}

/// The mixer channel a segment samples instead of the master composite: the
/// one its source surface is routed to, when it names a surface and that
/// surface is on a channel. Master/Domemaster/Deck surfaces sample the master
/// at the surface's crop (deck routing is not implemented, as for projectors).
pub(crate) fn segment_channel<'a>(
    seg: &crate::stage::LightingSegment,
    surfaces: &'a [crate::stage::KovvbojSurface],
) -> Option<&'a str> {
    let uuid = seg.source_surface.as_ref()?;
    let surf = surfaces.iter().find(|s| &s.uuid == uuid)?;
    match &surf.source {
        crate::stage::SurfaceSource::Channel(ch) => Some(ch),
        _ => None,
    }
}

/// Build the atlas layout that packs all of an output's segments.
pub(crate) fn output_atlas_layout(
    output: &crate::stage::LightingOutput,
    surfaces: &[crate::stage::KovvbojSurface],
) -> rustjay_projection::AtlasLayout {
    let segs: Vec<_> = output
        .segments
        .iter()
        .map(|s| {
            (
                [s.grid[0].max(1) as u32, s.grid[1].max(1) as u32],
                segment_region(s, surfaces),
            )
        })
        .collect();
    rustjay_projection::AtlasLayout::from_segments(segs)
}

/// Map a BGRA8 atlas readback into a [`rustjay_lighting::DmxFrame`] for a
/// lighting output. M3: multi-segment, profile-driven, scan-order aware.
pub(crate) fn build_dmx_frame(
    output: &crate::stage::LightingOutput,
    profiles: &[crate::stage::FixtureProfile],
    bgra: &[u8],
    layout: &rustjay_projection::AtlasLayout,
    own_source: &[bool],
    dim: f32,
) -> rustjay_lighting::DmxFrame {
    let mut frame = rustjay_lighting::DmxFrame::new();
    for (i, (tile, seg)) in layout.tiles.iter().zip(&output.segments).enumerate() {
        if !seg.enabled {
            continue;
        }
        let profile = profiles
            .iter()
            .find(|p| p.id == seg.profile)
            .unwrap_or_else(|| {
                log::warn!(
                    "[Lighting] profile '{}' not found; falling back to RGB",
                    seg.profile
                );
                profiles
                    .first()
                    .expect("at least one fixture profile must exist")
            });

        let pixels = rustjay_lighting::demux_tile(
            bgra,
            layout.size[0],
            [tile.offset[0], tile.offset[1]],
            [tile.size[0], tile.size[1]],
            seg.scan,
        );

        // A segment that sampled its own layer, not the master, took it before
        // the mixer's dim, so Master Dim is applied here instead.
        let factor = match own_source.get(i) {
            Some(true) => dim.clamp(0.0, 1.0),
            _ => 1.0,
        };
        let color = dimmed(&seg.color, factor, output.gamma);
        let footprint = profile.footprint();
        let mut fixtures = Vec::with_capacity(pixels.len() * footprint);
        for pixel in pixels {
            fixtures.extend_from_slice(&rustjay_lighting::color_pipeline(
                pixel,
                output.gamma,
                &color,
                profile,
            ));
        }

        let start_universe = match output.output_type {
            crate::stage::OutputType::Sacn => seg.start_universe.max(1),
            _ => seg.start_universe,
        };
        rustjay_lighting::pack_fixtures(
            &mut frame,
            footprint,
            &fixtures,
            start_universe,
            seg.start_channel,
        );
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artnet_output_packs_a_frame_into_universe_zero() {
        let output = crate::stage::LightingOutput {
            output_type: crate::stage::OutputType::ArtNet,
            segments: vec![crate::stage::LightingSegment {
                grid: [1, 1],
                start_universe: 0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let layout =
            rustjay_projection::AtlasLayout::from_segments(vec![([1, 1], [0.0, 0.0, 1.0, 1.0])]);
        let frame = build_dmx_frame(
            &output,
            &crate::stage::builtin_fixture_profiles(),
            &[0, 0, 255, 255],
            &layout,
            &[false],
            1.0,
        );
        assert_eq!(
            &frame.get(0).expect("Art-Net universe 0")[..3],
            &[255, 0, 0]
        );
        assert!(frame.get(1).is_none());
    }

    /// The bug (#38): Master Dim scales only what mixes into the master, so a
    /// segment that samples a layer stayed lit at Dim 0. Its DMX is dimmed
    /// instead, on the master's curve; a segment on the master is dimmed once,
    /// by the mixer.
    #[test]
    fn master_dim_reaches_a_segment_on_its_own_layer_once() {
        use crate::stage::LightingSegment;
        let segment = |start_channel| LightingSegment {
            grid: [1, 1],
            start_universe: 0,
            start_channel,
            ..Default::default()
        };
        let output = crate::stage::LightingOutput {
            output_type: crate::stage::OutputType::ArtNet,
            segments: vec![segment(1), segment(4)],
            ..Default::default()
        };
        let layout = output_atlas_layout(&output, &[]);
        let send = |bgra: &[u8], dim| {
            let px = bgra.repeat((layout.size[0] * layout.size[1]) as usize);
            let profiles = crate::stage::builtin_fixture_profiles();
            let frame = build_dmx_frame(&output, &profiles, &px, &layout, &[true, false], dim);
            frame.get(0).expect("Art-Net universe 0")[..6].to_vec()
        };
        let white = send(&[255; 4], 0.0);
        assert_eq!(&white[..3], &[0, 0, 0], "the layer's segment is dark");
        assert_eq!(&white[3..], &[255, 255, 255], "the master's is dimmed once");
        // At Dim 0.5 the layer's segment reads as the master's does, whose
        // pixels the mixer halved before the output's gamma.
        let half = send(&[255; 4], 0.5);
        let mixed = send(&[128, 128, 128, 255], 1.0);
        assert!(half[0].abs_diff(mixed[3]) <= 1, "{half:?} vs {mixed:?}");
    }
}

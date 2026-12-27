//! Lighting outputs' plumbing: building a DMX sender for an output's
//! protocol and transport, a calibration's universes left out of a frame, and
//! the LED surface's map, loaded and sampled.

/// Spawn a DMX transmitter for a lighting output's protocol + transport config.
pub(crate) fn build_dmx_sender(
    output_type: &crate::stage::OutputType,
    transport: &crate::stage::LightingTransport,
) -> std::io::Result<rustjay_lighting::DmxSender> {
    use crate::stage::OutputType;
    use rustjay_lighting::{ArtNetTransport, Dest, DmxTransport, SacnTransport};

    let default_dest = |t: &OutputType| match t {
        OutputType::ArtNet => Dest::Broadcast,
        _ => Dest::Multicast,
    };
    let dest = if transport.dest_ip.trim().is_empty() {
        default_dest(output_type)
    } else {
        match transport.dest_ip.trim().parse::<std::net::Ipv4Addr>() {
            Ok(ip) => Dest::Unicast(ip),
            Err(_) => default_dest(output_type),
        }
    };

    let tx: Box<dyn DmxTransport> = match output_type {
        OutputType::ArtNet => Box::new(ArtNetTransport::new(dest)?),
        _ => Box::new(SacnTransport::new(dest, transport.priority, "KOVVBOJ")?),
    };
    Ok(rustjay_lighting::DmxSender::spawn(tx, transport.fps))
}

/// `frame` without `skip`'s universes, so its sender stops sending them.
pub(crate) fn without_universes(
    frame: &rustjay_lighting::DmxFrame,
    skip: &[u16],
) -> rustjay_lighting::DmxFrame {
    let mut kept = rustjay_lighting::DmxFrame::new();
    for (universe, data) in frame.iter().filter(|(u, _)| !skip.contains(u)) {
        kept.set(universe, *data);
    }
    kept
}

/// An LED map loaded for sending: its sampler, and the channels it takes.
pub type LedMapSend = (rustjay_ledmap::PointMap, Vec<rustjay_lighting::PatchSpan>);

/// An LED map file as loaded: its path and when it was last written. A
/// re-calibration writes the same path, and a map that failed to load can be
/// fixed in place, so the path alone isn't enough to reload on (#40).
pub type LedMapKey = (String, Option<std::time::SystemTime>);

/// The key `led_map` is held under for the map at `path` now.
/// ponytail: one `stat` a frame while an output carries the map; throttle it
/// if a map on a slow network volume ever shows up in a profile.
pub fn led_map_key(path: &str) -> LedMapKey {
    let written = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    (path.to_string(), written)
}

/// Sample the LED surface for the lighting output that carries it: one tile
/// over the part of the canvas its map is placed on, at canvas resolution,
/// read back and looked up at each LED. Returns its DMX and the channels it
/// takes; `None` while no output carries it, or before the first readback.
pub(crate) fn sample_led_map(
    stage: &crate::stage::KovvbojStage,
    led_map: &mut Option<(LedMapKey, Option<LedMapSend>)>,
    led_sampler: &mut Option<rustjay_projection::SamplerId>,
    sub: &mut rustjay_engine::ProjectionSubsystem,
    active: &mut std::collections::HashSet<rustjay_projection::SamplerId>,
) -> Option<(rustjay_lighting::DmxFrame, Vec<rustjay_lighting::PatchSpan>)> {
    let carried = stage.lighting_outputs.iter().any(|o| o.led_map);
    let Some(led) = stage.led_surface.as_ref().filter(|_| carried) else {
        // Left out of `active`, the sampler is dropped as stale.
        *led_sampler = None;
        return None;
    };
    let key = led_map_key(&led.path);
    if led_map.as_ref().is_none_or(|(held, _)| *held != key) {
        let loaded = rustjay_ledmap::LedMap::load(&led.path)
            .inspect_err(|e| log::warn!("[LED] could not load {}: {e:#}", led.path))
            .ok()
            .map(|map| {
                let spans = crate::stage::led_map_spans(&map, "LED");
                (rustjay_ledmap::PointMap::from_ledmap(&map), spans)
            });
        *led_map = Some((key, loaded));
    }
    let (size, region, quad) = led_tile(&led.quad, stage.canvas_size);
    let layout = rustjay_projection::AtlasLayout::from_segments([(size, region)]);
    let id = match *led_sampler {
        Some(id) => {
            sub.update_pixel_sampler(id, layout);
            id
        }
        None => *led_sampler.insert(sub.add_pixel_sampler(layout)?),
    };
    active.insert(id);
    let (px, layout) = sub.pixel_sampler_atlas(id)?;
    // Mid-resize, the newest readback can still be the old size.
    let tile = layout.tiles.first()?;
    if px.len() != (layout.size[0] * layout.size[1] * 4) as usize {
        return None;
    }
    let bgra = rustjay_lighting::demux_tile(
        px,
        layout.size[0],
        tile.offset,
        tile.size,
        rustjay_lighting::ScanOrder::default(),
    )
    .concat();
    let (_, Some((map, spans))) = led_map.as_mut()? else {
        return None;
    };
    map.set_placement(Some(quad));
    Some((
        map.sample(&bgra, size[0] as usize, size[1] as usize),
        spans.clone(),
    ))
}

/// The tile an LED map is sampled through: its size in pixels (the placed
/// quad's bounding box at canvas resolution, at most 2048 a side), its region
/// on the canvas, and the quad in the tile's own 0–1 coordinates.
pub(crate) fn led_tile(
    quad: &[[f32; 2]; 4],
    canvas: [u32; 2],
) -> ([u32; 2], [f32; 4], [[f32; 2]; 4]) {
    let lo = quad
        .iter()
        .fold([1.0f32; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]);
    let hi = quad
        .iter()
        .fold([0.0f32; 2], |m, p| [m[0].max(p[0]), m[1].max(p[1])]);
    let lo = lo.map(|v| v.clamp(0.0, 1.0));
    let hi = [hi[0].clamp(lo[0], 1.0), hi[1].clamp(lo[1], 1.0)];
    let span = [(hi[0] - lo[0]).max(1e-6), (hi[1] - lo[1]).max(1e-6)];
    let size = [0, 1].map(|a| ((span[a] * canvas[a] as f32).ceil() as u32).clamp(1, 2048));
    let local = quad.map(|p| [(p[0] - lo[0]) / span[0], (p[1] - lo[1]) / span[1]]);
    (size, [lo[0], lo[1], hi[0], hi[1]], local)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An LED map rewritten in place (a re-calibration, or a broken map
    /// fixed) has a new key, so it's loaded again (#40).
    #[test]
    fn an_led_map_rewritten_in_place_is_reloaded() {
        let dir = std::env::temp_dir().join(format!("kv-ledmap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ledmap.json");
        let path_text = path.to_string_lossy().into_owned();
        let missing = led_map_key(&path_text);
        std::fs::write(&path, "{}").unwrap();
        let first = led_map_key(&path_text);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        file.set_modified(later).unwrap();
        let rewritten = led_map_key(&path_text);
        let _ = std::fs::remove_dir_all(&dir);
        assert_ne!(missing, first, "a map that appeared isn't loaded");
        assert_ne!(first, rewritten, "a map rewritten in place isn't reloaded");
    }

    /// A calibration's universes leave the frame; the rest stay as they were.
    #[cfg(feature = "projection")]
    #[test]
    fn without_universes_drops_only_those() {
        let mut frame = rustjay_lighting::DmxFrame::new();
        for u in 1..=3 {
            frame.universe_mut(u)[0] = u as u8;
        }
        let kept = without_universes(&frame, &[2]);
        let universes: Vec<_> = kept.iter().map(|(u, d)| (u, d[0])).collect();
        assert_eq!(universes, [(1, 1), (3, 3)]);
    }

    /// The LED tile is the placed quad's box at canvas resolution, clipped to
    /// the canvas, and the quad lands in the tile's corners.
    #[cfg(feature = "projection")]
    #[test]
    fn led_tile_covers_the_placed_quad_at_canvas_resolution() {
        let quad = [[0.25, 0.5], [0.75, 0.5], [0.75, 1.0], [0.25, 1.0]];
        let (size, region, local) = led_tile(&quad, [1920, 1080]);
        assert_eq!((size, region), ([960, 540], [0.25, 0.5, 0.75, 1.0]));
        assert_eq!(local, rustjay_ledmap::IDENTITY_QUAD);

        let off_left = [[-0.5, 0.0], [0.5, 0.0], [0.5, 1.0], [-0.5, 1.0]];
        let (size, region, local) = led_tile(&off_left, [1920, 1080]);
        assert_eq!((size, region), ([960, 1080], [0.0, 0.0, 0.5, 1.0]));
        assert_eq!(local[1], [1.0, 0.0]);
    }
}

//! Lighting outputs' plumbing: building a DMX sender for an output's
//! protocol and transport, a calibration's universes left out of a frame, and
//! the LED surface's map, loaded and sampled.

use crate::stage::{LightingTransport, OutputType};
use rustjay_projection::SamplerId;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What a lighting sender puts on the wire: its protocol, a unicast address
/// (`None` for the protocol's broadcast/multicast default), sACN's priority,
/// and the rate as the sender clamps it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wire {
    kind: OutputType,
    dest: Option<std::net::Ipv4Addr>,
    priority: u8,
    fps: f32,
}

/// The wire a sender built from these settings uses. An address that isn't
/// one falls back to the default, as `build_dmx_sender` does.
pub(crate) fn wire_as_built(kind: &OutputType, transport: &LightingTransport) -> Wire {
    Wire {
        kind: kind.clone(),
        dest: transport.dest_ip.trim().parse().ok(),
        priority: if *kind == OutputType::Sacn {
            transport.priority
        } else {
            0
        },
        fps: transport.fps.clamp(1.0, 60.0),
    }
}

/// The wire these settings ask for, or `None` while the address is half
/// typed (not empty, not an address): then the running sender is kept, rather
/// than one sending to the broadcast/multicast fallback a keystroke at a time.
pub(crate) fn wire(kind: &OutputType, transport: &LightingTransport) -> Option<Wire> {
    let text = transport.dest_ip.trim();
    let typed = text.is_empty() || text.parse::<std::net::Ipv4Addr>().is_ok();
    typed.then(|| wire_as_built(kind, transport))
}

/// How long changed settings must hold before their sender is rebuilt:
/// typing an address or dragging a value is one rebuild, not one per step.
const SETTLE: Duration = Duration::from_millis(400);

/// What each running lighting sender was built with, and a change of its
/// settings waiting to settle (#40).
#[derive(Default)]
pub struct SenderSettle {
    built: HashMap<SamplerId, Wire>,
    pending: HashMap<SamplerId, (Wire, Instant)>,
}

impl SenderSettle {
    /// `id`'s sender was built for `wire`.
    pub(crate) fn built(&mut self, id: SamplerId, wire: Wire) {
        self.built.insert(id, wire);
        self.pending.remove(&id);
    }

    /// Whether `id`'s running sender should give way to one for `now`: they
    /// differ, and `now` has held for [`SETTLE`]. Never while `now` is half
    /// typed (`None`), or before a sender was built.
    pub(crate) fn rebuild(&mut self, id: SamplerId, now: Option<&Wire>) -> bool {
        let built = self.built.get(&id);
        let Some(now) = now.filter(|now| built.is_some_and(|b| b != *now)) else {
            self.pending.remove(&id);
            return false;
        };
        match self.pending.get(&id) {
            Some((waiting, since)) if waiting == now => since.elapsed() >= SETTLE,
            _ => {
                self.pending.insert(id, (now.clone(), Instant::now()));
                false
            }
        }
    }
}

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
        // A map that won't load now (deleted, or read half-written) leaves the
        // one already playing in place: only if it's the same file, never
        // another surface's or another show's.
        let same_file = |((path, _), _): &(LedMapKey, Option<LedMapSend>)| *path == led.path;
        let playing = led_map.take().filter(same_file).and_then(|(_, map)| map);
        *led_map = Some((key, loaded.or(playing)));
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

    /// A sender is rebuilt once for settled settings: not while an address is
    /// half typed (that sent to the broadcast fallback a keystroke at a time),
    /// not on every step of a drag, and not for a change that doesn't reach
    /// the wire (#40).
    #[test]
    fn a_sender_is_rebuilt_once_its_settings_settle() {
        let id = SamplerId(7);
        let transport = |ip: &str, fps: f32| LightingTransport {
            dest_ip: ip.into(),
            fps,
            ..LightingTransport::default()
        };
        let artnet = OutputType::ArtNet;
        let mut settle = SenderSettle::default();
        settle.built(id, wire_as_built(&artnet, &transport("10.0.0.21", 44.0)));
        for typed in ["", "1", "10.", "10.0.0.", "10.0.0.2", "10.0.0.22"] {
            let now = wire(&artnet, &transport(typed, 44.0));
            assert!(
                !settle.rebuild(id, now.as_ref()),
                "rebuilt mid-edit at {typed:?}"
            );
        }
        let done = wire(&artnet, &transport("10.0.0.22", 44.0));
        assert!(
            !settle.rebuild(id, done.as_ref()),
            "rebuilt before it settled"
        );
        settle
            .pending
            .insert(id, (done.clone().unwrap(), Instant::now() - SETTLE));
        assert!(
            settle.rebuild(id, done.as_ref()),
            "a settled address wasn't applied"
        );
        settle.built(id, done.unwrap());
        let faster = wire(&artnet, &transport("10.0.0.22", 90.0));
        settle.built(id, wire_as_built(&artnet, &transport("10.0.0.22", 60.0)));
        assert!(
            !settle.rebuild(id, faster.as_ref()),
            "past the sender's 60 Hz isn't a change"
        );
        let half = wire(&artnet, &transport("10.0.0.", 60.0));
        assert!(half.is_none(), "a half-typed address counted");
    }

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

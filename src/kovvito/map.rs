//! A lighting output flattened into a kovvito box's `ledmap.json` v1
//! (rustjay-ledmap's `format.rs`): every LED it sends, at its own address,
//! at the point of the picture it shows in kovvboj.

use super::{Beam, box_name};
use std::collections::BTreeSet;

/// A lighting output flattened into the box's `ledmap.json`.
#[cfg(feature = "projection")]
#[derive(Debug)]
pub struct Map {
    /// `<name>.ledmap.json`: see [`box_name`].
    pub name: String,
    pub map: rustjay_ledmap::LedMap,
    /// The pictures its LEDs sample: "the master", "layer …", "deck A".
    pub pictures: BTreeSet<String>,
    /// "Art-Net" or "sACN": its universes are that protocol's, so the box
    /// has to send it too (the map doesn't say).
    pub protocol: &'static str,
    /// What kovvboj does with these LEDs that the box won't.
    pub warnings: Vec<String>,
    /// Whether a box could render at `PIXELS_SIZE=160x90` and keep every LED
    /// on a pixel of its own: see [`fits_small`].
    pub small: bool,
}

/// How many different pixels of a `w`×`h` picture `leds` sample, as a box's
/// `PointMap` picks them: the nearest, `round(u × (w − 1))`.
fn pixels(leds: &[rustjay_ledmap::Led], [w, h]: [u32; 2]) -> usize {
    let at = |c: f32, n: u32| (c.clamp(0.0, 1.0) * (n - 1) as f32).round() as u32;
    let set: std::collections::HashSet<_> = leds.iter().map(|l| (at(l.u, w), at(l.v, h))).collect();
    set.len()
}

/// Whether no two of `leds` that a box samples from different pixels at its
/// 320×180 would share one at 160×90. Then 160×90, a quarter of the pixels
/// to render, shows the same LEDs apart: a small or sparse rig's cheapest
/// setting.
pub fn fits_small(leds: &[rustjay_ledmap::Led]) -> bool {
    pixels(leds, [160, 90]) == pixels(leds, [320, 180])
}

/// The box's limits on a map (CheremyPixelPusher's `ledmap_summary`).
#[cfg(feature = "projection")]
const MAX_LEDS: usize = 20_000;
#[cfg(feature = "projection")]
const MAX_UNIVERSES: usize = 64;

/// One LED before it's numbered: where it samples, and its address.
#[cfg(feature = "projection")]
struct Point {
    uv: [f32; 2],
    universe: u16,
    channel: u16,
    order: String,
    /// A rig LED off its projector's beam: kovvboj sends it black, which a
    /// map can't say. It takes its channels from earlier LEDs, as kovvboj's
    /// does, then is left out.
    dark: bool,
}

/// A profile's colour order as a map writes it ("GRB", "RGBW"), or `None`
/// when it has channels a map can't carry (a dimmer, amber, pan…).
#[cfg(feature = "projection")]
fn order_of(profile: &rustjay_lighting::FixtureProfile) -> Option<String> {
    use rustjay_lighting::ChannelRole as R;
    profile
        .channels
        .iter()
        .map(|c| match c {
            R::Red => Some('R'),
            R::Green => Some('G'),
            R::Blue => Some('B'),
            R::White => Some('W'),
            _ => None,
        })
        .collect::<Option<String>>()
        .filter(|order| !order.is_empty())
}

/// What a box does with a white channel (CheremyPixelPusher
/// `pixels/src/main.rs`, `Tone`): `W = min(r,g,b)` taken out of R, G and B,
/// all of it: kovvboj's default white, MinSubtract at 100 %.
#[cfg(feature = "projection")]
fn white_as_the_box(color: &rustjay_lighting::SegmentColor) -> bool {
    color.white == rustjay_lighting::WhiteMode::MinSubtract { amount: 1.0 }
}

/// The gamma a box applies to every LED unless its `LED_GAMMA` says
/// otherwise: kovvboj's outputs' default.
#[cfg(feature = "projection")]
const BOX_GAMMA: f32 = 2.2;

/// Whether a segment's or the rig's brightness or gain trims its colours.
#[cfg(feature = "projection")]
fn trimmed(color: &rustjay_lighting::SegmentColor) -> bool {
    color.brightness != 1.0 || color.gain != [1.0; 3]
}

/// The addresses of `count` pixels `footprint` channels wide from
/// (`universe`, `channel`), as `pack_fixtures` lays them: a pixel that won't
/// fit moves whole to channel 1 of the next universe.
#[cfg(feature = "projection")]
fn addresses(count: usize, footprint: usize, universe: u16, channel: u16) -> Vec<(u16, u16)> {
    let (mut universe, mut ch) = (universe, channel.max(1) as usize - 1);
    (0..count)
        .map(|_| {
            if ch + footprint > 512 {
                universe = universe.wrapping_add(1);
                ch = 0;
            }
            ch += footprint;
            (universe, (ch - footprint + 1) as u16)
        })
        .collect()
}

/// `(col, row)` of each of a `cols`×`rows` tile's pixels in wire order: the
/// order `demux_tile` reads them in, read off a tile whose pixels are their
/// own indices.
#[cfg(feature = "projection")]
fn scan(cols: u32, rows: u32, order: rustjay_lighting::ScanOrder) -> Vec<(u32, u32)> {
    let tile: Vec<u8> = (0..cols * rows).flat_map(u32::to_le_bytes).collect();
    rustjay_lighting::demux_tile(&tile, cols, [0, 0], [cols, rows], order)
        .into_iter()
        .map(u32::from_le_bytes)
        .map(|i| (i % cols, i / cols))
        .collect()
}

/// Where `(u, v)` lands in a placement quad `[TL, TR, BR, BL]`, bilinearly,
/// as rustjay-ledmap's `PointMap` places an LED.
#[cfg(feature = "projection")]
fn bilerp(q: &[[f32; 2]; 4], u: f32, v: f32) -> [f32; 2] {
    [0, 1].map(|a| {
        let top = q[0][a] + (q[1][a] - q[0][a]) * u;
        let bottom = q[3][a] + (q[2][a] - q[3][a]) * u;
        top + (bottom - top) * v
    })
}

/// Lighting output `index` as the box's map: every LED it sends, at the point
/// of the picture it samples in kovvboj and at its own address, numbered in
/// wiring order (universe, then channel). `names` names layers by uuid.
#[cfg(feature = "projection")]
pub fn ledmap(
    stage: &crate::stage::KovvbojStage,
    index: usize,
    names: &std::collections::HashMap<String, String>,
    beam: Option<&Result<Beam, String>>,
) -> Result<Map, String> {
    use crate::stage::OutputType;
    let output = stage
        .lighting_outputs
        .get(index)
        .ok_or("no such lighting output")?;
    let sacn = output.output_type == OutputType::Sacn;
    if !matches!(output.output_type, OutputType::Sacn | OutputType::ArtNet) {
        return Err(format!("'{}' isn't Art-Net or sACN", output.name));
    }
    let profiles = &stage.fixture_profiles;
    // As kovvboj does: an unknown profile falls back to the first.
    let profile = |id: &str| profiles.iter().find(|p| p.id == id).or(profiles.first());
    let layer = |uuid: &str| match names.get(uuid) {
        Some(name) => format!("layer {name}"),
        None => format!("layer {uuid}"),
    };
    let mut points: Vec<Point> = Vec::new();
    let mut pictures = BTreeSet::new();
    let mut warnings = Vec::new();
    // Sources whose RGBW white a box makes differently.
    let mut white: Vec<String> = Vec::new();

    // Refused before a cell is built: a 4096×4096 grid is 16 M of them.
    let enabled = output.segments.iter().filter(|s| s.enabled);
    let cells: u64 = enabled
        .map(|s| s.grid.map(|n| u64::from(n.max(1))).iter().product::<u64>())
        .sum();
    if cells > MAX_LEDS as u64 {
        return Err(format!(
            "'{}': {cells} segment LEDs: a box takes at most {MAX_LEDS}",
            output.name
        ));
    }

    for seg in output.segments.iter().filter(|s| s.enabled) {
        let Some(p) = profile(&seg.profile) else {
            continue;
        };
        let Some(order) = order_of(p) else {
            warnings.push(format!(
                "segment {}: its profile {} (a map carries R, G, B and W)",
                seg.name, p.name
            ));
            continue;
        };
        if order.contains('W') && !white_as_the_box(&seg.color) {
            white.push(format!("segment {}", seg.name));
        }
        pictures.insert(match crate::dmx::segment_channel(seg, &stage.surfaces) {
            Some(uuid) => layer(uuid),
            None => "the master".into(),
        });
        let [u0, v0, u1, v1] = crate::dmx::segment_region(seg, &stage.surfaces);
        let [cols, rows] = seg.grid.map(|n| u32::from(n.max(1)));
        let start = if sacn {
            seg.start_universe.max(1)
        } else {
            seg.start_universe
        };
        let cells = scan(cols, rows, seg.scan);
        let at = addresses(cells.len(), p.footprint(), start, seg.start_channel);
        for ((col, row), (universe, channel)) in cells.into_iter().zip(at) {
            // The atlas draws the region into a cols×rows tile: one sample at
            // each pixel's centre.
            let t = [
                (col as f32 + 0.5) / cols as f32,
                (row as f32 + 0.5) / rows as f32,
            ];
            let uv = [u0 + (u1 - u0) * t[0], v0 + (v1 - v0) * t[1]];
            points.push(Point {
                uv,
                universe,
                channel,
                order: order.clone(),
                dark: false,
            });
        }
    }

    // Segments and the rig go out through the output's gamma, the LED map raw.
    let through_gamma = !points.is_empty() || output.spatial.is_some();
    let mut raw = false;
    if output.led_map
        && let Some(led) = &stage.led_surface
    {
        let map = rustjay_ledmap::LedMap::load(&led.path)
            .map_err(|e| format!("the LED surface's map {}: {e:#}", led.path))?;
        if map.space != rustjay_ledmap::Space::Canvas2d {
            return Err(format!(
                "the LED surface's map {} isn't canvas-2d",
                led.path
            ));
        }
        // Sampled through a tile of the quad's bounding box, clamped to it.
        let (_, [x0, y0, x1, y1], _) = crate::lighting_out::led_tile(&led.quad, stage.canvas_size);
        pictures.insert("the master".into());
        // As PointMap loads it: an LED with no R, G, B or W sends nothing,
        // channel 0 is 1, and u,v go through the quad, then the tile's clamp.
        let lit = map.leds.into_iter().filter(|l| {
            l.order
                .chars()
                .any(|c| "RGBW".contains(c.to_ascii_uppercase()))
        });
        for l in lit {
            let [u, v] = bilerp(&led.quad, l.u, l.v);
            let uv = [u.clamp(x0, x1), v.clamp(y0, y1)];
            raw = true;
            points.push(Point {
                uv,
                universe: l.universe,
                channel: l.channel.max(1),
                order: l.order,
                dark: false,
            });
        }
    }

    #[cfg(not(feature = "spatial"))]
    let _ = beam;
    #[cfg(feature = "spatial")]
    if output.spatial.is_some() {
        rig(
            stage,
            &mut points,
            &mut pictures,
            &mut warnings,
            &mut white,
            &layer,
            beam,
        )?;
    }

    // Later sources write over earlier ones, as kovvboj sends them: the LED
    // map over the segments, the rig over both.
    let before = points.len();
    let mut seen = std::collections::HashSet::new();
    points.reverse();
    points.retain(|p| seen.insert((p.universe, p.channel)));
    if points.len() < before {
        warnings.push(format!(
            "{} LED(s) on channels another LED takes too",
            before - points.len()
        ));
    }
    points.sort_by_key(|p| (p.universe, p.channel));
    // Channels an LED writes that the next one starts inside: kovvboj's later
    // source wins them, a box's later address does.
    let width = |p: &Point| {
        p.order
            .chars()
            .filter(|c| "RGBW".contains(c.to_ascii_uppercase()))
            .count()
    };
    let overlaps = points
        .windows(2)
        .filter(|w| {
            w[0].universe == w[1].universe
                && usize::from(w[0].channel) + width(&w[0]) > usize::from(w[1].channel)
        })
        .count();
    if overlaps > 0 {
        warnings.push(format!("{overlaps} LED(s) overlapping another's channels: kovvboj and a box light them differently"));
    }
    // A box sends only the universes its map has LEDs on. One where kovvboj
    // sends only dark rig LEDs would go unsent, and its controller fall back
    // to its own preset, lit.
    let lit: BTreeSet<u16> = points
        .iter()
        .filter(|p| !p.dark)
        .map(|p| p.universe)
        .collect();
    let unsent: Vec<String> = points
        .iter()
        .filter(|p| p.dark && !lit.contains(&p.universe))
        .map(|p| p.universe.to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if !unsent.is_empty() {
        return Err(format!(
            "'{}': universe(s) {}: every rig LED there is off the projector's beam, so a box \
             wouldn't send them and their controller would fall back to its own preset. Aim the \
             projector at them, or patch them off this output",
            output.name,
            unsent.join(", ")
        ));
    }
    points.retain(|p| !p.dark);

    let universes: BTreeSet<u16> = points.iter().map(|p| p.universe).collect();
    let refuse = |problem: String| Err(format!("'{}': {problem}", output.name));
    if points.is_empty() {
        return refuse("it sends no LEDs".into());
    }
    if points.len() > MAX_LEDS {
        return refuse(format!(
            "{} LEDs: a box takes at most {MAX_LEDS}",
            points.len()
        ));
    }
    if universes.len() > MAX_UNIVERSES {
        return refuse(format!(
            "{} universes: a box takes at most {MAX_UNIVERSES}",
            universes.len()
        ));
    }
    if sacn && universes.contains(&0) {
        return refuse("sACN universe 0: sACN starts at 1".into());
    }
    if let Some(p) = points
        .iter()
        .find(|p| p.universe > 32767 || !(1..=512).contains(&p.channel))
    {
        return refuse(format!(
            "universe {} channel {}: a box takes universe 0–32767, channel 1–512",
            p.universe, p.channel
        ));
    }
    // A box applies one gamma, LED_GAMMA, to every LED; kovvboj applies the
    // output's to the segments and the rig, and none to the LED map.
    let gamma = output.gamma;
    if raw && through_gamma {
        warnings.push(format!(
            "the LED map goes out without gamma and the segments and rig with {gamma:.1}: \
             a box applies one LED_GAMMA to all of them"
        ));
    } else if raw {
        warnings.push(format!(
            "the LED map goes out without gamma: set LED_GAMMA=1 on the box (it applies {BOX_GAMMA} unless set)"
        ));
    } else if (gamma - BOX_GAMMA).abs() > 1e-3 {
        warnings.push(format!(
            "its gamma ({gamma:.1}): set LED_GAMMA={gamma:.1} on the box (it applies {BOX_GAMMA} unless set)"
        ));
    }
    let trims = output
        .segments
        .iter()
        .filter(|s| s.enabled)
        .any(|s| trimmed(&s.color))
        || output.spatial.as_ref().is_some_and(|r| trimmed(&r.color));
    if trims {
        warnings.push("its brightness and gain trims".into());
    }
    if !white.is_empty() {
        warnings.push(format!(
            "its RGBW white ({}): a box takes all of the white out of R, G and B \
             (MinSubtract 100 %, kovvboj's default): set theirs to that for both to match",
            white.join(", ")
        ));
    }
    let [w, h] = stage.canvas_size;
    if w * 9 != h * 16 {
        warnings.push(format!("the canvas is {w}×{h}, not 16:9 like a box's 320×180: looks draw wider or narrower there"));
    }
    if pictures.len() > 1 {
        warnings
            .push("it samples more than one picture; a box shows one look over all of it".into());
    }

    let leds: Vec<rustjay_ledmap::Led> = points
        .into_iter()
        .enumerate()
        .map(|(i, p)| rustjay_ledmap::Led {
            i: i as u32,
            u: p.uv[0],
            v: p.uv[1],
            w: None,
            universe: p.universe,
            channel: p.channel,
            order: p.order,
            conf: 1.0,
        })
        .collect();
    let captured = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // LEDs kovvboj samples from different pixels of its picture that a box,
    // at 320×180, samples from one: they show one colour there.
    let merged = pixels(&leds, stage.canvas_size).saturating_sub(pixels(&leds, [320, 180]));
    if merged > 0 {
        warnings.push(format!(
            "{merged} LED(s) apart in kovvboj's picture share a pixel with another at a box's \
             320×180, so show one colour there: spread the rig over more of the picture, or \
             raise the box's PIXELS_SIZE"
        ));
    }
    let map = rustjay_ledmap::LedMap {
        version: rustjay_ledmap::LEDMAP_VERSION,
        space: rustjay_ledmap::Space::Canvas2d,
        source: rustjay_ledmap::Source {
            tool: format!("kovvboj {} ({})", env!("CARGO_PKG_VERSION"), output.name),
            captured: captured.to_string(),
            image_wh: stage.canvas_size,
        },
        leds,
    };
    Ok(Map {
        name: box_name(&output.name, "lights"),
        small: fits_small(&map.leds),
        map,
        pictures,
        protocol: if sacn { "sACN" } else { "Art-Net" },
        warnings,
    })
}

/// The 3D rig's LEDs, flattened as kovvboj samples them: each pixel reads the
/// source at `x/16 + ½, ½ − y/16` (world metres, depth ignored), then the
/// source's crop, clamped to the picture's edge (rustjay-spatial's
/// `probe.wgsl`, `projected_input`); or, lit by projectors, the picture where
/// the one lit projector's beam lands on it (`beam`), and nothing off the
/// beam. Patched as kovvboj patches it: from the first lighting output
/// carrying it, bar after bar (`patch_rows`).
// ponytail: mirrors the shader's flat front projection by hand; if the engine
// gives the rig another projection, this has to follow it.
#[cfg(feature = "spatial")]
fn rig(
    stage: &crate::stage::KovvbojStage,
    points: &mut Vec<Point>,
    pictures: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
    white: &mut Vec<String>,
    layer: &dyn Fn(&str) -> String,
    beam: Option<&Result<Beam, String>>,
) -> Result<(), String> {
    use crate::stage::{SpatialSource, SurfaceSource};
    let config = &stage.spatial;
    // Through the projector's beam, or the flat front view and a crop.
    let mut through: Option<&Beam> = None;
    let (picture, crop) = match &config.source {
        SpatialSource::Master => ("the master".to_string(), [0.0, 0.0, 1.0, 1.0]),
        SpatialSource::Deck(d) => (
            format!("deck {}", if *d == 1 { 'B' } else { 'A' }),
            [0.0, 0.0, 1.0, 1.0],
        ),
        SpatialSource::Layer(uuid) => (layer(uuid), [0.0, 0.0, 1.0, 1.0]),
        SpatialSource::Surface(uuid) => {
            let s = stage
                .surfaces
                .iter()
                .find(|s| &s.uuid == uuid)
                .ok_or("the rig's surface is gone")?;
            let picture = match &s.source {
                SurfaceSource::Channel(uuid) => layer(uuid),
                _ => "the master".into(),
            };
            (picture, s.uv_crop_rect)
        }
        SpatialSource::Projectors => match beam {
            Some(Ok(beam)) => {
                through = Some(beam);
                ("the master".to_string(), [0.0, 0.0, 1.0, 1.0])
            }
            Some(Err(why)) => return Err(format!("the 3D rig: {why}")),
            None => {
                return Err(
                    "the 3D rig takes the projectors' light, which only the running \
                            rig knows: export it from File → Export for kovvito…"
                        .into(),
                );
            }
        },
    };
    pictures.insert(picture);
    let patch = stage
        .lighting_outputs
        .iter()
        .find_map(|o| o.spatial.clone())
        .unwrap_or_default();
    let profiles = &stage.fixture_profiles;
    let Some(p) = profiles
        .iter()
        .find(|p| p.id == patch.profile)
        .or(profiles.first())
    else {
        return Ok(());
    };
    let Some(order) = order_of(p) else {
        warnings.push(format!(
            "the 3D rig: its profile {} (a map carries R, G, B and W)",
            p.name
        ));
        return Ok(());
    };
    if order.contains('W') && !white_as_the_box(&patch.color) {
        white.push("the 3D rig".into());
    }
    let model = rustjay_spatial::model::SpatialModel::load(&config.model_path)
        .map_err(|e| format!("the 3D rig {}: {e:#}", config.model_path))?;
    let layout = &model.layout;
    let bars: Vec<_> = layout
        .fixtures
        .iter()
        .map(|f| (f.name.clone(), f.probe_count, f.port.clone()))
        .collect();
    let rows = crate::spatial::patch_rows(
        &bars,
        (patch.start_universe, patch.start_channel),
        p.footprint(),
    );
    // The beam is the running rig's, the layout the file's: one rig, or the
    // points land on the wrong LEDs.
    let on_disk: Vec<(String, usize)> = bars.iter().map(|(n, c, _)| (n.clone(), *c)).collect();
    if through.is_some_and(|b| b.bars != on_disk || b.uv.len() != layout.positions.len()) {
        return Err(format!(
            "the running 3D rig isn't the model at {}: reload it",
            config.model_path
        ));
    }
    let mut positions = layout.positions.iter().enumerate();
    let (mut clamped, mut dark) = (0, 0);
    for row in rows {
        for ((universe, channel), pos) in
            addresses(row.pixels, row.footprint, row.universe, row.channel)
                .into_iter()
                .zip(positions.by_ref())
        {
            let (probe, pos) = pos;
            let uv = match through {
                // Off the beam it's dark in kovvboj: see `Point::dark`.
                Some(beam) => match beam.uv[probe] {
                    Some(uv) => uv,
                    None => {
                        dark += 1;
                        let order = order.clone();
                        points.push(Point {
                            uv: [0.0; 2],
                            universe,
                            channel,
                            order,
                            dark: true,
                        });
                        continue;
                    }
                },
                None => {
                    let flat = [pos[0] / 16.0 + 0.5, 0.5 - pos[1] / 16.0];
                    let uv = [0, 1].map(|a| crop[a] + (crop[a + 2] - crop[a]) * flat[a]);
                    clamped += usize::from(uv.iter().any(|c| !(0.0..=1.0).contains(c)));
                    uv.map(|c| c.clamp(0.0, 1.0))
                }
            };
            points.push(Point {
                uv,
                universe,
                channel,
                order: order.clone(),
                dark: false,
            });
        }
    }
    if let Some(beam) = through
        && dark > 0
    {
        warnings.push(format!(
            "{dark} rig LED(s) outside projector {}'s beam: left out of the map, so dark, as in kovvboj",
            beam.projector
        ));
    }
    if clamped > 0 {
        warnings.push(format!(
            "{clamped} rig LED(s) outside the 16 m square the rig samples: they show its edge"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kovvito::write_show;
    use crate::scene::Scene;
    use std::path::{Path, PathBuf};

    #[cfg(feature = "projection")]
    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kovvito-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// What a picture holds at `uv`, as BGRA: R and G are u and v, B a
    /// constant, so an RGBW LED's white (the least of the three) varies.
    #[cfg(feature = "projection")]
    fn paint(uv: [f32; 2]) -> [u8; 4] {
        let [u, v] = uv.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        [200, v, u, 255]
    }

    /// A `w`×`h` picture, each pixel what [`paint`] holds at its centre.
    #[cfg(feature = "projection")]
    fn picture(w: u32, h: u32, at: &dyn Fn(f32, f32) -> [f32; 2]) -> Vec<u8> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .flat_map(|(x, y)| paint(at((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32)))
            .collect()
    }

    /// The bytes an LED's channels carry in `frame`.
    #[cfg(feature = "projection")]
    fn shown(frame: &rustjay_lighting::DmxFrame, led: &rustjay_ledmap::Led) -> Vec<u8> {
        let data = frame.get(led.universe).expect("a universe the LED is on");
        let first = led.channel as usize - 1;
        data[first..first + led.order.len()].to_vec()
    }

    /// Within a step of rounding: kovvboj samples cell centres, a box the
    /// nearest pixel of its picture.
    #[cfg(feature = "projection")]
    fn close(a: &[u8], b: &[u8]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1)
    }

    /// What a box sends for each exported segment LED (its own `PointMap`
    /// over the picture) is what kovvboj's own DMX sends on those channels:
    /// same cell, address and colour order, white included, across a
    /// universe boundary and a serpentine scan.
    #[cfg(feature = "projection")]
    #[test]
    fn a_segment_map_sends_what_kovvboj_sends() {
        use crate::stage::{LightingOutput, LightingSegment, OutputType};
        use rustjay_lighting::{Corner, ScanOrder, SegmentColor, WhiteMode};
        let mut stage = crate::stage::KovvbojStage::new();
        let rgbw = |white| LightingSegment {
            grid: [4, 1],
            profile: "rgbw".into(),
            start_universe: 3,
            start_channel: 1,
            color: SegmentColor {
                white,
                ..Default::default()
            },
            ..Default::default()
        };
        stage.lighting_outputs.push(LightingOutput {
            name: "Box B".into(),
            output_type: OutputType::ArtNet,
            gamma: 1.0,
            segments: vec![
                LightingSegment {
                    region: [0.5, 0.0, 1.0, 0.5],
                    grid: [3, 2],
                    scan: ScanOrder {
                        start_corner: Corner::TopRight,
                        serpentine: true,
                        ..Default::default()
                    },
                    profile: "grb".into(),
                    start_universe: 0,
                    start_channel: 507,
                    ..Default::default()
                },
                rgbw(WhiteMode::default()),
            ],
            ..Default::default()
        });
        let output = &stage.lighting_outputs[0];

        // kovvboj: the atlas its sampler draws, each pixel what the picture
        // holds at that pixel's centre, through its own DMX packing.
        let layout = crate::dmx::output_atlas_layout(output, &stage.surfaces);
        let mut atlas = vec![0u8; (layout.size[0] * layout.size[1] * 4) as usize];
        for (tile, seg) in layout.tiles.iter().zip(&output.segments) {
            let [u0, v0, u1, v1] = seg.region;
            for y in 0..tile.size[1] {
                for x in 0..tile.size[0] {
                    let t = [
                        (x as f32 + 0.5) / tile.size[0] as f32,
                        (y as f32 + 0.5) / tile.size[1] as f32,
                    ];
                    let px =
                        ((tile.offset[1] + y) * layout.size[0] + tile.offset[0] + x) as usize * 4;
                    atlas[px..px + 4]
                        .copy_from_slice(&paint([u0 + (u1 - u0) * t[0], v0 + (v1 - v0) * t[1]]));
                }
            }
        }
        let profiles = &stage.fixture_profiles;
        let sent =
            crate::dmx::build_dmx_frame(output, profiles, &atlas, &layout, &[false, false], 1.0);

        let dir = temp("segments");
        let scene = Scene::from_mixer(&rustjay_mixer::Mixer::new(), &Default::default());
        let lines = write_show(
            &scene,
            Some((&stage, &[0], None)),
            &[],
            Path::new("/"),
            &dir,
        );
        assert!(
            lines[0].starts_with("Box B.ledmap.json: 10 LEDs, Art-Net universes 0–3"),
            "{lines:?}"
        );
        assert!(!lines[0].contains("RGBW white"), "{lines:?}");
        assert!(
            lines[0].contains("set LED_GAMMA=1.0 on the box"),
            "{lines:?}"
        );
        // Read back as the box reads it, and sampled by the box's PointMap.
        let map = rustjay_ledmap::LedMap::load(dir.join("Box B.ledmap.json")).unwrap();
        assert_eq!(map.space, rustjay_ledmap::Space::Canvas2d);
        assert!(
            map.leds
                .windows(2)
                .all(|w| (w[0].universe, w[0].channel) < (w[1].universe, w[1].channel))
        );
        assert!(map.leds.iter().enumerate().all(|(i, l)| l.i == i as u32));
        let addresses: Vec<(u16, u16)> = map.leds.iter().map(|l| (l.universe, l.channel)).collect();
        assert_eq!(
            &addresses[..3],
            [(0, 507), (0, 510), (1, 1)],
            "a pixel that won't fit moves whole"
        );
        assert_eq!(
            (map.leds[0].order.as_str(), map.leds[9].order.as_str()),
            ("GRB", "RGBW")
        );
        let [w, h] = [1280, 720];
        let mut by_box = rustjay_ledmap::PointMap::from_ledmap(&map).sample(
            &picture(w, h, &|u, v| [u, v]),
            w as usize,
            h as usize,
        );
        // Then the box's tone (CheremyPixelPusher pixels/src/main.rs, `Tone`):
        // gamma (LED_GAMMA, set to this output's 1.0), then on an RGBW LED the
        // white taken out of R, G and B.
        for led in map.leds.iter().filter(|l| l.order == "RGBW") {
            let data = by_box.universe_mut(led.universe);
            let first = led.channel as usize - 1;
            let white = data[first + 3];
            for c in &mut data[first..first + 3] {
                *c = c.saturating_sub(white);
            }
        }
        for led in &map.leds {
            let (a, b) = (shown(&sent, led), shown(&by_box, led));
            assert!(
                close(&a, &b),
                "LED {} {}: kovvboj {a:?}, box {b:?}",
                led.i,
                led.order
            );
        }

        // A white kovvboj keeps in R, G and B, a box still takes out.
        stage.lighting_outputs[0].segments[1] = rgbw(WhiteMode::Min { amount: 1.0 });
        let warned = ledmap(&stage, 0, &Default::default(), None)
            .unwrap()
            .warnings
            .join("\n");
        assert!(warned.contains("RGBW white (segment Segment)"), "{warned}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 160×90 keeps LEDs apart that are apart at 320×180, or it doesn't fit.
    #[test]
    fn a_sparse_map_fits_the_small_picture() {
        let led = |u: f32, v: f32| rustjay_ledmap::Led {
            i: 0,
            u,
            v,
            w: None,
            universe: 1,
            channel: 1,
            order: "RGB".into(),
            conf: 1.0,
        };
        let spread: Vec<_> = (0..18).map(|k| led((k as f32 + 0.5) / 18.0, 0.5)).collect();
        assert!(fits_small(&spread));
        // 300 along the width: 2 pixels apart at 320, 1 or none at 160.
        let dense: Vec<_> = (0..300)
            .map(|k| led((k as f32 + 0.5) / 300.0, 0.5))
            .collect();
        assert!(!fits_small(&dense));
    }

    /// The LED surface's map, placed by its quad, lands where kovvboj's
    /// `PointMap` samples it through the placement.
    #[cfg(feature = "projection")]
    #[test]
    fn a_placed_led_map_flattens_to_where_kovvboj_samples_it() {
        let dir = temp("placed");
        let led = |i: u32, u: f32, v: f32, channel: u16| rustjay_ledmap::Led {
            i,
            u,
            v,
            w: None,
            universe: 2,
            channel,
            order: "RGB".into(),
            conf: 1.0,
        };
        let original = rustjay_ledmap::LedMap {
            version: 1,
            space: rustjay_ledmap::Space::Canvas2d,
            source: rustjay_ledmap::Source {
                tool: "test".into(),
                captured: "0".into(),
                image_wh: [10, 10],
            },
            leds: vec![
                led(0, 0.0, 0.0, 1),
                led(1, 0.5, 0.25, 4),
                led(2, 1.0, 1.0, 7),
                led(3, 0.3, 0.9, 10),
                // Past the map's edge: kovvboj places it through the quad, then clamps.
                led(4, 1.3, 0.5, 13),
                rustjay_ledmap::Led {
                    order: "X".into(),
                    ..led(5, 0.5, 0.5, 16)
                },
            ],
        };
        let path = dir.join("strip.ledmap.json");
        original.save(&path).unwrap();
        let mut stage = crate::stage::KovvbojStage::new();
        let quad = [[0.1, 0.2], [0.8, 0.1], [0.9, 0.9], [0.2, 0.7]];
        stage.led_surface = Some(crate::stage::LedSurface {
            path: path.to_string_lossy().into(),
            quad,
            ..Default::default()
        });
        stage.lighting_outputs.push(crate::stage::LightingOutput {
            segments: vec![],
            led_map: true,
            gamma: 1.0,
            ..Default::default()
        });
        let map = ledmap(&stage, 0, &Default::default(), None).unwrap().map;

        // kovvboj: the tile over the quad's bounds at canvas size, sampled
        // through the quad; the box: the whole picture, sampled where the map says.
        let canvas = stage.canvas_size;
        let (size, [x0, y0, x1, y1], local) = crate::lighting_out::led_tile(&quad, canvas);
        let tile = picture(size[0], size[1], &|tx, ty| {
            [x0 + (x1 - x0) * tx, y0 + (y1 - y0) * ty]
        });
        let mut kovvboj = rustjay_ledmap::PointMap::from_ledmap(&original);
        kovvboj.set_placement(Some(local));
        let sent = kovvboj.sample(&tile, size[0] as usize, size[1] as usize);
        let whole = picture(canvas[0], canvas[1], &|u, v| [u, v]);
        let by_box = rustjay_ledmap::PointMap::from_ledmap(&map).sample(
            &whole,
            canvas[0] as usize,
            canvas[1] as usize,
        );
        assert_eq!(
            map.leds.len(),
            5,
            "the LED with no colour letters sends nothing"
        );
        for led in &map.leds {
            let (a, b) = (shown(&sent, led), shown(&by_box, led));
            assert!(close(&a, &b), "LED {}: kovvboj {a:?}, box {b:?}", led.i);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The 3D rig flattens as its probes sample, and each pixel sits at the
    /// address kovvboj packs it to.
    #[cfg(feature = "spatial")]
    #[test]
    fn a_rig_flattens_to_its_front_view_at_its_own_patch() {
        use crate::stage::{SpatialPatch, SpatialSource};
        let mut stage = crate::stage::KovvbojStage::new();
        stage.spatial.model_path =
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/led-cube.gltf").into();
        stage.spatial.source = SpatialSource::Master;
        stage.lighting_outputs.push(crate::stage::LightingOutput {
            segments: vec![],
            spatial: Some(SpatialPatch {
                start_universe: 1,
                start_channel: 1,
                ..Default::default()
            }),
            ..Default::default()
        });
        let map = ledmap(&stage, 0, &Default::default(), None).unwrap().map;
        let model = rustjay_spatial::model::SpatialModel::load(&stage.spatial.model_path).unwrap();
        let positions = &model.layout.positions;
        assert_eq!(map.leds.len(), positions.len());

        // kovvboj's packing, each pixel's bytes its index in the model.
        let bars: Vec<_> = model
            .layout
            .fixtures
            .iter()
            .map(|f| (f.name.clone(), f.probe_count, f.port.clone()))
            .collect();
        let mut frame = rustjay_lighting::DmxFrame::new();
        let mut first = 0u32;
        for row in crate::spatial::patch_rows(&bars, (1, 1), 3) {
            let data: Vec<u8> = (first..first + row.pixels as u32)
                .flat_map(|k| [k as u8, (k >> 8) as u8, 0])
                .collect();
            rustjay_lighting::pack_fixtures(&mut frame, 3, &data, row.universe, row.channel);
            first += row.pixels as u32;
        }
        for led in &map.leds {
            let data = frame.get(led.universe).unwrap();
            let c = led.channel as usize - 1;
            let p = positions[data[c] as usize | (data[c + 1] as usize) << 8];
            let want = [p[0] / 16.0 + 0.5, 0.5 - p[1] / 16.0].map(|c| c.clamp(0.0, 1.0));
            assert_eq!([led.u, led.v], want, "LED {}", led.i);
        }

        stage.spatial.source = SpatialSource::Projectors;
        let refused = ledmap(&stage, 0, &Default::default(), None).unwrap_err();
        assert!(refused.contains("only the running"), "{refused}");
    }

    /// Lit by a projector, each rig LED shows the picture where the beam
    /// lands on it, at the address kovvboj packs it to; off the beam it's
    /// left out, dark as in kovvboj; and the running rig's reasons come through.
    #[cfg(feature = "spatial")]
    #[test]
    fn a_projector_lit_rig_flattens_through_its_beam() {
        use crate::stage::{SpatialPatch, SpatialSource};
        let mut stage = crate::stage::KovvbojStage::new();
        stage.spatial.model_path =
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/led-cube.gltf").into();
        stage.spatial.source = SpatialSource::Projectors;
        stage.lighting_outputs.push(crate::stage::LightingOutput {
            segments: vec![],
            spatial: Some(SpatialPatch {
                start_universe: 1,
                start_channel: 1,
                ..Default::default()
            }),
            ..Default::default()
        });
        let model = rustjay_spatial::model::SpatialModel::load(&stage.spatial.model_path).unwrap();
        let n = model.layout.positions.len();
        // Every third probe off the beam; the rest at a point of their own.
        let at = |k: usize| {
            (!k.is_multiple_of(3)).then(|| [k as f32 / n as f32, 1.0 - k as f32 / n as f32])
        };
        let bars: Vec<_> = model
            .layout
            .fixtures
            .iter()
            .map(|f| (f.name.clone(), f.probe_count))
            .collect();
        let beam_of = |uv: Vec<Option<[f32; 2]>>| {
            Ok(Beam {
                projector: "P".into(),
                uv,
                bars: bars.clone(),
            })
        };
        let beam = beam_of((0..n).map(at).collect());
        let made = ledmap(&stage, 0, &Default::default(), Some(&beam)).unwrap();
        assert_eq!(
            made.map.leds.len(),
            (0..n).filter(|k| !k.is_multiple_of(3)).count()
        );
        // Apart in kovvboj's 1920-wide picture, some share a pixel at 320×180.
        assert!(
            made.warnings
                .iter()
                .any(|w| w.contains("share a pixel with another at a box's 320×180")),
            "{:?}",
            made.warnings
        );
        assert!(
            made.warnings.iter().any(|w| w.starts_with(&format!(
                "{} rig LED(s) outside projector P's beam",
                n.div_ceil(3)
            ))),
            "{:?}",
            made.warnings
        );

        // kovvboj's packing, each pixel's bytes its probe index.
        let bars: Vec<_> = model
            .layout
            .fixtures
            .iter()
            .map(|f| (f.name.clone(), f.probe_count, f.port.clone()))
            .collect();
        let mut frame = rustjay_lighting::DmxFrame::new();
        let mut first = 0u32;
        for row in crate::spatial::patch_rows(&bars, (1, 1), 3) {
            let data: Vec<u8> = (first..first + row.pixels as u32)
                .flat_map(|k| [k as u8, (k >> 8) as u8, 0])
                .collect();
            rustjay_lighting::pack_fixtures(&mut frame, 3, &data, row.universe, row.channel);
            first += row.pixels as u32;
        }
        for led in &made.map.leds {
            let data = frame.get(led.universe).unwrap();
            let c = led.channel as usize - 1;
            let k = data[c] as usize | (data[c + 1] as usize) << 8;
            assert_eq!(Some([led.u, led.v]), at(k), "LED {} is probe {k}", led.i);
        }

        let why = Err("2 projectors light it".to_string());
        let refused = ledmap(&stage, 0, &Default::default(), Some(&why)).unwrap_err();
        assert!(
            refused.contains("the 3D rig: 2 projectors light it"),
            "{refused}"
        );
        let short = beam_of(vec![None; n - 1]);
        let refused = ledmap(&stage, 0, &Default::default(), Some(&short)).unwrap_err();
        assert!(refused.contains("isn't the model"), "{refused}");
        let other = Ok(Beam {
            projector: "P".into(),
            uv: (0..n).map(at).collect(),
            bars: vec![("LED_X".into(), n)],
        });
        let refused = ledmap(&stage, 0, &Default::default(), Some(&other)).unwrap_err();
        assert!(refused.contains("isn't the model"), "{refused}");

        // A universe whose rig LEDs are all off the beam would go unsent,
        // its controller falling back to its own preset: refused.
        let universe_of: Vec<u16> = crate::spatial::patch_rows(&bars, (1, 1), 3)
            .iter()
            .flat_map(|r| addresses(r.pixels, r.footprint, r.universe, r.channel))
            .map(|(u, _)| u)
            .collect();
        let last = *universe_of.last().unwrap();
        let uv = universe_of
            .iter()
            .map(|u| (*u != last).then_some([0.5, 0.5]))
            .collect();
        let refused = ledmap(&stage, 0, &Default::default(), Some(&beam_of(uv))).unwrap_err();
        assert!(
            refused.contains(&format!("universe(s) {last}: every rig LED there")),
            "{refused}"
        );

        // A dark rig LED over a segment's takes its channels, as kovvboj's
        // black does: the segment's LED isn't in the map.
        stage.lighting_outputs[0].segments = vec![crate::stage::LightingSegment {
            grid: [1, 1],
            start_universe: 1,
            start_channel: 1,
            ..Default::default()
        }];
        let uv = (0..n).map(|k| (k != 0).then_some([0.5, 0.5])).collect();
        let made = ledmap(&stage, 0, &Default::default(), Some(&beam_of(uv))).unwrap();
        assert!(
            !made
                .map
                .leds
                .iter()
                .any(|l| (l.universe, l.channel) == (1, 1))
        );
        assert!(
            made.warnings
                .iter()
                .any(|w| w.contains("on channels another LED takes too")),
            "{:?}",
            made.warnings
        );
    }
    /// A show exported into the folder the LED surface's own map sits in
    /// leaves that map alone: writing over it would move the live LEDs.
    #[cfg(feature = "projection")]
    #[test]
    fn a_map_never_replaces_the_led_surfaces_own() {
        let dir = temp("own-map");
        let map = dir.join("Lighting.ledmap.json");
        let original = rustjay_ledmap::LedMap {
            version: 1,
            space: rustjay_ledmap::Space::Canvas2d,
            source: rustjay_ledmap::Source {
                tool: "calibration".into(),
                captured: "0".into(),
                image_wh: [10, 10],
            },
            leds: vec![rustjay_ledmap::Led {
                i: 0,
                u: 0.0,
                v: 0.0,
                w: None,
                universe: 1,
                channel: 1,
                order: "RGB".into(),
                conf: 1.0,
            }],
        };
        original.save(&map).unwrap();
        let before = std::fs::read(&map).unwrap();
        let mut stage = crate::stage::KovvbojStage::new();
        stage.led_surface = Some(crate::stage::LedSurface {
            path: map.to_string_lossy().into(),
            quad: [[0.5, 0.5], [1.0, 0.5], [1.0, 1.0], [0.5, 1.0]],
            ..Default::default()
        });
        stage.lighting_outputs.push(crate::stage::LightingOutput {
            segments: vec![],
            led_map: true,
            ..Default::default()
        });
        let scene = Scene::from_mixer(&rustjay_mixer::Mixer::new(), &Default::default());
        let lines = write_show(
            &scene,
            Some((&stage, &[0], None)),
            &[],
            Path::new("/"),
            &dir,
        );
        assert_eq!(std::fs::read(&map).unwrap(), before, "{lines:?}");
        assert!(lines[0].contains("LED surface's own map"), "{lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

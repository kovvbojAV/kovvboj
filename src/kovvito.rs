//! Shows for kovvito boxes: the LED players in CheremyPixelPusher (its SPEC.md
//! §6, rows Looks and Mapping).
//!
//! A look is one ISF layer as a box renders it: `<name>.fs`, the layer's
//! shader as is, and `<name>.json`, `{"values", "modulation"}` keyed by the
//! shader's own input names. The box renders it with this engine rev's
//! `IsfEffect` and `ModulationEngine` on its own clock, at 320×180, and never
//! links this crate. What the box can't carry is named in the look's warnings,
//! not dropped quietly.

use crate::scene::Scene;
use rustjay_core::EffectPlugin;
use rustjay_core::modulation::{ModulationEngine, ModulationSource};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod send;
pub use send::{box_url, send};

/// The most a box takes in one look file (`PUT /api/looks/<file>`).
const MAX_FILE: u64 = 1 << 20;

/// A layer made into a look, ready to write.
#[derive(Debug)]
pub struct Look {
    /// The file name the box takes: see [`box_name`].
    pub name: String,
    /// The layer's shader, copied as is.
    pub shader: PathBuf,
    /// `<name>.json`.
    pub json: Vec<u8>,
    /// What kovvboj does with this layer that the box won't.
    pub warnings: Vec<String>,
}

/// A name the box takes for a look's files: ASCII letters, digits, space, `_`
/// and `-`, 1–64 of them, no space at either end (its `look_file_name`).
pub fn box_name(name: &str, fallback: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        let c = if c.is_ascii_alphanumeric() || " _-".contains(c) {
            c
        } else {
            '_'
        };
        if !(c == '_' && out.ends_with('_')) {
            out.push(c);
        }
    }
    let out: String = out.trim_matches([' ', '_']).chars().take(64).collect();
    match out.trim_end() {
        "" => box_name(fallback, "look"),
        out => out.to_string(),
    }
}

/// The look of layer `uuid` in `scene`. `base` resolves a relative shader
/// path, as the scene's own load does.
pub fn look(scene: &Scene, uuid: &str, base: &Path) -> Result<Look, String> {
    let topology = scene.topology.as_ref().ok_or("the scene has no layers")?;
    let layer = topology
        .layers
        .iter()
        .find(|l| l.uuid == uuid)
        .ok_or_else(|| format!("layer {uuid} isn't in the scene"))?;
    let path = layer
        .source
        .path
        .as_deref()
        .filter(|_| layer.source.kind == crate::sources::SourceKind::Isf)
        .ok_or_else(|| {
            format!(
                "'{}' isn't an ISF shader layer: only those are looks",
                layer.name
            )
        })?;
    let shader = crate::scene::resolve(path, base);
    let fx = rustjay_isf::IsfEffect::from_path(&shader)
        .map_err(|e| format!("{}: {e:#}", shader.display()))?;
    let text =
        std::fs::read_to_string(&shader).map_err(|e| format!("{}: {e}", shader.display()))?;

    // What the box sets (its state's values) and what it modulates (inputs
    // with a range): the layer's own keys for anything else, its effects' and
    // its opacity, would be noise or, worse, land on an input of that name.
    let modulated: BTreeSet<String> = fx.parameters().into_iter().map(|p| p.id).collect();
    let mut known: BTreeSet<String> = fx.default_state().values.into_keys().collect();
    known.extend(modulated.iter().cloned());
    let prefix = format!("ch_{uuid}_");
    let input = |key: &str| key.strip_prefix(&prefix).map(str::to_owned);
    let values: BTreeMap<String, f32> = scene
        .params
        .iter()
        .filter_map(|(k, v)| input(k).filter(|k| known.contains(k)).map(|k| (k, *v)))
        .collect();

    let mut warnings = Vec::new();
    let mut unmodulated = BTreeSet::new();
    let effect_keys: Vec<String> = layer.fx.iter().map(|f| format!("fx{}_", f.uuid)).collect();
    let mut m = ModulationEngine::default();
    let sources = &scene.modulation.sources;
    // The clock's own controls: the box sets Speed once, when it loads the
    // look, and never reads the others (CheremyPixelPusher pixels/src/look.rs).
    use rustjay_isf::effect::{TIME_DIV, TIME_RESET, TIME_SPEED, TIME_SYNC};
    let clock = [
        (TIME_SPEED, "Speed"),
        (TIME_SYNC, "Sync"),
        (TIME_DIV, "Division"),
        (TIME_RESET, "Restart"),
    ];
    let mut clock_modulated = Vec::new();
    for (key, list) in &scene.modulation.assignments {
        let Some(name) = input(key) else { continue };
        if let Some((_, label)) = clock.iter().find(|(id, _)| *id == name) {
            clock_modulated.push(*label);
        } else if modulated.contains(&name) {
            let live = list
                .iter()
                .filter(|a| sources.iter().any(|s| s.uuid == a.source_id));
            m.assignments.insert(name, live.cloned().collect());
        } else if !effect_keys.iter().any(|f| name.starts_with(f.as_str())) {
            unmodulated.insert(name);
        }
    }
    // An ADSR opens on another source's gate: that one comes too.
    let mut used: BTreeSet<String> = m
        .assignments
        .values()
        .flatten()
        .map(|a| a.source_id.clone())
        .collect();
    let mut todo: Vec<String> = used.iter().cloned().collect();
    while let Some(id) = todo.pop() {
        if let Some(s) = sources.iter().find(|s| s.uuid == id)
            && let ModulationSource::ADSR {
                gate_source: Some(gate),
                ..
            } = &s.source
            && used.insert(gate.clone())
        {
            todo.push(gate.clone());
        }
    }
    m.sources = sources
        .iter()
        .filter(|s| used.contains(&s.uuid))
        .cloned()
        .collect();

    if !layer.fx.is_empty() {
        warnings.push(format!("its {} effect(s)", layer.fx.len()));
    }
    if layer.opacity < 1.0 {
        warnings.push(format!("its opacity ({:.0}%)", layer.opacity * 100.0));
    }
    // Colour inputs: the engine never applies a component's modulation at
    // this rev, in kovvboj or on a box; said so, as it looks like it should.
    let colour = |name: &str| {
        let colour =
            |i: &&rustjay_isf::isf::Input| matches!(i.ty, rustjay_isf::isf::InputType::Color(_));
        fx.isf.inputs.iter().filter(colour).any(|i| i.name == name)
    };
    for name in &unmodulated {
        warnings.push(if colour(name) {
            format!("modulation on {name}, a colour input, which does nothing in kovvboj either")
        } else {
            format!("modulation on {name} (the box modulates number and point inputs)")
        });
    }
    if !clock_modulated.is_empty() {
        clock_modulated.sort();
        warnings.push(format!(
            "modulation on its clock's {} (the box sets Speed once, when it loads the look)",
            clock_modulated.join(", ")
        ));
    }
    let on_sources = scene.modulation.assignments.keys().filter(|k| {
        k.strip_prefix("mod:")
            .and_then(|k| k.split_once(':'))
            .is_some_and(|(id, _)| used.contains(id))
    });
    if on_sources.count() > 0 {
        warnings.push("modulation of its modulation".into());
    }
    if values
        .get(rustjay_isf::effect::TIME_SYNC)
        .is_some_and(|v| *v >= 0.5)
    {
        warnings.push("tempo-synced TIME (the box runs TIME on its clock × Speed)".into());
    }
    if text.contains("PHASE_INPUTS") {
        warnings.push("PHASE_INPUTS rates (the box runs them at 1)".into());
    }
    if !fx.isf.imported.is_empty() || shader.with_extension("vs").exists() {
        warnings.push("files beside the shader (IMPORTED images, a .vs)".into());
    }
    // The groups it's in, innermost first; at most one step a group, so a
    // broken file's parent loop can't hang the export.
    let mut groups: Vec<&str> = Vec::new();
    let mut group = topology
        .groups
        .iter()
        .find(|g| g.members.iter().any(|m| m == uuid));
    for _ in 0..topology.groups.len() {
        let Some(g) = group else { break };
        if !g.fx.is_empty() {
            groups.push(&g.name);
        }
        group = g
            .parent
            .as_ref()
            .and_then(|p| topology.groups.iter().find(|g| g.uuid == *p));
    }
    if !groups.is_empty() {
        warnings.push(format!("group effects ({})", groups.join(", ")));
    }
    if !topology.master_fx.is_empty() {
        warnings.push(format!("{} master effect(s)", topology.master_fx.len()));
    }
    let others = topology
        .layers
        .iter()
        .filter(|l| l.uuid != uuid && !l.mute)
        .count();
    if others > 0 {
        warnings.push(format!("the mix ({others} other layer(s) show with it)"));
    }

    // Written straight from the structs, not through `serde_json::Value`,
    // which widens each f32 (0.1 would read 0.10000000149011612).
    #[derive(serde::Serialize)]
    struct File<'a> {
        values: &'a BTreeMap<String, f32>,
        modulation: &'a ModulationEngine,
    }
    let file = File {
        values: &values,
        modulation: &m,
    };
    let json = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
    let size = std::fs::metadata(&shader).map_err(|e| e.to_string())?.len();
    if size > MAX_FILE || json.len() as u64 > MAX_FILE {
        return Err(format!(
            "'{}': a box takes look files of at most 1 MB",
            layer.name
        ));
    }
    Ok(Look {
        name: box_name(&layer.name, uuid),
        shader,
        json,
        warnings,
    })
}

/// Write `look` into `dir` as `<name>.fs` and `<name>.json`, replacing a look
/// of that name.
pub fn write(look: &Look, dir: &Path) -> Result<(), String> {
    let at = |ext: &str| dir.join(format!("{}.{ext}", look.name));
    let fail = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(fail)?;
    // A look exported back into the folder its shader came from is there
    // already, and copying a file onto itself empties it.
    if !same_file(&look.shader, &at("fs")) {
        std::fs::copy(&look.shader, at("fs")).map_err(fail)?;
    }
    std::fs::write(at("json"), &look.json).map_err(fail)
}

/// Whether `a` and `b` are one file: both there, at one canonical path.
fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Export the look the UI or the API asked for. With no folder (the API's
/// way), it goes in the set's `kovvito/looks`: an API caller doesn't choose
/// where this process writes.
pub fn export_pending(state: &mut crate::KovvbojAppState, engine: &rustjay_core::EngineState) {
    let Some((uuid, dir)) = state.pending_look_export.take() else {
        return;
    };
    let dir = dir.unwrap_or_else(|| state.workspace.dir.join("kovvito").join("looks"));
    let scene = {
        let mixer = state.mixer.lock().unwrap_or_else(|e| e.into_inner());
        state.scene_snapshot_if_ready(&mixer)
    };
    let done = scene
        .ok_or_else(|| "the scene isn't ready yet".to_string())
        .and_then(|scene| look(&scene, &uuid, &crate::scene::topology_base()))
        .and_then(|look| write(&look, &dir).map(|_| look));
    use rustjay_core::NotificationLevel::{Error, Success, Warning};
    let (message, level) = match done {
        Ok(look) if look.warnings.is_empty() => (
            format!("Exported look '{}' to {}", look.name, dir.display()),
            Success,
        ),
        Ok(look) => {
            let message = format!(
                "Exported look '{}' to {}. A box won't show {}",
                look.name,
                dir.display(),
                look.warnings.join("; ")
            );
            (message, Warning)
        }
        Err(e) => (format!("Could not export the look: {e}"), Error),
    };
    log::info!("[kovvito] {message}");
    engine.notify(message, level, std::time::Duration::from_secs(10));
}

/// `name`, or `name 2`, `name 3`… when `taken` has it: two layers or
/// outputs of one name must not write one file.
fn unique(name: String, taken: &mut BTreeSet<String>) -> String {
    let mut n = 1;
    let mut out = name.clone();
    while !taken.insert(out.to_lowercase()) {
        n += 1;
        let base: String = name.chars().take(60).collect();
        out = format!("{} {n}", base.trim_end());
    }
    out
}

/// Write a show folder for kovvito boxes into `dir`: `looks/<name>.fs` and
/// `.json` for each layer in `looks` (uuids), and `<name>.ledmap.json` for
/// each lighting output `maps` names (indices into the stage's). No playlist: the box's
/// playlist format for looks isn't settled. Returns a line per look and map:
/// what it wrote and what a box won't show, or why it couldn't.
pub fn write_show(
    scene: &Scene,
    maps: Option<(&crate::stage::KovvbojStage, &[usize])>,
    looks: &[String],
    base: &Path,
    dir: &Path,
) -> Vec<String> {
    let mut lines = Vec::new();
    let mut taken = BTreeSet::new();
    for uuid in looks {
        let made = look(scene, uuid, base).and_then(|mut l| {
            l.name = unique(l.name, &mut taken);
            write(&l, &dir.join("looks")).map(|_| l)
        });
        lines.push(match made {
            Ok(l) if l.warnings.is_empty() => format!("looks/{}: written", l.name),
            Ok(l) => format!(
                "looks/{}: a box won't show {}",
                l.name,
                l.warnings.join("; ")
            ),
            Err(e) => format!("look: {e}"),
        });
    }
    #[cfg(feature = "projection")]
    if let Some((stage, outputs)) = maps {
        let names: std::collections::HashMap<String, String> = scene
            .topology
            .iter()
            .flat_map(|t| &t.layers)
            .map(|l| (l.uuid.clone(), l.name.clone()))
            .collect();
        let mut taken = BTreeSet::new();
        for &i in outputs {
            let made = ledmap(stage, i, &names).and_then(|mut m| {
                m.name = unique(m.name, &mut taken);
                let path = dir.join(format!("{}.ledmap.json", m.name));
                // The LED surface's own map: writing over it would move the
                // live LEDs and lose the calibration.
                let own = stage.led_surface.as_ref().map(|l| Path::new(&l.path));
                if own.is_some_and(|own| same_file(own, &path)) {
                    return Err(format!(
                        "{}: that's the LED surface's own map: export to another folder",
                        path.display()
                    ));
                }
                let json = serde_json::to_vec_pretty(&m.map).map_err(|e| e.to_string())?;
                std::fs::create_dir_all(dir)
                    .and_then(|_| std::fs::write(&path, json))
                    .map_err(|e| format!("{}: {e}", dir.display()))?;
                Ok(m)
            });
            lines.push(match made {
                Ok(m) => {
                    let universes: BTreeSet<u16> = m.map.leds.iter().map(|l| l.universe).collect();
                    let (first, last) = (universes.first(), universes.last());
                    let span = match (first, last) {
                        (Some(a), Some(b)) if a != b => format!("{} universes {a}–{b}", m.protocol),
                        _ => format!("{} universe {}", m.protocol, first.unwrap_or(&0)),
                    };
                    let pictures: Vec<&str> = m.pictures.iter().map(String::as_str).collect();
                    let mut line = format!(
                        "{}.ledmap.json: {} LEDs, {span}, sampling {}",
                        m.name,
                        m.map.leds.len(),
                        pictures.join(" and ")
                    );
                    if m.protocol == "sACN" {
                        line += " (sACN: tick Multicast in WLED's E1.31 settings)";
                    }
                    if !m.warnings.is_empty() {
                        line += &format!("; a box won't show {}", m.warnings.join("; "));
                    }
                    line
                }
                Err(e) => format!("map: {e}"),
            });
        }
    }
    #[cfg(not(feature = "projection"))]
    let _ = maps;
    lines
}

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
            });
        }
    }

    #[cfg(feature = "spatial")]
    if output.spatial.is_some() {
        rig(
            stage,
            &mut points,
            &mut pictures,
            &mut warnings,
            &mut white,
            &layer,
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

    let leds = points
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
        map,
        pictures,
        protocol: if sacn { "sACN" } else { "Art-Net" },
        warnings,
    })
}

/// The 3D rig's LEDs, flattened as kovvboj samples them: each pixel reads the
/// source at `x/16 + ½, ½ − y/16` (world metres, depth ignored), then the
/// source's crop, clamped to the picture's edge (rustjay-spatial's
/// `probe.wgsl`, `projected_input`). Patched as kovvboj patches it: from the
/// first lighting output carrying it, bar after bar (`patch_rows`).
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
) -> Result<(), String> {
    use crate::stage::{SpatialSource, SurfaceSource};
    let config = &stage.spatial;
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
        SpatialSource::Projectors => {
            return Err(
                "the 3D rig takes the projectors' light, where beams overlap and add up: \
                        there's no one picture to flatten it to. Set its Source to a picture"
                    .into(),
            );
        }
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
    let mut positions = layout.positions.iter();
    let mut clamped = 0;
    for row in rows {
        for ((universe, channel), pos) in
            addresses(row.pixels, row.footprint, row.universe, row.channel)
                .into_iter()
                .zip(positions.by_ref())
        {
            let flat = [pos[0] / 16.0 + 0.5, 0.5 - pos[1] / 16.0];
            let uv = [0, 1].map(|a| crop[a] + (crop[a + 2] - crop[a]) * flat[a]);
            clamped += usize::from(uv.iter().any(|c| !(0.0..=1.0).contains(c)));
            let uv = uv.map(|c| c.clamp(0.0, 1.0));
            points.push(Point {
                uv,
                universe,
                channel,
                order: order.clone(),
            });
        }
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
    use crate::scene::{FxDesc, GroupDesc, LayerDesc, Topology};
    use std::collections::HashMap;

    const SHADER: &str = r#"/*{"INPUTS": [
        {"NAME": "level", "TYPE": "float", "DEFAULT": 0.5},
        {"NAME": "centre", "TYPE": "point2D", "DEFAULT": [0.5, 0.5]},
        {"NAME": "tint", "TYPE": "color", "DEFAULT": [1.0, 0.0, 0.0, 1.0]}]}*/
void main() { gl_FragColor = tint * level * fract(TIME) * distance(isf_FragNormCoord, centre); }
"#;

    fn lfo(uuid: &str) -> serde_json::Value {
        serde_json::json!({"uuid": uuid, "source": {"LFO": {"waveform": "Sine", "frequency": 0.25,
            "phase": 0.0, "amplitude": 1.0, "bipolar": false, "tempo_sync": false, "division": 2,
            "phase_offset_degrees": 0.0, "enabled": true}}})
    }

    fn layer(uuid: &str, path: &Path, fx: Vec<FxDesc>) -> LayerDesc {
        LayerDesc {
            uuid: uuid.into(),
            name: "Fire / Ice".into(),
            source: crate::sources::SourceEntry {
                id: "fire".into(),
                name: "fire".into(),
                kind: crate::sources::SourceKind::Isf,
                path: Some(path.to_path_buf()),
                device_index: 0,
                text: None,
            },
            opacity: 0.5,
            blend_mode: Default::default(),
            solo: false,
            mute: false,
            fx,
        }
    }

    /// Export a layer, then read it back as the box does: `IsfEffect::from_path`
    /// for the shader, its `{values, modulation}` with `ModulationEngine` by serde.
    #[test]
    fn a_look_reads_back_as_the_box_reads_it() {
        let dir = std::env::temp_dir().join(format!("kovvito-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shader = dir.join("fire.fs");
        std::fs::write(&shader, SHADER).unwrap();
        let effect = FxDesc {
            uuid: "F".into(),
            path: "blur.fs".into(),
            enabled: true,
        };
        let mut scene = Scene::from_mixer(&rustjay_mixer::Mixer::new(), &Default::default());
        scene.topology = Some(Topology {
            layers: vec![
                layer("L", &shader, vec![effect.clone()]),
                layer("O", &shader, vec![]),
            ],
            groups: vec![GroupDesc {
                uuid: "G".into(),
                name: "Bus".into(),
                members: vec!["L".into()],
                parent: None,
                opacity: 1.0,
                blend_mode: Default::default(),
                solo: false,
                mute: false,
                collapsed: false,
                fx: vec![effect],
            }],
            ..Default::default()
        });
        let params = [
            ("level", 0.7),
            ("centre_x", 0.25),
            ("centre_y", 0.75),
            ("tint_r", 0.1),
            ("tint_g", 0.2),
            ("tint_b", 0.3),
            ("tint_a", 1.0),
            ("time_speed", 2.0),
            ("time_sync", 1.0),
            ("opacity", 0.5),
            ("fxF_amount", 0.3),
        ];
        scene.params = params
            .iter()
            .map(|(k, v)| (format!("ch_L_{k}"), *v))
            .collect();
        scene.params.insert("ch_O_level".into(), 0.9);
        let to = |id: &str, component: Option<usize>| serde_json::json!([{"source_id": id, "amount": 0.5, "component": component}]);
        scene.modulation = serde_json::from_value(serde_json::json!({"format": 1,
            "sources": [lfo("lfo"), lfo("gate"),
                {"uuid": "env", "source": {"ADSR": {"gate_source": "gate", "attack": 0.01,
                    "decay": 0.1, "sustain": 0.5, "release": 0.2}}},
                lfo("spare")],
            "assignments": {
                "ch_L_level": to("lfo", None),
                "ch_L_centre_x": [{"source_id": "env", "amount": 1.0, "component": null},
                                  {"source_id": "gone", "amount": 1.0, "component": null}],
                "ch_L_tint": to("spare", Some(0)),
                "ch_L_time_speed": to("spare", None),
                "ch_L_fxF_amount": to("spare", None),
                "ch_O_level": to("spare", None),
                "mod:lfo:frequency": to("spare", None)}}))
        .unwrap();

        let look = look(&scene, "L", Path::new("/nowhere")).unwrap();
        let out = dir.join("out");
        write(&look, &out).unwrap();
        assert_eq!(look.name, "Fire _ Ice");

        // The shader, byte for byte, loads as the box loads it.
        assert_eq!(
            std::fs::read_to_string(out.join("Fire _ Ice.fs")).unwrap(),
            SHADER
        );
        let fx = rustjay_isf::IsfEffect::from_path(&out.join("Fire _ Ice.fs")).unwrap();
        #[derive(serde::Deserialize)]
        struct Saved {
            values: HashMap<String, f32>,
            modulation: serde_json::Value,
        }
        let saved: Saved =
            serde_json::from_slice(&std::fs::read(out.join("Fire _ Ice.json")).unwrap()).unwrap();

        // Every value is the layer's, under the shader's own name, and lands
        // on a key the box's state has; the effect's and the mixer's don't come.
        let want: HashMap<String, f32> = params[..9]
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect();
        assert_eq!(saved.values, want);
        let mut state = fx.default_state();
        let ids: Vec<String> = fx.parameters().into_iter().map(|p| p.id).collect();
        assert!(
            saved
                .values
                .keys()
                .all(|k| state.values.contains_key(k) || ids.contains(k))
        );
        state.values.extend(saved.values);

        // The modulation is ModulationEngine's own format 1, whole through a
        // round trip: what the inputs use and the gate the envelope opens on.
        assert_eq!(saved.modulation["format"], 1);
        let m: ModulationEngine = serde_json::from_value(saved.modulation.clone()).unwrap();
        let again: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(again, saved.modulation);
        let sources: Vec<&str> = m.sources.iter().map(|s| s.uuid.as_str()).collect();
        assert_eq!(sources, ["lfo", "gate", "env"]);
        let mut modulated: Vec<&str> = m.assignments.keys().map(String::as_str).collect();
        modulated.sort();
        assert_eq!(modulated, ["centre_x", "level"]);
        assert_eq!(
            m.assignments["centre_x"].len(),
            1,
            "the gone source's entry is left out"
        );
        assert!(modulated.iter().all(|k| ids.iter().any(|id| id == k)));

        let warned = look.warnings.join("\n");
        for said in [
            "its 1 effect(s)",
            "its opacity (50%)",
            "modulation on tint, a colour input, which does nothing in kovvboj either",
            "modulation of its modulation",
            "tempo-synced TIME",
            "modulation on its clock's Speed",
            "group effects (Bus)",
            "the mix (1 other layer(s)",
        ] {
            assert!(warned.contains(said), "no {said:?} in\n{warned}");
        }
        assert!(
            !warned.contains("fxF"),
            "the effect's own modulation is the effect's warning"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_are_ones_the_box_takes() {
        assert_eq!(box_name("Fire / Ice: v2!", "u"), "Fire _ Ice_ v2");
        assert_eq!(box_name("  ☆☆  ", "a1b2"), "a1b2");
        assert_eq!(box_name("", ""), "look");
        let long = box_name(&format!("{} x", "a".repeat(63)), "u");
        assert_eq!(long, "a".repeat(63)); // cut at 64, then no space left at the end
    }
    /// A look exported into the folder its shader already lives in (looks
    /// exported, loaded back as layers, exported again) keeps its shader:
    /// copying a file onto itself empties it.
    #[test]
    fn a_look_exported_over_its_own_shader_keeps_it() {
        let dir = std::env::temp_dir().join(format!("kovvito-self-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("looks")).unwrap();
        let shader = dir.join("looks/Plasma.fs");
        std::fs::write(&shader, SHADER).unwrap();
        let look = Look {
            name: "Plasma".into(),
            shader: shader.clone(),
            json: b"{}".to_vec(),
            warnings: vec![],
        };
        write(&look, &dir.join("looks")).unwrap();
        assert_eq!(std::fs::read_to_string(&shader).unwrap(), SHADER);
        let _ = std::fs::remove_dir_all(&dir);
    }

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
        let lines = write_show(&scene, Some((&stage, &[0])), &[], Path::new("/"), &dir);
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
        let warned = ledmap(&stage, 0, &Default::default())
            .unwrap()
            .warnings
            .join("\n");
        assert!(warned.contains("RGBW white (segment Segment)"), "{warned}");
        let _ = std::fs::remove_dir_all(&dir);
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
        let map = ledmap(&stage, 0, &Default::default()).unwrap().map;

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
        let map = ledmap(&stage, 0, &Default::default()).unwrap().map;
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
        let refused = ledmap(&stage, 0, &Default::default()).unwrap_err();
        assert!(refused.contains("no one picture"), "{refused}");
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
        let lines = write_show(&scene, Some((&stage, &[0])), &[], Path::new("/"), &dir);
        assert_eq!(std::fs::read(&map).unwrap(), before, "{lines:?}");
        assert!(lines[0].contains("LED surface's own map"), "{lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn two_of_one_name_write_two_files() {
        let mut taken = BTreeSet::new();
        let names: Vec<String> = ["Box", "box", "Box 2", "Box"]
            .map(|n| unique(n.into(), &mut taken))
            .into();
        assert_eq!(names, ["Box", "box 2", "Box 2 2", "Box 3"]);
        let long = unique("a".repeat(64), &mut taken);
        assert_eq!(
            unique("a".repeat(64), &mut taken),
            format!("{} 2", "a".repeat(60))
        );
        assert_eq!(long.len(), 64);
    }
}

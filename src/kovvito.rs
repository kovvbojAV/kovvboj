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

#[cfg(feature = "projection")]
mod map;
#[cfg(feature = "projection")]
pub use map::{Map, ledmap};
mod send;
pub use send::{box_url, send};

/// Where a 3D rig's one lit virtual projector throws its picture on each of
/// the rig's LEDs, in probe order: `SpatialScene::projector_uv`, `None` off
/// its beam. Only the running rig knows where its projectors are
/// (`crate::spatial::SpatialRuntime::beam`), so the caller brings it.
#[derive(Debug, Clone)]
pub struct Beam {
    pub projector: String,
    pub uv: Vec<Option<[f32; 2]>>,
    /// The running rig's bars (name, LEDs), to check the model on disk is it.
    pub bars: Vec<(String, usize)>,
}

/// What a show folder writes maps for: the stage, its lighting outputs'
/// indices, and the running rig's beam when projectors light it.
pub type Maps<'a> = (
    &'a crate::stage::KovvbojStage,
    &'a [usize],
    Option<&'a Result<Beam, String>>,
);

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

/// Effects a box runs after a look's own shader, at most (CheremyPixelPusher
/// `pixels/src/look.rs`, `MAX_EFFECTS`): it refuses a look with more.
const MAX_EFFECTS: usize = 8;

/// One shader of a look, the layer's own or an effect's, as a box runs it.
struct Stage {
    /// Its ISF source.
    text: String,
    /// Its values and modulation, under its own input names.
    values: BTreeMap<String, f32>,
    modulation: ModulationEngine,
    /// What kovvboj does with it that a box won't.
    warnings: Vec<String>,
}

/// The shader at `path` with what `scene` sets on it under `prefix`
/// (`ch_<layer>_`, or `ch_<layer>_fx<slot>_` for an effect): values and
/// modulation for only the inputs a box sets and modulates, and an ADSR's
/// gate source with it. Keys starting with one of `others` belong to
/// another shader, and aren't this one's to warn about.
fn stage(scene: &Scene, path: &Path, prefix: &str, others: &[String]) -> Result<Stage, String> {
    let fx = rustjay_isf::IsfEffect::from_path(path)
        .map_err(|e| format!("{}: {e:#}", path.display()))?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;

    // What the box sets (its state's values) and what it modulates (inputs
    // with a range): the layer's other keys, its opacity or another shader's,
    // would be noise or, worse, land on an input of that name.
    let modulated: BTreeSet<String> = fx.parameters().into_iter().map(|p| p.id).collect();
    let mut known: BTreeSet<String> = fx.default_state().values.into_keys().collect();
    known.extend(modulated.iter().cloned());
    let input = |key: &str| key.strip_prefix(prefix).map(str::to_owned);
    let values: BTreeMap<String, f32> = scene
        .params
        .iter()
        .filter_map(|(k, v)| input(k).filter(|k| known.contains(k)).map(|k| (k, *v)))
        .collect();

    let mut warnings = Vec::new();
    let mut unmodulated = BTreeSet::new();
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
        } else if !others.iter().any(|f| name.starts_with(f.as_str())) {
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
    if !fx.isf.imported.is_empty() || path.with_extension("vs").exists() {
        warnings.push("files beside the shader (IMPORTED images, a .vs)".into());
    }
    Ok(Stage {
        text,
        values,
        modulation: m,
        warnings,
    })
}

/// The look of layer `uuid` in `scene`: its shader and, as a box runs them
/// after it, its enabled effects, each its own shader, values and
/// modulation. `base` resolves a relative shader path, as the scene's own
/// load does.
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
    let slot = |f: &crate::scene::FxDesc| format!("fx{}_", f.uuid);
    let effect_keys: Vec<String> = layer.fx.iter().map(slot).collect();
    let own = stage(scene, &shader, &format!("ch_{uuid}_"), &effect_keys)?;
    let mut warnings = own.warnings;

    /// One of a look's effects, as `<name>.json` carries it.
    #[derive(serde::Serialize)]
    struct Effect {
        shader: String,
        values: BTreeMap<String, f32>,
        modulation: ModulationEngine,
    }
    // Disabled ones aren't drawn in kovvboj either.
    let mut effects = Vec::new();
    for f in layer.fx.iter().filter(|f| f.enabled) {
        if effects.len() == MAX_EFFECTS {
            warnings.push(format!(
                "its effects after the first {MAX_EFFECTS} (a box takes {MAX_EFFECTS})"
            ));
            break;
        }
        let path = crate::scene::resolve(&f.path, base);
        let s = stage(scene, &path, &format!("ch_{uuid}_{}", slot(f)), &[])
            .map_err(|e| format!("'{}': effect {e}", layer.name))?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        warnings.extend(s.warnings.iter().map(|w| format!("effect {name}: {w}")));
        effects.push(Effect {
            shader: s.text,
            values: s.values,
            modulation: s.modulation,
        });
    }

    if layer.opacity < 1.0 {
        warnings.push(format!("its opacity ({:.0}%)", layer.opacity * 100.0));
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
    // No "effects" without any: a box from before effects reads the same.
    #[derive(serde::Serialize)]
    struct File<'a> {
        values: &'a BTreeMap<String, f32>,
        modulation: &'a ModulationEngine,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        effects: &'a Vec<Effect>,
    }
    let file = File {
        values: &own.values,
        modulation: &own.modulation,
        effects: &effects,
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
    maps: Option<Maps<'_>>,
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
    if let Some((stage, outputs, beam)) = maps {
        let names: std::collections::HashMap<String, String> = scene
            .topology
            .iter()
            .flat_map(|t| &t.layers)
            .map(|l| (l.uuid.clone(), l.name.clone()))
            .collect();
        let mut taken = BTreeSet::new();
        for &i in outputs {
            let made = ledmap(stage, i, &names, beam).and_then(|mut m| {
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
                    if m.small {
                        line += "; a box can render it at PIXELS_SIZE=160x90, a quarter of the \
                                 work, with every LED still on a pixel of its own";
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

    const EFFECT: &str = r#"/*{"INPUTS": [
        {"NAME": "inputImage", "TYPE": "image"},
        {"NAME": "amount", "TYPE": "float", "DEFAULT": 1.0}]}*/
void main() { vec4 c = IMG_THIS_PIXEL(inputImage); gl_FragColor = vec4(mix(c.rgb, 1.0 - c.rgb, amount), c.a); }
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
        let invert = dir.join("invert.fs");
        std::fs::write(&invert, EFFECT).unwrap();
        let effect = FxDesc {
            uuid: "F".into(),
            path: invert.clone(),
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
            effects: Option<Vec<Effect>>,
        }
        #[derive(serde::Deserialize)]
        struct Effect {
            shader: String,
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

        // Its effect, as the box runs it after the shader: its source, its
        // own values and its own modulation, from the effect's keys.
        let [effect] = saved.effects.unwrap().try_into().ok().expect("one effect");
        assert_eq!(effect.shader, EFFECT);
        assert!(rustjay_isf::IsfEffect::from_path(&invert).is_ok());
        assert_eq!(effect.values, HashMap::from([("amount".to_string(), 0.3)]));
        let m: ModulationEngine = serde_json::from_value(effect.modulation).unwrap();
        let sources: Vec<&str> = m.sources.iter().map(|s| s.uuid.as_str()).collect();
        assert_eq!(
            (
                m.assignments.keys().map(String::as_str).collect::<Vec<_>>(),
                sources
            ),
            (vec!["amount"], vec!["spare"])
        );

        let warned = look.warnings.join("\n");
        assert!(
            !warned.contains("effect(s)"),
            "a layer's effects are carried now:\n{warned}"
        );
        for said in [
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

        // A disabled effect isn't drawn in kovvboj either; a box takes eight.
        let layer = &mut scene.topology.as_mut().unwrap().layers[0];
        layer.fx = (0..10)
            .map(|i| FxDesc {
                uuid: format!("E{i}"),
                path: invert.clone(),
                enabled: i != 0,
            })
            .collect();
        let capped = super::look(&scene, "L", Path::new("/nowhere")).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&capped.json).unwrap();
        assert_eq!(json["effects"].as_array().unwrap().len(), MAX_EFFECTS);
        assert!(
            capped
                .warnings
                .iter()
                .any(|w| w.contains("after the first 8")),
            "{:?}",
            capped.warnings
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

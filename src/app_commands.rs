use crate::api_state::{AppCommand, ArtNetConfig};
use crate::sources::{Registry, SourceEntry};
use crate::{EffectTarget, KovvbojAppState, PendingEffect, PendingLayer, PendingRemoval};

/// Applies what the API queued since the last frame. A rejected command is
/// logged and shown as a notification: the HTTP call only said "queued".
pub fn drain(state: &mut KovvbojAppState, engine: &rustjay_core::EngineState) {
    let commands = engine
        .app_command_queue
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default();
    for value in commands {
        let result = serde_json::from_value::<AppCommand>(value)
            .map_err(|error| error.to_string())
            .and_then(|command| apply(state, command));
        if let Err(error) = result {
            log::warn!("[Kovvboj] remote show command failed: {error}");
            engine.notify(
                format!("Remote show command failed: {error}"),
                rustjay_core::NotificationLevel::Error,
                std::time::Duration::from_secs(6),
            );
        }
    }
}

pub fn apply(state: &mut KovvbojAppState, command: AppCommand) -> Result<(), String> {
    match command {
        AppCommand::AddLayer { source, deck } => {
            if deck.is_some_and(|deck| deck > 1) {
                return Err("deck must be 0 (A) or 1 (B)".into());
            }
            let source = find_source(&state.registry, &source, false)?;
            state.pending_layers.push(PendingLayer {
                source,
                saved: None,
                deck,
            });
        }
        AppCommand::AddEffect { shader, layer } => {
            let source = find_source(&state.registry, &shader, true)?;
            let path = source
                .path
                .ok_or_else(|| format!("shader '{}' has no file path", source.name))?;
            let target = match layer {
                Some(layer) => EffectTarget::Layer {
                    layer_uuid: find_layer(state, &layer)?,
                },
                None => EffectTarget::Master,
            };
            state.pending_effects.push(PendingEffect {
                path,
                target,
                index: None,
            });
        }
        AppCommand::RemoveLayer { layer } => {
            let layer_uuid = find_layer(state, &layer)?;
            state.pending_removals.push(PendingRemoval { layer_uuid });
        }
        AppCommand::ConfigureArtNet { config } => configure_artnet(state, config)?,
        AppCommand::SaveShow => state.pending_api_save = true,
        #[cfg(feature = "mixer")]
        AppCommand::ExportLook { layer } => {
            state.pending_look_export = Some((find_layer(state, &layer)?, None));
        }
        AppCommand::Record { on } => state.remote.record = Some(on),
        #[cfg(feature = "projection")]
        AppCommand::RecordHeadless { output, on } => {
            let headless = state
                .stage
                .headless_outputs
                .get_mut(output)
                .ok_or_else(|| format!("no headless output {output}"))?;
            if !matches!(headless.output_type, crate::stage::OutputType::Recording) {
                return Err(format!("headless output {output} isn't a Recording output"));
            }
            headless.recording.set(on);
        }
        AppCommand::ShowView { view } => state.remote.view = Some(view),
        AppCommand::Screenshot { name } => {
            // The name becomes a file name: nothing that could leave the folder.
            let ok = (1..=64).contains(&name.len())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !ok {
                return Err("a screenshot name is 1-64 letters, digits, - or _".into());
            }
            state.remote.screenshot = Some(name);
        }
    }
    Ok(())
}

fn find_source(
    registry: &Registry,
    query: &str,
    shaders_only: bool,
) -> Result<SourceEntry, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("source name cannot be empty".into());
    }
    let entries: Vec<&SourceEntry> = if shaders_only {
        registry.shaders.iter().collect()
    } else {
        registry
            .shaders
            .iter()
            .chain(&registry.images)
            .chain(&registry.videos)
            .chain(&registry.streams)
            .chain(&registry.builtins)
            .collect()
    };
    // An exact id wins. Ids can repeat across kinds (the built-in Solid Color
    // and the bundled solid_color.fs): then the built-in wins, as a file can
    // always be named by its path instead.
    let by_id: Vec<&SourceEntry> = entries.iter().copied().filter(|e| e.id == query).collect();
    if let Some(entry) = by_id.iter().find(|e| by_id.len() == 1 || e.path.is_none()) {
        return Ok((*entry).clone());
    }
    let mut matches = entries.into_iter().filter(|entry| {
        entry.name.eq_ignore_ascii_case(query)
            || entry
                .path
                .as_ref()
                .is_some_and(|path| path.to_string_lossy() == query)
    });
    let first = matches
        .next()
        .ok_or_else(|| format!("library source '{query}' was not found"))?;
    if matches.next().is_some() {
        return Err(format!("library source '{query}' is ambiguous; use its id"));
    }
    Ok(first.clone())
}

fn find_layer(state: &KovvbojAppState, query: &str) -> Result<String, String> {
    let mixer = state.mixer.lock().map_err(|_| "mixer lock poisoned")?;
    // An exact id wins: names repeat (two "ColorCycle" layers), and one
    // layer's id can equal another's name.
    if let Some(channel) = mixer.channels.iter().find(|channel| channel.uuid == query) {
        return Ok(channel.uuid.clone());
    }
    let mut matches = mixer
        .channels
        .iter()
        .filter(|channel| channel.name.eq_ignore_ascii_case(query));
    let first = matches
        .next()
        .ok_or_else(|| format!("layer '{query}' was not found"))?;
    if matches.next().is_some() {
        return Err(format!("layer '{query}' is ambiguous; use its id"));
    }
    Ok(first.uuid.clone())
}

#[cfg(feature = "projection")]
fn configure_artnet(state: &mut KovvbojAppState, config: ArtNetConfig) -> Result<(), String> {
    use crate::stage::{LightingOutput, LightingSegment, OutputType};

    let name = config.name.trim();
    if name.is_empty() {
        return Err("Art-Net output name cannot be empty".into());
    }
    if config.universe > 32_767 {
        return Err("Art-Net universe must be between 0 and 32767".into());
    }
    if !(1..=512).contains(&config.channel) {
        return Err("DMX start channel must be between 1 and 512".into());
    }
    if !(1..=4096).contains(&config.columns) || !(1..=4096).contains(&config.rows) {
        return Err("Art-Net grid rows and columns must be between 1 and 4096".into());
    }
    if !config.gamma.is_finite() || !(0.5..=4.0).contains(&config.gamma) {
        return Err("gamma must be between 0.5 and 4.0".into());
    }
    if !config.fps.is_finite() || !(1.0..=100.0).contains(&config.fps) {
        return Err("fps must be between 1 and 100".into());
    }
    if !config.dest_ip.trim().is_empty()
        && config.dest_ip.trim().parse::<std::net::Ipv4Addr>().is_err()
    {
        return Err("dest_ip must be an IPv4 address or empty for broadcast".into());
    }
    let profile = state
        .stage
        .fixture_profiles
        .iter()
        .find(|profile| profile.id == config.profile)
        .ok_or_else(|| format!("fixture profile '{}' was not found", config.profile))?;
    let footprint = profile.footprint();
    if footprint == 0 || footprint > 512 {
        return Err("fixture profile must use between 1 and 512 DMX channels".into());
    }
    let spans = crate::stage::lighting_segment_spans(
        &OutputType::ArtNet,
        name,
        "Segment",
        config.universe,
        config.channel,
        footprint,
        config.columns as usize * config.rows as usize,
    );
    if spans.iter().any(|span| span.universe > 32_767) {
        return Err("the fixture patch exceeds Art-Net universe 32767".into());
    }

    let mut output = LightingOutput {
        name: name.to_string(),
        enabled: config.enabled,
        output_type: OutputType::ArtNet,
        gamma: config.gamma,
        ..LightingOutput::default()
    };
    output.transport.dest_ip = config.dest_ip.trim().to_string();
    output.transport.fps = config.fps;
    output.segments = vec![LightingSegment {
        grid: [config.columns, config.rows],
        profile: config.profile,
        start_universe: config.universe,
        start_channel: config.channel,
        ..LightingSegment::default()
    }];
    if let Some(index) = state
        .stage
        .lighting_outputs
        .iter()
        .position(|output| output.name == name)
    {
        state.stage.lighting_outputs[index] = output;
    } else {
        state.stage.lighting_outputs.push(output);
    }
    Ok(())
}

#[cfg(not(feature = "projection"))]
fn configure_artnet(_state: &mut KovvbojAppState, _config: ArtNetConfig) -> Result<(), String> {
    Err("this KOVVBOJ build has no projection/lighting support".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::SourceKind;

    #[test]
    fn mcp_add_layer_uses_the_normal_pending_edit_queue() {
        let mut state = KovvbojAppState::default();
        state.registry.builtins.push(SourceEntry {
            id: "solid".into(),
            name: "Solid".into(),
            kind: SourceKind::SolidColor,
            path: None,
            device_index: 0,
            text: None,
        });
        apply(
            &mut state,
            AppCommand::AddLayer {
                source: "solid".into(),
                deck: Some(1),
            },
        )
        .unwrap();
        assert_eq!(state.pending_layers.len(), 1);
        assert_eq!(state.pending_layers[0].deck, Some(1));
        assert_eq!(state.pending_layers[0].source.id, "solid");
    }

    #[test]
    fn mcp_save_waits_for_pending_edits() {
        let mut state = KovvbojAppState::default();
        apply(&mut state, AppCommand::SaveShow).unwrap();
        assert!(state.pending_api_save);
    }

    #[cfg(feature = "projection")]
    #[test]
    fn mcp_can_patch_artnet_from_universe_zero() {
        let mut state = KovvbojAppState::default();
        state.stage.ensure_builtin_fixture_profiles();
        apply(
            &mut state,
            AppCommand::ConfigureArtNet {
                config: ArtNetConfig {
                    name: "Pixel bar".into(),
                    enabled: true,
                    dest_ip: String::new(),
                    gamma: 2.2,
                    fps: 44.0,
                    universe: 0,
                    channel: 1,
                    columns: 18,
                    rows: 1,
                    profile: "rgb".into(),
                },
            },
        )
        .unwrap();
        let output = &state.stage.lighting_outputs[0];
        assert_eq!(output.output_type, crate::stage::OutputType::ArtNet);
        assert_eq!(output.segments[0].start_universe, 0);
    }

    #[cfg(feature = "projection")]
    #[test]
    fn mcp_rejects_a_patch_beyond_artnet_address_space() {
        let mut state = KovvbojAppState::default();
        state.stage.ensure_builtin_fixture_profiles();
        let result = apply(
            &mut state,
            AppCommand::ConfigureArtNet {
                config: ArtNetConfig {
                    name: "Too far".into(),
                    enabled: true,
                    dest_ip: String::new(),
                    gamma: 2.2,
                    fps: 44.0,
                    universe: 32767,
                    channel: 512,
                    columns: 1,
                    rows: 1,
                    profile: "rgb".into(),
                },
            },
        );
        assert!(result.is_err());
        assert!(state.stage.lighting_outputs.is_empty());
    }

    #[test]
    fn remote_ui_commands_reach_the_shell_and_names_stay_in_the_folder() {
        let mut state = KovvbojAppState::default();
        apply(&mut state, AppCommand::Record { on: true }).unwrap();
        apply(
            &mut state,
            AppCommand::ShowView {
                view: crate::api_state::View::Stage,
            },
        )
        .unwrap();
        apply(
            &mut state,
            AppCommand::Screenshot {
                name: "stage-1".into(),
            },
        )
        .unwrap();
        assert_eq!(state.remote.record, Some(true));
        assert_eq!(state.remote.view, Some(crate::api_state::View::Stage));
        assert_eq!(state.remote.screenshot.as_deref(), Some("stage-1"));
        for bad in ["", "../x", "a/b", "a.png", &"x".repeat(65)] {
            let name = bad.to_string();
            assert!(
                apply(&mut state, AppCommand::Screenshot { name }).is_err(),
                "{bad:?}"
            );
        }
        #[cfg(feature = "projection")]
        assert!(
            apply(
                &mut state,
                AppCommand::RecordHeadless {
                    output: 9,
                    on: true
                }
            )
            .is_err()
        );
    }

    #[test]
    fn an_exact_layer_id_wins_over_a_name_it_collides_with() {
        use crate::sources::testing::StubSource;
        let state = KovvbojAppState::default();
        {
            let mut mixer = state.mixer.lock().unwrap();
            for (uuid, name) in [("ColorCycle", "ColorCycle"), ("ColorCycleB", "ColorCycle")] {
                mixer
                    .add_channel(rustjay_mixer::Channel::new(
                        uuid,
                        name,
                        Box::new(StubSource),
                    ))
                    .unwrap();
            }
        }
        assert_eq!(find_layer(&state, "ColorCycleB").unwrap(), "ColorCycleB");
        assert_eq!(find_layer(&state, "ColorCycle").unwrap(), "ColorCycle");
        assert!(
            find_layer(&state, "colorcycle").is_err(),
            "a shared name stays ambiguous"
        );
    }

    #[test]
    fn a_shared_source_id_picks_the_built_in_and_a_path_picks_the_file() {
        let mut state = KovvbojAppState::default();
        let entry = |kind, path: Option<&str>| SourceEntry {
            id: "solid_color".into(),
            name: "Solid Color".into(),
            kind,
            path: path.map(Into::into),
            device_index: 0,
            text: None,
        };
        state
            .registry
            .builtins
            .push(entry(SourceKind::SolidColor, None));
        state
            .registry
            .shaders
            .push(entry(SourceKind::Isf, Some("shaders/solid_color.fs")));
        let found = |q| find_source(&state.registry, q, false).unwrap().kind;
        assert_eq!(found("solid_color"), SourceKind::SolidColor);
        assert_eq!(found("shaders/solid_color.fs"), SourceKind::Isf);
    }
}

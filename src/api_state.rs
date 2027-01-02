//! Kovvboj's API state schema (app-owned).
//!
//! These DTOs serialize the deck/channel/effect structure + library registry
//! that this app publishes into `EngineState::app_state` (the generic opaque
//! JSON slot). The engine and `rustjay-api` know nothing about these types —
//! the schema lives entirely in the app. The snapshot is rebuilt each frame
//! with live (modulated) values, so HTTP reads and WebSocket deltas stay fresh.

use serde::{Deserialize, Serialize};

/// App-level snapshot published by Kovvboj.
#[derive(Debug, Clone, Serialize, Default)]
pub struct KovvbojStateSnapshot {
    /// Workspace containing the live show.
    pub workspace: String,
    /// Mixer crossfader value (live).
    pub crossfader: f32,
    /// All mixer channels.
    pub channels: Vec<KovvbojChannel>,
    /// Master-chain effects.
    pub master_effects: Vec<KovvbojEffect>,
    /// Library/registry snapshot.
    pub library: KovvbojLibrary,
    /// Pixel-mapped lighting patches, including Art-Net universes.
    #[cfg(feature = "projection")]
    pub lighting_outputs: Vec<crate::stage::LightingOutput>,
}

/// A structural or persistence command accepted through `/api/app/command`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppCommand {
    AddLayer {
        /// Library id, exact name, or source path.
        source: String,
        /// 0 for deck A, 1 for deck B, or no deck preference.
        deck: Option<usize>,
    },
    AddEffect {
        /// Shader id, exact name, or path.
        shader: String,
        /// Layer id/name. Omit to add to the master chain.
        layer: Option<String>,
    },
    RemoveLayer {
        /// Layer id or exact name.
        layer: String,
    },
    #[serde(rename = "configure_artnet")]
    ConfigureArtNet {
        config: ArtNetConfig,
    },
    SaveShow,
    /// Export an ISF layer as a kovvito look into the set's `kovvito/looks`.
    #[cfg(feature = "mixer")]
    ExportLook {
        /// Layer id or exact name.
        layer: String,
    },
    /// Start or stop recording the main output, as the top-bar REC does.
    Record {
        on: bool,
    },
    /// Start or stop recording one headless output (its index in OUTPUT); it
    /// has to be a Recording output.
    #[cfg(feature = "projection")]
    RecordHeadless {
        output: usize,
        on: bool,
    },
    /// Show MIX, STAGE or OUTPUT.
    ShowView {
        view: View,
    },
    /// Save a PNG of the control window as `screenshots/<name>.png` in the set.
    Screenshot {
        /// 1–64 letters, digits, `-` or `_`.
        name: String,
    },
}

/// The workflows the centre column can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    Mix,
    Stage,
    Output,
}

/// UI actions asked for over the API, which the shell does on its next frame.
#[derive(Debug, Default)]
pub struct RemoteUi {
    pub record: Option<bool>,
    pub view: Option<View>,
    pub screenshot: Option<String>,
}

/// Complete single-segment Art-Net configuration supplied by MCP.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtNetConfig {
    pub name: String,
    pub enabled: bool,
    pub dest_ip: String,
    pub gamma: f32,
    pub fps: f32,
    pub universe: u16,
    pub channel: u16,
    pub columns: u16,
    pub rows: u16,
    pub profile: String,
}

/// One mixer channel.
#[derive(Debug, Clone, Serialize)]
pub struct KovvbojChannel {
    /// Channel short UUID.
    pub uuid: String,
    /// Display name (e.g. "Channel A").
    pub name: String,
    /// Canonical opacity parameter id (e.g. `ch_a_opacity`).
    pub opacity_key: String,
    /// Canonical blend parameter id.
    pub blend_key: String,
    /// Canonical input-select parameter id.
    pub input_select_key: String,
    /// Live opacity (base + modulation).
    pub opacity: f32,
    /// Live blend mode name.
    pub blend: String,
    /// Live input selection.
    pub input_select: String,
    /// Decks owned by this channel.
    pub decks: Vec<KovvbojDeck>,
    /// Channel-level FX chain.
    pub effects: Vec<KovvbojEffect>,
}

/// One deck inside a channel.
#[derive(Debug, Clone, Serialize)]
pub struct KovvbojDeck {
    /// Deck short UUID.
    pub uuid: String,
    /// Display name (e.g. "ColorCycle").
    pub name: String,
    /// Parent channel UUID.
    pub channel_uuid: String,
    /// Canonical opacity parameter id.
    pub opacity_key: String,
    /// Canonical blend parameter id.
    pub blend_key: String,
    /// Live opacity (base + modulation).
    pub opacity: f32,
    /// Live blend mode name.
    pub blend: String,
    /// Deck-level FX chain.
    pub effects: Vec<KovvbojEffect>,
}

/// One effect slot.
#[derive(Debug, Clone, Serialize)]
pub struct KovvbojEffect {
    /// Effect slot UUID.
    pub uuid: String,
    /// Display name.
    pub name: String,
    /// Whether the slot is currently enabled.
    pub enabled: bool,
    /// Full canonical parameter prefix (e.g. `ch_a_fxabc_`).
    pub param_prefix: String,
}

/// Library/registry contents.
#[derive(Debug, Clone, Serialize, Default)]
pub struct KovvbojLibrary {
    /// ISF shaders.
    pub shaders: Vec<KovvbojSourceEntry>,
    /// Static images.
    pub images: Vec<KovvbojSourceEntry>,
    /// Video files.
    pub videos: Vec<KovvbojSourceEntry>,
    /// Configured live streams.
    pub streams: Vec<KovvbojSourceEntry>,
    /// Built-in generators.
    pub builtins: Vec<KovvbojSourceEntry>,
}

/// One entry in the Kovvboj library.
#[derive(Debug, Clone, Serialize)]
pub struct KovvbojSourceEntry {
    /// Stable identifier.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Source kind: `isf`, `image`, `video`, `solid_color`, `camera`, etc.
    pub kind: String,
    /// Absolute filesystem path, when applicable.
    pub path: Option<String>,
    /// Device index for camera/NDI sources.
    pub device_index: usize,
    /// The string a text layer renders.
    pub text: Option<String>,
}

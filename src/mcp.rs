use crate::api_state::{AppCommand, ArtNetConfig};
use anyhow::Context;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::service::ServiceExt;
use rmcp::{ServerHandler, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone)]
struct ApiClient {
    http: reqwest::Client,
    base_url: String,
    token: Option<String>,
}

impl ApiClient {
    fn from_env() -> Self {
        let base_url = std::env::var("KOVVBOJ_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:8081".into())
            .trim_end_matches('/')
            .to_string();
        let token = std::env::var("KOVVBOJ_TOKEN")
            .ok()
            .filter(|token| !token.trim().is_empty());
        Self {
            http: reqwest::Client::new(),
            base_url,
            token,
        }
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        self.send(self.http.get(format!("{}{path}", self.base_url)))
            .await
    }

    async fn put(&self, path: &str, body: Value) -> Result<Value, String> {
        self.send(
            self.http
                .put(format!("{}{path}", self.base_url))
                .json(&body),
        )
        .await
    }

    async fn command(&self, command: AppCommand) -> Result<Value, String> {
        self.send(
            self.http
                .post(format!("{}/api/app/command", self.base_url))
                .json(&command),
        )
        .await
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Value, String> {
        let request = match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        };
        let response = request.send().await.map_err(|error| {
            format!(
                "cannot reach KOVVBOJ at {}: {error}. Start KOVVBOJ, enable View → Web, and check KOVVBOJ_URL",
                self.base_url
            )
        })?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| format!("could not read KOVVBOJ's response: {error}"))?;
        if !status.is_success() {
            let detail = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|body| body["message"].as_str().map(str::to_owned))
                .unwrap_or(body);
            if status == reqwest::StatusCode::UNAUTHORIZED {
                return Err(
                    "KOVVBOJ rejected the web token. Copy the current token from the Web window or startup log into KOVVBOJ_TOKEN"
                        .into(),
                );
            }
            return Err(format!("KOVVBOJ returned HTTP {status}: {detail}"));
        }
        if body.trim().is_empty() {
            return Ok(json!({"status": "ok"}));
        }
        serde_json::from_str(&body).map_err(|error| format!("invalid JSON from KOVVBOJ: {error}"))
    }

    async fn show(&self) -> Result<Value, String> {
        let state = self.get("/api/app/state").await?;
        if state.is_null() {
            Err("KOVVBOJ has not published show state yet. Use a build with the api feature, enable View → Web, then retry".into())
        } else {
            Ok(state)
        }
    }
}

#[derive(Clone)]
struct KovvbojMcp {
    client: ApiClient,
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

impl KovvbojMcp {
    fn new(client: ApiClient) -> Self {
        Self {
            client,
            tool_router: Self::tool_router(),
        }
    }

    async fn accepted(&self, command: AppCommand, message: String) -> CallToolResult {
        outcome(self.client.command(command).await.map(|_| {
            json!({
                "status": "accepted",
                "message": message,
                "hint": "Use get_show to inspect the live result; save_show persists it immediately"
            })
        }))
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct AddLayerRequest {
    /// Library id, exact name, or path from get_library.
    source: String,
    /// Deck to join. Omit for no preference.
    deck: Option<Deck>,
}

#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Deck {
    A,
    B,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct AddEffectRequest {
    /// ISF shader id, exact name, or path from get_library.
    shader: String,
    /// Layer id or exact name. Omit to add to the master chain.
    layer: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct LayerRequest {
    /// Layer id or exact name from get_show.
    layer: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct SetParameterRequest {
    /// Canonical id or hierarchical path from list_parameters.
    path: String,
    /// New base value. KOVVBOJ clamps it to the parameter's declared range.
    value: f32,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ConfigureArtNetRequest {
    /// Output name. An existing output with this name is replaced.
    #[serde(default = "default_artnet_name")]
    name: String,
    /// Art-Net universe/PortAddress, including universe 0.
    universe: u16,
    /// Number of fixture columns.
    columns: u16,
    /// Number of fixture rows.
    #[serde(default = "default_one")]
    rows: u16,
    /// First DMX channel, from 1 to 512.
    #[serde(default = "default_one")]
    channel: u16,
    /// Fixture profile such as rgb, grb, bgr, rgbw, rgb_dimmer, or dim_rgb.
    #[serde(default = "default_profile")]
    profile: String,
    /// Destination IPv4 address; empty means Art-Net broadcast.
    #[serde(default)]
    dest_ip: String,
    #[serde(default = "default_gamma")]
    gamma: f32,
    #[serde(default = "default_fps")]
    fps: f32,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn default_artnet_name() -> String {
    "Art-Net".into()
}
fn default_one() -> u16 {
    1
}
fn default_profile() -> String {
    "rgb".into()
}
fn default_gamma() -> f32 {
    2.2
}
fn default_fps() -> f32 {
    44.0
}
fn default_true() -> bool {
    true
}

#[tool_router]
impl KovvbojMcp {
    #[tool(
        description = "Inspect the live show, layers, effects, library, workspace, and lighting patches"
    )]
    async fn get_show(&self) -> CallToolResult {
        outcome(self.client.show().await)
    }

    #[tool(description = "List sources and ISF shaders available for new layers and effects")]
    async fn get_library(&self) -> CallToolResult {
        outcome(
            self.client
                .show()
                .await
                .map(|state| state["library"].clone()),
        )
    }

    #[tool(description = "List every live parameter id, range, default, and current value")]
    async fn list_parameters(&self) -> CallToolResult {
        outcome(self.client.get("/api/app/params").await)
    }

    #[tool(description = "Add a library source as a new layer on deck A or B")]
    async fn add_layer(&self, Parameters(request): Parameters<AddLayerRequest>) -> CallToolResult {
        let deck = request.deck.map(|deck| match deck {
            Deck::A => 0,
            Deck::B => 1,
        });
        let source = request.source.clone();
        self.accepted(
            AppCommand::AddLayer {
                source: request.source,
                deck,
            },
            format!("Add layer '{source}'"),
        )
        .await
    }

    #[tool(
        description = "Append an ISF effect to a layer, or to the master chain when layer is omitted"
    )]
    async fn add_effect(
        &self,
        Parameters(request): Parameters<AddEffectRequest>,
    ) -> CallToolResult {
        let shader = request.shader.clone();
        self.accepted(
            AppCommand::AddEffect {
                shader: request.shader,
                layer: request.layer,
            },
            format!("Add effect '{shader}'"),
        )
        .await
    }

    #[tool(description = "Remove a layer and its effects from the live show")]
    async fn remove_layer(&self, Parameters(request): Parameters<LayerRequest>) -> CallToolResult {
        let layer = request.layer.clone();
        self.accepted(
            AppCommand::RemoveLayer {
                layer: request.layer,
            },
            format!("Remove layer '{layer}'"),
        )
        .await
    }

    #[tool(
        description = "Export an ISF layer as a kovvito look (<name>.fs + <name>.json) into the set's kovvito/looks folder; KOVVBOJ's notification says what a box won't show"
    )]
    async fn export_look(&self, Parameters(request): Parameters<LayerRequest>) -> CallToolResult {
        let layer = request.layer.clone();
        self.accepted(
            AppCommand::ExportLook {
                layer: request.layer,
            },
            format!("Export layer '{layer}' as a kovvito look"),
        )
        .await
    }

    #[tool(description = "Set a live parameter base value by canonical id or hierarchical path")]
    async fn set_parameter(
        &self,
        Parameters(request): Parameters<SetParameterRequest>,
    ) -> CallToolResult {
        outcome(
            self.client
                .put(
                    "/api/app/params",
                    json!({"path": request.path, "value": request.value}),
                )
                .await,
        )
    }

    #[tool(
        description = "Create or replace a named single-segment Art-Net output; universe 0 is supported"
    )]
    async fn configure_artnet(
        &self,
        Parameters(request): Parameters<ConfigureArtNetRequest>,
    ) -> CallToolResult {
        let name = request.name.clone();
        let universe = request.universe;
        self.accepted(
            AppCommand::ConfigureArtNet {
                config: ArtNetConfig {
                    name: request.name,
                    enabled: request.enabled,
                    dest_ip: request.dest_ip,
                    gamma: request.gamma,
                    fps: request.fps,
                    universe,
                    channel: request.channel,
                    columns: request.columns,
                    rows: request.rows,
                    profile: request.profile,
                },
            },
            format!("Configure Art-Net '{name}' from universe {universe}"),
        )
        .await
    }

    #[tool(description = "Save the live scene and stage/lighting patch to the current workspace")]
    async fn save_show(&self) -> CallToolResult {
        self.accepted(AppCommand::SaveShow, "Save the current show".into())
            .await
    }
}

#[tool_handler(
    name = "kovvboj",
    version = "0.4.1",
    instructions = "Build and control KOVVBOJ shows. Inspect before editing, use library ids when names are ambiguous, and save_show when the setup is ready. Structural commands are applied on the next render frame."
)]
impl ServerHandler for KovvbojMcp {}

fn outcome(result: Result<Value, String>) -> CallToolResult {
    match result {
        Ok(value) => CallToolResult::structured(value),
        Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
    }
}

pub async fn serve() -> anyhow::Result<()> {
    let server = KovvbojMcp::new(ApiClient::from_env());
    let service = server
        .serve(rmcp::transport::stdio())
        .await
        .context("start KOVVBOJ MCP stdio server")?;
    service.waiting().await.context("run KOVVBOJ MCP server")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::ServerHandler;

    #[test]
    fn advertises_show_setup_and_artnet_tools() {
        let server = KovvbojMcp::new(ApiClient::from_env());
        let names: Vec<_> = server
            .get_info()
            .capabilities
            .tools
            .map(|_| server.tool_router.list_all())
            .unwrap_or_default()
            .into_iter()
            .map(|tool| tool.name.to_string())
            .collect();
        for expected in [
            "get_show",
            "add_layer",
            "add_effect",
            "configure_artnet",
            "save_show",
            "export_look",
        ] {
            assert!(
                names.iter().any(|name| name == expected),
                "missing {expected}"
            );
        }
    }
}

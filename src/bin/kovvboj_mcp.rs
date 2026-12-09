#[tokio::main]
async fn main() -> anyhow::Result<()> {
    kovvboj::mcp::serve().await
}

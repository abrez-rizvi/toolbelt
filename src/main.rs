use clap::Parser;
use mcpax::cli::{Cli, Command};
use mcpax::commands::App;
use mcpax::compress::CompressConfig;
use mcpax::error::McpaxError;
use mcpax::scrape::default_ide_sources;
use mcpax::store::FsStore;
use mcpax::transport::DirectTransportFactory;
use std::io::Read;
use std::process;
use std::sync::Arc;
use std::time::Duration;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    match run(cli).await {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
        }
        Err(err) => {
            eprintln!("{}", err.format_axi());
            process::exit(err.exit_code());
        }
    }
}

async fn run(cli: Cli) -> Result<String, McpaxError> {
    let store = Arc::new(FsStore::from_env()?);
    let transport = Arc::new(DirectTransportFactory::new(Duration::from_secs(cli.timeout)));
    let app = App::new(store, transport, CompressConfig::default());

    match cli.command {
        None => app.dashboard(),
        Some(Command::Sync { server }) => {
            let sources = default_ide_sources();
            app.sync(&sources, server.as_deref()).await
        }
        Some(Command::Search {
            query,
            server,
            limit,
        }) => app.search(&query, server.as_deref(), limit),
        Some(Command::Schema { tool }) => app.schema(&tool),
        Some(Command::Call {
            tool,
            args,
            stdin,
            file,
            query,
        }) => {
            let stdin_data = read_stdin_if(stdin)?;
            let opts = query.into_query_opts()?;
            let out = app
                .call(
                    &tool,
                    &args,
                    stdin_data.as_deref(),
                    file.as_deref(),
                    &opts,
                )
                .await?;
            Ok(out.render())
        }
        Some(Command::Batch { stdin, file, query }) => {
            let stdin_data = read_stdin_if(stdin)?;
            let opts = query.into_query_opts()?;
            app.batch(stdin_data.as_deref(), file.as_deref(), &opts)
                .await
        }
        Some(Command::Expand { ref_id, query }) => {
            let opts = query.into_query_opts()?;
            let out = app.expand(&ref_id, &opts)?;
            Ok(out.render())
        }
    }
}

fn read_stdin_if(enabled: bool) -> Result<Option<String>, McpaxError> {
    if !enabled {
        return Ok(None);
    }
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf)?;
    Ok(Some(buf))
}

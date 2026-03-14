mod actions;
mod app;
mod git;
mod input;
mod model;
mod ui;

use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;

#[derive(Debug, Parser)]
#[command(name = "reviewer", version, about = "Review code before you push")]
struct Cli {
    #[arg(long)]
    repo: Option<PathBuf>,
    #[arg(long)]
    branch: Option<String>,
    #[arg(long)]
    since: Option<String>,
    #[arg(long)]
    until: Option<String>,
    #[arg(long)]
    author: Option<String>,
    #[arg(long)]
    path: Option<String>,
    #[arg(long)]
    query: Option<String>,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .without_time()
        .init();

    let cli = Cli::parse();
    let mut app = app::App::bootstrap(app::BootstrapOptions {
        repo: cli.repo,
        branch: cli.branch,
        filter: model::CommitFilter {
            author: cli.author,
            since: cli.since,
            until: cli.until,
            path: cli.path,
            query: cli.query,
        },
    })?;

    app.run()
}

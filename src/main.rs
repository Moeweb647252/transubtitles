use anyhow::{Result, anyhow};
use async_openai::config::OpenAIConfig;
use clap::Parser;

use crate::translator::Translator;

mod srt;
mod translator;

#[derive(Parser)]
struct Args {
    #[clap(short, long)]
    input: String,

    #[clap(short, long)]
    output: String,

    #[clap(short, long)]
    base_url: Option<String>,

    #[clap(short, long)]
    api_key: Option<String>,

    #[clap(short, long)]
    model: String,

    #[clap(short, long)]
    target_language: String,

    #[clap(short, long, default_value_t = 4)]
    context_lines: usize,

    #[clap(short = 'C', long, default_value_t = 4)]
    chunk_size: usize,

    #[clap(short, long, default_value_t = 4)]
    parallels: usize,

    #[clap(short, long, default_value_t = 5)]
    retry: usize,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let srt_content = std::fs::read_to_string(&args.input)?;
    let subtitles = srt::Subtitles::parse(&srt_content).map_err(|e| anyhow!(e))?;

    let client = if let Some(base_url) = args.base_url
        && let Some(api_key) = args.api_key
    {
        let config = OpenAIConfig::new()
            .with_api_base(base_url)
            .with_api_key(api_key);
        async_openai::Client::with_config(config)
    } else {
        async_openai::Client::new()
    };

    let translator = Translator::new(
        args.target_language,
        client,
        args.parallels,
        args.chunk_size,
        args.context_lines,
        args.model,
        args.retry,
    );

    let res = translator.translate(subtitles).await?;

    tokio::fs::write(args.output, res.generate().as_bytes()).await?;

    println!("Done!");

    Ok(())
}

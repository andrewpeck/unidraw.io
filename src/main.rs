use std::path::PathBuf;

use clap::Parser;
use unidraw::{Options, PageSelector, Scale, convert};

/// Convert a draw.io diagram into Unicode box-drawing text.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// The .drawio file to convert.
    input: PathBuf,
    /// Page number to render (1-based).
    #[arg(short, long, default_value_t = 1, conflicts_with = "page_name")]
    page: usize,
    /// Page name to render.
    #[arg(short = 'n', long)]
    page_name: Option<String>,
    /// Write to this file instead of stdout.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Pixels per character column: the base density, or the exact scale with --fixed.
    #[arg(long, default_value_t = 7.0)]
    col_width: f64,
    /// Pixels per character row: the base density, or the exact scale with --fixed.
    #[arg(long, default_value_t = 14.0)]
    row_height: f64,
    /// Divide pixels by a fixed scale instead of giving every distinct coordinate its own
    /// row or column.
    #[arg(long)]
    fixed: bool,
    /// Also draw layers that are hidden in the file.
    #[arg(long)]
    all_layers: bool,
}

fn main() -> Result<(), unidraw::Error> {
    let args = Args::parse();
    let xml = std::fs::read_to_string(&args.input)?;
    let page = match args.page_name {
        Some(name) => PageSelector::Name(name),
        None => PageSelector::Index(args.page),
    };
    let options = Options {
        scale: Scale {
            col_width: args.col_width,
            row_height: args.row_height,
        },
        adaptive: !args.fixed,
        all_layers: args.all_layers,
    };
    let text = convert(&xml, &page, options)?;
    match args.output {
        Some(path) => std::fs::write(path, text)?,
        None => print!("{text}"),
    }
    Ok(())
}

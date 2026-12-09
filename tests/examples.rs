//! Smoke tests over the real-world example drawings in the repository root: every page must
//! render in both grid modes, and every page with shapes must produce output.

use std::path::{Path, PathBuf};

use unidraw::{Options, PageSelector, Scale, convert, parse::parse_pages};

fn examples() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "drawio"))
        .collect();
    found.sort();
    found
}

#[test]
fn every_example_page_renders() {
    let files = examples();
    if files.is_empty() {
        return;
    }
    for path in files {
        let xml = std::fs::read_to_string(&path).unwrap();
        let pages = parse_pages(&xml).unwrap();
        for (index, page) in pages.iter().enumerate() {
            let shapes = page.cells.iter().any(|c| c.vertex && c.visible);
            for adaptive in [true, false] {
                let options = Options {
                    scale: Scale {
                        col_width: 7.0,
                        row_height: 14.0,
                    },
                    adaptive,
                    all_layers: false,
                };
                let text = convert(&xml, &PageSelector::Index(index + 1), options)
                    .unwrap_or_else(|e| panic!("{} page {}: {e}", path.display(), index + 1));
                assert!(
                    !shapes || !text.is_empty() || hidden_only(&xml, index),
                    "{} page {} rendered nothing",
                    path.display(),
                    index + 1
                );
            }
        }
    }
}

/// Whether a page's shapes all sit on hidden layers (so empty output is right).
fn hidden_only(xml: &str, index: usize) -> bool {
    let options = Options {
        scale: Scale {
            col_width: 7.0,
            row_height: 14.0,
        },
        adaptive: true,
        all_layers: true,
    };
    convert(xml, &PageSelector::Index(index + 1), options).is_ok_and(|t| !t.is_empty())
}

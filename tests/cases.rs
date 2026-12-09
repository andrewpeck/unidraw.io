//! Snapshot tests: every `tests/fixtures/cases/*.drawio` must render, with the default
//! options, to the `.txt` beside it. Pages after the first follow a `--- page N ---` line.
//!
//! After an intended change in output, regenerate the snapshots with
//! `UPDATE_SNAPSHOTS=1 cargo test --test cases` and review the diff.

use std::path::{Path, PathBuf};

use unidraw::{Options, PageSelector, Scale, convert, parse::parse_pages};

const DEFAULT: Options = Options {
    scale: Scale {
        col_width: 7.0,
        row_height: 14.0,
    },
    adaptive: true,
    all_layers: false,
};

fn cases() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cases");
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "drawio"))
        .collect();
    found.sort();
    found
}

/// Every page of a file, in order.
fn render_all(xml: &str) -> String {
    let count = parse_pages(xml).unwrap().len();
    (1..=count)
        .map(|page| {
            let text = convert(xml, &PageSelector::Index(page), DEFAULT).unwrap();
            match page {
                1 => text,
                _ => format!("--- page {page} ---\n{text}"),
            }
        })
        .collect()
}

#[test]
fn cases_match_snapshots() {
    let update = std::env::var_os("UPDATE_SNAPSHOTS").is_some();
    let all = cases();
    assert!(
        all.len() >= 50,
        "expected the case collection, found {}",
        all.len()
    );
    let failures: Vec<String> = all
        .iter()
        .filter_map(|drawio| {
            let actual = render_all(&std::fs::read_to_string(drawio).unwrap());
            let snapshot = drawio.with_extension("txt");
            if update {
                std::fs::write(&snapshot, &actual).unwrap();
                return None;
            }
            let expected = std::fs::read_to_string(&snapshot).unwrap_or_default();
            let name = drawio.file_stem().unwrap().to_string_lossy();
            (actual != expected).then(|| format!("{name}:\n{actual}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} case(s) differ from their snapshots:\n\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn every_case_also_renders_with_a_fixed_grid() {
    let fixed = Options {
        adaptive: false,
        ..DEFAULT
    };
    for drawio in cases() {
        let xml = std::fs::read_to_string(&drawio).unwrap();
        let pages = parse_pages(&xml).unwrap().len();
        for page in 1..=pages {
            let text = convert(&xml, &PageSelector::Index(page), fixed);
            assert!(text.is_ok(), "{}: {text:?}", drawio.display());
        }
    }
}

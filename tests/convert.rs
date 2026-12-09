use unidraw::{Options, PageSelector, Scale, convert};

const SCALE: Scale = Scale {
    col_width: 10.0,
    row_height: 20.0,
};

/// The original fixed-scale snapshots.
const FIXED: Options = Options {
    scale: SCALE,
    adaptive: false,
    all_layers: false,
};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn check(drawio: &str, page: PageSelector, expected: &str) {
    let actual = convert(&fixture(drawio), &page, FIXED).unwrap();
    assert_eq!(actual, fixture(expected), "\n{actual}");
}

#[test]
fn flowchart_page() {
    check("flowchart.drawio", PageSelector::Index(1), "flowchart.txt");
}

#[test]
fn containers_page_by_name() {
    check(
        "flowchart.drawio",
        PageSelector::Name("Containers".into()),
        "containers.txt",
    );
}

#[test]
fn containers_page_by_index() {
    check("flowchart.drawio", PageSelector::Index(2), "containers.txt");
}

#[test]
fn compressed_diagram() {
    check(
        "compressed.drawio",
        PageSelector::Index(1),
        "compressed.txt",
    );
}

#[test]
fn shapes_math_and_hidden_html() {
    let scale = Scale {
        col_width: 7.0,
        row_height: 14.0,
    };
    let options = Options { scale, ..FIXED };
    let actual = convert(&fixture("shapes.drawio"), &PageSelector::Index(1), options).unwrap();
    assert_eq!(actual, fixture("shapes.txt"), "\n{actual}");
}

/// The default: an adaptive grid at 7×14 pixels per character.
const ADAPTIVE: Options = Options {
    scale: Scale {
        col_width: 7.0,
        row_height: 14.0,
    },
    adaptive: true,
    all_layers: false,
};

#[test]
fn adaptive_snapshots() {
    let cases = [
        ("flowchart.drawio", 1, "flowchart.adaptive.txt"),
        ("flowchart.drawio", 2, "containers.adaptive.txt"),
        ("compressed.drawio", 1, "compressed.adaptive.txt"),
        ("shapes.drawio", 1, "shapes.adaptive.txt"),
    ];
    for (drawio, page, expected) in cases {
        let actual = convert(&fixture(drawio), &PageSelector::Index(page), ADAPTIVE).unwrap();
        assert_eq!(actual, fixture(expected), "{drawio} page {page}:\n{actual}");
    }
}

#[test]
fn missing_page_is_an_error() {
    let xml = fixture("flowchart.drawio");
    assert!(convert(&xml, &PageSelector::Index(3), FIXED).is_err());
    assert!(convert(&xml, &PageSelector::Index(0), FIXED).is_err());
    assert!(convert(&xml, &PageSelector::Name("Nope".into()), FIXED).is_err());
}

#[test]
fn scale_changes_size() {
    let xml = fixture("compressed.drawio");
    let small = convert(
        &xml,
        &PageSelector::Index(1),
        Options {
            scale: Scale {
                col_width: 20.0,
                row_height: 20.0,
            },
            ..FIXED
        },
    )
    .unwrap();
    assert!(
        small.lines().map(|l| l.chars().count()).max()
            < fixture("compressed.txt")
                .lines()
                .map(|l| l.chars().count())
                .max()
    );
}

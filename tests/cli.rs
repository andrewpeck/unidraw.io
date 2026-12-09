//! End-to-end tests of the command-line program.

use std::process::{Command, Output};

fn unidraw(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_unidraw"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .output()
        .unwrap()
}

fn stdout(args: &[&str]) -> String {
    let out = unidraw(args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

const MULTI: &str = "tests/fixtures/cases/file-multipage.drawio";

#[test]
fn pages_by_number_and_name() {
    assert!(stdout(&[MULTI]).contains("Page one"));
    assert!(stdout(&[MULTI, "-p", "2"]).contains("Page two"));
    assert!(stdout(&[MULTI, "--page-name", "Page-2"]).contains("Page two"));
}

#[test]
fn missing_page_fails() {
    let out = unidraw(&[MULTI, "-p", "9"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Page-1"));
    assert!(!unidraw(&[MULTI, "-n", "nope"]).status.success());
}

#[test]
fn missing_file_fails() {
    assert!(
        !unidraw(&["tests/fixtures/does-not-exist.drawio"])
            .status
            .success()
    );
}

#[test]
fn page_number_and_name_conflict() {
    assert!(
        !unidraw(&[MULTI, "-p", "1", "-n", "Page-1"])
            .status
            .success()
    );
}

#[test]
fn writes_output_file() {
    let path = std::env::temp_dir().join(format!("unidraw-cli-{}.txt", std::process::id()));
    let target = path.to_str().unwrap();
    assert!(stdout(&[MULTI, "-o", target]).is_empty());
    let written = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(written.contains("Page one"));
}

#[test]
fn fixed_scale_and_density() {
    let case = "tests/fixtures/cases/grid-close-lines.drawio";
    // Three lines 10px apart: one row each on the adaptive grid, one shared row when a fixed
    // row is 40px tall.
    assert_eq!(stdout(&[case]).lines().count(), 3);
    assert_eq!(
        stdout(&[case, "--fixed", "--row-height", "40"])
            .lines()
            .count(),
        1
    );
    let wide = stdout(&[case, "--fixed", "--col-width", "2"]);
    assert!(wide.lines().next().unwrap().chars().count() > 60);
}

#[test]
fn hidden_layers_flag() {
    let case = "tests/fixtures/cases/layer-hidden.drawio";
    assert!(!stdout(&[case]).contains("Hidden layer"));
    assert!(stdout(&[case, "--all-layers"]).contains("Hidden"));
}

#[test]
fn help_lists_options() {
    let help = stdout(&["--help"]);
    for flag in [
        "--page",
        "--page-name",
        "--output",
        "--col-width",
        "--row-height",
        "--fixed",
        "--all-layers",
    ] {
        assert!(help.contains(flag), "{flag} missing from --help");
    }
}

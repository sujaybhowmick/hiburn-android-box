//! Checks on the project's own configuration.

use std::fs;
use std::path::Path;
use std::process::Command;

fn read(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn ci_runs_every_check_for_main() {
    let ci = read(".github/workflows/ci.yml");
    for expected in [
        "pull_request:\n    branches: [main]",
        "push:\n    branches: [main]",
        "run: cargo fmt --check\n",
        "run: cargo clippy --all-targets --locked -- -D warnings\n",
        "run: cargo test --locked\n",
    ] {
        assert!(ci.contains(expected), "ci.yml lacks {expected:?}");
    }
}

#[test]
fn ci_uses_the_declared_rust_version() {
    let version = env!("CARGO_PKG_RUST_VERSION");
    assert!(
        !version.is_empty(),
        "Cargo.toml doesn't declare rust-version"
    );
    let expected = format!("RUSTUP_TOOLCHAIN: \"{version}\"\n");
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains(&expected), "ci.yml lacks {expected:?}");
}

/// Lines of one table in Cargo.toml, without comments and blank lines
fn cargo_table(name: &str) -> Vec<String> {
    read("Cargo.toml")
        .lines()
        .skip_while(|line| *line != format!("[{name}]"))
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

#[test]
fn runtime_dependencies_are_the_justified_ones() {
    let lines = cargo_table("dependencies");
    let names: Vec<_> = lines
        .iter()
        .map(|line| line.split([' ', '=']).next().unwrap())
        .collect();
    assert_eq!(names, ["clap", "serial2", "serde_json"]);
}

#[test]
fn pseudo_terminals_are_for_tests_only() {
    let has_unix = |table| {
        cargo_table(table)
            .iter()
            .any(|line| line.starts_with("serial2") && line.contains("\"unix\""))
    };
    assert!(has_unix("dev-dependencies"));
    assert!(!has_unix("dependencies"));
}

/// A MAC address with colons or dashes whose first three bytes aren't zero
fn has_real_mac(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(17).any(|window| {
        window.iter().enumerate().all(|(i, b)| match i % 3 {
            2 => matches!(b, b':' | b'-') && *b == window[2],
            _ => b.is_ascii_hexdigit(),
        }) && &window[..8] != b"00:00:00"
    })
}

#[test]
fn fixtures_do_not_identify_a_box() {
    assert!(has_real_mac("m12:34:56:78:9a:bc\n"));
    assert!(!has_real_mac("m00:00:00:00:00:F1, 09:16:31, Hi3798"));

    let log = read("tests/fixtures/hi3798mv100_boot.log");
    assert!(log.contains("CPU:           Hi3798Mv100"));
    assert!(log.contains("Press Ctrl+C to stop autoboot"));
    assert!(log.contains("Starting kernel"));

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
        assert!(!has_real_mac(&text), "{}", path.display());
    }
}

#[test]
fn readme_covers_every_option_and_action() {
    let output = Command::new(env!("CARGO_BIN_EXE_hiburn-android-box"))
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8(output.stdout).unwrap();
    let (actions, options) = help.split_once("Options:").unwrap();
    let actions = actions.split_once("Actions:").unwrap().1;
    let names: Vec<&str> = actions
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .chain(
            options
                .split([' ', '\n', ','])
                .filter(|word| word.starts_with("--")),
        )
        .collect();
    assert!(names.contains(&"printenv") && names.contains(&"--serial"));

    let readme = read("README.md");
    for name in names {
        assert!(
            readme.contains(&format!("`{name}")),
            "{name} is missing in README.md"
        );
    }
}

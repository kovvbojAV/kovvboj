//! `cargo xtask <gate>`: the checks a change must pass. `gates` runs every
//! check the required CI jobs run, for the current OS; CI calls it too, so a
//! local run and CI agree by construction. See CONTRIBUTING.md.

mod maintainer;

use std::path::Path;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace")
        .to_path_buf();
    let result = match std::env::args().nth(1).as_deref() {
        Some("gates") => gates(&root),
        Some("credits") => credits(&root),
        Some("file-size") => file_size(&root),
        Some("maintainer") => maintainer::run(&root, std::env::args().any(|a| a == "--ci")),
        _ => Err(
            "usage: cargo xtask <gates | credits | file-size | maintainer [--ci]>\n\
                  gates runs everything CI requires, for this OS; maintainer drives the\n\
                  real app (see CONTRIBUTING.md)"
                .into(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("\nxtask: {e}");
            ExitCode::FAILURE
        }
    }
}

type Check = fn(&Path) -> Result<(), String>;

/// What the required CI jobs run on this OS, in order: cheap checks first.
fn gate_list() -> Vec<(&'static str, Vec<&'static str>)> {
    let clippy = |features: &[&'static str]| {
        let mut args = vec!["clippy", "--locked", "--all-targets"];
        args.extend(features);
        args.extend(["--", "-D", "warnings"]);
        args
    };
    let mut list = vec![
        ("fmt", vec!["fmt", "--all", "--", "--check"]),
        // Default features (no projection): the build most contributors run.
        ("clippy", clippy(&["--workspace"])),
        // NDI builds without its SDK (grafton-ndi loads the runtime at run time).
        (
            "clippy (projection, ndi)",
            clippy(&["--features", "projection,ndi"]),
        ),
        // The 3D layer (embedded Bevy): releases build it.
        ("clippy (spatial)", clippy(&["--features", "spatial"])),
        // The maintainer harness's build: no camera, with the API. A no-webcam
        // build once failed to compile with nobody noticing.
        (
            "clippy (no webcam, api)",
            clippy(&[
                "--no-default-features",
                "--features",
                "mixer,egui,led,projection,api",
            ]),
        ),
        (
            "test",
            vec![
                "test",
                "--locked",
                "--features",
                "spatial",
                "--lib",
                "--bins",
                "--test",
                "film_look",
            ],
        ),
        ("test (xtask)", vec!["test", "--locked", "-p", "xtask"]),
    ];
    if cfg!(target_os = "linux") {
        // The snapshots are Linux (lavapipe) renders. One test at a time: since
        // egui 0.37, parallel snapshot renders segfault lavapipe.
        list.push((
            "test (ui snapshots)",
            vec![
                "test",
                "--locked",
                "--features",
                "projection",
                "--test",
                "ui_kittest",
                "--",
                "--test-threads=1",
            ],
        ));
    }
    list
}

fn gates(root: &Path) -> Result<(), String> {
    println!("gates: root {}", root.display());
    let own: [(&str, Check); 2] = [("credits", credits), ("file-size", file_size)];
    let mut passed = Vec::new();
    for (name, check) in own {
        println!("\n== {name}");
        check(root).map_err(|e| format!("gate `{name}` failed: {e}"))?;
        passed.push(name);
    }
    for (name, args) in gate_list() {
        println!("\n== {name}: cargo {}", args.join(" "));
        cargo(root, &args)
            .map_err(|e| format!("gate `{name}` failed: {e} (passed: {})", passed.join(", ")))?;
        passed.push(name);
    }
    println!(
        "\ngates: all {} passed: {}",
        passed.len(),
        passed.join(", ")
    );
    Ok(())
}

/// Every bundled shader has a row in `shaders/CREDITS.md` and every row is a
/// bundled shader; every folder of bundled fonts or icons holds its licence.
fn credits(root: &Path) -> Result<(), String> {
    let shaders = tracked(root, &["shaders/*.fs"])?;
    let doc = std::fs::read_to_string(root.join("shaders/CREDITS.md"))
        .map_err(|e| format!("shaders/CREDITS.md: {e}"))?;
    let rows = credited(&doc);
    let mut problems = Vec::new();
    for path in &shaders {
        let name = path.trim_start_matches("shaders/");
        if !rows.contains(&name) {
            problems.push(format!(
                "{path}: no row in shaders/CREDITS.md (who, where from, licence)"
            ));
        }
    }
    for name in &rows {
        if !shaders
            .iter()
            .any(|p| p.trim_start_matches("shaders/") == *name)
        {
            problems.push(format!(
                "shaders/CREDITS.md: `{name}` isn't bundled: remove its row"
            ));
        }
    }
    let assets = tracked(root, &["assets/*.ttf", "assets/*.otf", "assets/*.svg"])?;
    let mut dirs: Vec<&str> = assets
        .iter()
        .map(|a| a.rsplit_once('/').map_or("", |(d, _)| d))
        .collect();
    dirs.dedup();
    for dir in &dirs {
        let licensed = tracked(root, &[&format!("{dir}/*")])?.iter().any(|f| {
            let name = f.rsplit('/').next().unwrap_or("");
            name.starts_with("LICENSE") || name.starts_with("OFL")
        });
        if !licensed {
            problems.push(format!(
                "{dir}/: bundled fonts or icons with no LICENSE* or OFL* file beside them"
            ));
        }
    }
    finish("credits", shaders.len() + assets.len(), problems)
}

/// The shader file names a credits doc names, in backticks.
fn credited(doc: &str) -> Vec<&str> {
    doc.split('`')
        .skip(1)
        .step_by(2)
        .filter(|s| s.ends_with(".fs"))
        .collect()
}

/// Lines a Rust file may have, counted as `wc -l` does.
const BUDGET: usize = 1500;

/// Files over the budget when the gate arrived, at their size then. A file
/// may not grow past its row; once it is at or under the budget (or gone), its
/// row must be removed. Split by concern, never raise a row.
const OVER_BUDGET: &[(&str, usize)] = &[
    ("src/ui/mod.rs", 9147),
    ("src/lib.rs", 6551),
    ("src/stage/mod.rs", 2488),
    ("src/shell.rs", 2237),
];

fn file_size(root: &Path) -> Result<(), String> {
    let files = tracked(root, &["*.rs"])?;
    let mut problems = Vec::new();
    for path in &files {
        let lines = std::fs::read_to_string(root.join(path))
            .unwrap_or_default()
            .matches('\n')
            .count();
        match OVER_BUDGET.iter().find(|(p, _)| p == path) {
            Some((_, allowed)) if lines > *allowed => problems.push(format!(
                "{path}: {lines} lines, over its {allowed}-line row: split it by concern"
            )),
            Some(_) if lines <= BUDGET => problems.push(format!(
                "{path}: {lines} lines, within the {BUDGET}-line budget: remove its row"
            )),
            None if lines > BUDGET => problems.push(format!(
                "{path}: {lines} lines, over the {BUDGET}-line budget: split it by concern"
            )),
            _ => {}
        }
    }
    for (path, _) in OVER_BUDGET {
        if !files.iter().any(|f| f == path) {
            problems.push(format!("{path}: gone: remove its row"));
        }
    }
    finish("file-size", files.len(), problems)
}

/// Runs cargo in the checkout; Err if it fails.
fn cargo(root: &Path, args: &[&str]) -> Result<(), String> {
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|e| format!("could not run cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo {} failed", args.first().unwrap_or(&"")))
    }
}

fn finish(gate: &str, checked: usize, problems: Vec<String>) -> Result<(), String> {
    if problems.is_empty() {
        println!("{gate}: {checked} files, ok");
        return Ok(());
    }
    for p in &problems {
        eprintln!("  {p}");
    }
    Err(format!("{} problem(s)", problems.len()))
}

/// Tracked files matching git pathspecs, sorted, as `/`-separated paths.
fn tracked(root: &Path, pathspecs: &[&str]) -> Result<Vec<String>, String> {
    let out = Command::new("git")
        .args(["ls-files", "-z", "--"])
        .args(pathspecs)
        .current_dir(root)
        .output()
        .map_err(|e| format!("could not run git: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let mut files: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::credited;

    #[test]
    fn reads_shader_rows_from_the_credits_doc() {
        let doc =
            "`a.fs`, `b c.fs`\n| `Film look.fs` | x | `LICENSES/varda-MIT.txt` |\n`CREDIT: \"x\"`";
        assert_eq!(credited(doc), ["a.fs", "b c.fs", "Film look.fs"]);
    }
}

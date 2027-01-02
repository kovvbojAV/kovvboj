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
        Some("ui-literals") => ui_literals(&root),
        Some("reachability") => reachability(&root),
        Some("maintainer") => maintainer::run(&root, std::env::args().any(|a| a == "--ci")),
        _ => Err(
            "usage: cargo xtask <gates | credits | file-size | ui-literals | reachability | maintainer [--ci]>\n\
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
                "--test",
                "ladybug_looks",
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
    let own: [(&str, Check); 4] = [
        ("credits", credits),
        ("file-size", file_size),
        ("ui-literals", ui_literals),
        ("reachability", reachability),
    ];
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
    ("src/ui/mod.rs", 7598),
    ("src/lib.rs", 5800),
    ("src/stage/mod.rs", 2020),
    ("src/shell.rs", 1937),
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

/// Literal colours and glyph labels in shipped UI code, per file:
/// `(path, colours, glyphs)`. The palette is swappable at run time, so a
/// literal colour ignores the preset the user picked; a glyph typed as text
/// ("+ Add", "×", "▶") is an icon a screen reader can't name (`src/ui/icons.rs`).
/// Each row is the count when the gate landed: it may only shrink, a file not
/// listed may have none, and a file that drops below its row lowers it.
// ponytail: counts, not positions, so swapping one literal for another passes;
// list the literals themselves if that ever matters.
const UI_LITERALS: &[(&str, usize, usize)] = &[
    ("src/lib.rs", 0, 1),
    ("src/shell.rs", 2, 0),
    ("src/splash.rs", 2, 0),
    ("src/ui/egui_impl/library.rs", 1, 2),
    ("src/ui/egui_impl/spatial.rs", 2, 0),
    ("src/ui/laser_tab.rs", 9, 0),
    ("src/ui/ledmap_tab.rs", 1, 0),
    ("src/ui/mod.rs", 49, 19),
];

/// Text that stands in for an icon: the glyph alone, or leading a label.
const GLYPHS: [&str; 17] = [
    "+", "×", "✕", "✓", "✔", "▾", "▸", "▼", "▶", "▲", "⋯", "⋮", "−", "⌄", "›", "‹", "⚠",
];

fn ui_literals(root: &Path) -> Result<(), String> {
    let files = tracked(root, &["src/*.rs"])?;
    let mut problems = Vec::new();
    for path in &files {
        let src = std::fs::read_to_string(root.join(path)).unwrap_or_default();
        let found = count_ui_literals(&src);
        let row = UI_LITERALS.iter().find(|r| r.0 == path);
        let allowed = row.map_or((0, 0), |r| (r.1, r.2));
        if found.0 > allowed.0 {
            problems.push(format!(
                "{path}: {} literal colour(s), over its {}: paint with a `colors::*` role",
                found.0, allowed.0
            ));
        }
        if found.1 > allowed.1 {
            problems.push(format!(
                "{path}: {} glyph label(s), over its {}: draw an `Icon`",
                found.1, allowed.1
            ));
        }
        if row.is_some() && found != allowed && found.0 <= allowed.0 && found.1 <= allowed.1 {
            problems.push(format!(
                "{path}: now {found:?}, under its row {allowed:?}: lower the row (remove it at (0, 0))"
            ));
        }
    }
    for (path, ..) in UI_LITERALS {
        if !files.iter().any(|f| f == path) {
            problems.push(format!("{path}: gone: remove its row"));
        }
    }
    finish("ui-literals", files.len(), problems)
}

/// `(literal colours, glyph labels)` in one file's shipped code.
fn count_ui_literals(src: &str) -> (usize, usize) {
    let mut found = (0, 0);
    for line in shipped(src).lines() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        found.0 += line
            .match_indices("Color32::")
            .filter(|(i, m)| {
                let rest = &line[i + m.len()..];
                rest.starts_with("from_")
                    || (rest.starts_with(|c: char| c.is_ascii_uppercase())
                        && !rest.starts_with("TRANSPARENT"))
            })
            .count();
        for g in GLYPHS {
            found.1 += line.matches(&format!("\"{g}\"")).count();
            found.1 += line.matches(&format!("\"{g} ")).count();
        }
    }
    found
}

/// A file's shipped code.
// ponytail: what precedes the first `#[cfg(test)]`; a test module in the
// middle of a file would be counted with it.
fn shipped(src: &str) -> &str {
    src.split("#[cfg(test)]").next().unwrap_or_default()
}

/// Every command the API and MCP accept (`AppCommand`) is one a person can do
/// in the UI too. A row names the sink both paths share, which shipped UI code
/// must use; a command with no UI surface is in `API_ONLY` with its reason.
/// The variants are read from the enum, so a new one with no row fails.
// ponytail: proves the UI names the shared sink, not that a control reaches
// it; drive each command through the kittest harness if that ever matters.
const REACHED: &[(&str, &str)] = &[
    ("AddLayer", "pending_layers.push("),
    ("AddEffect", "pending_effects.push("),
    ("RemoveLayer", "PendingRemoval {"),
    ("ConfigureArtNet", "OutputType::ArtNet"),
    ("SaveShow", "save_workspace()"),
    ("ExportLook", "pending_look_export = Some("),
    ("Record", "remote::set_recording("),
    ("RecordHeadless", "rec_button(ui, &mut hl.recording)"),
    ("ShowView", "self.mode = mode"),
];

/// Commands with no UI surface, and why.
const API_ONLY: &[(&str, &str)] = &[(
    "Screenshot",
    "the maintainer harness's and the guide's PNGs of the control window; \
     a person uses the OS's screenshot",
)];

fn reachability(root: &Path) -> Result<(), String> {
    let api = std::fs::read_to_string(root.join("src/api_state.rs"))
        .map_err(|e| format!("src/api_state.rs: {e}"))?;
    let commands = enum_variants(&api, "AppCommand");
    // shell/remote.rs is the API's own way into the shell, not UI.
    let ui: String = tracked(root, &["src/ui/*.rs", "src/shell.rs", "src/shell/*.rs"])?
        .iter()
        .filter(|p| *p != "src/shell/remote.rs")
        .map(|p| shipped(&std::fs::read_to_string(root.join(p)).unwrap_or_default()).to_owned())
        .collect();
    let mut problems = Vec::new();
    if commands.len() < 9 || !commands.contains(&"AddLayer") {
        problems.push(format!(
            "src/api_state.rs: read only {commands:?} from `enum AppCommand`: fix the scan"
        ));
    }
    for c in &commands {
        let reached = REACHED.iter().any(|r| r.0 == *c);
        match (reached, API_ONLY.iter().any(|r| r.0 == *c)) {
            (false, false) => problems.push(format!(
                "{c}: the API takes it but the UI has no row: give it a UI surface and a \
                 REACHED row, or an API_ONLY row with the reason"
            )),
            (true, true) => problems.push(format!("{c}: in both REACHED and API_ONLY")),
            _ => {}
        }
    }
    for (c, sink) in REACHED {
        if !commands.contains(c) {
            problems.push(format!("{c}: no longer a command: remove its row"));
        } else if !ui.contains(sink) {
            problems.push(format!(
                "{c}: the UI no longer uses `{sink}`: fix the UI or the row"
            ));
        }
    }
    for (c, _) in API_ONLY {
        if !commands.contains(c) {
            problems.push(format!("{c}: no longer a command: remove its row"));
        }
    }
    finish_counting("reachability", commands.len(), "commands", problems)
}

/// The variant names of `enum <name>` in `src`, read at its 4-space indent.
fn enum_variants<'a>(src: &'a str, name: &str) -> Vec<&'a str> {
    let head = format!("pub enum {name} {{");
    let Some(start) = src.find(&head) else {
        return Vec::new();
    };
    src[start + head.len()..]
        .lines()
        .take_while(|l| *l != "}")
        .filter_map(|l| l.strip_prefix("    "))
        .filter(|l| l.starts_with(|c: char| c.is_ascii_uppercase()))
        .map(|l| {
            l.split(|c: char| !c.is_ascii_alphanumeric())
                .next()
                .unwrap_or(l)
        })
        .collect()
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
    finish_counting(gate, checked, "files", problems)
}

fn finish_counting(
    gate: &str,
    checked: usize,
    what: &str,
    problems: Vec<String>,
) -> Result<(), String> {
    if problems.is_empty() {
        println!("{gate}: {checked} {what}, ok");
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
    use super::{count_ui_literals, credited, enum_variants};

    #[test]
    fn reads_variants_at_the_enum_indent() {
        let src = "pub enum Other {\n    Nope,\n}\npub enum Cmd {\n    /// Doc.\n    \
                   #[cfg(x)]\n    Add {\n        Field: u8,\n    },\n    Save,\n    View(u8),\n}\n";
        assert_eq!(enum_variants(src, "Cmd"), ["Add", "Save", "View"]);
        assert!(enum_variants(src, "Missing").is_empty());
    }

    #[test]
    fn counts_literal_colours_and_glyph_labels_in_shipped_code() {
        let src = r#"
let a = egui::Color32::from_rgb(1, 2, 3);
let b = [Color32::WHITE, Color32::TRANSPARENT];
fn ink() -> Color32 { colors::ink() }
// Color32::RED in a comment
ui.button("+ Add"); ui.button("×"); ui.label("a + b"); ui.label("1920×1080");
#[cfg(test)]
mod tests { const C: Color32 = Color32::BLACK; fn t() { ui.button("▶"); } }
"#;
        assert_eq!(count_ui_literals(src), (2, 2));
    }

    #[test]
    fn reads_shader_rows_from_the_credits_doc() {
        let doc =
            "`a.fs`, `b c.fs`\n| `Film look.fs` | x | `LICENSES/varda-MIT.txt` |\n`CREDIT: \"x\"`";
        assert_eq!(credited(doc), ["a.fs", "b c.fs", "Film look.fs"]);
    }
}

//! The Ladybug look-alike shaders (see `shaders/CREDITS.md`) must keep getting
//! through the ISF -> SPIR-V -> WGSL compile, and keep the header contracts the
//! UI relies on: the mask dropdown's labels and a PHASE_INPUTS speed.

fn compile(name: &str) -> rustjay_isf::isf::Isf {
    let path = format!("{}/shaders/{name}", env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let isf = rustjay_isf::header::parse(&src).unwrap_or_else(|e| panic!("{name}: header: {e}"));
    rustjay_isf::generate_wgsl(&isf, &src).unwrap_or_else(|e| panic!("{name}: compile: {e}"));
    isf
}

fn long_labels(isf: &rustjay_isf::isf::Isf, input: &str) -> Vec<String> {
    let i = isf
        .inputs
        .iter()
        .find(|i| i.name == input)
        .unwrap_or_else(|| panic!("no input {input}"));
    let rustjay_isf::isf::InputType::Long(long) = &i.ty else {
        panic!("{input} isn't a long");
    };
    long.labels.clone()
}

const MASK: [&str; 8] = [
    "Whole picture",
    "Shadows",
    "Midtones",
    "Highlights",
    "Subject",
    "Colourful areas",
    "Edges",
    "Input alpha",
];

#[test]
fn riso_compiles_with_the_shared_mask() {
    assert_eq!(long_labels(&compile("Riso.fs"), "maskTarget"), MASK);
}

#[test]
fn block_outline_compiles_with_the_shared_mask_and_a_flow_speed() {
    let isf = compile("Block outline.fs");
    assert_eq!(long_labels(&isf, "maskTarget"), MASK);
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/shaders/Block outline.fs"
    ))
    .unwrap();
    assert!(src.contains(r#""PHASE_INPUTS": [ { "PARAM": "speed", "INDEX": 0 } ]"#));
}

#[test]
fn crosshatch_compiles_with_one_to_five_layers() {
    assert_eq!(
        long_labels(&compile("Crosshatch.fs"), "layers"),
        ["1", "2", "3", "4", "5"]
    );
}

const QUALITY: [&str; 3] = ["Low", "Medium", "High"];

#[test]
fn tone_geometry_compiles_with_a_quality_step() {
    assert_eq!(
        long_labels(&compile("Tone geometry.fs"), "quality"),
        QUALITY
    );
}

#[test]
fn quadtree_zoom_compiles_with_a_quality_step() {
    assert_eq!(
        long_labels(&compile("Quadtree zoom.fs"), "quality"),
        QUALITY
    );
}

#[test]
fn edge_pixels_compiles() {
    compile("Edge pixels.fs");
}

/// The blur shaders: two blur passes into buffers sized by `$quality`, then
/// the composite.
#[test]
fn the_blur_shaders_compile_with_quality_sized_passes() {
    for name in ["Contour.fs", "Contour map.fs", "ASCII ghost.fs"] {
        let isf = compile(name);
        assert_eq!(long_labels(&isf, "quality"), QUALITY, "{name}");
        assert_eq!(isf.passes.len(), 3, "{name}: blur, blur, composite");
        for pass in &isf.passes[..2] {
            let width = pass.width.as_deref().unwrap_or_default();
            assert!(width.contains("$quality"), "{name}: pass width {width:?}");
        }
    }
}

/// Trace motion's memory: last frame's luma and trail live in persistent
/// buffers, and the draw reads this frame's `motion` temporary rather than
/// the persistent copy, which would be a frame late.
#[test]
fn trace_motion_keeps_its_memory_in_persistent_passes() {
    let isf = compile("Trace motion.fs");
    assert_eq!(long_labels(&isf, "quality"), QUALITY);
    let passes: Vec<(Option<&str>, bool)> = isf
        .passes
        .iter()
        .map(|p| (p.target.as_deref(), p.persistent))
        .collect();
    assert_eq!(
        passes,
        [
            (Some("motion"), false),
            (Some("trailBuf"), true),
            (Some("prevLuma"), true),
            (None, false),
        ]
    );
}

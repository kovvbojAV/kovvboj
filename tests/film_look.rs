//! `shaders/Film look.fs` is multi-pass and leans on uint hashing; this fails
//! if it stops getting through the ISF -> SPIR-V -> WGSL compile.

#[test]
fn film_look_compiles() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/shaders/Film look.fs");
    let src = std::fs::read_to_string(path).expect("read Film look.fs");
    let isf = rustjay_isf::header::parse(&src).expect("header");
    assert_eq!(isf.passes.len(), 5, "hold + 3 halo passes + composite");
    rustjay_isf::generate_wgsl(&isf, &src).expect("compile");
}

//! SPEC.md is read by authors and models alike: its size is budgeted in model tokens.

#[test]
fn spec_fits_its_token_budget() {
    let bpe = tiktoken_rs::o200k_base().unwrap();
    let n = bpe.encode_with_special_tokens(sculta_tex::SPEC).len();
    eprintln!(
        "SPEC.md: {} bytes, {n} o200k tokens",
        sculta_tex::SPEC.len()
    );
    // 1810: natural materials (creases, pebble, depth, the pointer to `--spec nature`) belong on the page every author reads first
    // 1820: the pointer names metal finishes too (worn edges, brushed, knurl)
    assert!(n <= 1820, "SPEC.md is {n} tokens (budget 1820)");
    let more = bpe.encode_with_special_tokens(sculta_tex::SPEC_MORE).len();
    eprintln!("SPEC_MORE.md: {more} o200k tokens");
    assert!(more <= 1300, "SPEC_MORE.md is {more} tokens (budget 1300)");
    let nature = bpe.encode_with_special_tokens(sculta_tex::SPEC_NATURE).len();
    eprintln!("SPEC_NATURE.md: {nature} o200k tokens");
    // 1800: a recipe page read on demand; the Metal recipes (worn edges, satin, knurl, spiral brush) take ~550
    assert!(nature <= 1800, "SPEC_NATURE.md is {nature} tokens (budget 1800)");
    let mesh = bpe.encode_with_special_tokens(sculta_tex::SPEC_MESH).len();
    eprintln!("SPEC_MESH.md: {mesh} o200k tokens");
    assert!(mesh <= 1300, "SPEC_MESH.md is {mesh} tokens (budget 1300)");
}

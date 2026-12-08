//! SPEC.md is read by authors and models alike: its size is budgeted in model tokens.

#[test]
fn spec_fits_its_token_budget() {
    let bpe = tiktoken_rs::o200k_base().unwrap();
    let n = bpe.encode_with_special_tokens(sculta_tex::SPEC).len();
    eprintln!(
        "SPEC.md: {} bytes, {n} o200k tokens",
        sculta_tex::SPEC.len()
    );
    assert!(n <= 2550, "SPEC.md is {n} tokens (budget 2550)");
}

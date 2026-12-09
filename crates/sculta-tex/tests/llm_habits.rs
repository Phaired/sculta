//! .ftex forms LLMs write by habit: accepted when unambiguous, otherwise an error with the fix.
use sculta_tex::check;

#[test]
fn slash_comment_lines_are_comments() {
    check("size 256 tile\n// wood, light\n  // indented\nbase = rgb(0.5, 0.3, 0.2)").expect("must parse");
}

#[test]
fn percent_names_the_floor_form() {
    let e = check("size 256 tile\nbase = rgb(1,1,1) * ((uv.x*12) % 2)").expect_err("must fail");
    assert!(e.contains("use mod(x, m)"), "{e}");
}

#[test]
fn records_used_as_numbers_list_their_fields() {
    let e = check("size 256 tile\nbase = rgb(1,1,1) * smoothstep(0.1, 0.2, voronoi(uv*8))").expect_err("must fail");
    assert!(e.contains("got voronoi (pick a field: ."), "{e}");
}

#[test]
fn vector_width_mismatch_names_the_swizzle() {
    let e = check("size 256 tile\nbase = rgb(1,1,1) * fbm(uv*vec(3, 45, 3))").expect_err("must fail");
    assert!(e.contains("incompatible types: vec2 and vec3") && e.contains(".xy"), "{e}");
}

//! Multi-clause list comprehensions, iteration over lists, `if` filters, indexing, `str()`,
//! and `add([meshes])`.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

fn run(script: &str) -> Scene {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, script).unwrap_or_else(|e| panic!("script failed:\n{script}\nerr: {e}"));
    assert!(obs.ok, "expected ok observation, got: {}", obs.text);
    s
}

fn err(script: &str) -> String {
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, script).expect_err("script should fail")
}

/// Size of part `p` along x, y, z.
fn size(s: &Scene, name: &str) -> (f64, f64, f64) {
    let Ok(m) = s.get_part(name) else { panic!("missing part {name}") };
    let sz = m.aabb().size();
    (sz.x, sz.y, sz.z)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn two_for_clauses_flatten_in_python_order() {
    // [(0,0) (0,1) (0,2) (1,0) (1,1) (1,2)]: x outer, y inner
    let s = run(
        r#"
g = [(x, y) for x in range(2) for y in range(3)]
p = box(1 + g[4][0] + 10 * g[5][1], 1, 1)
"#,
    );
    // g[4] = (1, 1), g[5] = (1, 2) -> 1 + 1 + 20
    assert!(close(size(&s, "p").0, 22.0), "{:?}", size(&s, "p"));
}

#[test]
fn inner_range_may_depend_on_outer_variable() {
    // pairs (x, y) with y < x for x in 0..4: 0 + 1 + 2 + 3 = 6 items; last is (3, 2)
    let s = run(
        r#"
g = [(x, y) for x in range(4) for y in range(x)]
p = box(g[-1][0], g[-1][1], g[0][0])
"#,
    );
    assert_eq!(size(&s, "p"), (3.0, 2.0, 1.0));
}

#[test]
fn zero_iteration_outer_clause_is_fine() {
    let s = run(
        r#"
xs = [y for x in range(0) for y in range(x)]
p = box(1, 1, 1) | add([box(1, 1, 1) | move(2 * i, 0, 0) for i in range(3)])
"#,
    );
    assert!(close(size(&s, "p").0, 5.0));
}

#[test]
fn iterate_over_a_list_with_unpacking_and_filter() {
    let s = run(
        r#"
PTS = [(0, 0, 1), (4, 0, 1), (0, 6, 1), (9, 9, 0)]
p = box(1, 1, 1) | add([box(1, 1, 1) | move(x, y, 0) for (x, y, keep) in PTS if keep])
"#,
    );
    // (9, 9) is filtered out
    assert_eq!(size(&s, "p"), (5.0, 7.0, 1.0));
}

#[test]
fn filter_on_indexed_flags() {
    let s = run(
        r#"
ROUGE = [0, 1, 0, 1]
p = add([box(1, 1, 1) | move(3 * n, 0, 0) for n in range(4) if ROUGE[n]])
"#,
    );
    // n = 1 and 3 -> x from 2.5 to 9.5
    assert!(close(size(&s, "p").0, 7.0));
}

#[test]
fn indexing_lists_tuples_and_negative() {
    let s = run(
        r#"
L = [10, 20, (1, 2, 3)]
p = box(L[0] / 10, L[-1][2], L[2][-3] + L[1] / 20)
"#,
    );
    assert_eq!(size(&s, "p"), (1.0, 3.0, 2.0));
    assert!(err("L = [1, 2]\np = box(L[2], 1, 1)").contains("out of range"));
    assert!(err("L = [1, 2]\np = box(L[0.5], 1, 1)").contains("must be an integer"));
    assert!(err("x = 3\np = box(x[0], 1, 1)").contains("cannot index into number"));
}

#[test]
fn str_formats_whole_numbers_without_decimals() {
    let s = run(r#"p = add([text3d(str(n), height=1) | move(3 * i, 0, 0) for (i, n) in [(0, 7), (1, 12)]])"#);
    assert!(s.get_part("p").is_ok());
    let a = run(r#"p = text3d(str(12), height=1)"#);
    let b = run(r#"p = text3d("12", height=1)"#);
    assert_eq!(a.get_part("p").unwrap().faces.len(), b.get_part("p").unwrap().faces.len());
    assert!(close(size(&a, "p").0, size(&b, "p").0));
}

#[test]
fn add_list_in_pipe_and_call_forms() {
    let pipe = run("p = box(1, 1, 1) | add([box(1, 1, 1) | move(2, 0, 0), box(1, 1, 1) | move(4, 0, 0)])");
    let call = run("p = add([box(1, 1, 1), box(1, 1, 1) | move(2, 0, 0), box(1, 1, 1) | move(4, 0, 0)])");
    assert!(close(size(&pipe, "p").0, 5.0));
    assert!(close(size(&call, "p").0, 5.0));
    // cut accepts a list too
    let cut = run("p = box(6, 2, 2) | cut([box(1, 3, 3) | move(-2, 0, 0), box(1, 3, 3) | move(2, 0, 0)])");
    let v = cut.get_part("p").unwrap().signed_volume();
    assert!((v - 16.0).abs() < 1e-6, "volume {v}");
    assert!(err("p = add([])").contains("empty"));
    assert!(err("p = box(1, 1, 1) | add([box(1, 1, 1), 3])").contains("not a mesh"));
}

#[test]
fn loop_variables_are_restored() {
    let s = run(
        r#"
x = 5
y = 7
g = [(x, y) for x in range(2) for y in range(2)]
p = box(x, y, 1)
"#,
    );
    assert_eq!(size(&s, "p"), (5.0, 7.0, 1.0));
}

#[test]
fn limits_and_errors() {
    // per-clause cap still applies
    assert!(err("xs = [i for i in range(2049)]").contains("exceeds limit"));
    // the total bounds the product of nested clauses
    assert!(err("xs = [(a, b) for a in range(300) for b in range(300)]").contains("total list comprehension"));
    assert!(err("xs = [a for (a, b) in [(1, 2, 3)]]").contains("has 3 values, expected 2"));
    assert!(err("xs = [a for a in 3]").contains("expected 'range(...)' or list"));
    assert!(err("xs = [a for a in range(3) if]").contains("missing condition"));
    assert!(err("xs = [a for a in range(3)").contains("']'"));
    let many = format!("xs = [1 for a in [1]{}]", " for b in [1]".repeat(5000));
    assert!(err(&many).contains("nest"));
}

#[test]
fn macro_as_pipe_step() {
    let s = run(
        r#"
def lift(m, d=1) = m | move(0, 0, d)
def grid(m, n) = m | add([m | move(2 * i, 0, 0) for i in range(1, n)])
p = box(1, 1, 1) | lift(2) | lift(d=3) | grid(3)
"#,
    );
    let Ok(m) = s.get_part("p") else { panic!("missing p") };
    let bb = m.aabb();
    assert!(close(bb.min.z, 4.5), "{bb:?}");
    assert!(close(bb.size().x, 5.0), "{bb:?}");
}

#[test]
fn modulo_floor_and_friends() {
    // % follows Python (sign of the divisor): -7 % 3 == 2; 7.5 % 2 == 1.5
    let s = run("p = box(-7 % 3, 7.5 % 2 + 0.5, 1 + 10 % 4 * 2)");
    assert_eq!(size(&s, "p"), (2.0, 2.0, 5.0));
    // * / % share one precedence level, left to right
    let s = run("p = box(7 % 4 * 2, 2 * 7 % 4, 1)");
    assert_eq!(size(&s, "p"), (6.0, 2.0, 1.0));
    let s = run("p = box(floor(2.7), ceil(2.1), round(2.5))");
    assert_eq!(size(&s, "p"), (2.0, 3.0, 3.0));
    let s = run("p = box(floor(-0.5) + 2, min(4, 2, 9), max([1, 7, 3]))");
    assert_eq!(size(&s, "p"), (1.0, 2.0, 7.0));
    // grid row/column from a flat index
    let s = run("p = add([box(1, 1, 1) | move(2 * (i % 3), 2 * floor(i / 3), 0) for i in range(6)])");
    assert_eq!(size(&s, "p"), (5.0, 3.0, 1.0));
    assert!(err("p = box(1 % 0, 1, 1)").contains("by zero"));
    assert!(err("p = box(min([]), 1, 1)").contains("empty"));
}

#[test]
fn list_helpers() {
    let s = run("xs = concat([1, 2], [3], [])\np = box(len(xs), xs[-1], len(\"abcd\"))");
    assert_eq!(size(&s, "p"), (3.0, 3.0, 4.0));
    let s = run("p = box(len([1] + [2]), 1, 1)");
    assert_eq!(size(&s, "p"), (2.0, 1.0, 1.0));
    assert!(err("xs = concat([1], 2)").contains("expects list arguments"));
}

#[test]
fn user_defs_shadow_the_new_helpers() {
    let s = run("def linspace(x) = 2\np = box(floor(1.2) + 4, linspace([1, 2, 3]), 1)");
    assert_eq!(size(&s, "p"), (5.0, 2.0, 1.0));
    // floor is an upstream built-in: it cannot be redefined
    assert!(err("def floor(x) = 5").contains("built-in"));
}

#[test]
fn comparisons_and_logic_in_filters() {
    // multiples of 3 in 1..9 -> [3, 6, 9]
    let s = run("xs = [i for i in range(10) if i != 0 and i % 3 == 0]\np = box(len(xs), xs[-1], xs[0])");
    assert_eq!(size(&s, "p"), (3.0, 9.0, 3.0));
    // chained comparison and not: i in {1, 2, 3, 4}
    let s = run("xs = [i for i in range(6) if 0 < i <= 3 or not i < 4 and i != 5]\np = box(len(xs), 1, 1)");
    assert!(close(size(&s, "p").0, 4.0));
    // equality on strings and nested lists; booleans equal 1/0
    let s = run(
        r#"
a = "x" == "x"
b = [1, (2, 3)] == [1, (2, 3)]
c = [1, 2] != [1, 2, 3]
d = (2 > 1) == 1
p = add([box(1, 1, 1) | move(2 * i, 0, 0) for i in range(4) if [a, b, c, d][i]])
"#,
    );
    assert!(close(size(&s, "p").0, 7.0));
}

#[test]
fn and_or_skip_errors_when_the_left_side_decides() {
    // L[i] is out of range for i >= 1, but the left side already decides
    let s = run("L = [0]\nxs = [i for i in range(3) if i >= 1 or L[i] == 9]\np = box(len(xs), 1, 1)");
    assert!(close(size(&s, "p").0, 2.0));
    let s = run("L = [0]\nxs = [i for i in range(3) if i < 1 and L[i] == 0]\np = box(len(xs), 1, 1)");
    assert!(close(size(&s, "p").0, 1.0));
    // when the right side is needed, its error is reported
    assert!(err("L = [0]\nxs = [i for i in range(3) if i < 2 and L[i] == 0]").contains("out of range"));
}

#[test]
fn comparison_errors() {
    assert!(err("p = box(1, 1, 1) == box(1, 1, 1)").contains("meshes cannot be compared"));
    assert!(err("x = \"a\" < \"b\"").contains("not valid for strings"));
}

#[test]
fn not_and_or_stay_usable_as_names_in_kwargs_and_assignments() {
    // a keyword argument spelled `not=` is still parsed as a keyword, not as the operator
    let s = run("def f(x, not=2) = x * not\np = box(f(3), f(1, not=4), 1)");
    assert_eq!(size(&s, "p"), (6.0, 4.0, 1.0));
}

#[test]
fn conditional_expression_is_lazy() {
    // recursion stops thanks to the lazy branch
    let s = run("def stack(n) = box(1, 1, 1) if n <= 1 else box(1, 1, 1) | add(stack(n - 1) | move(0, 0, 1))\np = stack(5)");
    assert!(close(size(&s, "p").2, 5.0));
    // the branch not taken is not evaluated (L[9] would fail)
    let s = run("L = [7]\nx = L[0] if len(L) > 0 else L[9]\ny = L[9] if len(L) > 5 else 2\np = box(x, y, 1)");
    assert_eq!(size(&s, "p"), (7.0, 2.0, 1.0));
    // right-associative chain, inside a comprehension body, and inside a filter
    let s = run("xs = [1 if i % 2 == 0 else 3 for i in range(4)]\np = box(xs[0], xs[1], 4 if 0 else 2 if 1 else 3)");
    assert_eq!(size(&s, "p"), (1.0, 3.0, 2.0));
    let s = run("xs = [i for i in range(6) if (i > 1 if i < 4 else False)]\np = box(len(xs), 1, 1)");
    assert!(close(size(&s, "p").0, 2.0));
    // inside a keyword argument
    let s = run("p = box(1, 1, 1) | move(0, 0, 1 if 2 > 1 else 0)");
    let Ok(m) = s.get_part("p") else { panic!("missing p") };
    assert!(close(m.aabb().min.z, 0.5));
}

#[test]
fn power_text_slices_membership() {
    let s = run("p = box(-2 ** 2 + 6, 2 ** 3 ** 2 / 256, 9 ** 0.5)");
    assert_eq!(size(&s, "p"), (2.0, 2.0, 3.0));
    let s = run("s = \"N\" + str(7) + \"!\"\np = box(len(s), len(\"abcdef\"[1:-1]), len(s[::-1]))");
    assert_eq!(size(&s, "p"), (3.0, 4.0, 3.0));
    let s = run("p = box(len(\"a\" + 1), 1, 1)");
    assert_eq!(size(&s, "p"), (2.0, 1.0, 1.0));
    let s = run("xs = [0, 1, 2, 3, 4, 5]\np = box(len(xs[1:4]), xs[::-1][0], sum(xs[-2:]))");
    assert_eq!(size(&s, "p"), (3.0, 5.0, 9.0));
    let s = run("xs = [0, 1, 2, 3, 4, 5]\np = box(len(xs[::2]), xs[4:1:-1][0], len(xs[10:]) + 1)");
    assert_eq!(size(&s, "p"), (3.0, 4.0, 1.0));
    let s = run("R = [1, 3, 5]\na = [n for n in range(7) if n in R]\nb = [n for n in range(7) if n not in R and n != 0]\np = box(len(a), len(b), 1)");
    assert_eq!(size(&s, "p"), (3.0, 3.0, 1.0));
    assert!(err("x = 1 in 3").contains("list or string"));
}

#[test]
fn list_and_math_helpers() {
    let s = run("p = box(len(range(2, 10, 3)), sum(linspace(0, 1, 5)) * 2, len(zip([1, 2, 3], [4, 5])))");
    assert_eq!(size(&s, "p"), (3.0, 5.0, 2.0));
    let s = run("p = add([box(1, 1, 1) | move(3 * i, 0, 0) for (i, v) in enumerate([7, 8, 9]) if v > 7])");
    assert!(close(size(&s, "p").0, 4.0));
    let s = run("p = box(clamp(5, 0, 2), lerp(0, 10, 0.3), hypot(3, 4) + sign(-3) + pow(2, 2) - log(exp(1)))");
    assert!(close(size(&s, "p").0, 2.0) && close(size(&s, "p").1, 3.0) && (size(&s, "p").2 - 7.0).abs() < 1e-9);
    // zat: the top of a surface at (x, y), on the relief rather than the bounding box
    let s = run("s = sphere(0.5, segs=64, rings=32)\np = box(zat(s, 0, 0), zat(s, 0.3, 0), 1, at=(3, 0, 0))");
    let (a, b, _) = size(&s, "p");
    assert!((a - 0.5).abs() < 1e-3 && (b - 0.4).abs() < 2e-3, "{a} {b}");
    assert!(err("s = sphere(0.5)\nz = zat(s, 2, 0)").contains("no surface"));
    // smoothstep as in .ftex: 0, ramp, 1
    let s = run("p = box(1 + smoothstep(0, 2, -1), 1 + smoothstep(0, 2, 1), 1 + smoothstep(0, 2, 9))");
    assert_eq!(size(&s, "p"), (1.0, 1.5, 2.0));
    let s = run("P = lerp((0, 0, 0), (10, 20, 30), 0.5)\nq = rev([1, 2, 3])\np = box(P[0], P[1], q[0])");
    assert_eq!(size(&s, "p"), (5.0, 10.0, 3.0));
    assert!(err("x = clamp(1, 3, 2)").contains("greater than"));
}

#[test]
fn union_or_group_of_a_list_needs_no_base_part() {
    let s = run("p = group([box(1, 1, 1), box(1, 1, 1) | move(2, 0, 0)])\nq = union([box(1, 1, 1), box(1, 1, 1) | move(4, 0, 0)])");
    assert!(close(size(&s, "p").0, 3.0));
    assert!(close(size(&s, "q").0, 5.0));
    // the scene-hierarchy form of group() is unchanged
    let s = run("a = box(1, 1, 1)\nb = box(1, 1, 1) | move(3, 0, 0)\ngroup(\"g\", [\"a\", \"b\"])");
    assert!(s.get_part("a").is_ok() && s.get_part("b").is_ok());
}

#[test]
fn duplicate_named_parts_are_reported() {
    let mut s = Scene::new();
    let obs = eval_script(&mut s, Dialect::Pipe, "wheel = cyl(1, 1)\nrim = wheel | mat(\"x\", color=(1, 0, 0))").unwrap();
    assert!(obs.warnings.iter().any(|w| w.contains("DUPLICATE_PART") && w.contains("'rim'") && w.contains("'wheel'")), "{:?}", obs.warnings);
    // a local helper or a real change gives no warning
    for script in ["_w = cyl(1, 1)\nrim = _w | mat(\"x\", color=(1, 0, 0))", "a = box(1, 1, 1)\nb = a | add(box(1, 1, 1) | move(2, 0, 0))"] {
        let mut s = Scene::new();
        let obs = eval_script(&mut s, Dialect::Pipe, script).unwrap();
        assert!(!obs.warnings.iter().any(|w| w.contains("DUPLICATE_PART")), "{script}: {:?}", obs.warnings);
    }
}

#[test]
fn loop_variables_do_not_leak_into_macro_bodies() {
    // the body sees the global `i`, not the caller's loop variable
    let s = run("i = 100\ndef f(x) = x + i\nxs = [f(0) for i in range(3)]\np = box(xs[0], 1, 1)");
    assert!(close(size(&s, "p").0, 100.0));
    // without a global, the name is unknown inside the body
    assert!(err("def h() = i\nxs = [h() for i in range(3)]").contains("unknown identifier 'i'"));
    // arguments still see the loop variable; a parameter with the same name works
    let s = run("def f(i) = i * 2\nxs = [f(i + 1) for i in range(3)]\np = box(xs[2], 1, 1)");
    assert!(close(size(&s, "p").0, 6.0));
    // a macro's own loop, called from a loop with the same variable name, and nested calls
    let s = run("def g(n) = sum([k for k in range(n)])\nxs = [g(k + 2) for k in range(3)]\np = box(xs[2], len(xs), 1)");
    assert_eq!(size(&s, "p"), (6.0, 3.0, 1.0));
    // the caller's loop variable is back after the call
    let s = run("def z() = 1\nxs = [z() + j for j in range(3)]\np = box(xs[2], 1, 1)");
    assert!(close(size(&s, "p").0, 3.0));
}

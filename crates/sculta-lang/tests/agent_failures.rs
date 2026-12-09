//! Evals that agents failed in the Ember bench, each now either accepted or answered with the
//! exact fix.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

fn eval(script: &str) -> Result<sculta_core::Observation, String> {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, script).map_err(|e| e.to_string())
}

#[test]
fn a_smooth_tube_that_turns_tighter_than_its_radius_still_builds() {
    // a rolled armrest edge whose last point turns back down: the curve's samples were closer
    // than the miters of a 3.4 cm tube allow
    let obs = eval("x = tube([(0.285,-0.290,0.50),(0.280,-0.315,0.565),(0.280,-0.281,0.632),(0.343,-0.166,0.655),(0.365,-0.029,0.678),(0.354,0.070,0.698),(0.315,0.170,0.748),(0.250,0.247,0.792),(0.235,0.262,0.765)], r=0.034, smooth=true)")
        .expect("smooth tube builds");
    assert!(obs.ok, "{}", obs.text);
}

#[test]
fn a_bevel_too_wide_for_its_edges_names_a_width_that_fits() {
    let shell = "def band(rxo,ryo,cy,rxi,ryi)=[(rxo*cos(rad(-40+260*i/32)),cy+ryo*sin(rad(-40+260*i/32))) for i in range(33)]+[(rxi*cos(rad(220-260*i/32)),cy+ryi*sin(rad(220-260*i/32))) for i in range(33)]\n\
        s=loft([(0.10,band(0.44,0.45,-0.06,0.27,0.29)),(0.35,band(0.45,0.46,-0.055,0.28,0.30)),(0.60,band(0.45,0.46,-0.04,0.28,0.30)),(0.76,band(0.435,0.445,-0.025,0.29,0.305)),(0.805,band(0.405,0.415,-0.015,0.305,0.325))],segs=66) | bulge(0.012) | bevel(top_rim,W,segs=2)";
    let err = eval(&shell.replace('W', "0.035")).expect_err("too wide");
    let w = err
        .split("use width=")
        .nth(1)
        .and_then(|r| r.split(' ').next())
        .unwrap_or_else(|| panic!("no width in: {err}"));
    let obs =
        eval(&shell.replace('W', w)).unwrap_or_else(|e| panic!("width={w} does not fit: {e}"));
    assert!(obs.ok, "{}", obs.text);
}

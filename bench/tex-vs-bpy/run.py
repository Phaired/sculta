"""Runs every generated file of runs/<model>/<material>/ to a textured GLB and records the
measures in results/runs.json.

    python3 bench/tex-vs-bpy/run.py

Needs: the sculta binary built with `--features tex` (SCULTA_BIN, default target/release/sculta),
Blender (BLENDER_BIN, default the macOS app), Node with `gltf-validator` installed (GLTF_VALIDATOR_DIR,
the folder holding its node_modules), and tiktoken for the o200k counts."""
import json
import os
import pathlib
import subprocess
import time

import tiktoken

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SCULTA = os.environ.get("SCULTA_BIN", str(ROOT / "target/release/sculta"))
BLENDER = os.environ.get("BLENDER_BIN", os.path.expanduser("~/Applications/Blender-5.3.app/Contents/MacOS/Blender"))
VALIDATOR = os.environ.get("GLTF_VALIDATOR_DIR", str(HERE))
OUT = HERE / "out"
CAM = "1.6,1.3,1.9:0,0,0:35"
ENC = tiktoken.get_encoding("o200k_base")


def validate(glb):
    """Khronos glTF validator: (errors, warnings)."""
    js = (
        "const v=require('gltf-validator'),fs=require('fs');"
        f"v.validateBytes(new Uint8Array(fs.readFileSync({json.dumps(str(glb))})))"
        ".then(r=>console.log(r.issues.numErrors+' '+r.issues.numWarnings))"
    )
    r = subprocess.run(["node", "-e", js], cwd=VALIDATOR, capture_output=True, text=True)
    e, w = r.stdout.split()
    return int(e), int(w)


def build(tool, src, glb):
    if tool == "ftex":
        scene = glb.with_suffix(".sculta")
        scene.write_text(f'sample = box(1, 1, 1) | mat("m", tex="{src.resolve()}", tile=1)\n')
        cmd = [SCULTA, "eval", "--strict", "--scene", "--out", str(glb), str(scene)]
        env = dict(os.environ, SCULTA_TEX_CACHE="off")
    else:
        cmd = [BLENDER, "-b", "--factory-startup", "--python", str(HERE / "harness_bpy.py"), "--", str(src), str(glb)]
        env = dict(os.environ)
    t0 = time.perf_counter()
    r = subprocess.run(cmd, capture_output=True, text=True, env=env)
    dt = time.perf_counter() - t0
    log = (r.stdout + r.stderr)[-4000:]
    ok = r.returncode == 0 and glb.exists()
    # Blender exits 0 after a Python error: only the GLB proves the run
    return ok, dt, log


def main():
    usage = {}
    for line in (HERE / "usage.tsv").read_text().splitlines():
        m, mat, tool, k, tok, ms = line.split("\t")
        usage[(m, mat, tool, k)] = (int(tok), int(ms))
    rows = []
    for src in sorted((HERE / "runs").glob("*/*/*_*.*")):
        model, mat = src.parts[-3], src.parts[-2]
        tool, k = src.stem.split("_")
        out = OUT / model / mat
        out.mkdir(parents=True, exist_ok=True)
        glb = out / f"{tool}_{k}.glb"
        glb.unlink(missing_ok=True)
        ok, dt, log = build(tool, src, glb)
        row = {
            "model": model, "material": mat, "tool": tool, "trial": int(k),
            "code_tokens": len(ENC.encode(src.read_text())),
            "agent_tokens": usage.get((model, mat, tool, k), (None, None))[0],
            "generation_ms": usage.get((model, mat, tool, k), (None, None))[1],
            "runs": ok, "seconds": round(dt, 2),
        }
        if ok:
            row["glb_bytes"] = glb.stat().st_size
            row["validator_errors"], row["validator_warnings"] = validate(glb)
            png = out / f"{tool}_{k}.png"
            subprocess.run([SCULTA, "tex", "preview", str(glb), str(png), "--size", "512x512",
                            "--cam-gltf", CAM], capture_output=True)
        else:
            row["error"] = log.strip().splitlines()[-1] if log.strip() else "no output"
        row["pass"] = ok and row.get("validator_errors", 1) == 0
        rows.append(row)
        print(model, mat, tool, k, "PASS" if row["pass"] else "FAIL", row["seconds"], "s", row.get("error", ""))
    (HERE / "results").mkdir(exist_ok=True)
    (HERE / "results" / "runs.json").write_text(json.dumps(rows, indent=1) + "\n")


if __name__ == "__main__":
    main()

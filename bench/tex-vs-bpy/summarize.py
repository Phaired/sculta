"""Aggregates results/runs.json and results/judge.json into results/summary.json and prints
the Markdown table of the README.

    python3 bench/tex-vs-bpy/summarize.py"""
import json
import sys
import pathlib
import statistics as st

HERE = pathlib.Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else pathlib.Path(__file__).resolve().parent
runs = json.loads((HERE / "results/runs.json").read_text())
judge = json.loads((HERE / "results/judge.json").read_text())
key = json.loads((HERE / "results/judge_key.json").read_text())

# blind scores back onto their runs
score = {}
for mat, marks in judge.items():
    for letter, v in marks.items():
        score[key[f"{mat}/{letter}"]] = v["score"]
for r in runs:
    png = f"out/{r['model']}/{r['material']}/{r['tool']}_{r['trial']}.png"
    r["judge"] = score.get(png)

summary = []
for model in ("sonnet", "haiku"):
    for tool in ("ftex", "bpy"):
        rs = [r for r in runs if r["model"] == model and r["tool"] == tool]
        if not rs:
            continue
        mats = sorted({r["material"] for r in rs})
        passed = [r for r in rs if r["pass"]]
        summary.append({
            "model": model, "tool": tool, "materials": mats, "trials": len(rs),
            "first_try": sum(1 for r in rs if r["trial"] == 1 and r["pass"]) / len(mats),
            "pass_rate": len(passed) / len(rs),
            "pass_at_3": sum(1 for m in mats if any(r["pass"] for r in rs if r["material"] == m)) / len(mats),
            "code_tokens": st.median(r["code_tokens"] for r in rs),
            "agent_tokens": st.median(r["agent_tokens"] for r in rs),
            "generation_s": st.median(r["generation_ms"] for r in rs) / 1000,
            "run_s": st.median(r["seconds"] for r in passed) if passed else None,
            "judge": st.mean(r["judge"] for r in passed) if passed else None,
        })
(HERE / "results/summary.json").write_text(json.dumps({"runs": runs, "summary": summary}, indent=1) + "\n")

print("| Model | Tool | 1st try | Pass@3 | Runs passed | Code tokens | Agent tokens | Generation | Script → GLB | Blind judge /10 |")
print("|---|---|---|---|---|---|---|---|---|---|")
for s in summary:
    name = ".ftex (Sculta)" if s["tool"] == "ftex" else "bpy nodes (Blender)"
    run = f"{s['run_s']:.2f} s" if s["run_s"] is not None else "–"
    jd = f"{s['judge']:.1f}" if s["judge"] is not None else "–"
    print(f"| {s['model'].capitalize()} | {name} | {s['first_try']:.0%} | {s['pass_at_3']:.0%} | "
          f"{round(s['pass_rate'] * s['trials'])}/{s['trials']} | {s['code_tokens']:.0f} | {s['agent_tokens'] / 1000:.1f} k | "
          f"{s['generation_s']:.0f} s | {run} | {jd} |")

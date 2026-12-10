# Ember bench: models on Sculta

Ten objects (`objets.tsv`, descriptions in French): 3 from a reference photo, 4 from a text description,
3 invented. Each run is one agent with four tools (write, read, run `sculta` / render, view image) in
its own folder, one attempt per object, export and final render required.

| Run | Agent | Brief | Tokens (sum, 10 objects) | Fidelity | Quality | Cost |
|---|---|---|---|---|---|---|
| `ember_steps` | Muse Ember 1.1 (free tier) | step-by-step method | 16.65 M | 8.10 | 6.90 | $0 |
| `opus_steps` | Claude Opus | step-by-step method | 12.83 M | 7.65 | 6.80 | $9.39 |
| `ember_goal` | Muse Ember 1.1 | goal + done criteria | 12.63 M (−24 %) | 8.10 | 7.25 | $0 |
| `ember_goal_verdict` | Muse Ember 1.1 | goal + done criteria + `--verdict` | 10.84 M (−35 %) | 7.95 | 7.25 | $0 |

Replay after `tube(r=[...], smooth=true)` and 1024-point paths (`ember_tube4`, goal + verdict brief, cactus, lampe, souche, theiere only): fidelity 8.50 → 9.13, quality 7.50 → 7.88, tokens 3.43 M → 4.29 M (+25 %). Cactus 8.5 → 10 with half the tokens; souche and lampe kept their scores with longer scripts (per-point radii, dense springs). Their failed evals were an existing `+` on lists and one pinched union, nothing from the new options. Four objects, one run each, judge ±1.

Tokens are prompt + output summed over every request (most prompt tokens are cache reads). Scores are
means over the 10 objects, 0–10, from `tools/juge2.py`: one vision judge (Muse Spark 1.3), two
independent gradings per object (two views, temperature 0.7), averaged.

How to read it, honestly:

- **Ten objects, one run each.** Differences of a few tenths are noise: the two gradings of one
  object often differ by 1–3 points (`ecart_f`, `ecart_q` in the judge files). What holds is the
  order of magnitude: the free model is level with Opus on this set, and the goal brief cuts tokens
  by a quarter to a third without a visible loss.
- **One cheap judge**, not people. It reads the reference photo when there is one; it can miss
  details a person would see. Look at `results/renders.jpg` (final render of every run) and judge
  for yourself.
- Opus needed fewer requests (median 168 s per object vs 335–380 s for Ember) but cost money.

Judge noise and close-up (`ember_goal_verdict.judge_rerun.jsonl`, `.judge3.jsonl`): re-running `juge2` on the
same renders moves a score by 0.35 (fidelity) / 0.20 (quality) on average, 1.0 at most. `juge3` shows the
judge, with each view, a 600 px close-up of the densest small-detail area (`tools/vue_detail.py`: 1800 px
render, square with the most fine edges). It changed the slot machine (6.3/6.0 → 9/8, text readable), the
teapot quality (7.8 → 6, facets up close), the camera fidelity (6.8 → 6) and the armchair quality
(6.3 → 5.5); means 7.9/7.3 → 8.2/7.3. Replays from here on are scored with `juge3`.

Replays scored with `juge3`, against `runs_final` scored the same way (`results/ember_bulge.judge3.jsonl`,
`ember_plus.judge3.jsonl`, `ember_goal_verdict.judge3.jsonl`): `bulge` (armchair, stump, delivery
rider) 8/6.8 → 7.3/6 with no `bulge(` in any script; `+` on lists (roulette, slot machine)
8/7.5 → 7.8/6.3, tokens −42%, failed evals 5 → 0 on the roulette. Two or three objects each: within
the judge's noise except where the main README says otherwise.

`runs_bulge` and `runs_bulge2` embedded a frozen copy of the spec in the brief, so spec changes never
reached the agents; `prep` now pastes the live `sculta spec` of the bench binary. With it (`bulge3`,
`results/ember_bulge3.judge3.jsonl`): armchair 7.5/8 with `bulge` in 10 of 13 drafts (dropped from the
body after two engine failures, since fixed), stump 8/6 without `bulge`. One run each.

`bulge4` (armchair, binary with the `bulge` fix, `results/ember_bulge4.judge3.jsonl`): `bulge` kept in
the final body, 8/6, 2.8M tokens, 6 of 12 evals failed. One run.

`bulge5` (armchair, binary 73c0e93 with the eval fixes and the repeat guard,
`results/ember_bulge5.judge3.jsonl`): 0 of 6 evals failed, 1.34M tokens (2.8M in `bulge4`), 7.5/6.
One run.

`bulge6` (armchair, binary 55fbd05, `results/ember_bulge6.judge3.jsonl`): 5/4.5, 1.6M tokens, 2 of 8
evals failed. One run; lower than `bulge5` on the same task, so a single draw does not measure the engine.

Engine against agent noise: `jp_moteur` (the final scripts of `bulge4`-`bulge6` rendered by 73c0e93 and
55fbd05, judged blind in pairs, both orders, `outils/juge_paires.py`): 5 ties, 1 win for 55fbd05.
`fauteuil7` (three runs, binary b6e9c15, median by `outils/mediane.py`): 7.5/6, 1.83M tokens, 5 failed
evals; per run 8/6 0 failed, 7.5/6.5 5 failed, 7/6 6 failed. Compare medians from now on.
`fauteuil8` (three runs, binary a95c945: one-body rule in the spec, named tangent-union hint): 8.5/7,
1.43M tokens, 5 failed evals; per run 8.5/7 6 failed, 9/7.5 5 failed, 6/5.5 1 failed. No tangent union
left; the failures moved to `bevel`/`bulge` on the one body (`results/ember_fauteuil8.median.json`).
`fauteuil9` (three runs, binary 2f394b8: "bevel boxes only", the bulge seam fix): 7/6, 1.41M tokens,
2 failed evals (from 5). Scores within noise of `fauteuil8`; the run without `bulge` scored lowest (6/5,
"rigid, cubic"). Of the failures replayed, one was the engine's (a zero-area triangle where a bevel ends on a
face, fixed after this run); `results/ember_fauteuil9.median.json`.

`nuit_base52e5da3_t1..5` against `nuit_ca75055_t1..5` (five draws per binary on the armchair, slot machine and roulette, `outils/lancer_tirages.sh`): all 30 runs scored by `juge3` (8 of them after the OpenRouter key was topped up). Medians of the five draws, fidelity/quality, tokens, failed evals: armchair 8/6, 1.48M, 1 against 7.5/6.5, 1.58M, 2; slot machine 8/7, 0.95M, 2 against 8/7, 1.03M, 0; roulette 8/7, 2.06M, 4 against 7.5/7, 1.43M, 0. Scores are equal within half a point; ca75055 has fewer failed evals on the slot machine and roulette (one more on the armchair) and 31% fewer tokens on the roulette. Medians in `results/ember_nuit_*.median.json`.

Files:

- `prompts/steps.md`, `prompts/goal.md`, `prompts/goal_verdict.md`: the briefs as measured (French);
  `{DESC}` and the summary of the language spec are filled in per object.
- `results/*.json`: per object requests, time, tokens, evals and failed evals, renders looked at.
- `results/*.judge.jsonl`: the judge's scores and one-line defects per object.
- `tools/or_agent.py` (minimal OpenRouter tool-calling agent) and `tools/juge2.py` (judge);
  both read `OPENROUTER_API_KEY`. Reference photos are not included.

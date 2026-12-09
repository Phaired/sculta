#!/usr/bin/env python3
"""or_agent.py MODEL RUN_DIR PROMPT_FILE CAP_USD
Agent minimal OpenRouter (tool calling) : mêmes outils que les sous-agents Claude, restreints au dossier RUN_DIR.
Clé : variable d'environnement OPENROUTER_API_KEY (jamais écrite sur disque ici).
Journal : RUN_DIR/or_log.jsonl (une ligne par requête : temps, usage, coût), RUN_DIR/or_resume.json."""
import base64, json, os, shlex, subprocess, sys, time, urllib.request, urllib.error

MODEL, RUN, PROMPT, CAP = sys.argv[1], os.path.abspath(sys.argv[2]), sys.argv[3], float(sys.argv[4])
KEY = os.environ["OPENROUTER_API_KEY"]
MAX_TURNS = 60
ALLOWED = {"bin/sculta", "bin/rendu", "bin/verifier_glb", "ls", "cat", "head", "tail", "grep", "wc"}

TOOLS = [
    {"type": "function", "function": {"name": "write_file", "description": "Écrit (remplace) un fichier texte dans le dossier de travail.",
     "parameters": {"type": "object", "properties": {"path": {"type": "string", "description": "chemin relatif au dossier de travail"}, "content": {"type": "string"}}, "required": ["path", "content"]}}},
    {"type": "function", "function": {"name": "read_file", "description": "Lit un fichier texte du dossier de travail.",
     "parameters": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}}},
    {"type": "function", "function": {"name": "run", "description": "Exécute une commande dans le dossier de travail. Programmes permis : bin/sculta, bin/rendu, bin/verifier_glb, ls, cat, head, tail, grep, wc. Pas de pipes ni de redirections.",
     "parameters": {"type": "object", "properties": {"command": {"type": "string"}}, "required": ["command"]}}},
    {"type": "function", "function": {"name": "view_image", "description": "Affiche une image (png/jpg) du dossier de travail pour que tu la regardes.",
     "parameters": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}}},
]

def inside(p):
    a = os.path.abspath(os.path.join(RUN, p))
    if not (a == RUN or a.startswith(RUN + os.sep)): raise ValueError("chemin hors du dossier de travail")
    return a

def tool(name, args):
    if name == "write_file":
        p = inside(args["path"]); os.makedirs(os.path.dirname(p), exist_ok=True)
        open(p, "w").write(args["content"]); return f"écrit {args['path']} ({len(args['content'])} car.)", None
    if name == "read_file":
        return open(inside(args["path"])).read()[:20000], None
    if name == "run":
        argv = shlex.split(args["command"].replace(RUN + "/", ""))
        if not argv or argv[0] not in ALLOWED: return "ERR: programme non permis", None
        for a in argv[1:]:
            if a.startswith("/") or ".." in a: inside(a)
        r = subprocess.run([os.path.join(RUN, argv[0]) if argv[0].startswith("bin/") else argv[0]] + argv[1:], cwd=RUN, capture_output=True, text=True, timeout=300)
        out = (r.stdout + r.stderr)[-6000:]
        return f"[rc={r.returncode}]\n{out}", None
    if name == "view_image":
        p = inside(args["path"]); ext = "png" if p.endswith(".png") else "jpeg"
        return "image jointe ci-dessous", f"data:image/{ext};base64," + base64.b64encode(open(p, "rb").read()).decode()
    return "ERR: outil inconnu", None

def call(messages):
    body = json.dumps({"model": MODEL, "messages": messages, "tools": TOOLS, "usage": {"include": True}, "max_tokens": 32000, **({"reasoning": {"effort": os.environ["OR_EFFORT"]}} if os.environ.get("OR_EFFORT") else {})}).encode()
    for attempt in range(9):
        try:
            req = urllib.request.Request("https://openrouter.ai/api/v1/chat/completions", body,
                                         {"Authorization": f"Bearer {KEY}", "Content-Type": "application/json"})
            return json.load(urllib.request.urlopen(req, timeout=600))
        except urllib.error.HTTPError as e:
            err = e.read().decode()[:500]
            if e.code in (429, 500, 502, 503) and attempt < 8: time.sleep(15 * (attempt + 1)); continue
            return {"error": f"HTTP {e.code}: {err}"}
        except Exception as e:
            if attempt < 8: time.sleep(10); continue
            return {"error": str(e)}

def main():
    log = open(os.path.join(RUN, "or_log.jsonl"), "a")
    messages = [{"role": "user", "content": open(PROMPT).read()}]
    t0 = time.time(); cost = 0.0; tot = dict(prompt=0, completion=0, cached=0, reasoning=0); t_api = 0.0; t_tool = 0.0
    stop = "fini"; final = ""; n = 0; nudges = 0
    for n in range(1, MAX_TURNS + 1):
        if cost >= CAP: stop = f"plafond {CAP} $ atteint"; break
        ta = time.time(); r = call(messages); dt = time.time() - ta; t_api += dt
        if "error" in r or not r.get("choices"):
            stop = "erreur API: " + str(r.get("error", r))[:300]; log.write(json.dumps({"n": n, "err": stop}) + "\n"); break
        u = r.get("usage", {}) or {}
        c = float(u.get("cost") or 0); cost += c
        tot["prompt"] += u.get("prompt_tokens", 0); tot["completion"] += u.get("completion_tokens", 0)
        tot["cached"] += (u.get("prompt_tokens_details") or {}).get("cached_tokens", 0) or 0
        tot["reasoning"] += (u.get("completion_tokens_details") or {}).get("reasoning_tokens", 0) or 0
        msg = r["choices"][0]["message"]
        log.write(json.dumps({"n": n, "dt": round(dt, 2), "usage": u, "provider": r.get("provider"), "cost_cum": round(cost, 5)}) + "\n"); log.flush()
        am = {"role": "assistant", "content": msg.get("content") or ""}
        if msg.get("tool_calls"): am["tool_calls"] = msg["tool_calls"]
        if msg.get("reasoning_details"): am["reasoning_details"] = msg["reasoning_details"]
        messages.append(am)
        calls = msg.get("tool_calls") or []
        if not calls:
            if not (msg.get("content") or "").strip() and nudges < 3:
                nudges += 1; messages.append({"role": "user", "content": "Ta réponse était vide (limite de longueur atteinte en réfléchissant). Continue la tâche en appelant les outils, en réfléchissant plus brièvement."}); continue
            final = msg.get("content") or ""; break
        imgs = []
        for tc in calls:
            tt = time.time()
            try: args = json.loads(tc["function"].get("arguments") or "{}"); out, img = tool(tc["function"]["name"], args)
            except Exception as e: out, img = f"ERR: {e}", None
            t_tool += time.time() - tt
            messages.append({"role": "tool", "tool_call_id": tc["id"], "content": out})
            if img: imgs.append(img)
        if imgs:
            messages.append({"role": "user", "content": [{"type": "text", "text": "Image(s) demandée(s) :"}] + [{"type": "image_url", "image_url": {"url": u}} for u in imgs]})
    else:
        stop = f"limite de {MAX_TURNS} requêtes"
    res = dict(model=MODEL, arret=stop, requetes=n, duree_s=round(time.time() - t0, 1), api_s=round(t_api, 1), outils_s=round(t_tool, 1),
               tokens=tot, cout_usd=round(cost, 5), reponse=final[:2000])
    json.dump(res, open(os.path.join(RUN, "or_resume.json"), "w"), ensure_ascii=False, indent=1)
    print(json.dumps(res, ensure_ascii=False))

main()

#!/usr/bin/env python3
"""juge3.py SORTIE.jsonl ID:VUE1,VUE2+DETAIL [...] : juge v3 = juge v2 + un gros plan (outils/vue_detail.py) montré avec chaque vue. Juge v2 : deux notations indépendantes (une par vue, température 0.7), moyenne et écart. Note chaque rendu avec un juge vision peu coûteux (OpenRouter).
L'ID renvoie à objets.tsv (description, référence éventuelle). 2 notes par image, moyenne. Clé : OPENROUTER_API_KEY."""
import base64, json, os, re, sys, urllib.request

B = os.environ.get('BENCH_DIR', os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
JUGE = os.environ.get('JUGE', 'tencent/hy4-flash')
OBJ = {}
for l in open(B + '/objets.tsv'):
    if l.strip():
        oid, mode, cat, desc, ref = (l.rstrip('\n').split('\t') + [''])[:5]
        OBJ[oid] = dict(mode=mode, cat=cat, desc=desc, ref=ref)

def img(p):
    ext = 'png' if p.endswith('.png') else 'jpeg'
    return {"type": "image_url", "image_url": {"url": f"data:image/{ext};base64," + base64.b64encode(open(p, 'rb').read()).decode()}}

GRILLE = """Tu es un juge strict de modèles 3D. Note le RENDU d'un modèle 3D fait par une IA.
Barème de fidélité (0-10) : 10 = on reconnaît exactement cet objet précis, silhouette et proportions justes, tous les éléments demandés présents ; 7 = clairement le bon objet, quelques proportions ou détails faux ; 5 = le bon type d'objet mais forme générique ou éléments importants manquants ; 3 = vaguement apparenté ; 0 = rien à voir.
Barème de qualité (0-10) : finition visuelle indépendamment de la fidélité (matières crédibles, formes propres, pas d'artefacts, pièces qui ne flottent pas). Une scène simpliste en primitives brutes ne dépasse pas 5.
Réponds UNIQUEMENT par un objet JSON : {"fidelite": n, "qualite": n, "defauts": "une phrase"}"""

def juger(oid, render, detail=None):
    o = OBJ[oid]
    content = [{"type": "text", "text": GRILLE + "\n\nSujet demandé : " + o['desc']}]
    if o['ref']:
        content += [{"type": "text", "text": "Image de référence (l'objet à reproduire) :"}, img(f"{B}/refs/{o['ref']}")]
    content += [{"type": "text", "text": "Rendu à noter :"}, img(render)]
    if detail:
        content += [{"type": "text", "text": "Gros plan du même modèle sur sa zone la plus détaillée (texte, petites pièces) : tiens-en compte dans les deux notes."}, img(detail)]
    body = json.dumps({"model": JUGE, "messages": [{"role": "user", "content": content}], "usage": {"include": True},
                       "temperature": 0.7, "max_tokens": 4000}).encode()
    req = urllib.request.Request("https://openrouter.ai/api/v1/chat/completions", body,
                                 {"Authorization": "Bearer " + os.environ["OPENROUTER_API_KEY"], "Content-Type": "application/json"})
    r = json.load(urllib.request.urlopen(req, timeout=300))
    txt = r["choices"][0]["message"].get("content") or ""
    m = re.search(r'\{.*\}', txt, re.S)
    j = json.loads(m.group(0)) if m else {}
    return j, float((r.get("usage") or {}).get("cost") or 0)

out = open(sys.argv[1], 'a')
for arg in sys.argv[2:]:
    oid, paths = arg.split(':', 1)
    paths, _, detail = paths.partition('+')
    path = paths + ('+' + detail if detail else '')
    notes = []; cost = 0
    for p in paths.split(','):
        try:
            j, c = juger(oid, p, detail or None); cost += c
            if 'fidelite' in j: notes.append(j)
        except Exception as e:
            print('ERR', oid, e, file=sys.stderr)
    if notes:
        res = dict(id=oid, image=path, juge=JUGE, fidelite=sum(float(n['fidelite']) for n in notes) / len(notes),
                   qualite=sum(float(n['qualite']) for n in notes) / len(notes), defauts=notes[0].get('defauts', ''), n=len(notes), ecart_f=abs(float(notes[0]['fidelite'])-float(notes[-1]['fidelite'])), ecart_q=abs(float(notes[0]['qualite'])-float(notes[-1]['qualite'])), cout=round(cost, 5))
    else:
        res = dict(id=oid, image=path, juge=JUGE, erreur=True, cout=round(cost, 5))
    out.write(json.dumps(res, ensure_ascii=False) + '\n'); out.flush(); print(json.dumps(res, ensure_ascii=False))

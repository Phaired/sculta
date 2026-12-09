#!/usr/bin/env python3
"""vue_detail.py IN.glb OUT.png [az el] : gros plan cadré automatiquement pour le juge.
Rend la scène en 1800x1800 (128 spp, même cadrage que `rendu`), puis garde le carré de 600 px
(1/3 de la diagonale) le plus riche en petits détails : la plus forte densité de contours fins
(texte, rivets, petites pièces), le fond uni ne comptant pas. Écrit OUT.png (600x600)."""
import os, subprocess, sys
from PIL import Image, ImageFilter
J = os.environ.get('JOLTEON', 'jolteon')
glb, out = sys.argv[1], sys.argv[2]
az, el = (sys.argv[3], sys.argv[4]) if len(sys.argv) > 4 else ('35', '20')
big = out.rsplit('.', 1)[0] + '_1800.png'
r = subprocess.run([J, 'render', glb, '--mode', 'pt', '--backend', 'cpu', '--spp', '128', '--res', '1800x1800',
                    '--env', 'studio_soft', '--az', az, '--el', el, '--no-strict', '--out', big], capture_output=True)
if r.returncode:
    sys.exit('ERR: rendu jolteon')
im = Image.open(big).convert('L')
# fine detail = edges of a 2 px blur minus edges of an 8 px blur: small features, not big silhouettes
fine = Image.eval(im.filter(ImageFilter.GaussianBlur(1)).filter(ImageFilter.FIND_EDGES), lambda v: v)
coarse = im.filter(ImageFilter.GaussianBlur(6)).filter(ImageFilter.FIND_EDGES)
s = 30  # score grid: one cell per 30 px
W = 1800 // s
fd, cd = fine.resize((W, W), Image.BOX), coarse.resize((W, W), Image.BOX)
f, c = fd.load(), cd.load()
cell = [[max(0, f[x, y] - 2 * c[x, y]) for x in range(W)] for y in range(W)]
win = 600 // s
best, at = -1, (600, 600)
for y in range(0, W - win + 1):
    for x in range(0, W - win + 1):
        v = sum(sum(row[x:x + win]) for row in cell[y:y + win])
        if v > best:
            best, at = v, (x * s, y * s)
Image.open(big).convert('RGB').crop((at[0], at[1], at[0] + 600, at[1] + 600)).save(out)
print(f'détail : {out} (zone {at[0]},{at[1]} +600 px, score {best})')

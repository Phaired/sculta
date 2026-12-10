# Kit « Saint-Gobelet » : décors low-poly, petite ville française années 70-80

## Le style en une phrase
Formes simples et franches (boîtes, biseaux légers, peu de faces), mais des **surfaces riches** : motifs nets (papier peint, carrelage, parquet, tuiles, pavés), usure et salissure discrètes, affiches et enseignes peintes, ombres de contact. La profondeur vient des couches (sol / plinthe / mur / décal / objet), pas du nombre de polygones.

## Palette (sRGB)
- Façades pastel : ocre #d79a4b, rose saumon #d98c7a, jaune paille #e3c48f, vert d'eau #9fc3b0, blanc cassé #e8dcc0
- Toits et briques : terracotta #b5532f, brun #6b3a24
- Volets, portes, enseignes : vert bouteille #2f5a3a, bordeaux #6e1a1f, rouge #8a1d22, bleu canard #0d6b78
- Accents : moutarde #c9a227, crème #f1d27a, noir doux #1e1c1a
- Sols : parquet #a8643a, carrelage #d8cfc0/#b4a48e, pavé #b9b2a6, bitume #4a4846, gazon #7fa75a
Pas de couleur saturée pure (#ff0000, #00ff00) : toujours un peu cassée.

## Textures du kit (déjà dans ton dossier)
**Motifs qui se répètent** (en-tête `tile` : à poser avec `tile=` en mètres et `origin=(0,0,0)` pour que les motifs se raccordent d'une pièce à l'autre) :
| fichier | tile conseillé | params |
|---|---|---|
| papier_losanges.ftex | 0.5 | fond, motif |
| papier_rayures.ftex | 0.5 | fond, motif |
| carrelage.ftex | 0.6 (carreaux 30 cm) | c1, c2, joint |
| parquet.ftex | 1 | tint |
| tuiles.ftex | 1 (toit) | tint |
| crepi.ftex | 2 (façade) | tint |
| paves_rue.ftex | 1 (pavés anciens de ruelle, place) | tint |
| paves.ftex | 2 (trottoir, dalles 50 cm) | tint |
| bitume.ftex | 2 (rue) | tint |
| gazon.ftex | 2 | tint |
| store.ftex | 1, `along="x"` | c1, c2 |
| faience.ftex | 0.6 (carreaux 15 cm, mur de cuisine/bar) | tint, joint |
| beton.ftex | 2 (garage, cour, trottoir brut) | tint |
| tole.ftex | 1, `along="x"` (hangar, garage, palissade) | tint, rouille |
| lino.ftex | 0.6 (damier cuisine/bar) | c1, c2 |
| feutre.ftex | 0.5 (table de jeu, billard) | tint |
| moquette.ftex | 1 (chambre, bureau) | tint, usure |
| pierre.ftex | 1 (église, mairie, soubassement, muret, pont) | tint, joint |
| brique.ftex | 1 (mur de briques) | tint, joint |
| tissu.ftex | 0.5 | tint, carreau (0 uni, 1 carreaux), c2 |

**Textures « maillage »** (sans `tile` dans l'en-tête ; elles lisent l'objet : arêtes, hauteur, facettes) :
- pneu.ftex : roues (cyl axis=y)
- bois_peint.ftex (meubles, volets, portes) : tint ; `vary=1` + t2, t3 → teinte au hasard par exemplaire
- metal_peint.ftex (voiture, lampadaire, grille) : tint
- feuillage.ftex (arbres, haies low-poly) : tint

**Images posées sur une face** (décals, `mat(..., tex=...)` sans tile, sur une boîte très fine) :
- affiche.ftex (fond, encre, accent, **motif**=0..3, **nom**="BAL") : affiche murale ; varie motif, nom et fond d'une affiche à l'autre (un mat par affiche) ; `nom=""` pour un motif sans texte (flanc de flipper, carrosserie)
- carte.ftex (mer, terre, encre, nom="FRANCE") : carte murale (silhouette de France, villes, fleuve) ; pour un autre tracé, `poly(c, v1, …)` dans une copie
- horloge.ftex (fond, encre, h, mn) : cadran à aiguilles, sur `cyl(r, 0.04, segs=24, axis=y)`
- verre.ftex (teinte) : **verre transparent** (vitrine dont on doit voir l'intérieur, vitrine de comptoir, porte vitrée) ; vitre.ftex reste pour les fenêtres sombres
- enseigne.ftex (fond, encre, **nom**="TABAC PRESSE", **ar** = largeur/hauteur du panneau, obligatoire sinon le texte est écrasé) : panneau peint avec filet
- etiquettes.ftex (fond, encre, bande, nom="VIN") : étiquette de bouteille, bocal, boîte, carton, paquet : **chaque petit objet de commerce ou de bar porte une étiquette** (mat par variante, noms différents)
- ardoise.ftex (fond, craie, nom="MENU", ar ; liste : lignes=1, l1=, l2=, l3= « BAGUETTE 1F »…) : tableau noir, ardoise de menu, panneau de gare peint (change fond)
- vitre.ftex : vitrine / carreau sombre avec reflet
- ombre.ftex (force) : **ombre de contact** transparente, à poser à plat sous chaque meuble, voiture, banc, arbre
- salete.ftex (force, haut=0|1) : **bande de salissure** transparente, bas de l'image = sol, à poser contre le bas d'un mur

## Règles de construction
0. **Aucune grande surface en couleur unie** : tout ce qui dépasse 0,5 m² (mur, sol, toit, meuble, voiture, store, tapis) prend une texture du kit. `mat(color=...)` est réservé aux petites pièces (poignées, pieds fins, ampoules). C'est le premier critère de qualité du jeu.
1. Échelle réelle en mètres, Z vers le haut. Pièce : plafond 2,6 m ; étage de façade 3 m ; porte 0,9 × 2,1 ; table 0,75 de haut.
2. **Couches** : chaque surface a son épaisseur et son décroché. Plinthe (3 cm devant le mur), appui de fenêtre (6 cm devant), encadrements, gouttière, bordure de trottoir (15 cm). Ce sont ces décrochés qui donnent la profondeur.
3. **Décals** (`rot()` tourne autour de l'origine du monde, pas de l'objet : tourne une boîte centrée en (0,0,0) puis `move()`) : boîte de 2 mm d'épaisseur avec **2 mm d'air** entre sa face arrière et la surface : mur dont la face avant est en y=Y, décal à `at=(x, Y - 0.003, z)` (faces en Y-0,004 et Y-0,002) ; sol en z=0 : `z0=0.002`. Une face du décal dans le plan de la surface laisse un rectangle gris granuleux, même si le décal est transparent. `| allow("floating")`. Vérifie avec `outils/decal_check.py objet.glb` (0 exigé).
4. **Ombres de contact obligatoires** : une `ombre.ftex` sous chaque objet posé (décal = 1,6 × son emprise, centré sous lui ; `rond=1` sous un objet rond ; force par défaut 0,9), à z0 = 0,002 au-dessus du sol. C'est ce qui « pose » les objets.
5. **Salissure** : `salete.ftex` en bas des murs (hauteur 0,4-0,6 m), sous les appuis de fenêtre (bande verticale étroite, `haut=1` : la salissure part du haut), dans les angles. Visible : garde la force par défaut (0,6) ; 0,4 seulement en intérieur très propre.
6. **Usure** : les meubles et volets en bois_peint (arêtes éclaircies automatiquement) ; le métal en metal_peint.
7. **Variation** : plusieurs objets semblables (chaises, voitures, volets) → soit un seul mat bois_peint/metal_peint avec `vary=1` (3 teintes au hasard), soit **un mat par teinte avec un nom différent** (`mat("volet_vert", tex="bois_peint.ftex", tint="#2f5a3a")`, `mat("volet_bleu", ...)`) : les textures maillage refusent une liste `tint=[...]`. Les textures `tile` acceptent la liste. Jamais trois objets identiques côte à côte.
8b. Noms de params réservés dans mat() : r, m, a, faces, tag (n'en crée pas dans tes .ftex).
8. Les surfaces à motif répété restent **nettes** : ne mets pas de salissure dans le .ftex du mur, ajoute un décal par-dessus.
9. Low-poly : cylindres à 8-12 segments (roues octogonales, lampadaires), `bevel(all, 0.01)` sur les meubles, pas de sphères lisses. Biseaute **chaque boîte avant l'union** (`union([box(...) | bevel(all, 0.01), box(...) | bevel(all, 0.01)])`) : un bevel posé après l'union de boîtes qui se chevauchent rétrécit le biseau et peut retourner quelques triangles.
10. Sols extérieurs : casse la régularité des pavés avec 2-3 décals de salete posés à plat (taches) et une bordure de trottoir d'une autre teinte.
11. Lisibilité : de la vue principale, chaque élément important doit se détacher par sa couleur ou son ombre. Les murs ouverts d'une pièce (côté caméra) sont absents.

## Lisibilité
- Aucun nom de marque réelle (pub, enseigne, étiquette) : des noms génériques ou inventés (APÉRITIF, CAFÉ DU COMMERCE, PRIMEURS DUPONT).
- Tout objet nommé dans la consigne doit se lire depuis la vue principale : au premier plan ou en bord d'étal, et 1,3 à 1,5 fois sa taille réelle si besoin (balance, tourne-disque, horloge). Un élément de 10 cm sur une scène de 10 m est invisible.
- Bande blanche de quai, marquage au sol : au moins 15 cm de large, couleur franche.
- Scène compacte : le rendu cadre toute la scène, donc un sol trop grand rapetisse tout. Sol = emprise des objets + 1 m de marge, pas plus ; regroupe les objets (un îlot dense vaut mieux qu'un terrain vide).
- Une liste nue `p = [box(...) for i in ...]` n'est PAS exportée (perdue sans avertissement) : écris toujours `p = union([...])`.
- Commentaires : `#` seulement (`//` est refusé). Division entière : `floor(a/b)`.
- `z0=` s'ajoute au z de `at=` : quand tu donnes `z0`, mets `at=(x, y, 0)`.
- `text()` rend les accents (É, È, Ç) : écris CINÉMA, ÉTÉ, CAFÉ correctement.
- Compréhension de liste : pas de dépliage `for a, b in [...]` ; itère sur une liste de tuples `for p in [...]` et utilise `p[0]`, `p[1]`.
- Pièce en coupe : la caméra du jeu regarde depuis le côté ouvert (−y) et la droite, entre az 0 et az 45 (vues du juge : az 35 el 20 et az 5 el 40). Deux murs pleins : le fond (+y) et le côté gauche (−x), qui ne masquent rien depuis ces vues. Avant et droite ouverts (ou muret de 0,9 m). Aucun mur, poutre ou bardage au premier plan.
- Petits accessoires (réchaud, bidon, cendrier, outil) : 1,5× la taille réelle, groupés par 3 ou plus, posés sur un support visible. Un objet isolé de moins de 25 cm disparaît.
- Eau : `eau.ftex` (tint, rides et reflets, rough 0,08) ; `ecume.ftex` en décal au bord ; sable : `sable.ftex`.
- Mur de garage, parking, cave, chantier : `parpaing.ftex` (blocs béton 50×20).
- Décals d'ombre ou de lumière qui se chevauchent : une pièce par décal (jamais dans un même `at=[...]` ni une même union), sinon ils fusionnent et l'image s'étire.
- Lumière au sol sous une lampe ou un néon : décal `lumiere.ftex` (force 0,3 ; `teinte=` pour une lueur colorée : orange devant un four, bleue sous un écran, rose sous un néon), le pendant clair de `ombre.ftex`.
- Sol de hall, d'école, de mairie : `granito.ftex` (terrazzo à éclats ; params tint, eclat1..3).
- Rayonnage plein de livres : `livres.ftex` sur le fond de chaque étagère (dos colorés), au lieu de centaines de boîtes.
- Rayures radiales (parasol, manège, ombrelle) : `radial(N)` de panneaux triangulaires minces avec `tint=[c1, c2]` par copie, au lieu d'une texture rayée sur un cône.
- Texte sur une face du dessus (marquage au sol, plaque posée à plat) : il se lit à l'endroit pour quelqu'un placé côté −y qui regarde vers +y (haut des lettres vers +y). Texte sur une face verticale : il se lit à l'endroit depuis l'extérieur de la face (vérifié au rendu le 10/12).
- Étiquette sur un objet rond : bande `cyl` un peu plus large que l'objet, étiquette `etiquettes.ftex` avec un texte court (3-5 lettres) ; pour un texte long, décal plat devant l'objet.
- Pièce en coupe : **pas de plafond, de poutre ni de solive** (ils cachent les murs du fond depuis la vue en plongée) ; les lampes et néons pendent d'un fil fin ou se fixent au mur.
- Poteaux et pieds : au moins 8 cm de côté.

## Organisation du script
- Ensemble réutilisable (étal, banc, voiture, lampadaire) : une fonction `def etal(x=0, y=0, c1="#8a1d22") = union([...])` dont chaque pièce ajoute `x`, `y`, puis `a = etal(2, 0) | mat(...)`, `b = etal(5, 0, "#2f5a3a") | mat(...)`. On ne recopie pas les lignes, et on n'a pas besoin de « déplacer un groupe ».
- Pièces intermédiaires : nom qui commence par `_` (`_cadre = ...`) : elles ne sont pas exportées.
- Copies identiques tournées : `inst(proto, at=[...], rot=[...])`.
- Noms réservés : n'appelle aucune pièce ni fonction `flat`, `smooth`, `box`, `cyl`, `mat`… (mots du langage).
- Un mat à paramètres = un nom unique : deux `mat("livre", tint=...)` différents partagent la première définition ; nomme-les `livre1`, `livre2`…
- Lettres en relief (néon, enseigne découpée) : `text3d("MOT", height=0.3, depth=0.03) | rot(90,0,0) | move(x, y_mur - 0.03, z)` les dresse face à la caméra (−y), lisibles ; vérifié au rendu sur deux décors. Construites à plat à l'origine : faire `rot` avant `move`.
- `scale()` agit aussi autour de l'origine du monde : même méthode que `rot()` (construire centré, `scale`, puis `move`).
- `rot()` tourne autour de l'origine du monde : construis l'objet centré en (0,0,0), assemble ses pièces (déjà matérialisées) en `_obj = union([...])` puis `del("piece")` pour chacune, et pose chaque copie : `obj1 = _obj | rot(0,0,a) | move(x,y,0)`. L'union garde le matériau de chaque pièce.

## Recettes
**Pièce intérieure** : sol (parquet/carrelage, tile + origin) ; 2 murs du fond (papier peint, tile 0,5) ; plinthes ; bande de salete en bas des murs ; fenêtre (cadre bois_peint + vitre) ; meubles en boîtes biseautées ; tapis (boîte 1 cm, tissu) ; affiche / cadre ; lampe ; une ombre sous chaque meuble.
**Façade de rue** : trottoir (paves, bordure 15 cm) + chaussée (bitume) ; mur (crepi, tile 2) avec soubassement plus sombre (boîte 0,5 m, 2 cm devant) ; fenêtres : vitre + volets bois_peint ouverts de part et d'autre + appui ; toit (tuiles, faces="top", débord 30 cm) + gouttière ; salete sous chaque appui et en pied de mur.
**Boutique** : vitrine (vitre) avec encadrement bordeaux ou vert ; enseigne (enseigne.ftex, ar) au-dessus ; store rayé incliné de 15-20° (store.ftex, along="x") ; porte vitrée ; quelques objets en vitrine ; ombre sous le store sur le trottoir.
**Terrasse de café** : trottoir pavé ; tables rondes (cyl 10 seg) et chaises bois_peint vary=1 ; parasol ou store ; ardoise ; une ombre sous chaque table.
**Parc / nature** : gazon ; allée (paves ou gravier) ; arbres = copie `recette_arbre.sculta` (tronc conique, branches, 4 masses facettées `sphere(r, segs=8, rings=5) | flat()`, feuillage.ftex) ; jamais d'arbre en cubes ; banc bois_peint + pieds metal_peint ; lampadaire metal_peint ; haie (boîtes feuillage) ; ombre sous chaque arbre et banc.
**Voiture années 70** : copie `recette_voiture.sculta` (berline 4 m testée : caisse et habitacle en `loft` de sections en plan à coins arrondis, passages de roue découpés ; à copier telle quelle, vitres, roues `cyl(..., axis=y)` + pneu.ftex, jantes et pare-chocs chromés, phares, feux, calandre). Elle est construite centrée en (0,0,0) : pour la placer, ajoute `| move(x, y, 0)` à **chaque** ligne (ou `| rot(0,0,a)` avant le move pour l'orienter), change `tint`. Jamais une voiture en boîtes empilées. Ombre dessous (5 × 2,3 m).
**Intérieur de bar / tripot** : sol lino ou carrelage ; bas des murs en faïence ou lambris (boîtes bois_peint), haut en papier peint ; comptoir en bois_peint avec dessus métal ; étagères de bouteilles (cyl 8 seg, couleurs variées) ; tables de jeu (feutre) ; lumière : suspensions avec abat-jour (cyl ouvert) et ampoule émissive légère ; affiches, horloge, miroir (boîte vitre).
**Atelier / garage** : sol beton ; murs crépi ou tôle ; établi bois_peint, outils sur panneau, bidons (cyl metal_peint), pneus (cyl 12 seg noirs), voiture sur cales ; taches d'huile = décals ombre/salete à plat.
**Ruelle / rue étroite** : n'élève qu'**une** façade complète (celle du fond ou d'un côté) ; l'autre côté est coupé à hauteur de rez-de-chaussée (ou absent) pour que la vue principale voie la ruelle, comme une pièce en coupe.
**Gare** : quai = boîte béton 0,9 m de haut avec bande blanche peinte (boîte fine) au bord ; voie en contrebas : ballast (beton.ftex tint gris-brun), traverses bois_peint brun espacées de 0,6 m, rails = 2 boîtes fines metal_peint gris ; bâtiment en briques (brique.ftex, tile 1) avec marquise (tôle) sur poteaux ; panneau du nom (ardoise.ftex fond bleu, nom=) ; horloge (cyl + décal).
**Salle de classe / bureau** : tableau = ardoise.ftex sur un cadre bois ; pupitres en rangées (bois_peint vary=1) ; cartes et affiches = décals affiche.ftex ; estrade = boîte 20 cm parquet.
**Marché** : étal = tréteaux + plateau bois_peint, bâche inclinée store.ftex (c1, c2 différents par étal) ; marchandises = petits cylindres/boîtes colorés groupés dans des cagettes (bois_peint) ; ardoises de prix (ardoise.ftex nom="2F50").
**Profondeur sans saleté** : décrochés (plinthe, cimaise, encadrements, corniche), objets du quotidien posés partout (3-5 par meuble), décals (affiches, panneaux, étiquettes, horloges), contrastes de teinte entre couches, et **la lumière** : lampes, néons, fenêtres éclairées = mat avec color sombre (#301000) + emissive ≤ 1, une ombre de contact sous chaque objet.
**Objets ronds** (bouteille, verre, vase, lavabo, cuvette, abat-jour, pot, cendrier, jeton, pompe, pied de table) : jamais un simple cylindre ; un demi-profil `revolve([(r,z)…], segs=20, smooth=true)` (lisse ; round= seulement pour arrondir un angle précis), voir `recette_formes.sculta` (bouteille + étiquette, verre à pied, lavabo sur colonne, WC, cendrier). Objets mous ou bombés (réservoir, fauteuil, carrosserie) : `box | bevel(all, 0.03, segs=2) | bulge(0.01..0.03)`.
**Néon / lampe allumée** : tube ou plaque `mat("neon", color="#fff6e0", emissive=(1,0.97,0.9), emissive_strength=3)` ; l'abat-jour reste mat, l'ampoule dessous émissive.
**Miroir** : `mat("miroir", color="#d8dde0", metallic=1, roughness=0.05)` (reflète la pièce ; pas de vitre.ftex, trop sombre) dans un cadre bois ou métal.
**Fauteuil club / canapé** : boîtes (assise, dossier, accoudoirs) qui se recouvrent → `union([...])` → `bevel(all, 0.03, segs=2)` → `bulge(0.03)` une seule fois sur l'ensemble (bulge avant l'union échoue). `revolve` : `smooth=true` OU `round=`, pas les deux.
**Vélo** : copie `recette_velo.sculta` (centré à l'origine, à pencher puis déplacer).
**Lampadaire** : mât cyl 8 seg metal_peint vert bouteille, bras, lanterne (boîte + vitre émissive légère : mat avec color sombre, emissive ≤ 1).

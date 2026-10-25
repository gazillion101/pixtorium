# French glossary (fr)

Address: imperatives for actions (Cliquez, Choisissez, Faites glisser), "vous"/"votre" where a possessive is needed. Sentence case. U+00A0 (non-breaking space) before ":", "?" and "!" inside sentences; "…" attached to the word, no space before.

| English | French | Note |
|---|---|---|
| layer | calque | Adobe |
| group (layer group) | groupe | Adobe |
| mask (layer mask) | masque de fusion | Adobe uses "masque de fusion" for layer mask; "masque" alone where short |
| clipping mask | masque d'écrêtage | Adobe |
| selection | sélection | Adobe |
| brush | pinceau | Adobe |
| eraser | gomme | Adobe |
| adjustment layer | calque de réglage | Adobe |
| adjustment | réglage | Adobe |
| filter | filtre | Adobe |
| effect | effet | |
| operation | opération | |
| preview | aperçu | Adobe |
| History | Historique | Adobe |
| undo / redo | annuler / rétablir | |
| canvas | zone de travail | |
| picture / image | image | "picture" and "image" both: image |
| crop | recadrer | Adobe |
| resize | redimensionner | |
| rotate | pivoter / rotation | |
| flip | retourner | Adobe (Retourner horizontalement) |
| blend mode | mode de fusion | Adobe |
| opacity | opacité | Adobe |
| lock | verrouiller | Adobe |
| gradient | dégradé | Adobe |
| fill | remplir / remplissage | Adobe |
| stroke | contour | Adobe |
| frame (picture frame) | cadre | |
| look (preset look) | ambiance | named presets keep evocative names |
| gallery | galerie | |
| assistant | assistant | |
| agent (AI agent) | agent | |
| model (AI model) | modèle | |
| prompt | requête | |
| macro | macro | |
| guide | repère | Adobe |
| ruler | règle | Adobe |
| grid | grille | Adobe |
| zoom | zoom | |
| tab | onglet | |
| panel | panneau | Adobe |
| toolbox | boîte à outils | Adobe: "Outils" |
| Apply | Appliquer | |
| Cancel | Annuler | |
| Undo / Redo | Annuler / Rétablir | |
| Save / Open | Enregistrer / Ouvrir | Adobe |
| merge down | fusionner avec le calque inférieur | |
| flatten | aplatir | Adobe |
| sharpen / blur / noise | netteté (accentuer) / flou / bruit | Adobe |
| highlights / shadows / midtones | tons clairs / tons foncés / tons moyens | Adobe |
| hue / saturation / brightness | teinte / saturation / luminosité | Adobe |
| levels / curves | niveaux / courbes | Adobe |
| Scatter (op) / Spread (param) | Dispersion / Étalement | different concepts |
| Distort (menu, op) / Warp / Liquify | Distorsion / Gauchissement / Fluidité | Fluidité is Adobe's term |
| Fuzziness (Color Range) | Tolérance de couleur | "Tolérance" alone = magic wand tolerance |
| Jitter | Instabilité | Adobe (brush dynamics) |
| Blend (op / amount) | Fusion | same root as "mode de fusion" |
| Sharp / Soft / Softer / Softest (edge) | Net / Doux / Plus doux / Très doux | |
| Dodge / Burn | Densité − / Densité + | Adobe tool names |
| Invert (image op) / Invert (mask) | Négatif / Inverser | Adobe |
| Color lookup (op) | Recherche de couleurs | Adobe; a loaded .cube file is a "table de correspondance de couleurs" |
| Gradient map | Courbe de transfert de dégradé | Adobe |
| Match colors | Associer les couleurs | not verified against Adobe |
| Seed | Valeur initiale | |
| Involve | Pixels touchés | |
| Mat (frame) | Passe-partout | |
| Stamp / Picture hose | Tampon / Tuyau d'images | Adobe: Tuyau d'images |

Notes for the reviewer
- Address: imperatives (Cliquez, Faites glisser) and "vous"/"votre"; the example prompts for the assistant are also vous-form (« réchauffez l'image »).
- Apostrophes are typographic (U+2019); U+00A0 before : ; ? ! » and after «. Applied mechanically by the batch tooling, so any new strings need the same.
- Text that names another parameter (e.g. "Écart", "Rayon", "Seuil" inside operation descriptions) repeats the French label capitalised as in the UI; keep them in step when renaming a label.
- Identifiers shown to agents (key_tolerance, edge_preserving_contrast, bark_1 … winter, `angle`) stay in English as in the source.
- Texture names (Bonedry, Bondery, Mohave, Rainform, Clash, Scotch, Mirage) and Photoshop-like names are kept as proper names; "Bondery" and "Ceramc" are as spelled in the English source (probable typos; "Ceramc" was translated as Céramique).

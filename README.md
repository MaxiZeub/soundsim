# soundsim

Logiciel auto-hébergé de simulation de caissons et de sound system, écrit en Rust, avec une interface web.

> Tous les résultats sont **simulés**. Il faut les valider par une mesure (UMIK-1 + REW).

## Ce que fait la V1 (0.1.0)

| Domaine | Méthode | Précision attendue |
|---|---|---|
| Caisson seul : clos, bass-reflex, passe-bande 4, pavillon avant, tapped horn (type Hornresp) | Thiele-Small + matrices de transfert (onde plane, Webster) | ±1–2 dB vs Hornresp (validé sur le 12" V3 : 105,6 dB / 2,83 V, identique au modèle Python) |
| Filtres processeur (DCX2496) | LR 12/24/48, Butterworth, Bessel, PEQ, plateaux, gain, délai, polarité | exact |
| Système : sommation des voies, interférences, alignement | somme complexe des sources (réponse × filtres × propagation) | dépend des modèles de caissons |
| Propagation 3D basses fréquences : modes de salle, interférences, diffraction par les caissons et obstacles | **FDTD 3D** (équation des ondes, schéma SLF 7 points, parois à impédance de Kowalczyk–van Walstijn, couches absorbantes pour le plein air) | validé : champ libre ±1 dB, premier mode de salle à ±1,5 Hz, plein air ±1,5 dB à 25 m |
| Propagation hautes fréquences | sources images (salle parallélépipédique) ou sol seul (plein air), directivité piston, absorption de l'air ISO 9613-1 | indicative (pas de diffusion ni de directivité mesurée) |
| Bibliothèque HP | saisie, **import de datasheet PDF** (extraction automatique des T/S à vérifier), courbes .frd/.zma/REW | dépend de la fiche |
| Géométrie | blocs ou **STL** (voxelisés) pour les caissons et obstacles | à la taille de la grille (≈ λ/10 à fmax) |

La FDTD tourne sous `fmax` (250–400 Hz selon la taille du lieu) ; au-dessus, la méthode des sources images prend le relais (fondu entre 0,6 et 0,85 × fmax). Les résultats 3D sont stockés par source : changer un filtre, un gain ou un délai ne nécessite pas de relancer le calcul, seule la géométrie le fait.

## Prévu ensuite

- Directivité réelle des caissons à partir des STEP : maillage Gmsh + BEM (Bempp-cl) dans un conteneur annexe.
- Absorption des parois par bande d'octave, salles non parallélépipédiques (STL de la salle).
- FDTD sur GPU (Vulkan / wgpu, Tesla P4) et découpage NUMA.
- Export des presets DCX, import des mesures REW pour comparer simulé / mesuré.

## Lancer en local

```bash
cargo run --release -p soundsim-server   # http://localhost:8080
cargo test --release --workspace
```

Variables : `SOUNDSIM_DATA` (données, défaut `./data`), `SOUNDSIM_WEB` (défaut `./web`), `SOUNDSIM_ADDR` (défaut `0.0.0.0:8080`), `SOUNDSIM_THREADS` (threads de calcul, défaut tous).
L'import de PDF utilise `pdftotext` (paquet `poppler-utils`), déjà présent dans l'image Docker.

## Déploiement

Image : `ghcr.io/maxizeub/soundsim:<version>`, construite par GitHub Actions à chaque push sur `main` (étiquette = version de `crates/server/Cargo.toml`, plus `sha-…`). Changer de version = changer ce numéro.
Voir `docker-compose.yml`. Les données (projets, bibliothèque, résultats 3D) sont dans `/data` : les résultats 3D se recalculent, mais la bibliothèque et les projets doivent être sauvegardés.

## Architecture

```
crates/core    moteur de calcul (aucune dépendance web)
  acoustics    constantes, Bessel/Struve, rayonnement piston, absorption de l'air
  driver       paramètres Thiele-Small, déduction des paramètres manquants
  enclosure    caissons (clos, BR, passe-bande, pavillon avant)
  filter       filtres type processeur
  fdtd         solveur ondulatoire 3D
  ism, field   sources images et propagation analytique
  stl          lecture et voxelisation STL
  datasheet    extraction T/S depuis le texte d'une fiche
  curves       FRD/ZMA/REW, phase minimale
  system       projet, sources, cartes SPL, couplage FDTD/analytique
crates/server  API axum + tâches de calcul en arrière-plan
web/           interface (three.js, uPlot, sans build)
```

Licences des bibliothèques web incluses : three.js (MIT), uPlot (MIT).

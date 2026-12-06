# soundsim

Logiciel auto-hébergé de simulation de caissons et de sound system, écrit en Rust, avec une interface web.

> Tous les résultats sont **simulés**. Il faut les valider par une mesure (UMIK-1 + REW).

## Ce que fait la V1 (0.1.0)

| Domaine | Méthode | Précision attendue |
|---|---|---|
| Caisson seul : clos, bass-reflex, passe-bande 4, pavillon avant, tapped horn (type Hornresp) | Thiele-Small + matrices de transfert (onde plane, Webster) | ±1–2 dB vs Hornresp (validé sur le 12" V3 : 105,6 dB / 2,83 V, identique au modèle Python) |
| Processeur générique : sorties avec chaînes de filtres | LR 12/24/48, Butterworth, Bessel, PEQ, plateaux, passe-tout, gain, délai, polarité | exact |
| Système : sommation des voies, interférences, alignement | somme complexe des sources (réponse × filtres × propagation) | dépend des modèles de caissons |
| Propagation 3D basses fréquences : modes de salle, interférences, diffraction par les caissons et obstacles | **FDTD 3D** (équation des ondes, schéma SLF 7 points, parois à impédance de Kowalczyk–van Walstijn, couches absorbantes pour le plein air) | validé : champ libre ±1 dB, premier mode de salle à ±1,5 Hz, plein air ±1,5 dB à 25 m |
| Calcul 3D sur GPU | même schéma FDTD en WGSL (wgpu / Vulkan, f32) ; repli automatique sur le CPU ; `SOUNDSIM_GPU` = auto / off / force, `SOUNDSIM_GPU_MEM_MB` (défaut 5500) ; `GET /api/gpu` pour le diagnostic | identique au CPU (écart < 0,01 dB, `examples/gpu_check.rs`) |
| Propagation hautes fréquences | sources images (salle parallélépipédique) ou sol seul (plein air), directivité piston, absorption de l'air ISO 9613-1 | indicative (pas de diffusion ni de directivité mesurée) |
| Bibliothèque HP | saisie, **import de datasheet PDF 100 % local** (poppler, OCR tesseract pour les scans, aucune IA ni service en ligne), aperçu de la page avec les valeurs surlignées, courbes .frd/.zma/REW | dépend de la fiche |
| Musique sur la piste | morceau rejoué dans le navigateur à travers des biquads équivalents à chaque sortie ; la carte de chaque sortie est pondérée par son niveau instantané ; écoute par convolution avec la réponse impulsionnelle calculée au point choisi | indicative (somme énergétique des voies, pas de propagation instantanée) |
| Public | zones remplies (densité) ou personnes placées ; FDTD : un bloc absorbant par personne ; analytique : atténuation du son rasant sous la hauteur des têtes et sol de salle plus absorbant | estimée (ordres de grandeur de la littérature) |
| Import Hornresp | enregistrement .txt (sections S1…Sn, Con/Exp/Par, chambres Vrc/Vtc, HP) → pavillon avant ou tapped horn | géométrie exacte, chambre lumpée |
| Alignement des voies (Outils) | délai et polarité par sortie maximisant la sommation à ±¾ d'octave de chaque coupure, moyenne sur les points d'écoute | simulé, à confirmer en mesure |
| SPL max et limiteurs (Outils) | par caisson et par fréquence : minimum de Xmax, Pe et tension d'ampli ; marge et seuil (V, dBu si gain d'ampli saisi) par sortie | estimé (sinus, sans compression thermique) |
| Configurations de subs (Outils) | cardioïde, end-fire, arc électronique, ligne : positions, orientations, délais et polarités par caisson, annulable | exacte géométriquement |
| Comparaison A/B (Outils) | deux scénarios mémorisés avec le projet ; uniformité par bande (part de la piste à ±3 dB, écart-type, p5–p95, médiane) | simulé |
| Export processeur (Outils) | filtres, gains, délais, polarités, seuils : CSV, texte, JSON neutres, pour n'importe quel processeur | — |
| Mode chantier (Caissons) | fiche de fabrication et liste de débit (.md, .csv) : panneaux, pavillon déplié, contrôle des volumes, nombre de plaques, masse | cotes estimées, à vérifier sur plan |
| Géométrie | blocs ou **STL** (voxelisés) pour les caissons et obstacles | à la taille de la grille (≈ λ/10 à fmax) |

La FDTD tourne sous `fmax` (250–400 Hz selon la taille du lieu) ; au-dessus, la méthode des sources images prend le relais (fondu entre 0,6 et 0,85 × fmax). Les résultats 3D sont stockés par source : changer un filtre, un gain ou un délai ne nécessite pas de relancer le calcul, seule la géométrie le fait.

## Prévu ensuite

- Directivité réelle des caissons à partir des STEP : maillage Gmsh + BEM (Bempp-cl) dans un conteneur annexe.
- Absorption des parois par bande d'octave, salles non parallélépipédiques (STL de la salle).
- Découpage NUMA du calcul CPU.
- Import des mesures REW pour comparer simulé / mesuré.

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

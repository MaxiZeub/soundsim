//! Projet complet : bibliothèque HP, caissons, processeur (sorties), sources placées, environnement,
//! points d'écoute, cartes SPL. Combine propagation analytique (images) et FDTD (basses fréquences).
use crate::driver::Driver;
use crate::enclosure::{Speaker, SpeakerResponse};
use crate::fdtd::{Face, FdtdConfig, FdtdResult, Material, Obstacle, Scene};
use crate::field::{aim_vector, transfer, Atmos, Directive};
use crate::filter::{chain_eval, Filter};
use crate::freq::FreqGrid;
use crate::ism::{ground_images, images, Image, RoomBox};
use crate::C64;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f64::consts::PI;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cabinet {
    pub id: String,
    pub name: String,
    pub driver_id: String,
    pub speaker: Speaker,
    /// encombrement extérieur L × P × H (m), pour l'obstacle 3D si pas de STL
    pub size: [f64; 3],
    /// fichier STL (nom dans le dossier du projet), optionnel
    #[serde(default)]
    pub stl: Option<String>,
    #[serde(default)]
    pub notes: String,
    /// Réponse connue (mesure REW ou fiche) : dB SPL à 1 m dans l'axe pour 2,83 V, remplace le modèle TS.
    #[serde(default)]
    pub measured: Option<crate::curves::Curve>,
}

/// Sortie de processeur (voie) : chaîne de filtres commune à toutes les sources qui y sont branchées.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Output {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub delay_ms: f64,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub mute: bool,
    /// couleur d'affichage (#rrggbb), facultative
    #[serde(default)]
    pub color: String,
    /// gain de l'ampli de cette voie (dB), pour exprimer les seuils de limiteur en dBu
    #[serde(default)]
    pub amp_gain_db: Option<f64>,
}

impl Output {
    pub fn eval(&self, f: f64) -> C64 {
        if self.mute {
            return C64::new(0.0, 0.0);
        }
        let g = 10f64.powf(self.gain_db / 20.0) * if self.invert { -1.0 } else { 1.0 };
        chain_eval(&self.filters, f) * g * C64::from_polar(1.0, -2.0 * PI * f * self.delay_ms * 1e-3)
    }
    /// bande passante nominale d'après les passe-haut / passe-bas de la chaîne
    pub fn band(&self) -> (f64, f64) {
        let mut lo: f64 = 20.0;
        let mut hi: f64 = 20000.0;
        for fl in &self.filters {
            match fl {
                Filter::Highpass { fc, .. } => lo = lo.max(*fc),
                Filter::Lowpass { fc, .. } => hi = hi.min(*fc),
                _ => {}
            }
        }
        (lo, hi.max(lo * 1.01))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub cabinet_id: String,
    /// centre de la face avant (bouche), m
    pub position: [f64; 3],
    #[serde(default)]
    pub azimuth_deg: f64,
    #[serde(default)]
    pub elevation_deg: f64,
    /// tension aux bornes pour 0 dB de gain (V RMS)
    #[serde(default = "v283")]
    pub volts: f64,
    /// tension max de l'ampli (V RMS) pour le SPL max
    #[serde(default)]
    pub amp_vmax: Option<f64>,
    /// sortie du processeur qui alimente cette source (None = signal direct)
    #[serde(default)]
    pub output_id: Option<String>,
    /// filtres propres à cette source (égalisation individuelle), en plus de la sortie
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub delay_ms: f64,
    #[serde(default)]
    pub invert: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
}
fn v283() -> f64 {
    2.83
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Environment {
    /// plein air : sol + air ; size = zone de calcul (x, y, z)
    Outdoor { size: [f64; 3], ground_absorption: f64, temp_c: f64, rh: f64 },
    /// salle parallélépipédique ; absorption par face (None = ouverte), ordre des images
    Room { size: [f64; 3], absorption: [Option<f64>; 6], temp_c: f64, rh: f64, ism_order: usize },
}

impl Environment {
    pub fn size(&self) -> [f64; 3] {
        match self {
            Environment::Outdoor { size, .. } | Environment::Room { size, .. } => *size,
        }
    }
    pub fn atmos(&self) -> Atmos {
        match self {
            Environment::Outdoor { temp_c, rh, .. } | Environment::Room { temp_c, rh, .. } => Atmos { temp_c: *temp_c, rh: *rh },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listener {
    pub name: String,
    pub position: [f64; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FdtdOptions {
    pub enabled: bool,
    pub fmax: f64,
    pub ppw: f64,
    pub duration: f64,
    /// ajoute les caissons comme obstacles
    pub cabinets_as_obstacles: bool,
    #[serde(default)]
    pub snapshots: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    #[serde(default)]
    pub notes: String,
    pub drivers: Vec<Driver>,
    pub cabinets: Vec<Cabinet>,
    /// processeur : sorties (voies)
    #[serde(default)]
    pub outputs: Vec<Output>,
    pub sources: Vec<Source>,
    pub environment: Environment,
    pub listeners: Vec<Listener>,
    /// hauteur du plan de la carte SPL (m)
    pub map_height: f64,
    /// pas de la carte analytique (m)
    pub map_step: f64,
    pub freq: FreqGrid,
    pub fdtd: FdtdOptions,
    /// obstacles supplémentaires (scène, bar, murs...)
    #[serde(default)]
    pub obstacles: Vec<Obstacle>,
    /// public : zones remplies et personnes placées une à une
    #[serde(default)]
    pub audience: Vec<Crowd>,
    /// scénarios mémorisés pour la comparaison A/B (copies du projet, sans leurs propres scénarios)
    #[serde(default)]
    pub scenarios: Vec<serde_json::Value>,
}

/// Public. Une zone rectangulaire remplie à une densité donnée (grille légèrement aléatoire,
/// reproductible), ou des personnes placées une à une (`positions`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Crowd {
    #[serde(default)]
    pub name: String,
    /// [x0, y0, x1, y1] (m) ; None = seulement les positions
    #[serde(default)]
    pub zone: Option<[f64; 4]>,
    /// personnes / m² (concert debout : 2 à 4)
    #[serde(default = "dens2")]
    pub density: f64,
    #[serde(default)]
    pub positions: Vec<[f64; 2]>,
    /// taille (m)
    #[serde(default = "h175")]
    pub height: f64,
    /// absorption moyenne d'un corps habillé (0–1) pour le calcul 3D
    #[serde(default = "a05")]
    pub absorption: f64,
}
fn dens2() -> f64 {
    2.0
}
fn h175() -> f64 {
    1.75
}
fn a05() -> f64 {
    0.5
}

impl Crowd {
    /// Positions (x, y) des personnes.
    pub fn people(&self) -> Vec<[f64; 2]> {
        let mut v = self.positions.clone();
        if let Some([x0, y0, x1, y1]) = self.zone {
            let (xa, xb, ya, yb) = (x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1));
            let d = self.density.clamp(0.05, 6.0);
            let sp = 1.0 / d.sqrt();
            let nx = ((xb - xa) / sp).floor().max(1.0) as usize;
            let ny = ((yb - ya) / sp).floor().max(1.0) as usize;
            let (ox, oy) = (xa + (xb - xa - (nx - 1) as f64 * sp) / 2.0, ya + (yb - ya - (ny - 1) as f64 * sp) / 2.0);
            for j in 0..ny {
                for i in 0..nx {
                    // gigue reproductible ±25 % du pas
                    let h = ((i as u64).wrapping_mul(73856093) ^ (j as u64).wrapping_mul(19349663)).wrapping_mul(0x9E3779B97F4A7C15);
                    let jx = ((h >> 11) % 1000) as f64 / 1000.0 - 0.5;
                    let jy = ((h >> 31) % 1000) as f64 / 1000.0 - 0.5;
                    v.push([ox + i as f64 * sp + jx * sp * 0.5, oy + j as f64 * sp + jy * sp * 0.5]);
                }
            }
        }
        v
    }
}

/// Atténuation en excès du son rasant au-dessus d'un public debout (dB/m parcouru sous la hauteur
/// des têtes dans une zone de public). Ordres de grandeur de la littérature (effet « seat dip » /
/// public), ESTIMÉS : quasi nul sous 125 Hz, ≈ 0,15 dB/m au-dessus de 1 kHz.
pub fn crowd_db_per_m(f: f64) -> f64 {
    let t = ((f / 125.0).log2() / 3.0).clamp(0.0, 1.0); // 125 Hz → 0, 1 kHz → 1
    0.15 * t * t * (3.0 - 2.0 * t)
}

/// Longueur (m) du trajet a → b qui traverse une zone de public sous la hauteur des têtes.
pub fn crowd_path(p: &Project, a: [f64; 3], b: [f64; 3]) -> f64 {
    if p.audience.is_empty() {
        return 0.0;
    }
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
    let n = 32;
    let mut l = 0.0;
    for k in 0..n {
        let t = (k as f64 + 0.5) / n as f64;
        let q = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
        if p.audience.iter().any(|c| {
            q[2] < c.height
                && match c.zone {
                    Some([x0, y0, x1, y1]) => q[0] >= x0.min(x1) && q[0] <= x0.max(x1) && q[1] >= y0.min(y1) && q[1] <= y0.max(y1),
                    None => c.positions.iter().any(|pp| (pp[0] - q[0]).powi(2) + (pp[1] - q[1]).powi(2) < 0.09),
                }
        }) {
            l += len / n as f64;
        }
    }
    l
}

/// Réponse d'un caisson, avec erreurs lisibles.
pub fn cabinet_response(p: &Project, cab: &Cabinet, freqs: &[f64], volts: f64, amp: Option<f64>) -> Result<SpeakerResponse, String> {
    if let Some(c) = &cab.measured {
        return Ok(measured_response(c, freqs, volts, amp, cab));
    }
    let d = p.drivers.iter().find(|d| d.id == cab.driver_id).ok_or(format!("HP « {} » introuvable", cab.driver_id))?;
    let ts = d.complete().map_err(|e| format!("{} {} : {e}", d.brand, d.model))?;
    Ok(cab.speaker.simulate(&ts, freqs, volts, amp))
}

/// Source prête au calcul : réponse complexe à 1 m (4π) × chaîne, directivité, images.
pub struct Prepared {
    pub id: String,
    pub name: String,
    pub a: Vec<C64>,
    pub dir: Directive,
    pub images: Vec<Image>,
    pub position: [f64; 3],
    /// sortie du processeur ("" = branchée en direct)
    pub output: String,
}

pub fn prepare(p: &Project, freqs: &[f64]) -> Result<Vec<Prepared>, String> {
    let mut out = vec![];
    for s in p.sources.iter().filter(|s| s.enabled) {
        let cab = p.cabinets.iter().find(|c| c.id == s.cabinet_id).ok_or(format!("caisson « {} » introuvable", s.cabinet_id))?;
        let r = cabinet_response(p, cab, freqs, s.volts, s.amp_vmax)?;
        let g = 10f64.powf(s.gain_db / 20.0) * if s.invert { -1.0 } else { 1.0 };
        let outp = s.output_id.as_ref().and_then(|id| p.outputs.iter().find(|o| &o.id == id));
        let a: Vec<C64> = freqs
            .iter()
            .zip(r.p1m_free.iter())
            .map(|(&f, &p1)| {
                let ho = outp.map(|o| o.eval(f)).unwrap_or(C64::new(1.0, 0.0));
                p1 * ho * chain_eval(&s.filters, f) * g * C64::from_polar(1.0, -2.0 * PI * f * s.delay_ms * 1e-3)
            })
            .collect();
        let radius = (r.radiating_area / PI).sqrt();
        let dir = Directive { radius, axis: aim_vector(s.azimuth_deg, s.elevation_deg), floor_db: -20.0 };
        let ims = match &p.environment {
            Environment::Outdoor { ground_absorption, .. } => ground_images(s.position, *ground_absorption),
            Environment::Room { size, absorption, ism_order, .. } => {
                let mut ab = *absorption;
                let frac = p.audience_floor_fraction();
                if frac > 0.0 {
                    let a_pub = p.audience.iter().map(|c| c.absorption).fold(0.0, f64::max);
                    ab[4] = Some(ab[4].unwrap_or(0.0) * (1.0 - frac) + a_pub * frac);
                }
                images(&RoomBox { size: *size, absorption: ab }, s.position, *ism_order)
            }
        };
        out.push(Prepared { id: s.id.clone(), name: s.name.clone(), a, dir, images: ims, position: s.position, output: s.output_id.clone().filter(|_| outp.is_some()).unwrap_or_default() });
    }
    if out.is_empty() {
        return Err("aucune source active".into());
    }
    Ok(out)
}

/// Résultats FDTD par source (id source → résultat).
pub type FdtdSet = HashMap<String, FdtdResult>;

/// Fusion FDTD (bas) / analytique (haut) : poids FDTD en fonction de f.
fn fdtd_weight(f: f64, fmax: f64) -> f64 {
    let (lo, hi) = (fmax * 0.6, fmax * 0.85);
    if f <= lo { 1.0 } else if f >= hi { 0.0 } else { 0.5 * (1.0 + (PI * (f - lo) / (hi - lo)).cos()) }
}

/// H FDTD au point le plus proche d'un plan horizontal ou d'un point d'écoute enregistré.
fn fdtd_at(r: &FdtdResult, pos: [f64; 3], listener_idx: Option<usize>, k: usize) -> Option<C64> {
    if let Some(li) = listener_idx {
        if let Some(h) = r.points_h.get(li) {
            return Some(h[k]);
        }
    }
    let pl = r.planes.iter().filter(|p| p.axis == "z").min_by(|a, b| (a.coord - pos[2]).abs().partial_cmp(&(b.coord - pos[2]).abs()).unwrap())?;
    if (pl.coord - pos[2]).abs() > 2.0 * r.dx {
        return None;
    }
    let u = ((pos[0] / pl.du).floor() as isize).clamp(0, pl.nu as isize - 1) as usize;
    let v = ((pos[1] / pl.du).floor() as isize).clamp(0, pl.nv as isize - 1) as usize;
    let h = pl.h[k][v * pl.nu + u];
    if h.re.is_nan() { None } else { Some(C64::new(h.re as f64, h.im as f64)) }
}

/// Interpolation de la réponse FDTD (calculée sur sa propre grille de fréquences).
fn fdtd_interp(r: &FdtdResult, pos: [f64; 3], li: Option<usize>, f: f64) -> Option<C64> {
    let fr = &r.freqs;
    if fr.is_empty() || f < fr[0] || f > *fr.last().unwrap() {
        return None;
    }
    let i = fr.partition_point(|x| *x < f).min(fr.len() - 1);
    if i == 0 {
        return fdtd_at(r, pos, li, 0);
    }
    let (a, b) = (fdtd_at(r, pos, li, i - 1)?, fdtd_at(r, pos, li, i)?);
    let t = (f - fr[i - 1]) / (fr[i] - fr[i - 1]);
    Some(a * (1.0 - t) + b * t)
}

#[derive(Clone, Debug, Serialize)]
pub struct PointResult {
    pub name: String,
    pub position: [f64; 3],
    pub freqs: Vec<f64>,
    pub total_spl: Vec<f64>,
    pub total_phase: Vec<f64>,
    /// par source
    pub sources: Vec<(String, Vec<f64>)>,
}

pub fn h_source_pub(p: &Project, s: &Prepared, fd: Option<&FdtdSet>, pos: [f64; 3], li: Option<usize>, f: f64, atm: &Atmos) -> C64 {
    h_source(p, s, fd, pos, li, f, atm)
}

fn h_source(p: &Project, s: &Prepared, fd: Option<&FdtdSet>, pos: [f64; 3], li: Option<usize>, f: f64, atm: &Atmos) -> C64 {
    let mut ha = transfer(&s.images, pos, f, &s.dir, atm);
    if !p.audience.is_empty() {
        let l = crowd_path(p, s.position, pos);
        if l > 0.0 {
            ha *= 10f64.powf(-crowd_db_per_m(f) * l / 20.0);
        }
    }
    if let Some(r) = fd.and_then(|m| m.get(&s.id)) {
        let w = fdtd_weight(f, p.fdtd.fmax);
        if w > 0.0 {
            if let Some(hf) = fdtd_interp(r, pos, li, f) {
                return hf * w + ha * (1.0 - w);
            }
        }
    }
    ha
}

pub fn listener_responses(p: &Project, fd: Option<&FdtdSet>) -> Result<Vec<PointResult>, String> {
    let freqs = p.freq.freqs();
    let srcs = prepare(p, &freqs)?;
    let atm = p.environment.atmos();
    Ok(p
        .listeners
        .par_iter()
        .enumerate()
        .map(|(li, l)| {
            let mut tot = vec![C64::new(0.0, 0.0); freqs.len()];
            let mut per = vec![];
            for s in &srcs {
                let v: Vec<f64> = freqs
                    .iter()
                    .enumerate()
                    .map(|(k, &f)| {
                        let pr = s.a[k] * h_source(p, s, fd, l.position, Some(li), f, &atm);
                        tot[k] += pr;
                        crate::acoustics::spl(pr.norm())
                    })
                    .collect();
                per.push((s.name.clone(), v));
            }
            PointResult {
                name: l.name.clone(),
                position: l.position,
                freqs: freqs.clone(),
                total_spl: tot.iter().map(|c| crate::acoustics::spl(c.norm())).collect(),
                total_phase: tot.iter().map(|c| c.arg().to_degrees()).collect(),
                sources: per,
            }
        })
        .collect())
}

#[derive(Clone, Debug, Serialize)]
pub struct MapResult {
    pub z: f64,
    pub step: f64,
    pub nx: usize,
    pub ny: usize,
    pub freqs: Vec<f64>,
    /// dB SPL [f][y*nx+x] (NaN = dans un obstacle)
    pub spl: Vec<Vec<f32>>,
    /// bandes : (nom, dB SPL [cellule]) — somme énergétique des fréquences de la bande
    pub bands: Vec<(String, Vec<f32>)>,
    /// contribution de chaque sortie du processeur seule (id sortie, dB SPL [cellule]),
    /// moyenne énergétique sur toutes les fréquences de la carte (≈ bruit rose si tiers d'octave)
    pub outputs: Vec<(String, Vec<f32>)>,
}

/// Carte SPL sur le plan horizontal à p.map_height, aux fréquences `freqs`.
pub fn spl_map(p: &Project, fd: Option<&FdtdSet>, freqs: &[f64], bands: &[(String, f64, f64)]) -> Result<MapResult, String> {
    let srcs = prepare(p, freqs)?;
    let atm = p.environment.atmos();
    let size = p.environment.size();
    let step = p.map_step.max(0.05);
    let nx = (size[0] / step).ceil() as usize;
    let ny = (size[1] / step).ceil() as usize;
    let z = p.map_height;
    let mut outs: Vec<String> = vec![];
    for s in &srcs {
        if !outs.contains(&s.output) {
            outs.push(s.output.clone());
        }
    }
    let (cells, per_out): (Vec<Vec<f32>>, Vec<Vec<f64>>) = (0..nx * ny)
        .into_par_iter()
        .map(|i| {
            let pos = [(i % nx) as f64 * step + step / 2.0, (i / nx) as f64 * step + step / 2.0, z];
            let mut e_out = vec![0.0f64; outs.len()];
            let v = freqs
                .iter()
                .enumerate()
                .map(|(k, &f)| {
                    let mut tot = C64::new(0.0, 0.0);
                    let mut by_out = vec![C64::new(0.0, 0.0); outs.len()];
                    for s in &srcs {
                        let h = s.a[k] * h_source(p, s, fd, pos, None, f, &atm);
                        tot += h;
                        by_out[outs.iter().position(|o| o == &s.output).unwrap()] += h;
                    }
                    for (j, b) in by_out.iter().enumerate() {
                        e_out[j] += b.norm_sqr();
                    }
                    crate::acoustics::spl(tot.norm()) as f32
                })
                .collect();
            (v, e_out)
        })
        .unzip();
    let nf = freqs.len().max(1) as f64;
    let outputs: Vec<(String, Vec<f32>)> = outs
        .iter()
        .enumerate()
        .map(|(j, id)| (id.clone(), per_out.iter().map(|e| if e[j] > 0.0 { crate::acoustics::spl((e[j] / nf).sqrt()) as f32 } else { f32::NAN }).collect()))
        .collect();
    let spl: Vec<Vec<f32>> = (0..freqs.len()).map(|k| cells.iter().map(|c| c[k]).collect()).collect();
    let bands_out = bands
        .iter()
        .map(|(name, lo, hi)| {
            let ks: Vec<usize> = freqs.iter().enumerate().filter(|(_, f)| **f >= *lo && **f <= *hi).map(|(k, _)| k).collect();
            let v = cells
                .iter()
                .map(|c| {
                    if ks.is_empty() {
                        return f32::NAN;
                    }
                    let e: f64 = ks.iter().map(|&k| 10f64.powf(c[k] as f64 / 10.0)).sum::<f64>() / ks.len() as f64;
                    (10.0 * e.log10()) as f32
                })
                .collect();
            (name.clone(), v)
        })
        .collect();
    Ok(MapResult { z, step, nx, ny, freqs: freqs.to_vec(), spl, bands: bands_out, outputs })
}

/// Réponse impulsionnelle du système complet en un point (Pa pour l'entrée pleine échelle =
/// tension réglée de chaque source), échantillonnée à `fs`, longueur `n` (puissance de 2).
/// Évaluée sur une grille linéaire (Δf = fs/n), donc retards et réflexions exacts ; 0 sous 15 Hz.
pub fn point_ir(p: &Project, fd: Option<&FdtdSet>, pos: [f64; 3], li: Option<usize>, fs: f64, n: usize) -> Result<Vec<f32>, String> {
    use rustfft::FftPlanner;
    let nb = n / 2 + 1;
    let fmax = (fs / 2.0).min(20000.0);
    let freqs: Vec<f64> = (0..nb).map(|k| k as f64 * fs / n as f64).collect();
    let fe: Vec<f64> = freqs.iter().map(|&f| f.clamp(15.0, fmax)).collect();
    let srcs = prepare(p, &fe)?;
    let atm = p.environment.atmos();
    let h: Vec<C64> = fe
        .par_iter()
        .enumerate()
        .map(|(k, &f)| {
            let fr = freqs[k];
            if fr < 10.0 || fr > fmax {
                return C64::new(0.0, 0.0);
            }
            // fondus aux extrémités (10–15 Hz, dernier 10 % avant fmax)
            let w = if fr < 15.0 { (fr - 10.0) / 5.0 } else if fr > 0.9 * fmax { (fmax - fr) / (0.1 * fmax) } else { 1.0 };
            srcs.iter().map(|s| s.a[k] * h_source(p, s, fd, pos, li, f, &atm)).sum::<C64>() * w
        })
        .collect();
    let mut buf: Vec<C64> = vec![C64::new(0.0, 0.0); n];
    for k in 0..nb {
        buf[k] = h[k];
        if k > 0 && k < n - k {
            buf[n - k] = h[k].conj();
        }
    }
    FftPlanner::<f64>::new().plan_fft_inverse(n).process(&mut buf);
    Ok(buf.iter().map(|c| (c.re / n as f64) as f32).collect())
}

/// Scène FDTD à partir de l'environnement, des caissons (blocs ou STL) et des obstacles.
pub fn fdtd_scene(p: &Project, meshes: &HashMap<String, crate::stl::Mesh>) -> Scene {
    let mut materials = vec![];
    let mut face = |a: Option<f64>, name: &str| match a {
        Some(a) => {
            materials.push(Material { name: name.into(), absorption: a });
            Face::Wall { material: materials.len() - 1 }
        }
        None => Face::Open,
    };
    let names = ["mur gauche", "mur droit", "mur avant", "mur arrière", "sol", "plafond"];
    let faces: [Face; 6] = match &p.environment {
        Environment::Room { absorption, .. } => std::array::from_fn(|i| face(absorption[i], names[i])),
        Environment::Outdoor { ground_absorption, .. } => std::array::from_fn(|i| if i == 4 { face(Some(*ground_absorption), "sol") } else { Face::Open }),
    };
    materials.push(Material { name: "caisson".into(), absorption: 0.02 });
    let cab_mat = materials.len() - 1;
    let mut obstacles = p.obstacles.clone();
    if p.fdtd.cabinets_as_obstacles {
        for s in p.sources.iter().filter(|s| s.enabled) {
            if let Some(c) = p.cabinets.iter().find(|c| c.id == s.cabinet_id) {
                if let Some(m) = c.stl.as_ref().and_then(|f| meshes.get(f)) {
                    obstacles.push(Obstacle::Mesh { mesh: Some(m.clone()), file: c.stl.clone().unwrap(), material: cab_mat });
                } else {
                    // bloc derrière la face avant, orienté selon l'azimut (approx. : axes alignés)
                    let a = aim_vector(s.azimuth_deg, 0.0);
                    let (w, d, h) = (c.size[0], c.size[1], c.size[2]);
                    let along_y = a[1].abs() >= a[0].abs();
                    let (sx, sy) = if along_y { (w, d) } else { (d, w) };
                    let back = [-a[0].signum() * if along_y { 0.0 } else { 1.0 }, -a[1].signum() * if along_y { 1.0 } else { 0.0 }];
                    let cx = s.position[0] + back[0] * sx / 2.0;
                    let cy = s.position[1] + back[1] * sy / 2.0;
                    // on laisse une cellule d'air devant la bouche
                    let margin = 0.05;
                    let min = [cx - sx / 2.0 + if back[0] > 0.0 { margin } else { 0.0 }, cy - sy / 2.0 + if back[1] > 0.0 { margin } else { 0.0 }, (s.position[2] - h / 2.0).max(0.0)];
                    let max = [cx + sx / 2.0 - if back[0] < 0.0 { margin } else { 0.0 }, cy + sy / 2.0 - if back[1] < 0.0 { margin } else { 0.0 }, s.position[2] + h / 2.0];
                    obstacles.push(Obstacle::Cuboid { min, max, material: cab_mat });
                }
            }
        }
    }
    // public : un bloc 40 × 25 cm par personne (corps jusqu'aux épaules ≈ 0,83 × taille :
    // le plan d'écoute à hauteur d'oreille reste dans l'air), matériau absorbant
    let people = p.people();
    if !people.is_empty() {
        let a = p.audience.iter().map(|c| c.absorption).fold(0.0, f64::max);
        materials.push(Material { name: "public".into(), absorption: a });
        let m = materials.len() - 1;
        for (q, h, _) in people {
            obstacles.push(Obstacle::Cuboid { min: [q[0] - 0.2, q[1] - 0.125, 0.0], max: [q[0] + 0.2, q[1] + 0.125, h * 0.83], material: m });
        }
    }
    Scene { size: p.environment.size(), faces, materials, obstacles }
}

pub fn fdtd_config(p: &Project) -> FdtdConfig {
    let fmin = p.freq.fmin.max(15.0);
    let freqs = FreqGrid::new(fmin, p.fdtd.fmax, 24).freqs();
    FdtdConfig {
        fmax: p.fdtd.fmax,
        ppw: p.fdtd.ppw,
        duration: p.fdtd.duration,
        freqs,
        planes_z: vec![p.map_height],
        planes_y: vec![],
        points: p.listeners.iter().map(|l| l.position).collect(),
        snapshots: p.fdtd.snapshots,
        sponge_m: 4.0,
    }
}

fn measured_response(c: &crate::curves::Curve, freqs: &[f64], volts: f64, amp: Option<f64>, cab: &Cabinet) -> SpeakerResponse {
    use crate::freq::interp_log;
    let g = 20.0 * (volts / 2.83).log10();
    let spl: Vec<f64> = freqs.iter().map(|f| interp_log(&c.freqs, &c.mag, *f) + g).collect();
    let phase: Vec<f64> = if c.phase.len() == c.freqs.len() {
        // phase déroulée puis interpolée
        let mut un = c.phase.clone();
        for i in 1..un.len() {
            while un[i] - un[i - 1] > 180.0 { un[i] -= 360.0; }
            while un[i] - un[i - 1] < -180.0 { un[i] += 360.0; }
        }
        freqs.iter().map(|f| interp_log(&c.freqs, &un, *f)).collect()
    } else {
        crate::curves::min_phase_deg(&c.freqs, &c.mag, freqs)
    };
    // la courbe est prise comme niveau à 1 m dans l'axe (champ libre)
    let p1m_free = spl.iter().zip(phase.iter()).map(|(l, ph)| C64::from_polar(crate::acoustics::P_REF * 10f64.powf(l / 20.0), ph.to_radians())).collect();
    let spl_max = spl.iter().map(|l| match amp { Some(va) => l + 20.0 * (va / volts).log10(), None => f64::NAN }).collect();
    SpeakerResponse {
        freqs: freqs.to_vec(),
        spl,
        phase,
        z_mag: vec![f64::NAN; freqs.len()],
        z_phase: vec![f64::NAN; freqs.len()],
        excursion_mm: vec![0.0; freqs.len()],
        port_velocity: vec![0.0; freqs.len()],
        spl_max,
        p1m_free,
        radiating_area: cab.size[0] * cab.size[2] * 0.5,
        volts,
    }
}

impl Project {
    /// Toutes les personnes (x, y, taille, absorption).
    pub fn people(&self) -> Vec<([f64; 2], f64, f64)> {
        self.audience.iter().flat_map(|c| c.people().into_iter().map(move |q| (q, c.height, c.absorption))).collect()
    }
    /// Part du sol couverte par le public (≈ 0,25 m² au sol par personne).
    pub fn audience_floor_fraction(&self) -> f64 {
        let s = self.environment.size();
        (self.people().len() as f64 * 0.25 / (s[0] * s[1]).max(1.0)).min(1.0)
    }
    /// Migration des projets 0.1 : les filtres étaient portés par chaque source.
    /// On crée une sortie par chaîne de filtres distincte et on y branche les sources.
    pub fn migrate(&mut self) {
        if !self.outputs.is_empty() || self.sources.iter().all(|s| s.filters.is_empty()) {
            return;
        }
        let mut outs: Vec<Output> = vec![];
        for s in self.sources.iter_mut() {
            if s.output_id.is_some() || s.filters.is_empty() {
                continue;
            }
            let key = serde_json::to_string(&s.filters).unwrap_or_default();
            let found = outs.iter().find(|o| serde_json::to_string(&o.filters).unwrap_or_default() == key).map(|o| o.id.clone());
            let id = match found {
                Some(id) => id,
                None => {
                    let n = outs.len() + 1;
                    outs.push(Output { id: format!("out{n}"), name: format!("Sortie {n}"), filters: s.filters.clone(), gain_db: 0.0, delay_ms: 0.0, invert: false, mute: false, color: String::new(), amp_gain_db: None });
                    format!("out{n}")
                }
            };
            s.output_id = Some(id);
            s.filters.clear();
        }
        self.outputs = outs;
    }

    /// Bandes d'analyse pour les cartes : une par sortie + global.
    pub fn bands(&self) -> Vec<(String, f64, f64)> {
        let mut v: Vec<(String, f64, f64)> = self.outputs.iter().filter(|o| !o.mute).map(|o| {
            let (lo, hi) = o.band();
            (format!("{} ({}–{})", o.name, fmt_hz(lo), fmt_hz(hi)), lo, hi)
        }).collect();
        let lo = v.iter().map(|b| b.1).fold(f64::INFINITY, f64::min);
        let hi = v.iter().map(|b| b.2).fold(0.0, f64::max);
        let (lo, hi) = if lo.is_finite() && hi > lo { (lo, hi) } else { (20.0, 20000.0) };
        v.push((format!("Global ({}–{})", fmt_hz(lo), fmt_hz(hi)), lo, hi));
        v
    }
}

fn fmt_hz(f: f64) -> String {
    if f >= 1000.0 { format!("{} kHz", (f / 100.0).round() / 10.0) } else { format!("{} Hz", f.round()) }
}

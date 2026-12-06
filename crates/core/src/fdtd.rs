//! Simulation ondulatoire 3D (FDTD, schéma SLF 7 points) pour les basses fréquences.
//! - Parois localement réactives (Kowalczyk & van Walstijn 2008), admittance réelle par matériau.
//! - Faces « ouvertes » : couche éponge + paroi absorbante (plein air).
//! - Obstacles : boîtes et maillages STL voxelisés (caissons, scène, murs...).
//! - Sortie : fonction de transfert H(f) normalisée = p(récepteur) / p(1 m, champ libre) de la même source.
//!   La pression réelle s'obtient en multipliant par la réponse du caisson à 1 m (4π) et par ses filtres.
use crate::acoustics::C0;
use crate::stl::Mesh;
use crate::C64;
use num_complex::Complex32;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f64::consts::PI;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Material {
    pub name: String,
    /// coefficient d'absorption (0 = rigide, 1 = absorbant total), incidence normale, indépendant de f
    pub absorption: f64,
}

impl Material {
    /// admittance spécifique normalisée β = 1/ξ, avec R = √(1-α), ξ = (1+R)/(1-R)
    pub fn beta(&self) -> f64 {
        let a = self.absorption.clamp(0.0, 0.9999);
        let r = (1.0 - a).sqrt();
        (1.0 - r) / (1.0 + r)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Obstacle {
    Cuboid { min: [f64; 3], max: [f64; 3], material: usize },
    Mesh {
        #[serde(skip)]
        mesh: Option<Mesh>,
        /// identifiant du fichier STL côté serveur
        #[serde(default)]
        file: String,
        material: usize,
    },
}

/// Face du domaine : matériau (index) ou ouverte (champ libre).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Face {
    Wall { material: usize },
    Open,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    /// dimensions du domaine (m) : x (largeur), y (profondeur), z (hauteur)
    pub size: [f64; 3],
    /// faces x-, x+, y-, y+, z- (sol), z+ (plafond)
    pub faces: [Face; 6],
    pub materials: Vec<Material>,
    #[serde(default)]
    pub obstacles: Vec<Obstacle>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FdtdConfig {
    pub fmax: f64,
    /// points par longueur d'onde à fmax (8–12)
    #[serde(default = "ppw")]
    pub ppw: f64,
    /// durée simulée (s)
    pub duration: f64,
    /// fréquences d'analyse (Hz)
    pub freqs: Vec<f64>,
    /// hauteurs des plans horizontaux enregistrés (m)
    #[serde(default)]
    pub planes_z: Vec<f64>,
    /// positions y des plans verticaux (coupe x-z) enregistrés (m)
    #[serde(default)]
    pub planes_y: Vec<f64>,
    /// points d'écoute (réponse impulsionnelle complète)
    #[serde(default)]
    pub points: Vec<[f64; 3]>,
    /// nombre d'images pour l'animation de propagation (plan horizontal 0), 0 = aucune
    #[serde(default)]
    pub snapshots: usize,
    /// épaisseur des couches absorbantes des faces ouvertes (m)
    #[serde(default = "sponge_m")]
    pub sponge_m: f64,
}
fn sponge_m() -> f64 {
    4.0
}
fn ppw() -> f64 {
    10.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlaneResult {
    /// "z" (horizontal) ou "y" (vertical)
    pub axis: String,
    pub coord: f64,
    /// dimensions en cellules (u, v) ; u = x, v = y (plan z) ou z (plan y)
    pub nu: usize,
    pub nv: usize,
    /// origine (m) des axes u, v et pas (m)
    pub du: f64,
    /// H[f][v*nu+u] ; NaN dans les solides
    pub h: Vec<Vec<Complex32>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FdtdResult {
    pub source: [f64; 3],
    pub freqs: Vec<f64>,
    pub dx: f64,
    pub dt: f64,
    pub dims: [usize; 3],
    pub steps: usize,
    pub planes: Vec<PlaneResult>,
    /// H aux points d'écoute [point][f]
    pub points_h: Vec<Vec<C64>>,
    /// réponse impulsionnelle normalisée aux points (échantillonnée à 1/dt)
    pub points_ir: Vec<Vec<f32>>,
    /// images du plan horizontal 0 : [frame][cellule]
    pub snapshots: Vec<Vec<f32>>,
    pub snapshot_dt: f64,
    pub compute_seconds: f64,
    /// matériel utilisé (« GPU … » ou « CPU … »)
    #[serde(default)]
    pub device: String,
}

const SOLID: u16 = u16::MAX;

pub struct Grid {
    pub nx: usize,
    pub ny: usize,
    pub nz: usize,
    pub dx: f64,
    /// classe : 0 = air intérieur (K=6, sans pertes), 1..=254 = index table, 255 = solide
    pub cls: Vec<u16>,
    /// table : (2 - Kλ², λ², B+S) avec B = λ/2 Σβ faces solides, S = σdt/2 éponge
    pub table: Vec<[f32; 3]>,
    pub lambda: f64,
    /// index de la première cellule d'air du domaine utile (paroi + éponge éventuelle)
    pub origin: [usize; 3],
    /// nombre de cellules du domaine utile
    pub useful: [usize; 3],
}

impl Grid {
    #[inline]
    pub fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.ny + y) * self.nx + x
    }
    pub fn cell_of(&self, p: [f64; 3]) -> [usize; 3] {
        let f = |v: f64, k: usize| {
            let i = (v / self.dx).floor() as isize;
            (i.clamp(0, self.useful[k] as isize - 1) as usize) + self.origin[k]
        };
        [f(p[0], 0), f(p[1], 1), f(p[2], 2)]
    }
    pub fn center(&self, c: [usize; 3]) -> [f64; 3] {
        let f = |k: usize| (c[k] as f64 - self.origin[k] as f64 + 0.5) * self.dx;
        [f(0), f(1), f(2)]
    }

    pub fn build(scene: &Scene, cfg: &FdtdConfig) -> Result<Grid, String> {
        let dx = C0 / cfg.fmax / cfg.ppw;
        let lambda = 0.995 / 3f64.sqrt();
        let n_open = scene.faces.iter().filter(|f| matches!(f, Face::Open)).count();
        let sp_m: f64 = std::env::var("SS_SPONGE_M").ok().and_then(|v| v.parse().ok()).unwrap_or(cfg.sponge_m);
        let sponge = if n_open > 0 { ((sp_m / dx).ceil() as usize).max(12) } else { 0 };
        let pad = |f: &Face| if matches!(f, Face::Open) { sponge } else { 0 };
        let pads = [pad(&scene.faces[0]), pad(&scene.faces[1]), pad(&scene.faces[2]), pad(&scene.faces[3]), pad(&scene.faces[4]), pad(&scene.faces[5])];
        // les éponges sont ajoutées À L'EXTÉRIEUR du domaine utile : on décale l'origine
        let useful = [(scene.size[0] / dx).ceil() as usize, (scene.size[1] / dx).ceil() as usize, (scene.size[2] / dx).ceil() as usize];
        let nx = useful[0] + 2 + pads[0] + pads[1];
        let ny = useful[1] + 2 + pads[2] + pads[3];
        let nz = useful[2] + 2 + pads[4] + pads[5];
        let origin = [1 + pads[0], 1 + pads[2], 1 + pads[4]];
        let ncell = nx * ny * nz;
        if ncell > 400_000_000 {
            return Err(format!("grille trop grande ({:.0} M cellules) : baisser fmax ou la taille", ncell as f64 / 1e6));
        }
        let mut solid_mat = vec![u8::MAX; ncell]; // u8::MAX = air ; sinon index matériau
        let mut g = Grid { nx, ny, nz, dx, cls: vec![0; ncell], table: vec![[0.0; 3]], lambda, origin, useful };
        // parois du domaine (rembourrage d'une cellule)
        let face_mat = |f: &Face| match f {
            Face::Wall { material } => *material as u8,
            Face::Open => 254, // pseudo-matériau absorbant (β = 1)
        };
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let m = if x == 0 { Some(face_mat(&scene.faces[0])) } else if x == nx - 1 { Some(face_mat(&scene.faces[1])) } else if y == 0 { Some(face_mat(&scene.faces[2])) } else if y == ny - 1 { Some(face_mat(&scene.faces[3])) } else if z == 0 { Some(face_mat(&scene.faces[4])) } else if z == nz - 1 { Some(face_mat(&scene.faces[5])) } else { None };
                    if let Some(m) = m {
                        solid_mat[g.idx(x, y, z)] = m;
                    }
                }
            }
        }
        // obstacles
        for ob in &scene.obstacles {
            match ob {
                Obstacle::Cuboid { min, max, material } => {
                    let a = g.cell_of(*min);
                    let b = g.cell_of(*max);
                    for z in a[2]..=b[2] {
                        for y in a[1]..=b[1] {
                            for x in a[0]..=b[0] {
                                let c = g.center([x, y, z]);
                                if (0..3).all(|i| c[i] >= min[i] - 1e-9 && c[i] <= max[i] + 1e-9) {
                                    solid_mat[g.idx(x, y, z)] = *material as u8;
                                }
                            }
                        }
                    }
                }
                Obstacle::Mesh { mesh: Some(mesh), material, .. } => {
                    let m = *material as u8;
                    let (gx, gy, gz) = (nx, ny, nz);
                    mesh.voxelize(dx, [gx, gy, gz], origin, |x, y, z| {
                        let i = (z * gy + y) * gx + x;
                        solid_mat[i] = m;
                    });
                }
                Obstacle::Mesh { mesh: None, .. } => return Err("maillage STL non chargé".into()),
            }
        }
        // classification
        let betas: Vec<f64> = scene.materials.iter().map(|m| m.beta()).collect();
        let beta_of = |m: u8| if m == 254 { 1.0 } else { *betas.get(m as usize).unwrap_or(&0.0) };
        let dt = lambda * dx / C0;
        let mut table_map: HashMap<(u8, u32), u16> = HashMap::new();
        let l2 = lambda * lambda;
        // profil d'éponge (faces ouvertes x+, y+, z+)
        let smax: f64 = std::env::var("SS_SMAX").ok().and_then(|v| v.parse().ok()).unwrap_or(0.1);
        let sigma_max = 2.0 * smax / dt; // S = σdt/2 jusqu'à smax
        let open: Vec<bool> = scene.faces.iter().map(|f| matches!(f, Face::Open)).collect();
        let lim = [nx, ny, nz];
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let i = g.idx(x, y, z);
                    if solid_mat[i] != u8::MAX {
                        g.cls[i] = SOLID;
                        continue;
                    }
                    let nb = [(x - 1, y, z), (x + 1, y, z), (x, y - 1, z), (x, y + 1, z), (x, y, z - 1), (x, y, z + 1)];
                    let mut k = 0u8;
                    let mut bsum = 0.0;
                    for &(a, b, c) in &nb {
                        let m = solid_mat[g.idx(a, b, c)];
                        if m == u8::MAX { k += 1 } else { bsum += beta_of(m) }
                    }
                    // éponge
                    let mut s = 0.0;
                    let pos = [x, y, z];
                    for ax in 0..3 {
                        // distance (cellules) à la paroi ouverte, côté min et côté max
                        let dists = [(open[2 * ax], pos[ax] as f64 - 1.0), (open[2 * ax + 1], (lim[ax] - 2 - pos[ax]) as f64)];
                        for (is_open, d_in) in dists {
                            if is_open && d_in < sponge as f64 {
                                let r = 1.0 - d_in / sponge as f64;
                                s += sigma_max * r * r * dt / 2.0;
                            }
                        }
                    }
                    if k == 6 && s == 0.0 {
                        g.cls[i] = 0;
                        continue;
                    }
                    let b = lambda / 2.0 * bsum;
                    let key = (k, ((b + s) * 1e4).round() as u32);
                    let id = match table_map.get(&key) {
                        Some(id) => *id,
                        None => {
                            let id = g.table.len();
                            if id >= 65000 {
                                return Err("trop de combinaisons de parois (réduire le nombre de matériaux)".into());
                            }
                            g.table.push([(2.0 - k as f64 * l2) as f32, l2 as f32, (b + s) as f32]);
                            table_map.insert(key, id as u16);
                            id as u16
                        }
                    };
                    g.cls[i] = id;
                }
            }
        }
        Ok(g)
    }

    /// Cellule d'air la plus proche (pour placer une source/un micro hors des solides).
    pub fn nearest_air(&self, c: [usize; 3]) -> [usize; 3] {
        if self.cls[self.idx(c[0], c[1], c[2])] != SOLID {
            return c;
        }
        for r in 1..20isize {
            for dz in -r..=r {
                for dy in -r..=r {
                    for dx in -r..=r {
                        let (x, y, z) = (c[0] as isize + dx, c[1] as isize + dy, c[2] as isize + dz);
                        if x < 1 || y < 1 || z < 1 || x >= self.nx as isize - 1 || y >= self.ny as isize - 1 || z >= self.nz as isize - 1 {
                            continue;
                        }
                        if self.cls[self.idx(x as usize, y as usize, z as usize)] != SOLID {
                            return [x as usize, y as usize, z as usize];
                        }
                    }
                }
            }
        }
        c
    }
}

/// Lance une simulation pour une source ponctuelle (monopôle) à la position `src`.
/// Préparation commune CPU / GPU : excitation, plans et points enregistrés, analyse fréquentielle.
pub struct RunSetup {
    pub steps: usize,
    pub dt: f64,
    /// cellule de la source
    pub si: usize,
    pub exc: Vec<f32>,
    /// décimation de la DFT des plans
    pub dec: usize,
    pub omega: Vec<f64>,
    tail: usize,
    /// plans : (axe, coordonnée, nu, nv, cellules)
    pub recs: Vec<(&'static str, f64, usize, usize, Vec<usize>)>,
    pub pts: Vec<usize>,
    pub snap_every: usize,
    pub n_snap: usize,
}

impl RunSetup {
    pub fn new(grid: &Grid, cfg: &FdtdConfig, src: [f64; 3]) -> Self {
        let (nx, ny) = (grid.nx, grid.ny);
        let dt = grid.lambda * grid.dx / C0;
        let steps = (cfg.duration / dt).ceil() as usize;
        let sc = grid.nearest_air(grid.cell_of(src));
        let si = grid.idx(sc[0], sc[1], sc[2]);
        // excitation : dérivée de gaussienne (pas de composante continue), −20 dB vers 1,3·fmax
        let sigma = (2.3f64).sqrt() / (PI * cfg.fmax * 1.3);
        let tc = 4.0 * sigma;
        let exc = (0..steps)
            .map(|n| {
                let t = n as f64 * dt - tc;
                (-t / sigma * (-(t / sigma).powi(2)).exp()) as f32
            })
            .collect();
        let fs = 1.0 / dt;
        let dec = ((fs / (6.0 * cfg.fmax)).floor() as usize).max(1);
        let tail = (steps as f64 * 0.15) as usize;
        let mut recs = vec![];
        for &zh in &cfg.planes_z {
            let iz = grid.cell_of([0.0, 0.0, zh])[2];
            let (nu, nv) = (grid.useful[0], grid.useful[1]);
            let (ox, oy) = (grid.origin[0], grid.origin[1]);
            let cells: Vec<usize> = (0..nv).flat_map(|v| (0..nu).map(move |u| (iz * ny + v + oy) * nx + u + ox)).collect();
            recs.push(("z", zh, nu, nv, cells));
        }
        for &yv in &cfg.planes_y {
            let iy = grid.cell_of([0.0, yv, 0.0])[1];
            let (nu, nv) = (grid.useful[0], grid.useful[2]);
            let (ox, oz) = (grid.origin[0], grid.origin[2]);
            let cells: Vec<usize> = (0..nv).flat_map(|v| (0..nu).map(move |u| ((v + oz) * ny + iy) * nx + u + ox)).collect();
            recs.push(("y", yv, nu, nv, cells));
        }
        let pts = cfg.points.iter().map(|p| { let c = grid.nearest_air(grid.cell_of(*p)); grid.idx(c[0], c[1], c[2]) }).collect();
        let snap_steps = steps.min((steps as f64 * 0.5) as usize); // animation sur la première moitié
        let snap_every = if cfg.snapshots > 0 { (snap_steps / cfg.snapshots).max(1) } else { usize::MAX };
        let n_snap = if cfg.snapshots > 0 && recs.first().map(|r| r.0 == "z").unwrap_or(false) { cfg.snapshots.min(steps.div_ceil(snap_every)) } else { 0 };
        let omega = cfg.freqs.iter().map(|f| 2.0 * PI * f).collect();
        RunSetup { steps, dt, si, exc, dec, omega, tail, recs, pts, snap_every, n_snap }
    }
    /// fenêtre de fin (demi-Hann sur les derniers 15 %)
    pub fn win(&self, n: usize) -> f64 {
        if n + self.tail < self.steps { 1.0 } else { 0.5 * (1.0 + (PI * (n + self.tail - self.steps) as f64 / self.tail as f64).cos()) }
    }
    /// pas où l'on prend une image du plan horizontal
    pub fn is_snap(&self, n: usize) -> bool {
        self.n_snap > 0 && n % self.snap_every == 0 && n / self.snap_every < self.n_snap
    }
    /// facteurs de la DFT décimée (fenêtre × décimation incluses) pour le m-ième pas analysé
    pub fn twiddles(&self, m: usize) -> Vec<Complex32> {
        let n = m * self.dec;
        let t = (n + 1) as f64 * self.dt;
        let w = self.win(n) * self.dec as f64;
        self.omega.iter().map(|om| { let a = -om * t; Complex32::new((a.cos() * w) as f32, (a.sin() * w) as f32) }).collect()
    }
}

/// Mise en forme des résultats bruts (DFT des plans, séries aux points, images).
pub fn finalize(grid: &Grid, cfg: &FdtdConfig, su: RunSetup, src: [f64; 3], accs: Vec<Vec<Complex32>>, pts_ts: Vec<Vec<f32>>, snapshots: Vec<Vec<f32>>, t0: std::time::Instant, device: String) -> FdtdResult {
    let (dx, dt, nf) = (grid.dx, su.dt, cfg.freqs.len());
    let omega = &su.omega;
    // spectre exact (non décimé) de l'excitation, pour la normalisation
    let mut gspec = vec![C64::new(0.0, 0.0); nf];
    for (n, &e) in su.exc.iter().enumerate() {
        let t = (n + 1) as f64 * dt;
        for k in 0..nf {
            gspec[k] += C64::from_polar(e as f64, -omega[k] * t);
        }
    }
    // p(1 m, champ libre) d'un monopôle injecté : G(f) · dx³ / (c² dt² 4π)
    let pref: Vec<C64> = gspec.iter().map(|g| g * dx.powi(3) / (C0 * C0 * dt * dt * 4.0 * PI)).collect();
    let planes = su
        .recs
        .iter()
        .zip(accs)
        .map(|((axis, coord, nu, nv, cells), acc)| {
            let mut h = vec![vec![Complex32::new(f32::NAN, f32::NAN); cells.len()]; nf];
            for (j, &ci) in cells.iter().enumerate() {
                if grid.cls[ci] == SOLID {
                    continue;
                }
                for k in 0..nf {
                    let v = acc[j * nf + k];
                    let hv = C64::new(v.re as f64, v.im as f64) / pref[k];
                    h[k][j] = Complex32::new(hv.re as f32, hv.im as f32);
                }
            }
            PlaneResult { axis: (*axis).into(), coord: *coord, nu: *nu, nv: *nv, du: dx, h }
        })
        .collect();
    // points : DFT pleine résolution, fenêtrée
    let points_h = pts_ts
        .par_iter()
        .map(|ts| {
            (0..nf)
                .map(|k| {
                    let mut acc = C64::new(0.0, 0.0);
                    for (n, &v) in ts.iter().enumerate() {
                        acc += C64::from_polar(v as f64 * su.win(n), -omega[k] * (n + 1) as f64 * dt);
                    }
                    acc / pref[k]
                })
                .collect()
        })
        .collect();
    FdtdResult {
        source: src,
        freqs: cfg.freqs.clone(),
        dx,
        dt,
        dims: [grid.nx, grid.ny, grid.nz],
        steps: su.steps,
        planes,
        points_h,
        points_ir: pts_ts,
        snapshots,
        snapshot_dt: if su.n_snap > 0 { su.snap_every as f64 * dt } else { 0.0 },
        compute_seconds: t0.elapsed().as_secs_f64(),
        device,
    }
}

/// Calcul FDTD : sur le GPU (Vulkan) si disponible et autorisé (SOUNDSIM_GPU = auto | off | force),
/// sinon sur le CPU (rayon).
pub fn run(grid: &Grid, cfg: &FdtdConfig, src: [f64; 3], progress: &(dyn Fn(f64) + Sync)) -> FdtdResult {
    #[cfg(feature = "gpu")]
    {
        match crate::fdtd_gpu::run_gpu(grid, cfg, src, progress) {
            Ok(Some(r)) => return r,
            Ok(None) => {}
            Err(e) => eprintln!("FDTD GPU indisponible, calcul sur le CPU : {e}"),
        }
    }
    run_cpu(grid, cfg, src, progress)
}

pub fn run_cpu(grid: &Grid, cfg: &FdtdConfig, src: [f64; 3], progress: &(dyn Fn(f64) + Sync)) -> FdtdResult {
    let t0 = std::time::Instant::now();
    let su = RunSetup::new(grid, cfg, src);
    let (nx, ny, nz) = (grid.nx, grid.ny, grid.nz);
    let plane = nx * ny;
    let l2 = (grid.lambda * grid.lambda) as f32;
    let steps = su.steps;
    let nf = cfg.freqs.len();
    let mut accs: Vec<Vec<Complex32>> = su.recs.iter().map(|r| vec![Complex32::new(0.0, 0.0); r.4.len() * nf]).collect();
    let mut pts_ts: Vec<Vec<f32>> = vec![Vec::with_capacity(steps); su.pts.len()];
    let mut snapshots: Vec<Vec<f32>> = vec![];
    let mut p_now = vec![0f32; nx * ny * nz];
    let mut p_prev = vec![0f32; nx * ny * nz];
    let cls = &grid.cls;
    let table = &grid.table;
    for n in 0..steps {
        // mise à jour : p_prev <- p_next
        {
            let pn = &p_now;
            p_prev.par_chunks_mut(plane).enumerate().for_each(|(z, out)| {
                if z == 0 || z == nz - 1 {
                    return;
                }
                let base = z * plane;
                for y in 1..ny - 1 {
                    let row = y * nx;
                    for x in 1..nx - 1 {
                        let i = base + row + x;
                        let c = cls[i];
                        if c == SOLID {
                            continue;
                        }
                        let s = pn[i - 1] + pn[i + 1] + pn[i - nx] + pn[i + nx] + pn[i - plane] + pn[i + plane];
                        let o = row + x;
                        if c == 0 {
                            out[o] = (2.0 - 6.0 * l2) * pn[i] + l2 * s - out[o];
                        } else {
                            let t = table[c as usize];
                            out[o] = (t[0] * pn[i] + t[1] * s + (t[2] - 1.0) * out[o]) / (1.0 + t[2]);
                        }
                    }
                }
            });
        }
        std::mem::swap(&mut p_now, &mut p_prev);
        // source douce (ajoutée à p^{n+1})
        p_now[su.si] += su.exc[n];
        for (k, &i) in su.pts.iter().enumerate() {
            pts_ts[k].push(p_now[i]);
        }
        // analyse DFT décimée (temps de p^{n+1} = (n+1) dt)
        if n % su.dec == 0 {
            let tw = su.twiddles(n / su.dec);
            let pn = &p_now;
            for (r, acc) in su.recs.iter().zip(accs.iter_mut()) {
                acc.par_chunks_mut(nf).zip(r.4.par_iter()).for_each(|(acc, &ci)| {
                    let v = pn[ci];
                    if v != 0.0 {
                        for k in 0..nf {
                            acc[k] += tw[k] * v;
                        }
                    }
                });
            }
        }
        if su.is_snap(n) {
            snapshots.push(su.recs[0].4.iter().map(|&ci| p_now[ci]).collect());
        }
        if n % 200 == 0 {
            progress(n as f64 / steps as f64);
        }
    }
    progress(1.0);
    let device = format!("CPU ({} threads)", rayon::current_num_threads());
    finalize(grid, cfg, su, src, accs, pts_ts, snapshots, t0, device)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Champ libre approché (grand domaine ouvert, sol absorbant) : |H| à r ≈ 1/r.
    #[test]
    fn free_field_amplitude() {
        let scene = Scene {
            size: [8.0, 8.0, 8.0],
            faces: [
                Face::Wall { material: 0 }, Face::Open, Face::Wall { material: 0 }, Face::Open, Face::Wall { material: 0 }, Face::Open,
            ],
            materials: vec![Material { name: "absorbant".into(), absorption: 1.0 }],
            obstacles: vec![],
        };
        let cfg = FdtdConfig { fmax: 300.0, ppw: 10.0, duration: 0.02, freqs: vec![150.0, 200.0, 250.0], planes_z: vec![], planes_y: vec![], points: vec![[4.0, 6.0, 4.0]], snapshots: 0, sponge_m: 1.0 };
        let g = Grid::build(&scene, &cfg).unwrap();
        let r = run(&g, &cfg, [4.0, 4.0, 4.0], &|_| {});
        // distance effective entre centres de cellules
        let a = g.center(g.cell_of([4.0, 4.0, 4.0]));
        let b = g.center(g.cell_of([4.0, 6.0, 4.0]));
        let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        for (k, h) in r.points_h[0].iter().enumerate() {
            let expect = 1.0 / d;
            let err_db = 20.0 * (h.norm() / expect).log10();
            assert!(err_db.abs() < 1.0, "f={} |H|={} attendu {} ({err_db:.2} dB)", r.freqs[k], h.norm(), expect);
        }
    }
}

#[cfg(test)]
mod room_tests {
    use super::*;
    /// Salle 5 × 4 × 2,5 m peu absorbante : premier mode axial à c/2L = 34,3 Hz.
    #[test]
    fn first_axial_mode() {
        let w = || Face::Wall { material: 0 };
        let scene = Scene { size: [5.0, 4.0, 2.5], faces: [w(), w(), w(), w(), w(), w()], materials: vec![Material { name: "béton".into(), absorption: 0.05 }], obstacles: vec![] };
        let freqs: Vec<f64> = (0..60).map(|i| 25.0 + i as f64 * 0.5).collect();
        let cfg = FdtdConfig { fmax: 120.0, ppw: 10.0, duration: 2.0, freqs: freqs.clone(), planes_z: vec![1.2], planes_y: vec![], points: vec![[4.8, 2.0, 1.2]], snapshots: 0, sponge_m: 1.0 };
        let g = Grid::build(&scene, &cfg).unwrap();
        let r = run(&g, &cfg, [0.2, 2.0, 1.2], &|_| {});
        let h = &r.points_h[0];
        let (imax, _) = h.iter().enumerate().max_by(|a, b| a.1.norm().partial_cmp(&b.1.norm()).unwrap()).unwrap();
        let fpk = freqs[imax];
        assert!((fpk - 34.3).abs() < 1.5, "pic à {fpk} Hz");
        assert_eq!(r.planes[0].h.len(), freqs.len());
    }
}

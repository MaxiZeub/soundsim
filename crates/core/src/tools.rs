//! Outils système : alignement automatique des voies, SPL max et limiteurs, score d'uniformité.
use crate::acoustics::spl;
use crate::filter::chain_eval;
use crate::freq::FreqGrid;
use crate::system::{cabinet_response, prepare, FdtdSet, Project};
use crate::C64;
use serde::Serialize;
use std::f64::consts::PI;

/// Réponse complexe de chaque sortie du processeur (somme de ses caissons) aux points demandés.
/// Retour : (id sortie, [point][f]). La sortie "" regroupe les caissons branchés en direct.
pub fn output_responses(p: &Project, fd: Option<&FdtdSet>, pts: &[([f64; 3], Option<usize>)], freqs: &[f64]) -> Result<Vec<(String, Vec<Vec<C64>>)>, String> {
    let srcs = prepare(p, freqs)?;
    let atm = p.environment.atmos();
    let mut ids: Vec<String> = vec![];
    for s in &srcs {
        if !ids.contains(&s.output) {
            ids.push(s.output.clone());
        }
    }
    Ok(ids
        .into_iter()
        .map(|id| {
            let h = pts
                .iter()
                .map(|(pos, li)| {
                    freqs
                        .iter()
                        .enumerate()
                        .map(|(k, &f)| srcs.iter().filter(|s| s.output == id).map(|s| s.a[k] * crate::system::h_source_pub(p, s, fd, *pos, *li, f, &atm)).sum())
                        .collect()
                })
                .collect();
            (id, h)
        })
        .collect())
}

fn listener_pts(p: &Project, which: &[usize]) -> Vec<([f64; 3], Option<usize>)> {
    let idx: Vec<usize> = if which.is_empty() { (0..p.listeners.len()).collect() } else { which.to_vec() };
    idx.into_iter().filter(|&i| i < p.listeners.len()).map(|i| (p.listeners[i].position, Some(i))).collect()
}

#[derive(Serialize, Clone, Debug)]
pub struct AlignOut {
    pub id: String,
    pub name: String,
    /// coupure avec la voie précédente (Hz) ; None pour la voie de référence
    pub xover_hz: Option<f64>,
    pub delay_ms: f64,
    pub invert: bool,
    pub delay_before_ms: f64,
    pub invert_before: bool,
    /// écart de phase avec les voies déjà alignées à la coupure (°), avant / après
    pub phase_before_deg: Option<f64>,
    pub phase_after_deg: Option<f64>,
    /// sommation à la coupure : |A+B| / (|A|+|B|) en dB (0 = parfaitement en phase), avant / après
    pub sum_before_db: Option<f64>,
    pub sum_after_db: Option<f64>,
}

/// Alignement des voies, de la plus grave à la plus aiguë : pour chaque voie, délai (±1 période
/// de la coupure, pas de 0,02 ms) et polarité qui maximisent l'énergie sommée sur ±¾ d'octave autour
/// de la coupure, moyennée sur les points d'écoute choisis. Les délais finaux sont ramenés à ≥ 0.
pub fn align(p: &Project, fd: Option<&FdtdSet>, which: &[usize]) -> Result<Vec<AlignOut>, String> {
    let pts = listener_pts(p, which);
    if pts.is_empty() {
        return Err("aucun point d'écoute".into());
    }
    let freqs = FreqGrid::new(20.0, 20000.0, 48).freqs();
    let resp = output_responses(p, fd, &pts, &freqs)?;
    let mut outs: Vec<(&crate::system::Output, Vec<Vec<C64>>)> = resp
        .into_iter()
        .filter_map(|(id, h)| p.outputs.iter().find(|o| o.id == id && !o.mute).map(|o| (o, h)))
        .collect();
    outs.sort_by(|a, b| a.0.band().0.partial_cmp(&b.0.band().0).unwrap());
    if outs.is_empty() {
        return Err("aucune sortie du processeur n'a de caisson actif".into());
    }
    let mut acc: Vec<Vec<C64>> = outs[0].1.clone();
    let mut res = vec![AlignOut {
        id: outs[0].0.id.clone(), name: outs[0].0.name.clone(), xover_hz: None, delay_ms: outs[0].0.delay_ms, invert: outs[0].0.invert,
        delay_before_ms: outs[0].0.delay_ms, invert_before: outs[0].0.invert, phase_before_deg: None, phase_after_deg: None, sum_before_db: None, sum_after_db: None,
    }];
    let mut rel = vec![0.0f64];
    for k in 1..outs.len() {
        let (o, h) = (&outs[k].0, &outs[k].1);
        let prev_hi = outs[k - 1].0.band().1;
        let lo = o.band().0;
        let fc = if prev_hi < 19000.0 && lo > 21.0 { (prev_hi * lo).sqrt() } else if lo > 21.0 { lo } else { prev_hi };
        let ks: Vec<usize> = (0..freqs.len()).filter(|&i| freqs[i] >= fc / 2f64.powf(0.75) && freqs[i] <= fc * 2f64.powf(0.75)).collect();
        let kc = (0..freqs.len()).min_by(|&a, &b| (freqs[a] - fc).abs().partial_cmp(&(freqs[b] - fc).abs()).unwrap()).unwrap();
        let stats = |tau: f64, pol: f64| -> (f64, f64, f64) {
            // énergie sur la zone, phase et sommation à fc (moyennes sur les points)
            let mut e = 0.0;
            let (mut ph, mut sm) = (C64::new(0.0, 0.0), 0.0);
            for (a, b) in acc.iter().zip(h) {
                for &i in &ks {
                    let bb = b[i] * pol * C64::from_polar(1.0, -2.0 * PI * freqs[i] * tau);
                    e += (a[i] + bb).norm_sqr();
                }
                let bb = b[kc] * pol * C64::from_polar(1.0, -2.0 * PI * freqs[kc] * tau);
                ph += a[kc] * bb.conj() / (a[kc].norm() * bb.norm()).max(1e-30);
                sm += 20.0 * ((a[kc] + bb).norm() / (a[kc].norm() + bb.norm()).max(1e-30)).log10();
            }
            (e, ph.arg().to_degrees(), sm / acc.len() as f64)
        };
        let span = (1.5 / fc).max(0.005);
        let n = (span / 2e-5).round() as i64;
        let mut best = (f64::MIN, 0.0, 1.0);
        let mut cands = vec![];
        for pol in [1.0, -1.0] {
            for j in -n..=n {
                let tau = j as f64 * 2e-5;
                let (e, _, _) = stats(tau, pol);
                cands.push((e, tau, pol));
                if e > best.0 {
                    best = (e, tau, pol);
                }
            }
        }
        // à énergie quasi égale (≤ 0,1 dB), on préfère le plus petit délai et la polarité d'origine
        let thr = best.0 * 10f64.powf(-0.01);
        let (_, tau, pol) = cands
            .into_iter()
            .filter(|c| c.0 >= thr)
            .min_by(|a, b| (a.1.abs() + if a.2 < 0.0 { 1e-4 } else { 0.0 }).partial_cmp(&(b.1.abs() + if b.2 < 0.0 { 1e-4 } else { 0.0 })).unwrap())
            .unwrap();
        let (_, ph0, s0) = stats(0.0, 1.0);
        let (_, ph1, s1) = stats(tau, pol);
        for (a, b) in acc.iter_mut().zip(h) {
            for i in 0..freqs.len() {
                a[i] += b[i] * pol * C64::from_polar(1.0, -2.0 * PI * freqs[i] * tau);
            }
        }
        rel.push(tau * 1e3);
        let inv = if pol < 0.0 { !o.invert } else { o.invert };
        res.push(AlignOut {
            id: o.id.clone(), name: o.name.clone(), xover_hz: Some(fc), delay_ms: o.delay_ms + tau * 1e3, invert: inv, delay_before_ms: o.delay_ms, invert_before: o.invert,
            phase_before_deg: Some(ph0), phase_after_deg: Some(ph1), sum_before_db: Some(s0), sum_after_db: Some(s1),
        });
    }
    let m = res.iter().map(|r| r.delay_ms).fold(f64::INFINITY, f64::min);
    for r in res.iter_mut() {
        r.delay_ms = ((r.delay_ms - m) * 100.0).round() / 100.0;
    }
    Ok(res)
}

#[derive(Serialize, Clone, Debug)]
pub struct LimitSource {
    pub name: String,
    pub cabinet: String,
    /// tension max aux bornes de l'ampli pour cette voie (V RMS sinus) et crête
    pub v_rms: f64,
    pub v_peak: f64,
    /// fréquence et cause de la limite la plus contraignante (Xmax, Pe, ampli)
    pub limit_hz: f64,
    pub cause: String,
    /// puissance correspondante sur l'impédance minimale dans la bande (W)
    pub watts: f64,
}

#[derive(Serialize, Clone, Debug)]
pub struct LimitOut {
    pub id: String,
    pub name: String,
    /// marge de niveau disponible par rapport aux réglages actuels (dB)
    pub headroom_db: f64,
    /// seuil conseillé à la sortie du processeur (dBu), si le gain de l'ampli est connu
    pub threshold_dbu: Option<f64>,
    pub sources: Vec<LimitSource>,
    pub warnings: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct LimitResult {
    pub outputs: Vec<LimitOut>,
    pub freqs: Vec<f64>,
    /// SPL max (sinus, chaque voie à son limiteur) [point][f]
    pub points: Vec<(String, Vec<f64>)>,
    /// SPL actuel aux mêmes points
    pub points_now: Vec<(String, Vec<f64>)>,
}

/// SPL max réel : pour chaque caisson, tension max par fréquence = min(Xmax, Pe, ampli) ; chaque voie
/// monte jusqu'à ce que l'un de ses caissons atteigne sa limite (sinus, cas le plus défavorable).
pub fn limits(p: &Project, fd: Option<&FdtdSet>, which: &[usize]) -> Result<LimitResult, String> {
    let freqs = FreqGrid::new(20.0, 20000.0, 12).freqs();
    let mut lim_db: std::collections::HashMap<String, f64> = Default::default();
    let mut outs = vec![];
    for o in p.outputs.iter().filter(|o| !o.mute) {
        let srcs: Vec<_> = p.sources.iter().filter(|s| s.enabled && s.output_id.as_deref() == Some(o.id.as_str())).collect();
        if srcs.is_empty() {
            continue;
        }
        let (blo, bhi) = o.band();
        let mut lsrc = vec![];
        let mut warnings = vec![];
        let mut l_min = f64::INFINITY;
        for s in &srcs {
            let cab = p.cabinets.iter().find(|c| c.id == s.cabinet_id).ok_or("caisson introuvable")?;
            let r = cabinet_response(p, cab, &freqs, s.volts, None)?;
            let d = p.drivers.iter().find(|d| d.id == cab.driver_id);
            let ts = d.and_then(|d| d.complete().ok());
            let n = cab.speaker.n_drivers.max(1) as f64;
            let (xmax, pe, re) = ts.as_ref().map(|t| (t.xmax, t.pe, t.re)).unwrap_or((0.0, 0.0, 8.0));
            if cab.measured.is_none() && xmax <= 0.0 {
                warnings.push(format!("{} : Xmax inconnu, limite d'excursion ignorée", cab.name));
            }
            if pe <= 0.0 {
                warnings.push(format!("{} : Pe inconnue, limite thermique ignorée", cab.name));
            }
            if s.amp_vmax.is_none() {
                warnings.push(format!("{} : tension max de l'ampli non renseignée", s.name));
            }
            let mut best = (f64::INFINITY, 0.0, String::new());
            let mut zmin = f64::INFINITY;
            for (k, &f) in freqs.iter().enumerate() {
                let hc = (o.eval(f) * chain_eval(&s.filters, f)).norm() * 10f64.powf(s.gain_db / 20.0);
                if hc < 1e-3 {
                    continue; // hors bande (< −60 dB)
                }
                if f >= blo / 1.5 && f <= bhi * 1.5 {
                    zmin = zmin.min(r.z_mag[k]);
                }
                let mut cands = vec![];
                if xmax > 0.0 && r.excursion_mm[k] > 0.0 && cab.measured.is_none() {
                    cands.push((s.volts * xmax * 1e3 / r.excursion_mm[k], "excursion (Xmax)"));
                }
                if pe > 0.0 {
                    let v = (pe * re).sqrt();
                    cands.push((match cab.speaker.wiring { crate::enclosure::Wiring::Parallel => v, crate::enclosure::Wiring::Series => v * n }, "thermique (Pe)"));
                }
                if let Some(va) = s.amp_vmax {
                    cands.push((va, "ampli"));
                }
                for (v, c) in cands {
                    // gain de niveau L tel que L · volts · |H| = v
                    let l = v / (s.volts * hc);
                    if l < best.0 {
                        best = (l, f, c.to_string());
                    }
                }
            }
            if !best.0.is_finite() {
                continue;
            }
            l_min = l_min.min(best.0);
            let v_rms = best.0 * s.volts;
            lsrc.push(LimitSource { name: s.name.clone(), cabinet: cab.name.clone(), v_rms, v_peak: v_rms * 2f64.sqrt(), limit_hz: best.1, cause: best.2, watts: if zmin.is_finite() { v_rms * v_rms / zmin } else { f64::NAN } });
        }
        if !l_min.is_finite() {
            warnings.push("aucune limite connue (ni Xmax, ni Pe, ni tension d'ampli) : niveau actuel conservé".into());
            outs.push(LimitOut { id: o.id.clone(), name: o.name.clone(), headroom_db: f64::NAN, threshold_dbu: None, sources: vec![], warnings });
            continue;
        }
        // tous les caissons de la voie montent ensemble : seuil = le plus contraignant
        for ls in lsrc.iter_mut() {
            let s = srcs.iter().find(|s| s.name == ls.name).unwrap();
            ls.v_rms = l_min * s.volts;
            ls.v_peak = ls.v_rms * 2f64.sqrt();
        }
        let threshold_dbu = o.amp_gain_db.map(|g| 20.0 * (lsrc.iter().map(|l| l.v_rms).fold(f64::INFINITY, f64::min) / 0.775).log10() - g);
        lim_db.insert(o.id.clone(), 20.0 * l_min.log10());
        outs.push(LimitOut { id: o.id.clone(), name: o.name.clone(), headroom_db: 20.0 * l_min.log10(), threshold_dbu, sources: lsrc, warnings });
    }
    let pts = listener_pts(p, which);
    let resp = output_responses(p, fd, &pts, &freqs)?;
    let mut points = vec![];
    let mut points_now = vec![];
    for (j, (_, li)) in pts.iter().enumerate() {
        let name = li.map(|i| p.listeners[i].name.clone()).unwrap_or_default();
        let mx: Vec<f64> = (0..freqs.len())
            .map(|k| spl(resp.iter().map(|(id, h)| h[j][k] * 10f64.powf(lim_db.get(id).copied().unwrap_or(0.0) / 20.0)).sum::<C64>().norm()))
            .collect();
        let now: Vec<f64> = (0..freqs.len()).map(|k| spl(resp.iter().map(|(_, h)| h[j][k]).sum::<C64>().norm())).collect();
        points.push((name.clone(), mx));
        points_now.push((name, now));
    }
    Ok(LimitResult { outputs: outs, freqs, points, points_now })
}

#[derive(Serialize, Clone, Debug)]
pub struct Uniformity {
    pub band: String,
    pub cells: usize,
    /// moyenne énergétique, médiane, écart-type, percentiles 5 / 95 (dB SPL)
    pub mean: f64,
    pub median: f64,
    pub std: f64,
    pub p5: f64,
    pub p95: f64,
    /// part de la surface à ±3 dB et ±6 dB de la médiane (%)
    pub within3: f64,
    pub within6: f64,
}

/// Statistiques d'uniformité d'une carte (dB) sur les cellules retenues.
pub fn uniformity(band: &str, v: &[f32], mask: &[bool]) -> Uniformity {
    let mut x: Vec<f64> = v.iter().zip(mask).filter(|(a, m)| **m && a.is_finite()).map(|(a, _)| *a as f64).collect();
    x.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = x.len();
    if n == 0 {
        return Uniformity { band: band.into(), cells: 0, mean: f64::NAN, median: f64::NAN, std: f64::NAN, p5: f64::NAN, p95: f64::NAN, within3: 0.0, within6: 0.0 };
    }
    let q = |t: f64| x[((n - 1) as f64 * t).round() as usize];
    let med = q(0.5);
    let m_lin = x.iter().map(|d| 10f64.powf(d / 10.0)).sum::<f64>() / n as f64;
    let avg = x.iter().sum::<f64>() / n as f64;
    let std = (x.iter().map(|d| (d - avg).powi(2)).sum::<f64>() / n as f64).sqrt();
    let w = |t: f64| 100.0 * x.iter().filter(|d| (*d - med).abs() <= t).count() as f64 / n as f64;
    Uniformity { band: band.into(), cells: n, mean: 10.0 * m_lin.log10(), median: med, std, p5: q(0.05), p95: q(0.95), within3: w(3.0), within6: w(6.0) }
}

/// Masque des cellules de la carte : zones de public s'il y en a, sinon tout le sol hors 1 m autour des caissons.
pub fn map_mask(p: &Project, nx: usize, ny: usize, step: f64) -> Vec<bool> {
    let zones: Vec<[f64; 4]> = p.audience.iter().filter_map(|c| c.zone).collect();
    (0..nx * ny)
        .map(|i| {
            let (x, y) = ((i % nx) as f64 * step + step / 2.0, (i / nx) as f64 * step + step / 2.0);
            if !zones.is_empty() {
                zones.iter().any(|z| x >= z[0].min(z[2]) && x <= z[0].max(z[2]) && y >= z[1].min(z[3]) && y <= z[1].max(z[3]))
            } else {
                p.sources.iter().filter(|s| s.enabled).all(|s| (s.position[0] - x).hypot(s.position[1] - y) > 1.0)
            }
        })
        .collect()
}

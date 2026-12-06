//! Modèles de caissons à constantes localisées + pavillon (matrices de transfert, Webster / onde plane).
use crate::acoustics::{zrad_piston, C0, RHO};
use crate::driver::TsFull;
use crate::C64;
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, SQRT_2};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Flare {
    /// section varie exponentiellement
    Exp,
    /// pavillon conique : √S linéaire
    Con,
    /// section linéaire
    Lin,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HornSegment {
    /// m
    pub length: f64,
    /// m²
    pub s_in: f64,
    /// m²
    pub s_out: f64,
    #[serde(default = "default_flare")]
    pub flare: Flare,
}
fn default_flare() -> Flare {
    Flare::Exp
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Enclosure {
    /// Baffle infini (référence)
    #[default]
    InfiniteBaffle,
    /// Boîte close. vb en m³, ql pertes (7 = peu, 3 = beaucoup d'absorbant)
    Sealed { vb: f64, #[serde(default = "ql_default")] ql: f64 },
    /// Bass-reflex. fb (Hz) ou port_length (m) ; port_area m²
    Vented {
        vb: f64,
        port_area: f64,
        #[serde(default)]
        fb: Option<f64>,
        #[serde(default)]
        port_length: Option<f64>,
        #[serde(default = "ql_default")]
        ql: f64,
    },
    /// Passe-bande 4e ordre : chambre arrière close, chambre avant accordée
    Bandpass4 { v_rear: f64, v_front: f64, port_area: f64, fb: f64, #[serde(default = "ql_default")] ql: f64 },
    /// Pavillon avant (type Hornresp) : chambre arrière close, chambre avant, pavillon par segments
    FrontHorn { v_rear: f64, v_front: f64, segments: Vec<HornSegment> },
    /// Pavillon « tapped horn » : arrière du cône à la gorge (avec chambre v_throat),
    /// avant du cône injecté au point P ; segments_1 = gorge → P, segments_2 = P → bouche
    TappedHorn {
        #[serde(default)]
        v_throat: f64,
        segments_1: Vec<HornSegment>,
        segments_2: Vec<HornSegment>,
    },
}
fn ql_default() -> f64 {
    7.0
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Wiring {
    #[default]
    Parallel,
    Series,
}

/// Un caisson complet : HP × n dans une enceinte.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Speaker {
    pub enclosure: Enclosure,
    #[serde(default = "one")]
    pub n_drivers: usize,
    #[serde(default)]
    pub wiring: Wiring,
}
fn one() -> usize {
    1
}

/// Résultat d'une simulation de caisson pour une tension donnée.
#[derive(Clone, Debug, Serialize)]
pub struct SpeakerResponse {
    pub freqs: Vec<f64>,
    /// dB SPL à 1 m, demi-espace (2π), dans l'axe
    pub spl: Vec<f64>,
    /// degrés
    pub phase: Vec<f64>,
    /// |Z| vu par l'ampli (Ω)
    pub z_mag: Vec<f64>,
    pub z_phase: Vec<f64>,
    /// débattement crête (mm)
    pub excursion_mm: Vec<f64>,
    /// vitesse d'air crête dans l'évent (m/s), si évent
    pub port_velocity: Vec<f64>,
    /// SPL max (dB, 2π, 1 m) limité par Xmax, Pe et la tension ampli fournie
    pub spl_max: Vec<f64>,
    /// Pression complexe à 1 m en champ libre 4π (Pa) — utilisée par le moteur système / 3D
    #[serde(skip)]
    pub p1m_free: Vec<C64>,
    /// Aire de la surface rayonnante principale (m²), pour la directivité piston
    pub radiating_area: f64,
    /// Tension utilisée (V RMS)
    pub volts: f64,
}

impl Speaker {
    pub fn simulate(&self, ts: &TsFull, freqs: &[f64], volts: f64, amp_volts_max: Option<f64>) -> SpeakerResponse {
        let n = self.n_drivers.max(1) as f64;
        let mmd = ts.mmd();
        let sd = ts.sd;
        let sdn = n * sd;
        let v_drv = match self.wiring {
            Wiring::Parallel => volts,
            Wiring::Series => volts / n,
        };
        let mut out = SpeakerResponse {
            freqs: freqs.to_vec(),
            spl: vec![],
            phase: vec![],
            z_mag: vec![],
            z_phase: vec![],
            excursion_mm: vec![],
            port_velocity: vec![],
            spl_max: vec![],
            p1m_free: vec![],
            radiating_area: sdn,
            volts,
        };
        let horn_mats: Option<Vec<[C64; 4]>> = match &self.enclosure {
            Enclosure::FrontHorn { segments, .. } => Some(freqs.iter().map(|f| horn_tmatrix(segments, *f)).collect()),
            _ => None,
        };
        let th_mats: Option<Vec<([C64; 4], [C64; 4])>> = match &self.enclosure {
            Enclosure::TappedHorn { segments_1, segments_2, .. } => Some(freqs.iter().map(|f| (horn_tmatrix(segments_1, *f), horn_tmatrix(segments_2, *f))).collect()),
            _ => None,
        };
        let comp = |v: f64| v / (RHO * C0 * C0); // compliance acoustique
        for (fi, &f) in freqs.iter().enumerate() {
            let w = 2.0 * PI * f;
            let jw = C64::new(0.0, w);
            let ze = C64::new(ts.re, w * ts.le);
            let zmd = C64::new(ts.rms, 0.0) + jw * mmd + 1.0 / (jw * ts.cms);
            let zr_cone = zrad_piston(sdn, f);
            // charges acoustiques (pour l'ensemble des n HP) : face avant / arrière
            // et fonctions donnant les débits rayonnés à partir du débit cône U
            let (zaf, zab, kind): (C64, C64, Rad) = match &self.enclosure {
                Enclosure::InfiniteBaffle => (zr_cone, zr_cone, Rad::Cone),
                Enclosure::Sealed { vb, ql } => {
                    let cab = comp(*vb);
                    let rab = ql / (2.0 * PI * ts.fs * cab).max(1e-9); // pertes ~ ql
                    let zb = par(1.0 / (jw * cab), C64::new(rab * 10.0, 0.0));
                    (zr_cone, zb, Rad::Cone)
                }
                Enclosure::Vented { vb, port_area, fb, port_length, ql } => {
                    let cab = comp(*vb);
                    let a = (port_area / PI).sqrt();
                    let map = match (port_length, fb) {
                        (Some(l), _) => RHO * (l + 0.85 * a) / port_area,
                        (None, Some(fb)) => (1.0 / ((2.0 * PI * fb).powi(2) * cab) - 8.0 * RHO / (3.0 * PI * PI * a)).max(1e-3),
                        _ => RHO * 0.2 / port_area,
                    };
                    let fbx = 1.0 / (2.0 * PI * ((map + 8.0 * RHO / (3.0 * PI * PI * a)) * cab).sqrt());
                    let ral = ql / (2.0 * PI * fbx * cab);
                    let zb = par(1.0 / (jw * cab), C64::new(ral, 0.0));
                    let zp = jw * map + zrad_piston(*port_area, f);
                    (zr_cone, par(zb, zp), Rad::Port { zb, zp, sign: -1.0, cone: true, area: *port_area })
                }
                Enclosure::Bandpass4 { v_rear, v_front, port_area, fb, ql } => {
                    let cr = comp(*v_rear);
                    let cf = comp(*v_front);
                    let a = (port_area / PI).sqrt();
                    let map = (1.0 / ((2.0 * PI * fb).powi(2) * cf) - 8.0 * RHO / (3.0 * PI * PI * a)).max(1e-3);
                    let ral = ql / (2.0 * PI * fb * cf);
                    let zf = par(1.0 / (jw * cf), C64::new(ral, 0.0));
                    let zp = jw * map + zrad_piston(*port_area, f);
                    (par(zf, zp), 1.0 / (jw * cr), Rad::Port { zb: zf, zp, sign: 1.0, cone: false, area: *port_area })
                }
                Enclosure::FrontHorn { v_rear, v_front, segments } => {
                    let m = horn_mats.as_ref().unwrap()[fi];
                    let s_mouth = segments.last().map(|s| s.s_out).unwrap_or(sdn);
                    let zm = zrad_piston(s_mouth, f);
                    let zt = (m[0] * zm + m[1]) / (m[2] * zm + m[3]);
                    let zfc = 1.0 / (jw * comp(*v_front).max(1e-9));
                    let zr = 1.0 / (jw * comp(*v_rear).max(1e-9));
                    (par(zt, zfc), zr, Rad::Horn { zt, c: m[2], d: m[3], zm, area: s_mouth })
                }
                Enclosure::TappedHorn { v_throat, segments_1, segments_2 } => {
                    let (m1, m2) = th_mats.as_ref().unwrap()[fi];
                    let s_mouth = segments_2.last().or(segments_1.last()).map(|s| s.s_out).unwrap_or(sdn);
                    let zm = zrad_piston(s_mouth, f);
                    let one = C64::new(1.0, 0.0);
                    // impédance d'entrée de la section 2 vue du point P
                    let z2 = (m2[0] * zm + m2[1]) / (m2[2] * zm + m2[3]);
                    let yrc = jw * comp(*v_throat);
                    // débit U1 (section 1, vers P) pour un débit cône U = 1
                    let u1 = -(one + m1[2] * z2 + yrc * m1[0] * z2) / (m1[2] * z2 + m1[3] + yrc * (m1[0] * z2 + m1[1]));
                    let pp = z2 * (u1 + one);
                    let p0 = m1[0] * pp + m1[1] * u1;
                    let za = pp - p0; // charge acoustique nette (avant − arrière) par unité de débit
                    let um = (u1 + one) / (m2[2] * zm + m2[3]); // débit bouche par unité de U
                    (za, C64::new(0.0, 0.0), Rad::Tapped { um, area: s_mouth })
                }
            };
            let zm_tot = zmd + (zaf + zab) * (n * sd * sd);
            let zin = ze + ts.bl * ts.bl / zm_tot; // par HP
            let i = v_drv / zin;
            let u = ts.bl * i / zm_tot; // vitesse cône
            let ucone = u * sdn; // débit total
            let (utot, uport) = match kind {
                Rad::Cone => (ucone, None),
                Rad::Port { zb, zp, sign, cone, .. } => {
                    let up = ucone * zb / (zb + zp) * sign;
                    (if cone { ucone + up } else { up }, Some(up))
                }
                Rad::Horn { zt, c, d, zm, .. } => {
                    let pt = ucone * zaf;
                    let ut = pt / zt;
                    (ut / (c * zm + d), None)
                }
                Rad::Tapped { um, .. } => (ucone * um, None),
            };
            let area = match kind {
                Rad::Cone => sdn,
                Rad::Port { area, cone, .. } => if cone { sdn } else { area },
                Rad::Horn { area, .. } => area,
                Rad::Tapped { area, .. } => area,
            };
            out.radiating_area = area;
            let p_free = jw * RHO * utot / (4.0 * PI); // 1 m, 4π
            let p_half = p_free * 2.0;
            let zamp = match self.wiring {
                Wiring::Parallel => zin / n,
                Wiring::Series => zin * n,
            };
            let x_pk = SQRT_2 * u.norm() / w;
            out.spl.push(crate::acoustics::spl(p_half.norm()));
            out.phase.push(p_half.arg().to_degrees());
            out.z_mag.push(zamp.norm());
            out.z_phase.push(zamp.arg().to_degrees());
            out.excursion_mm.push(x_pk * 1e3);
            out.port_velocity.push(uport.map(|up| SQRT_2 * up.norm() / match &self.enclosure {
                Enclosure::Vented { port_area, .. } | Enclosure::Bandpass4 { port_area, .. } => *port_area,
                _ => 1.0,
            }).unwrap_or(0.0));
            // limites
            let mut vlim = f64::INFINITY;
            if ts.xmax > 0.0 && x_pk > 0.0 {
                vlim = vlim.min(volts * ts.xmax / x_pk);
            }
            if ts.pe > 0.0 {
                // puissance thermique : Pe sur Re (approx.), par HP
                let v_pe = (ts.pe * ts.re).sqrt();
                let v_pe_tot = match self.wiring { Wiring::Parallel => v_pe, Wiring::Series => v_pe * n };
                vlim = vlim.min(v_pe_tot);
            }
            if let Some(va) = amp_volts_max {
                vlim = vlim.min(va);
            }
            let smax = if vlim.is_finite() { out.spl[fi] + 20.0 * (vlim / volts).log10() } else { f64::NAN };
            out.spl_max.push(smax);
            out.p1m_free.push(p_free);
        }
        out
    }
}

enum Rad {
    Cone,
    Port { zb: C64, zp: C64, sign: f64, cone: bool, area: f64 },
    Horn { zt: C64, c: C64, d: C64, zm: C64, area: f64 },
    Tapped { um: C64, area: f64 },
}

fn par(a: C64, b: C64) -> C64 {
    a * b / (a + b)
}

/// Matrice de transfert [p_in, U_in] = M [p_out, U_out] d'un pavillon découpé en tronçons cylindriques.
pub fn horn_tmatrix(segs: &[HornSegment], f: f64) -> [C64; 4] {
    let k = 2.0 * PI * f / C0;
    let mut a = C64::new(1.0, 0.0);
    let mut b = C64::new(0.0, 0.0);
    let mut c = C64::new(0.0, 0.0);
    let mut d = C64::new(1.0, 0.0);
    for s in segs {
        let nsub = ((s.length / 0.002).ceil() as usize).clamp(4, 2000);
        let dl = s.length / nsub as f64;
        for i in 0..nsub {
            let t0 = i as f64 / nsub as f64;
            let t1 = (i + 1) as f64 / nsub as f64;
            let si = 0.5 * (area_at(s, t0) + area_at(s, t1));
            let zc = RHO * C0 / si;
            let (cs, sn) = ((k * dl).cos(), (k * dl).sin());
            let ea = C64::new(cs, 0.0);
            let eb = C64::new(0.0, zc * sn);
            let ec = C64::new(0.0, sn / zc);
            let ed = C64::new(cs, 0.0);
            let (na, nb, nc, nd) = (a * ea + b * ec, a * eb + b * ed, c * ea + d * ec, c * eb + d * ed);
            a = na; b = nb; c = nc; d = nd;
        }
    }
    [a, b, c, d]
}

pub fn area_at(s: &HornSegment, t: f64) -> f64 {
    match s.flare {
        Flare::Exp => s.s_in * (s.s_out / s.s_in).powf(t),
        Flare::Con => (s.s_in.sqrt() + (s.s_out.sqrt() - s.s_in.sqrt()) * t).powi(2),
        Flare::Lin => s.s_in + (s.s_out - s.s_in) * t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::Driver;
    fn d12() -> TsFull {
        Driver { re: Some(5.5), le: Some(0.4e-3), bl: Some(15.8), fs: Some(61.0), qms: Some(3.1), mms: Some(0.063), sd: Some(0.0551), ..Default::default() }
            .complete()
            .unwrap()
    }
    #[test]
    fn sealed_asymptote_matches_efficiency() {
        let ts = d12();
        let sp = Speaker { enclosure: Enclosure::InfiniteBaffle, n_drivers: 1, wiring: Wiring::Parallel };
        let r = sp.simulate(&ts, &[300.0], 2.83, None);
        // dans la bande passante, ~ sensibilité théorique
        assert!((r.spl[0] - ts.spl_283).abs() < 1.5, "{} vs {}", r.spl[0], ts.spl_283);
    }
    #[test]
    fn horn_12_v3_matches_python_model() {
        // Caisson 12" V3 : gorge 200×200 → 317×350 (230 mm) → 503×600 (460 mm), AR 47 L, AV 1,6 L
        // Référence (modèle Python validé) : moyenne 180–1000 Hz ≈ 105,6 dB / 2,83 V
        let ts = d12();
        let segs = vec![
            HornSegment { length: 0.23, s_in: 0.2 * 0.2, s_out: 0.3172 * 0.35, flare: Flare::Lin },
            HornSegment { length: 0.23, s_in: 0.3172 * 0.35, s_out: 0.503 * 0.6, flare: Flare::Lin },
        ];
        let sp = Speaker { enclosure: Enclosure::FrontHorn { v_rear: 0.047, v_front: 0.0016, segments: segs }, n_drivers: 1, wiring: Wiring::Parallel };
        let fr = crate::freq::FreqGrid::new(180.0, 1000.0, 48).freqs();
        let r = sp.simulate(&ts, &fr, 2.83, None);
        let m: f64 = r.spl.iter().sum::<f64>() / r.spl.len() as f64;
        assert!((m - 105.6).abs() < 1.0, "moyenne {m}");
    }
    #[test]
    fn tapped_horn_reduces_to_front_horn_when_p_is_at_throat() {
        // avec segments_1 très court et fermé, un tapped horn doit ressembler à un pavillon avant à petite chambre AR
        let ts = d12();
        let segs = vec![HornSegment { length: 0.6, s_in: 0.05, s_out: 0.3, flare: Flare::Exp }];
        let fr = vec![150.0, 300.0, 600.0];
        let fh = Speaker { enclosure: Enclosure::FrontHorn { v_rear: 0.03, v_front: 1e-6, segments: segs.clone() }, n_drivers: 1, wiring: Wiring::Parallel }.simulate(&ts, &fr, 2.83, None);
        let th = Speaker { enclosure: Enclosure::TappedHorn { v_throat: 0.03, segments_1: vec![HornSegment { length: 1e-4, s_in: 1e-6, s_out: 1e-6, flare: Flare::Lin }], segments_2: segs }, n_drivers: 1, wiring: Wiring::Parallel }.simulate(&ts, &fr, 2.83, None);
        for i in 0..fr.len() {
            assert!((fh.spl[i] - th.spl[i]).abs() < 1.0, "{} : {} vs {}", fr[i], fh.spl[i], th.spl[i]);
        }
    }
}

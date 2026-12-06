//! Import des fichiers d'enregistrement Hornresp (export « .txt »).
//! Hornresp : sections en cm², longueurs en cm, Mmd en g, Le en mH, Vtc/Vrc en cm³.
use crate::driver::Driver;
use crate::enclosure::{Enclosure, Flare, HornSegment};
use crate::acoustics::RHO;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HornrespRecord {
    pub comment: String,
    /// angle solide de rayonnement en multiples de π (2.0 = demi-espace)
    pub ang_pi: f64,
    pub eg: f64,
    pub segments: Vec<HornSegment>,
    /// HP présent dans le fichier (peut ne pas être celui utilisé : ne garder que la géométrie si besoin)
    pub driver: Driver,
    pub n_drivers: usize,
    /// m³
    pub vrc: f64,
    pub vtc: f64,
    /// m²
    pub atc: f64,
    pub xmax_mm: Option<f64>,
    pub pmax_w: Option<f64>,
    /// interprétation proposée
    pub enclosure: Enclosure,
    pub interpretation: String,
}

fn num(v: &str) -> Option<f64> {
    v.trim().split_whitespace().next()?.replace(',', ".").parse().ok()
}

pub fn parse(text: &str) -> Result<HornrespRecord, String> {
    let mut r = HornrespRecord { ang_pi: 2.0, n_drivers: 1, ..Default::default() };
    let mut section = String::new();
    // segments : (s_in, s_out, longueur, flare)
    let mut cur_in: Option<f64> = None;
    let mut cur_out: Option<f64> = None;
    let mut segs: Vec<(f64, f64, f64, Flare)> = vec![];
    let mut seen_rms = false;
    let mut seen_le = false;
    let mut found_any = false;
    for raw in text.lines() {
        let line = raw.trim_matches(|c: char| c.is_whitespace() || c == '\0');
        if line.is_empty() { continue; }
        if let Some(s) = line.strip_prefix('|') { section = s.to_uppercase(); continue; }
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim();
        let v = v.trim();
        match k {
            "Comment" => r.comment = v.to_string(),
            "Ang" => { r.ang_pi = num(v).unwrap_or(2.0); }
            "Eg" => r.eg = num(v).unwrap_or(2.83),
            _ => {}
        }
        if section.starts_with("HORN") {
            if k.len() == 2 && k.starts_with('S') && k[1..].chars().all(|c| c.is_ascii_digit()) {
                found_any = true;
                let x = num(v).unwrap_or(0.0) * 1e-4;
                if cur_in.is_none() { cur_in = Some(x) } else if cur_out.is_none() { cur_out = Some(x) } else { cur_in = Some(x); cur_out = None; }
            } else if ["Con", "Exp", "Par", "Tra", "Le"].contains(&k) || k.starts_with('L') && k.len() == 3 {
                let fl = match k { "Con" => Flare::Con, "Par" => Flare::Lin, _ => Flare::Exp };
                let len = num(v).unwrap_or(0.0) * 1e-2;
                if let (Some(a), Some(b)) = (cur_in, cur_out) {
                    if len > 0.0 && a > 0.0 && b > 0.0 { segs.push((a, b, len, fl)); }
                }
                cur_in = None; cur_out = None;
            }
        } else if section.starts_with("TRADITIONAL DRIVER") {
            let d = &mut r.driver;
            match k {
                "Sd" => d.sd = num(v).map(|x| x * 1e-4),
                "Bl" => d.bl = num(v),
                "Cms" => d.cms = num(v),
                "Rms" if !seen_rms => { seen_rms = true; r.driver.notes = format!("Rms = {} N·s/m", v); }
                "Mmd" => d.mms = num(v).map(|x| x * 1e-3),
                "Le" if !seen_le => { seen_le = true; d.le = num(v).map(|x| x * 1e-3); }
                "Re" => d.re = num(v),
                "Nd" => r.n_drivers = num(v).map(|x| x.max(1.0) as usize).unwrap_or(1),
                _ => {}
            }
        } else if section.starts_with("CHAMBER") {
            match k {
                "Vrc" => r.vrc = num(v).unwrap_or(0.0) * 1e-6,
                "Vtc" => r.vtc = num(v).unwrap_or(0.0) * 1e-6,
                "Atc" => r.atc = num(v).unwrap_or(0.0) * 1e-4,
                _ => {}
            }
        } else if section.starts_with("MAXIMUM SPL") {
            match k {
                "Xmax" => r.xmax_mm = num(v),
                "Pmax" => r.pmax_w = num(v),
                _ => {}
            }
        }
    }
    if !found_any || segs.is_empty() {
        return Err("fichier Hornresp non reconnu (aucun segment de pavillon)".into());
    }
    // Mmd (sans charge d'air) → Mms ; Rms → Qms ; Fs
    {
        let d = &mut r.driver;
        if let (Some(mmd), Some(sd)) = (d.mms, d.sd) {
            let a = (sd / PI).sqrt();
            d.mms = Some(mmd + (8.0 / 3.0) * RHO * a.powi(3));
        }
        if let (Some(m), Some(c)) = (d.mms, d.cms) {
            let ws = 1.0 / (m * c).sqrt();
            d.fs = Some(ws / (2.0 * PI));
            if let Some(rms) = r.driver.notes.strip_prefix("Rms = ").and_then(|s| num(s)) {
                if rms > 0.0 { r.driver.qms = Some(ws * m / rms); }
            }
        }
        let d = &mut r.driver;
        d.xmax = r.xmax_mm.map(|x| x * 1e-3);
        d.pe = r.pmax_w;
        d.model = r.comment.clone();
        d.source = "Hornresp".into();
    }
    let segments: Vec<HornSegment> = segs.iter().map(|(a, b, l, f)| HornSegment { length: *l, s_in: *a, s_out: *b, flare: f.clone() }).collect();
    r.segments = segments.clone();
    // Interprétation : Vrc = 0 avec chambre Vtc et ≥ 2 segments → tapped horn
    // (HP entre S1 côté chambre fermée et S2) ; sinon pavillon avant à chambres.
    if r.vrc <= 0.0 && segments.len() >= 2 {
        r.enclosure = Enclosure::TappedHorn { v_throat: r.vtc, segments_1: vec![segments[0].clone()], segments_2: segments[1..].to_vec() };
        r.interpretation = "tapped horn : chambre Vtc + S1→S2 entre les deux faces du HP, S2→bouche ensuite".into();
    } else {
        r.enclosure = Enclosure::FrontHorn { v_rear: r.vrc, v_front: r.vtc, segments };
        r.interpretation = "pavillon avant : chambre arrière Vrc, chambre de gorge Vtc".into();
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    const HOG: &str = "ID = 54.10\r\n\r\nComment = Hogscoop / PD 1850/3\r\n\r\n|RADIATION, SOURCE AND MOUTH PARAMETER VALUES:\r\n\r\nAng = 2.0 x Pi\r\nEg = 2.83\r\n\r\n|HORN PARAMETER VALUES:\r\n\r\nS1 = 786.60\r\nS2 = 1052.40\r\nCon = 86.65\r\nF12 = 0.00\r\nS2 = 1052.40\r\nS3 = 1389.60\r\nCon = 6.78\r\nF23 = 0.00\r\nS3 = 1389.60\r\nS4 = 1067.40\r\nCon = 9.71\r\nF34 = 0.00\r\nS4 = 1067.40\r\nS5 = 3591.00\r\nExp = 128.61\r\nF45 = 25.82\r\n\r\n|TRADITIONAL DRIVER PARAMETER VALUES:\r\n\r\nSd = 1164.16\r\nBl = 31.54\r\nCms = 1.05E-04\r\nRms = 2.97\r\nMmd = 196.69\r\nLe = 1.33\r\nRe = 5.22\r\nNd = 1\r\n\r\n|ADVANCED DRIVER PARAMETER VALUES FOR SEMI-INDUCTANCE MODEL:\r\n\r\nLe = 0.00\r\n\r\n|CHAMBER PARAMETER VALUES:\r\n\r\nVrc = 0.00\r\nVtc = 50660.03\r\nAtc = 844.33\r\n\r\n|MAXIMUM SPL PARAMETER VALUES:\r\n\r\nPmax = 800\r\nXmax = 11.1\r\n";
    #[test]
    fn hog_scoop() {
        let r = parse(HOG).unwrap();
        assert_eq!(r.segments.len(), 4);
        assert!((r.segments[3].s_out - 0.3591).abs() < 1e-6);
        assert!((r.segments[0].length - 0.8665).abs() < 1e-6);
        assert!((r.vtc - 0.05066).abs() < 1e-5);
        assert!((r.driver.le.unwrap() - 1.33e-3).abs() < 1e-9);
        let fs = r.driver.fs.unwrap();
        assert!(fs > 30.0 && fs < 40.0, "fs {fs}");
        assert!(matches!(r.enclosure, Enclosure::TappedHorn { .. }));
    }
}

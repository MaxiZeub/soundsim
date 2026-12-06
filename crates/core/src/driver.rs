//! Haut-parleur : paramètres Thiele-Small + courbes éventuelles (FRD/ZMA).
use crate::acoustics::{C0, RHO};
use crate::curves::Curve;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Driver {
    pub id: String,
    pub brand: String,
    pub model: String,
    /// "15\" mid-bass", "compression 2\"", ...
    pub kind: String,
    pub znom: Option<f64>,
    pub re: Option<f64>,
    /// H
    pub le: Option<f64>,
    /// T·m
    pub bl: Option<f64>,
    pub fs: Option<f64>,
    pub qms: Option<f64>,
    pub qes: Option<f64>,
    pub qts: Option<f64>,
    /// kg (masse mobile y compris charge d'air)
    pub mms: Option<f64>,
    /// m/N
    pub cms: Option<f64>,
    /// m²
    pub sd: Option<f64>,
    /// m³
    pub vas: Option<f64>,
    /// m (crête, linéaire)
    pub xmax: Option<f64>,
    /// W AES / RMS
    pub pe: Option<f64>,
    /// dB 1 W / 1 m ou 2,83 V / 1 m (datasheet)
    pub sensitivity: Option<f64>,
    pub notes: String,
    /// "datasheet", "mesure", "estimé" ...
    pub source: String,
    /// Réponse mesurée/datasheet (dB, deg)
    pub frd: Option<Curve>,
    /// Impédance (Ω, deg)
    pub zma: Option<Curve>,
}

/// Paramètres complets, cohérents, utilisés pour les calculs.
#[derive(Clone, Debug, Serialize)]
pub struct TsFull {
    pub re: f64,
    pub le: f64,
    pub bl: f64,
    pub fs: f64,
    pub qms: f64,
    pub qes: f64,
    pub qts: f64,
    pub mms: f64,
    pub cms: f64,
    pub rms: f64,
    pub sd: f64,
    pub vas: f64,
    pub xmax: f64,
    pub pe: f64,
    /// sensibilité théorique 2,83 V / 1 m demi-espace (dB)
    pub spl_283: f64,
    pub ebp: f64,
}

impl Driver {
    /// Déduit les paramètres manquants. Erreur si les données sont insuffisantes.
    pub fn complete(&self) -> Result<TsFull, String> {
        let re = self.re.ok_or("Re manquant")?;
        let fs = self.fs.ok_or("Fs manquant")?;
        let ws = 2.0 * PI * fs;
        let le = self.le.unwrap_or(0.0);
        // Sd : direct, ou depuis Vas + Cms
        let mut sd = self.sd;
        let mut cms = self.cms;
        let mut mms = self.mms;
        if sd.is_none() && cms.is_none() {
            // Cms depuis Fs + Mms, puis Sd depuis Vas (fiches sans Sd ni Cms)
            if let (Some(m), Some(_)) = (mms, self.vas) {
                cms = Some(1.0 / (ws * ws * m));
            }
        }
        if sd.is_none() {
            if let (Some(v), Some(c)) = (self.vas, cms) {
                sd = Some((v / (RHO * C0 * C0 * c)).sqrt());
            }
        }
        let sd = sd.ok_or("Sd manquant (ou Vas + Cms)")?;
        if cms.is_none() {
            if let Some(v) = self.vas {
                cms = Some(v / (RHO * C0 * C0 * sd * sd));
            } else if let Some(m) = mms {
                cms = Some(1.0 / (ws * ws * m));
            }
        }
        let cms = cms.ok_or("Cms manquant (ou Vas, ou Mms)")?;
        if mms.is_none() {
            mms = Some(1.0 / (ws * ws * cms));
        }
        let mms = mms.unwrap();
        let qms = self.qms.ok_or("Qms manquant")?;
        let qes = match (self.qes, self.qts) {
            (Some(q), _) => q,
            (None, Some(qt)) => 1.0 / (1.0 / qt - 1.0 / qms),
            _ => match self.bl {
                Some(bl) => ws * mms * re / (bl * bl),
                None => return Err("Qes, Qts ou Bl manquant".into()),
            },
        };
        let bl = self.bl.unwrap_or_else(|| (ws * mms * re / qes).sqrt());
        let qts = qms * qes / (qms + qes);
        let rms = ws * mms / qms;
        let vas = RHO * C0 * C0 * sd * sd * cms;
        // rendement de référence, demi-espace
        let eta0 = 4.0 * PI * PI / (C0 * C0 * C0) * fs.powi(3) * vas / qes;
        let w_283 = 2.83 * 2.83 / re;
        let spl_283 = 112.1 + 10.0 * (eta0 * w_283).log10();
        Ok(TsFull {
            re, le, bl, fs, qms, qes, qts, mms, cms, rms, sd, vas,
            xmax: self.xmax.unwrap_or(0.0),
            pe: self.pe.unwrap_or(0.0),
            spl_283,
            ebp: fs / qes,
        })
    }
}

impl TsFull {
    /// Masse mobile sans la charge d'air (rayonnement ajouté explicitement dans les modèles).
    pub fn mmd(&self) -> f64 {
        let a = (self.sd / PI).sqrt();
        (self.mms - (8.0 / 3.0) * RHO * a.powi(3)).max(self.mms * 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_15_300() {
        // the box 15-300/8-A, notice Thomann
        let d = Driver {
            re: Some(5.7), le: Some(1.2e-3), bl: Some(17.3), fs: Some(52.6), qms: Some(14.08),
            mms: Some(0.1055), vas: Some(0.1003), cms: Some(0.09e-3), ..Default::default()
        };
        let t = d.complete().unwrap();
        assert!((t.sd * 1e4 - 887.0).abs() < 10.0, "Sd {}", t.sd * 1e4);
        assert!((t.qes - 0.67).abs() < 0.08, "Qes {}", t.qes);
    }
}

//! Filtres de processeur génériques : passe-haut / passe-bas Butterworth, Linkwitz-Riley, Bessel,
//! égaliseurs paramétriques, plateaux, gain, délai, polarité. Évalués en analogique (s = jω).
use crate::C64;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    Butterworth,
    LinkwitzRiley,
    Bessel,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Filter {
    Highpass { fc: f64, order: u32, alignment: Alignment },
    Lowpass { fc: f64, order: u32, alignment: Alignment },
    Peq { fc: f64, q: f64, gain_db: f64 },
    LowShelf { fc: f64, gain_db: f64 },
    HighShelf { fc: f64, gain_db: f64 },
    /// passe-tout 1er ordre (q ignoré) ou 2e ordre
    Allpass { fc: f64, order: u32, #[serde(default = "q707")] q: f64 },
    Gain { db: f64 },
    DelayMs { ms: f64 },
    Invert,
}

fn q707() -> f64 {
    std::f64::consts::FRAC_1_SQRT_2
}

/// Pôles normalisés (ωc = 1) d'un Butterworth d'ordre n, sous forme de sections (Q par section, + section du 1er ordre si impair).
fn butter_qs(n: u32) -> (Vec<f64>, bool) {
    let mut qs = vec![];
    for k in 0..n / 2 {
        let theta = PI * (2 * k + 1) as f64 / (2 * n) as f64;
        qs.push(1.0 / (2.0 * theta.sin()));
    }
    (qs, n % 2 == 1)
}

/// Bessel (normalisation phase, comme la plupart des processeurs) : facteur de fréquence et Q par section.
fn bessel_sections(n: u32) -> (Vec<(f64, f64)>, Option<f64>) {
    match n {
        1 => (vec![], Some(1.0)),
        2 => (vec![(1.0, 0.5773)], None),
        3 => (vec![(1.0839, 0.6910)], Some(0.9416)),
        4 => (vec![(1.1691, 0.8055), (0.9707, 0.5219)], None),
        _ => (vec![(1.2131, 0.8055), (1.0016, 0.5219)], None),
    }
}

fn hp_lp(s: C64, fc: f64, order: u32, al: Alignment, hp: bool) -> C64 {
    let wc = 2.0 * PI * fc;
    let sn = if hp { wc / s } else { s / wc }; // transformation passe-haut : s -> 1/s
    let mut h = C64::new(1.0, 0.0);
    match al {
        Alignment::Butterworth => {
            let (qs, odd) = butter_qs(order);
            for q in qs {
                h /= sn * sn + sn / q + 1.0;
            }
            if odd {
                h /= sn + 1.0;
            }
        }
        Alignment::LinkwitzRiley => {
            // LR(n) = Butterworth(n/2)²
            let half = (order / 2).max(1);
            let b = hp_lp(s, fc, half, Alignment::Butterworth, hp);
            h = b * b;
        }
        Alignment::Bessel => {
            let (secs, first) = bessel_sections(order);
            for (fk, q) in secs {
                let x = sn / fk;
                h /= x * x + x / q + 1.0;
            }
            if let Some(fk) = first {
                h /= sn / fk + 1.0;
            }
        }
    }
    h
}

impl Filter {
    pub fn eval(&self, f: f64) -> C64 {
        let w = 2.0 * PI * f;
        let s = C64::new(0.0, w);
        match self {
            Filter::Highpass { fc, order, alignment } => hp_lp(s, *fc, *order, *alignment, true),
            Filter::Lowpass { fc, order, alignment } => hp_lp(s, *fc, *order, *alignment, false),
            Filter::Peq { fc, q, gain_db } => {
                let a = 10f64.powf(gain_db / 40.0);
                let x = s / (2.0 * PI * fc);
                (x * x + x * (a / q) + 1.0) / (x * x + x / (a * q) + 1.0)
            }
            Filter::LowShelf { fc, gain_db } => {
                let a = 10f64.powf(gain_db / 40.0);
                let x = s / (2.0 * PI * fc);
                let q = std::f64::consts::FRAC_1_SQRT_2;
                a * (x * x + x * (a.sqrt() / q) + a) / (a * x * x + x * (a.sqrt() / q) + 1.0)
            }
            Filter::HighShelf { fc, gain_db } => {
                let a = 10f64.powf(gain_db / 40.0);
                let x = s / (2.0 * PI * fc);
                let q = std::f64::consts::FRAC_1_SQRT_2;
                a * (a * x * x + x * (a.sqrt() / q) + 1.0) / (x * x + x * (a.sqrt() / q) + a)
            }
            Filter::Allpass { fc, order, q } => {
                let x = s / (2.0 * PI * fc);
                if *order <= 1 { (1.0 - x) / (1.0 + x) } else { (x * x - x / *q + 1.0) / (x * x + x / *q + 1.0) }
            }
            Filter::Gain { db } => C64::new(10f64.powf(db / 20.0), 0.0),
            Filter::DelayMs { ms } => C64::from_polar(1.0, -w * ms * 1e-3),
            Filter::Invert => C64::new(-1.0, 0.0),
        }
    }
}

pub fn chain_eval(chain: &[Filter], f: f64) -> C64 {
    chain.iter().fold(C64::new(1.0, 0.0), |acc, x| acc * x.eval(f))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lr24_sums_flat() {
        let lp = Filter::Lowpass { fc: 180.0, order: 4, alignment: Alignment::LinkwitzRiley };
        let hp = Filter::Highpass { fc: 180.0, order: 4, alignment: Alignment::LinkwitzRiley };
        for f in [30.0, 100.0, 180.0, 400.0, 2000.0] {
            let s = lp.eval(f) + hp.eval(f);
            assert!((s.norm() - 1.0).abs() < 1e-9, "{f}: {}", s.norm());
        }
        assert!((20.0 * lp.eval(180.0).norm().log10() + 6.02).abs() < 0.05);
    }
    #[test]
    fn allpass_flat() {
        let a = Filter::Allpass { fc: 100.0, order: 2, q: 0.707 };
        for f in [10.0, 100.0, 1000.0] {
            assert!((a.eval(f).norm() - 1.0).abs() < 1e-9);
        }
    }
    #[test]
    fn butter_3db() {
        let lp = Filter::Lowpass { fc: 1000.0, order: 3, alignment: Alignment::Butterworth };
        assert!((20.0 * lp.eval(1000.0).norm().log10() + 3.01).abs() < 0.05);
    }
}

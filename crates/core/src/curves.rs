//! Courbes mesurées / datasheet : import FRD (f, dB, phase) et ZMA (f, Ω, phase), exports REW.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Curve {
    pub freqs: Vec<f64>,
    pub mag: Vec<f64>,
    #[serde(default)]
    pub phase: Vec<f64>,
}

/// Lit un fichier texte FRD/ZMA/REW : lignes « f mag [phase] », séparateurs espace, tab, virgule ou point-virgule.
/// Les lignes de commentaire (*, #, ', ;, texte) sont ignorées. Virgule décimale acceptée si le séparateur est ; ou tab.
pub fn parse_curve(text: &str) -> Result<Curve, String> {
    let mut c = Curve::default();
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with(['*', '#', '\'', ';', '"']) {
            continue;
        }
        let uses_semicolon_or_tab = l.contains(';') || l.contains('\t');
        let norm: String = if uses_semicolon_or_tab { l.replace(',', ".") } else { l.to_string() };
        let vals: Vec<f64> = norm
            .split(|ch: char| ch.is_whitespace() || ch == ';' || (!uses_semicolon_or_tab && ch == ','))
            .filter(|s| !s.is_empty())
            .map_while(|s| s.parse::<f64>().ok())
            .collect();
        if vals.len() < 2 || vals[0] <= 0.0 {
            continue;
        }
        c.freqs.push(vals[0]);
        c.mag.push(vals[1]);
        if vals.len() >= 3 {
            c.phase.push(vals[2]);
        }
    }
    if c.freqs.len() < 3 {
        return Err("fichier sans données exploitables (attendu : fréquence, valeur, [phase])".into());
    }
    if c.phase.len() != c.freqs.len() {
        c.phase.clear();
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rew_export() {
        let t = "* Measurement data measured by REW\n* Freq(Hz), SPL(dB), Phase(degrees)\n20.000, 85.1, -12.0\n21.0, 86.0, -10.5\n22,87,-9\n";
        let c = parse_curve(t).unwrap();
        assert_eq!(c.freqs.len(), 3);
        assert_eq!(c.phase[2], -9.0);
        let t2 = "f;dB\n20,5;85,1\n21,0;86\n22;87\n";
        let c2 = parse_curve(t2).unwrap();
        assert_eq!(c2.freqs[0], 20.5);
    }
}

/// Phase minimale (méthode du cepstre) à partir d'un module en dB, renvoyée aux fréquences demandées (degrés).
pub fn min_phase_deg(freqs: &[f64], mag_db: &[f64], at: &[f64]) -> Vec<f64> {
    use rustfft::{num_complex::Complex, FftPlanner};
    let n = 1 << 15;
    let fs = 96000.0;
    let df = fs / n as f64;
    let mut buf: Vec<Complex<f64>> = (0..n)
        .map(|i| {
            let k = if i <= n / 2 { i } else { n - i };
            let f = (k as f64 * df).max(freqs[0] * 0.5);
            let db = crate::freq::interp_log(freqs, mag_db, f);
            Complex::new(db / 20.0 * std::f64::consts::LN_10, 0.0)
        })
        .collect();
    let mut pl = FftPlanner::new();
    pl.plan_fft_inverse(n).process(&mut buf);
    for (i, v) in buf.iter_mut().enumerate() {
        *v /= n as f64;
        if i > 0 && i < n / 2 {
            *v *= 2.0;
        } else if i > n / 2 {
            *v = Complex::new(0.0, 0.0);
        }
    }
    pl.plan_fft_forward(n).process(&mut buf);
    at.iter()
        .map(|f| {
            let x = f / df;
            let i = (x.floor() as usize).min(n / 2 - 1);
            let t = x - i as f64;
            (buf[i].im * (1.0 - t) + buf[i + 1].im * t).to_degrees()
        })
        .collect()
}

#[cfg(test)]
mod mp_tests {
    #[test]
    fn min_phase_of_first_order_lowpass() {
        // passe-bas 1er ordre à 1 kHz : phase −45° à fc
        let fr: Vec<f64> = (0..400).map(|i| 10.0 * 1.02f64.powi(i)).collect();
        let db: Vec<f64> = fr.iter().map(|f| -10.0 * (1.0 + (f / 1000.0).powi(2)).log10()).collect();
        let ph = super::min_phase_deg(&fr, &db, &[1000.0]);
        assert!((ph[0] + 45.0).abs() < 5.0, "{}", ph[0]);
    }
}

use serde::{Deserialize, Serialize};

/// Grille de fréquences logarithmique.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FreqGrid {
    pub fmin: f64,
    pub fmax: f64,
    /// points par octave
    pub ppo: usize,
}

impl Default for FreqGrid {
    fn default() -> Self {
        Self { fmin: 20.0, fmax: 20000.0, ppo: 48 }
    }
}

impl FreqGrid {
    pub fn new(fmin: f64, fmax: f64, ppo: usize) -> Self {
        Self { fmin, fmax, ppo }
    }
    pub fn freqs(&self) -> Vec<f64> {
        let oct = (self.fmax / self.fmin).log2();
        let n = (oct * self.ppo as f64).ceil() as usize + 1;
        (0..n)
            .map(|i| self.fmin * 2f64.powf(i as f64 / self.ppo as f64))
            .filter(|f| *f <= self.fmax * 1.0001)
            .collect()
    }
}

/// Interpolation linéaire en log(f).
pub fn interp_log(fx: &[f64], ys: &[f64], f: f64) -> f64 {
    if fx.is_empty() {
        return 0.0;
    }
    if f <= fx[0] {
        return ys[0];
    }
    if f >= fx[fx.len() - 1] {
        return ys[ys.len() - 1];
    }
    let i = fx.partition_point(|x| *x < f);
    let (f0, f1) = (fx[i - 1], fx[i]);
    let t = (f.ln() - f0.ln()) / (f1.ln() - f0.ln());
    ys[i - 1] + t * (ys[i] - ys[i - 1])
}

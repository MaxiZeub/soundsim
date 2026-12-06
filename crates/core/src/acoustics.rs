//! Constantes et fonctions acoustiques de base.
use crate::C64;
use std::f64::consts::PI;

pub const RHO: f64 = 1.205; // kg/m³ (20 °C)
pub const C0: f64 = 343.0; // m/s
pub const P_REF: f64 = 2e-5;

pub fn spl(p: f64) -> f64 {
    20.0 * (p.abs().max(1e-12) / P_REF).log10()
}

/// Bessel J0 (Abramowitz & Stegun 9.4.1-9.4.6).
pub fn j0(x: f64) -> f64 {
    let ax = x.abs();
    if ax <= 3.0 {
        let y = (x / 3.0).powi(2);
        1.0 + y * (-2.2499997 + y * (1.2656208 + y * (-0.3163866 + y * (0.0444479 + y * (-0.0039444 + y * 0.00021)))))
    } else {
        let y = 3.0 / ax;
        let f0 = 0.79788456 + y * (-0.00000077 + y * (-0.00552740 + y * (-0.00009512 + y * (0.00137237 + y * (-0.00072805 + y * 0.00014476)))));
        let t0 = ax - 0.78539816 + y * (-0.04166397 + y * (-0.00003954 + y * (0.00262573 + y * (-0.00054125 + y * (-0.00029333 + y * 0.00013558)))));
        f0 * t0.cos() / ax.sqrt()
    }
}

/// Bessel J1 (Abramowitz & Stegun).
pub fn j1(x: f64) -> f64 {
    let ax = x.abs();
    let r = if ax <= 3.0 {
        let y = (x / 3.0).powi(2);
        x * (0.5 + y * (-0.56249985 + y * (0.21093573 + y * (-0.03954289 + y * (0.00443319 + y * (-0.00031761 + y * 0.00001109))))))
    } else {
        let y = 3.0 / ax;
        let f1 = 0.79788456 + y * (0.00000156 + y * (0.01659667 + y * (0.00017105 + y * (-0.00249511 + y * (0.00113653 - y * 0.00020033)))));
        let t1 = ax - 2.35619449 + y * (0.12499612 + y * (0.00005650 + y * (-0.00637879 + y * (0.00074348 + y * (0.00079824 - y * 0.00029166)))));
        let v = f1 * t1.cos() / ax.sqrt();
        if x < 0.0 { -v } else { v }
    };
    r
}

/// Struve H1, approximation d'Aarts & Janssen (2003), erreur < 0,005.
pub fn struve_h1(x: f64) -> f64 {
    if x.abs() < 1e-6 {
        return 2.0 * x * x / (3.0 * PI);
    }
    2.0 / PI - j0(x) + (16.0 / PI - 5.0) * x.sin() / x + (12.0 - 36.0 / PI) * (1.0 - x.cos()) / (x * x)
}

/// Impédance acoustique de rayonnement d'un piston plan en baffle infini (Pa·s/m³), aire S.
pub fn zrad_piston(s: f64, f: f64) -> C64 {
    let a = (s / PI).sqrt();
    let k = 2.0 * PI * f / C0;
    let x = 2.0 * k * a;
    if x < 1e-6 {
        return C64::new(0.0, 0.0);
    }
    let r = 1.0 - 2.0 * j1(x) / x;
    let i = 2.0 * struve_h1(x) / x;
    C64::new(r, i) * (RHO * C0 / s)
}

/// Directivité d'un piston circulaire de rayon a (baffle) : 2 J1(ka sinθ)/(ka sinθ).
pub fn piston_directivity(a: f64, f: f64, theta: f64) -> f64 {
    let k = 2.0 * PI * f / C0;
    let x = k * a * theta.sin().abs();
    if x < 1e-6 { 1.0 } else { 2.0 * j1(x) / x }
}

/// Atténuation atmosphérique ISO 9613-1, en dB/m.
pub fn air_absorption_db_per_m(f: f64, temp_c: f64, rh_pct: f64) -> f64 {
    let t = temp_c + 273.15;
    let t0 = 293.15;
    let t01 = 273.16;
    let pa = 1.0; // pression relative (101,325 kPa)
    let csat = -6.8346 * (t01 / t).powf(1.261) + 4.6151;
    let psat = 10f64.powf(csat);
    let h = rh_pct * psat / pa;
    let fro = pa * (24.0 + 4.04e4 * h * (0.02 + h) / (0.391 + h));
    let frn = pa * (t / t0).powf(-0.5) * (9.0 + 280.0 * h * (-4.170 * ((t / t0).powf(-1.0 / 3.0) - 1.0)).exp());
    let f2 = f * f;
    8.686 * f2
        * (1.84e-11 / pa * (t / t0).sqrt()
            + (t / t0).powf(-2.5)
                * (0.01275 * (-2239.1 / t).exp() / (fro + f2 / fro) + 0.1068 * (-3352.0 / t).exp() / (frn + f2 / frn)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bessel_values() {
        assert!((j1(1.0) - 0.4400506).abs() < 1e-6);
        assert!((j1(5.0) - (-0.3275791)).abs() < 1e-6);
        assert!((j0(2.0) - 0.2238908).abs() < 1e-6);
    }
    #[test]
    fn air_abs() {
        // ISO 9613-1 : 1 kHz, 20 °C, 50 % HR ≈ 4,7 dB/km ; 4 kHz ≈ 24 dB/km (ordre de grandeur)
        let a1 = air_absorption_db_per_m(1000.0, 20.0, 50.0) * 1000.0;
        assert!(a1 > 3.5 && a1 < 6.0, "{a1}");
    }
}

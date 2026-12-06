//! Propagation analytique (champ libre, sol, sources images) d'une source directive.
use crate::acoustics::{air_absorption_db_per_m, piston_directivity, C0};
use crate::ism::Image;
use crate::C64;
use std::f64::consts::PI;

#[derive(Clone, Debug)]
pub struct Directive {
    /// rayon équivalent du piston (m) ; 0 = omnidirectionnel
    pub radius: f64,
    /// axe principal (vecteur unitaire)
    pub axis: [f64; 3],
    /// rayonnement arrière pour une source en caisson : on borne la chute à ce niveau (dB) hors axe
    pub floor_db: f64,
}

pub fn aim_vector(azimuth_deg: f64, elevation_deg: f64) -> [f64; 3] {
    // azimut 0 = +y (vers le public), positif vers +x ; élévation positive vers le haut
    let (a, e) = (azimuth_deg.to_radians(), elevation_deg.to_radians());
    [a.sin() * e.cos(), a.cos() * e.cos(), e.sin()]
}

impl Directive {
    pub fn gain(&self, f: f64, dir: [f64; 3], mirror: [f64; 3]) -> f64 {
        if self.radius <= 0.0 {
            return 1.0;
        }
        let ax = [self.axis[0] * mirror[0], self.axis[1] * mirror[1], self.axis[2] * mirror[2]];
        let cosv = (ax[0] * dir[0] + ax[1] * dir[1] + ax[2] * dir[2]).clamp(-1.0, 1.0);
        let theta = cosv.acos();
        let floor = 10f64.powf(self.floor_db / 20.0);
        let g = if theta > PI / 2.0 {
            // derrière le baffle : modèle simple (moitié de la valeur à 90°, bornée)
            piston_directivity(self.radius, f, PI / 2.0).abs() * 0.5
        } else {
            piston_directivity(self.radius, f, theta).abs()
        };
        g.max(floor)
    }
}

pub struct Atmos {
    pub temp_c: f64,
    pub rh: f64,
}

/// Fonction de transfert (relative à p à 1 m en champ libre) source → récepteur, somme des images.
pub fn transfer(images: &[Image], rcv: [f64; 3], f: f64, d: &Directive, atm: &Atmos) -> C64 {
    let k = 2.0 * PI * f / C0;
    let a_db = air_absorption_db_per_m(f, atm.temp_c, atm.rh);
    let mut acc = C64::new(0.0, 0.0);
    for im in images {
        let v = [rcv[0] - im.pos[0], rcv[1] - im.pos[1], rcv[2] - im.pos[2]];
        let r = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(0.05);
        let dir = [v[0] / r, v[1] / r, v[2] / r];
        let g = d.gain(f, dir, im.mirror);
        let att = 10f64.powf(-a_db * r / 20.0);
        // réflexions : perte de cohérence en haute fréquence (rugosité ~3 cm, sol/murs réels)
        let refl = (im.mirror[0] * im.mirror[1] * im.mirror[2] < 0.0) || im.gain < 0.999;
        let coh = if refl { (-(k * 0.03).powi(2)).exp() } else { 1.0 };
        acc += C64::from_polar(im.gain * g * att * coh / r, -k * r);
    }
    acc
}

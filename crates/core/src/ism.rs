//! Méthode des sources images (Allen & Berkley) pour salle parallélépipédique, et sol seul (plein air).
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub pos: [f64; 3],
    /// coefficient de réflexion cumulé (amplitude)
    pub gain: f64,
    /// signe de miroir par axe (pour la directivité)
    pub mirror: [f64; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoomBox {
    pub size: [f64; 3],
    /// coefficients d'absorption des 6 faces : x-, x+, y-, y+, z- (sol), z+ (plafond) ; None = ouverte
    pub absorption: [Option<f64>; 6],
}

fn refl(a: Option<f64>) -> f64 {
    match a {
        Some(a) => (1.0 - a.clamp(0.0, 1.0)).sqrt(),
        None => 0.0,
    }
}

/// Liste des sources images jusqu'à l'ordre `order` (somme des réflexions).
pub fn images(room: &RoomBox, src: [f64; 3], order: usize) -> Vec<Image> {
    let r: Vec<f64> = room.absorption.iter().map(|a| refl(*a)).collect();
    let n = order as i64;
    let mut out = vec![];
    for nx in -n..=n {
        for ny in -n..=n {
            for nz in -n..=n {
                for px in 0..2i64 {
                    for py in 0..2i64 {
                        for pz in 0..2i64 {
                            // nombre de réflexions sur chaque face
                            let cnt = |nn: i64, p: i64| ((nn - p).abs(), nn.abs());
                            let (ax0, ax1) = cnt(nx, px);
                            let (ay0, ay1) = cnt(ny, py);
                            let (az0, az1) = cnt(nz, pz);
                            let tot = ax0 + ax1 + ay0 + ay1 + az0 + az1;
                            if tot as usize > order {
                                continue;
                            }
                            let g = r[0].powi(ax0 as i32) * r[1].powi(ax1 as i32) * r[2].powi(ay0 as i32) * r[3].powi(ay1 as i32) * r[4].powi(az0 as i32) * r[5].powi(az1 as i32);
                            if g < 1e-4 && tot > 0 {
                                continue;
                            }
                            let sgn = |p: i64| (1 - 2 * p) as f64;
                            let pos = [
                                sgn(px) * src[0] + 2.0 * nx as f64 * room.size[0],
                                sgn(py) * src[1] + 2.0 * ny as f64 * room.size[1],
                                sgn(pz) * src[2] + 2.0 * nz as f64 * room.size[2],
                            ];
                            out.push(Image { pos, gain: g, mirror: [sgn(px), sgn(py), sgn(pz)] });
                        }
                    }
                }
            }
        }
    }
    out
}

/// Plein air : source directe + image par le sol (z = 0).
pub fn ground_images(src: [f64; 3], ground_absorption: f64) -> Vec<Image> {
    vec![
        Image { pos: src, gain: 1.0, mirror: [1.0, 1.0, 1.0] },
        Image { pos: [src[0], src[1], -src[2]], gain: refl(Some(ground_absorption)), mirror: [1.0, 1.0, -1.0] },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn count_order1() {
        let room = RoomBox { size: [5.0, 4.0, 3.0], absorption: [Some(0.1); 6] };
        let im = images(&room, [1.0, 1.0, 1.0], 1);
        assert_eq!(im.len(), 7); // directe + 6 premières réflexions
    }
}

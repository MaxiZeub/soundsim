//! Lecture STL (binaire ou ASCII), transformation et voxelisation (parité de rayons selon z).
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub tris: Vec<[[f64; 3]; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Placement {
    /// échelle (0.001 si le STL est en mm)
    #[serde(default = "mm")]
    pub scale: f64,
    /// rotation autour de z (degrés), appliquée avant la translation
    #[serde(default)]
    pub rot_z_deg: f64,
    /// position (m) du coin min de la boîte englobante après rotation
    pub position: [f64; 3],
}
fn mm() -> f64 {
    0.001
}

impl Mesh {
    pub fn parse(bytes: &[u8]) -> Result<Mesh, String> {
        let is_ascii = bytes.starts_with(b"solid") && std::str::from_utf8(&bytes[..bytes.len().min(2048)]).map(|s| s.contains("facet")).unwrap_or(false);
        if is_ascii {
            let txt = String::from_utf8_lossy(bytes);
            let mut v = vec![];
            for l in txt.lines() {
                let l = l.trim();
                if let Some(r) = l.strip_prefix("vertex") {
                    let n: Vec<f64> = r.split_whitespace().filter_map(|s| s.parse().ok()).collect();
                    if n.len() == 3 {
                        v.push([n[0], n[1], n[2]]);
                    }
                }
            }
            let tris = v.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>();
            if tris.is_empty() {
                return Err("STL ASCII vide".into());
            }
            return Ok(Mesh { tris });
        }
        if bytes.len() < 84 {
            return Err("STL trop court".into());
        }
        let n = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
        if bytes.len() < 84 + n * 50 {
            return Err("STL binaire tronqué".into());
        }
        let rd = |o: usize| f32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as f64;
        let mut tris = Vec::with_capacity(n);
        for t in 0..n {
            let o = 84 + t * 50 + 12;
            let p = |k: usize| [rd(o + k * 12), rd(o + k * 12 + 4), rd(o + k * 12 + 8)];
            tris.push([p(0), p(1), p(2)]);
        }
        Ok(Mesh { tris })
    }

    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for t in &self.tris {
            for p in t {
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
        }
        (lo, hi)
    }

    pub fn placed(&self, pl: &Placement) -> Mesh {
        let (s, c) = pl.rot_z_deg.to_radians().sin_cos();
        let mut m = Mesh { tris: self.tris.iter().map(|t| t.map(|p| { let (x, y, z) = (p[0] * pl.scale, p[1] * pl.scale, p[2] * pl.scale); [x * c - y * s, x * s + y * c, z] })).collect() };
        let (lo, _) = m.bounds();
        for t in m.tris.iter_mut() {
            for p in t.iter_mut() {
                for i in 0..3 {
                    p[i] += pl.position[i] - lo[i];
                }
            }
        }
        m
    }

    /// Remplit les cellules (indices grille, cellule i centrée en (i-0.5)·dx) intérieures au maillage.
    pub fn voxelize(&self, dx: f64, dims: [usize; 3], origin: [usize; 3], mut fill: impl FnMut(usize, usize, usize)) {
        let (nx, ny, nz) = (dims[0], dims[1], dims[2]);
        let ctrk = |i: usize, k: usize| (i as f64 - origin[k] as f64 + 0.5) * dx;
        // regroupement des triangles par colonne (x, y)
        let mut cols: std::collections::HashMap<(usize, usize), Vec<usize>> = Default::default();
        for (ti, t) in self.tris.iter().enumerate() {
            let xs = t.map(|p| p[0]);
            let ys = t.map(|p| p[1]);
            let lo = |v: f64, k: usize| ((v / dx + origin[k] as f64 - 0.5).floor().max(1.0)) as usize;
            let hi = |v: f64, k: usize, n: usize| (((v / dx + origin[k] as f64 - 0.5).ceil().max(0.0)) as usize + 1).min(n - 1);
            let x0 = lo(xs.iter().cloned().fold(f64::INFINITY, f64::min), 0);
            let x1 = hi(xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max), 0, nx);
            let y0 = lo(ys.iter().cloned().fold(f64::INFINITY, f64::min), 1);
            let y1 = hi(ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max), 1, ny);
            for x in x0..x1 {
                for y in y0..y1 {
                    cols.entry((x, y)).or_default().push(ti);
                }
            }
        }
        for ((x, y), list) in cols {
            let (px, py) = (ctrk(x, 0) + 1e-7, ctrk(y, 1) + 1.3e-7);
            let mut zs: Vec<f64> = vec![];
            for &ti in &list {
                let [a, b, c] = self.tris[ti];
                let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
                if d.abs() < 1e-18 {
                    continue;
                }
                let l1 = ((b[1] - c[1]) * (px - c[0]) + (c[0] - b[0]) * (py - c[1])) / d;
                let l2 = ((c[1] - a[1]) * (px - c[0]) + (a[0] - c[0]) * (py - c[1])) / d;
                let l3 = 1.0 - l1 - l2;
                if l1 >= 0.0 && l2 >= 0.0 && l3 >= 0.0 {
                    zs.push(l1 * a[2] + l2 * b[2] + l3 * c[2]);
                }
            }
            zs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            zs.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
            for pair in zs.chunks_exact(2) {
                for z in 1..nz - 1 {
                    let cz = ctrk(z, 2);
                    if cz >= pair[0] && cz <= pair[1] {
                        fill(x, y, z);
                    }
                }
            }
        }
    }
}

/// Boîte (cube) en STL ASCII, pour les tests.
pub fn cube_ascii(size: f64) -> String {
    let v = |x: f64, y: f64, z: f64| format!("vertex {} {} {}\n", x * size, y * size, z * size);
    let quads = [
        [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]],
        [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]],
        [[0., 1., 0.], [1., 1., 0.], [1., 1., 1.], [0., 1., 1.]],
        [[0., 0., 0.], [0., 1., 0.], [0., 1., 1.], [0., 0., 1.]],
        [[1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]],
    ];
    let mut s = String::from("solid cube\n");
    for q in quads {
        for t in [[0, 1, 2], [0, 2, 3]] {
            s += "facet normal 0 0 0\nouter loop\n";
            for k in t {
                s += &v(q[k][0], q[k][1], q[k][2]);
            }
            s += "endloop\nendfacet\n";
        }
    }
    s + "endsolid cube\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cube_voxel_count() {
        let m = Mesh::parse(cube_ascii(1000.0).as_bytes()).unwrap(); // 1 m en mm
        let m = m.placed(&Placement { scale: 0.001, rot_z_deg: 0.0, position: [1.0, 1.0, 0.0] });
        let mut n = 0;
        m.voxelize(0.1, [40, 40, 20], [1, 1, 1], |_, _, _| n += 1);
        assert!((n as i32 - 1000).abs() <= 120, "{n}");
    }
}

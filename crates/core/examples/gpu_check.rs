//! Compare FDTD GPU et CPU sur une salle avec obstacle et une face ouverte (VK_ICD_FILENAMES + SOUNDSIM_GPU=force pour lavapipe).
use soundsim_core::fdtd::*;
fn main() {
    let w = || Face::Wall { material: 0 };
    let scene = Scene { size: [8.0, 6.0, 3.0], faces: [w(), w(), w(), Face::Open, w(), w()], materials: vec![Material { name: "b".into(), absorption: 0.1 }],
        obstacles: vec![Obstacle::Cuboid { min: [3.0, 2.0, 0.0], max: [4.0, 3.0, 1.5], material: 0 }] };
    let freqs: Vec<f64> = (0..40).map(|i| 30.0 + i as f64 * 5.0).collect();
    let cfg = FdtdConfig { fmax: 200.0, ppw: 10.0, duration: 0.3, freqs, planes_z: vec![1.6], planes_y: vec![], points: vec![[6.0, 4.0, 1.6], [1.0, 5.0, 1.0]], snapshots: 20, sponge_m: 2.0 };
    let g = Grid::build(&scene, &cfg).unwrap();
    println!("grille {} × {} × {}", g.nx, g.ny, g.nz);
    let c = run_cpu(&g, &cfg, [1.0, 1.0, 0.5], &|_| {});
    let gp = soundsim_core::fdtd_gpu::run_gpu(&g, &cfg, [1.0, 1.0, 0.5], &|_| {}).unwrap().expect("pas de GPU");
    println!("CPU {:.2} s ({}) · GPU {:.2} s ({})", c.compute_seconds, c.device, gp.compute_seconds, gp.device);
    let mut emax = 0.0f64;
    for (pc, pg) in c.points_h.iter().zip(&gp.points_h) { for (a, b) in pc.iter().zip(pg) { emax = emax.max(20.0 * ((a - b).norm() / a.norm().max(1e-9) + 1.0).log10()); } }
    let mut pmax = 0.0f64;
    for (hc, hg) in c.planes[0].h.iter().zip(&gp.planes[0].h) { for (a, b) in hc.iter().zip(hg) { if a.re.is_finite() && a.norm() > 1e-3 { pmax = pmax.max(20.0 * (((a - b).norm() / a.norm()) as f64 + 1.0).log10()); } } }
    let smax = c.snapshots.iter().zip(&gp.snapshots).flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs())).fold(0.0f32, f32::max);
    println!("écart max points {:.4} dB · plans {:.4} dB · images {:e} ({} / {})", emax, pmax, smax, c.snapshots.len(), gp.snapshots.len());
}

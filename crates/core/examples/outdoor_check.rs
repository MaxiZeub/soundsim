use soundsim_core::fdtd::*;
use soundsim_core::ism::ground_images;
use soundsim_core::field::{transfer, Directive, Atmos};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let sponge_dur: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0.25);
    let scene = Scene { size: [20.0, 30.0, 8.0], faces: [Face::Open, Face::Open, Face::Open, Face::Open, Face::Wall { material: 0 }, Face::Open],
        materials: vec![Material { name: "sol".into(), absorption: 0.1 }], obstacles: vec![] };
    let freqs = vec![40.0, 63.0, 125.0, 200.0];
    let pts = vec![[10.0, 7.0, 1.6], [10.0, 14.0, 1.6], [10.0, 27.0, 1.6], [16.0, 14.0, 1.6]];
    let cfg = FdtdConfig { fmax: 250.0, ppw: 10.0, duration: sponge_dur, freqs: freqs.clone(), planes_z: vec![], planes_y: vec![], points: pts.clone(), snapshots: 0, sponge_m: 2.0 };
    let g = Grid::build(&scene, &cfg).unwrap();
    let src = [10.0, 2.0, 0.375];
    let r = run(&g, &cfg, src, &|_| {});
    let sc = g.center(g.nearest_air(g.cell_of(src)));
    let ims = ground_images(sc, 0.1);
    let d = Directive { radius: 0.0, axis: [0.0, 1.0, 0.0], floor_db: -20.0 };
    for (pi, p) in pts.iter().enumerate() {
        let pc = g.center(g.nearest_air(g.cell_of(*p)));
        let line: Vec<String> = freqs.iter().enumerate().map(|(k, f)| {
            let a = transfer(&ims, pc, *f, &d, &Atmos { temp_c: 20.0, rh: 60.0 }).norm();
            format!("{f}Hz fdtd {:.1} ana {:.1}", 20.0 * r.points_h[pi][k].norm().log10(), 20.0 * a.log10())
        }).collect();
        println!("{:?}: {}", p, line.join(" | "));
    }
}

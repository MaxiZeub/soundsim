use soundsim_core::{driver::Driver, enclosure::*, freq::FreqGrid};
fn main() {
    let seg = |l: f64, a: f64, b: f64| HornSegment { length: l * 1e-2, s_in: a * 1e-4, s_out: b * 1e-4, flare: Flare::Con };
    let new = Speaker { enclosure: Enclosure::FrontHorn { v_rear: 0.052, v_front: 0.020, segments: vec![
        seg(27.38, 544.80, 722.16), seg(15.25, 722.16, 1054.92), seg(15.36, 1054.92, 1785.57), seg(8.97, 1785.57, 2206.16)] }, n_drivers: 1, wiring: Wiring::Parallel };
    let old = Speaker { enclosure: Enclosure::FrontHorn { v_rear: 0.035, v_front: 0.004, segments: vec![HornSegment { length: 0.80, s_in: 0.0275, s_out: 0.18, flare: Flare::Exp }] }, n_drivers: 1, wiring: Wiring::Parallel };
    let pd = Driver { sd: Some(0.089), cms: Some(1.33e-4), mms: Some(0.10995 + 8.0/3.0*1.205*(0.089f64/3.14159).powf(1.5)), re: Some(6.2), bl: Some(29.65), le: Some(1.4e-3), qms: None, ..Default::default() };
    let mut pd = pd; { let m = pd.mms.unwrap(); let ws = 1.0/(m*1.33e-4f64).sqrt(); pd.fs = Some(ws/6.2832); pd.qms = Some(ws*m/7.10); }
    let b15 = Driver { re: Some(5.7), le: Some(1.2e-3), bl: Some(17.3), fs: Some(52.6), qms: Some(14.08), mms: Some(0.1055), cms: Some(0.09e-3), vas: Some(0.1003), pe: Some(300.0), xmax: Some(4.0e-3), ..Default::default() };
    let kap = Driver { re: Some(6.5), le: Some(1.4e-3), bl: Some(21.6), fs: Some(35.0), mms: Some(0.102), qms: Some(7.3), sd: Some(0.08563), pe: Some(500.0), xmax: Some(6.0e-3), ..Default::default() };
    let fr = FreqGrid::new(40.0, 600.0, 12).freqs();
    let cols: Vec<(&str, SpeakerResponse)> = [("PD154 new", &pd, &new), ("15-300 new", &b15, &new), ("15-300 old", &b15, &old), ("Kappa new", &kap, &new), ("Kappa old", &kap, &old)]
        .iter().map(|(n, d, s)| (*n, s.simulate(&d.complete().unwrap(), &fr, 2.83, Some(60.0)))).collect();
    print!("{:>6}", "Hz"); for (n, _) in &cols { print!(" | {:>11} z  ", n); } println!();
    for i in 0..fr.len() { print!("{:6.1}", fr[i]); for (_, c) in &cols { print!(" | {:6.1} {:5.1}", c.spl[i], c.z_mag[i]); } println!(); }
}

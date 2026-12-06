use soundsim_core::{driver::Driver, enclosure::*, freq::FreqGrid, hornresp};
fn main() {
    let txt = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let r = hornresp::parse(&txt).unwrap();
    println!("{} | {} | fs {:.1} qms {:.2}", r.comment, r.interpretation, r.driver.fs.unwrap(), r.driver.qms.unwrap());
    let thebox = Driver { re: Some(5.5), le: Some(1.3e-3), bl: Some(23.8), fs: Some(40.0), qms: Some(7.6), qes: Some(0.45), mms: Some(0.185), vas: Some(0.2083), sd: Some(0.1277), xmax: Some(6.0e-3), pe: Some(500.0), ..Default::default() };
    let rcf = Driver { re: Some(5.4), le: Some(2.5e-3), bl: Some(26.5), fs: Some(30.0), qms: Some(7.4), qes: Some(0.31), mms: Some(0.215), vas: Some(0.274), sd: Some(0.122), xmax: Some(12.0e-3), pe: Some(750.0), ..Default::default() };
    let fr = FreqGrid::new(20.0, 300.0, 12).freqs();
    let th = Speaker { enclosure: r.enclosure.clone(), n_drivers: 1, wiring: Wiring::Parallel };
    let flh = Speaker { enclosure: Enclosure::FrontHorn { v_rear: 0.2, v_front: r.vtc, segments: r.segments.clone() }, n_drivers: 1, wiring: Wiring::Parallel };
    let mut cols = vec![];
    for (name, d, sp) in [("PD1850 TH", &r.driver, &th), ("18-500 TH", &thebox, &th), ("RCF TH", &rcf, &th), ("PD1850 FLH", &r.driver, &flh)] {
        let ts = d.complete().unwrap();
        let vmax = Some(80.0);
        cols.push((name, sp.simulate(&ts, &fr, 2.83, vmax)));
    }
    print!("{:>6}", "Hz"); for (n, _) in &cols { print!(" | {:>10} spl/max", n); } println!();
    for i in 0..fr.len() {
        print!("{:6.1}", fr[i]);
        for (_, c) in &cols { print!(" | {:6.1} {:6.1}    ", c.spl[i], c.spl_max[i]); }
        println!();
    }
}

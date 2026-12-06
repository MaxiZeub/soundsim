//! Extraction de bout en bout sur des PDF de test (poppler requis ; tesseract pour le scan).
use soundsim_core::datasheet::extract_words;
use soundsim_core::pdfread::read_pdf;
use std::path::Path;

fn ex(name: &str) -> soundsim_core::datasheet::Extraction {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    let tmp = std::env::temp_dir().join(format!("ss-test-{name}"));
    let t = read_pdf(&p, &tmp).unwrap();
    extract_words(&t.words)
}
fn near(a: Option<f64>, b: f64, tol: f64) -> bool {
    a.map(|a| (a - b).abs() <= b.abs() * tol).unwrap_or(false)
}

#[test]
fn table4() {
    let e = ex("table4.pdf");
    let d = &e.driver;
    assert!(near(d.fs, 30.0, 1e-6) && near(d.re, 5.4, 1e-6) && near(d.qms, 7.4, 1e-6) && near(d.qes, 0.31, 1e-6));
    assert!(near(d.vas, 0.274, 1e-6) && near(d.mms, 0.215, 1e-6) && near(d.cms, 131e-6, 1e-6), "cms {:?}", d.cms);
    assert!(near(d.sd, 0.122, 1e-6) && near(d.bl, 26.5, 1e-6) && near(d.le, 2.5e-3, 1e-6) && near(d.xmax, 0.012, 1e-6));
    assert!(near(d.pe, 750.0, 1e-6), "pe {:?}", d.pe);
    assert!(near(d.sensitivity, 95.6, 1e-6) && near(d.znom, 8.0, 1e-6));
    assert!(e.missing.is_empty(), "{:?}", e.missing);
}

#[test]
fn twocol() {
    let e = ex("twocol.pdf");
    let d = &e.driver;
    assert!(near(d.fs, 35.0, 1e-6) && near(d.re, 6.5, 1e-6) && near(d.vas, 0.171, 1e-6), "{:?} {:?} {:?}", d.fs, d.re, d.vas);
    assert!(near(d.mms, 0.102, 1e-6) && near(d.bl, 21.6, 1e-6) && near(d.le, 1.4e-3, 1e-6) && near(d.xmax, 4.3e-3, 1e-6));
    assert!(near(d.sd, 0.08563, 1e-6) && near(d.pe, 500.0, 1e-6) && near(d.sensitivity, 99.3, 1e-6));
}

#[test]
fn french() {
    let e = ex("french.pdf");
    let d = &e.driver;
    assert!(near(d.fs, 40.0, 1e-6) && near(d.re, 5.5, 1e-6) && near(d.qes, 0.45, 1e-6) && near(d.vas, 0.2083, 1e-6));
    assert!(near(d.mms, 0.185, 1e-6) && near(d.cms, 0.09e-3, 1e-6) && near(d.sd, 0.1277, 1e-6) && near(d.bl, 23.8, 1e-6));
    assert!(near(d.xmax, 0.006, 1e-6) && near(d.pe, 500.0, 1e-6) && near(d.sensitivity, 96.6, 1e-6), "pe {:?}", d.pe);
}

#[test]
fn dual_versions() {
    let e = ex("dual.pdf");
    assert!(near(e.driver.re, 2.9, 1e-6));
    let re = e.found.iter().find(|f| f.param == "re").unwrap();
    assert!(re.alternatives.iter().any(|a| (a.value - 5.6).abs() < 1e-9));
}

#[test]
fn scanned() {
    if std::process::Command::new("tesseract").arg("--version").output().is_err() {
        eprintln!("tesseract absent : test ignoré");
        return;
    }
    let e = ex("scan.pdf");
    let d = &e.driver;
    let got = [d.fs, d.re, d.qms, d.qes, d.qts, d.vas, d.mms, d.sd, d.bl, d.le, d.xmax].iter().filter(|x| x.is_some()).count();
    assert!(got >= 9, "OCR : {got}/11 trouvés {:?}", e.found.iter().map(|f| (&f.param, f.value)).collect::<Vec<_>>());
    assert!(near(d.fs, 30.0, 1e-6) && near(d.vas, 0.274, 1e-6) && near(d.mms, 0.215, 1e-6), "{:?} {:?} {:?}", d.fs, d.vas, d.mms);
}

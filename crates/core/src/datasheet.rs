//! Extraction des paramètres Thiele-Small depuis le texte d'une datasheet (PDF converti en texte).
//! Résultat à faire valider par l'utilisateur : chaque valeur garde l'extrait source.
use crate::driver::Driver;
use regex::Regex;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Found {
    pub param: String,
    /// valeur en SI
    pub value: f64,
    pub raw: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Extraction {
    pub driver: Driver,
    pub found: Vec<Found>,
    pub missing: Vec<String>,
}

struct Spec {
    key: &'static str,
    labels: &'static str,
    /// convertit (valeur, unité en minuscules) -> SI ; None si l'unité est incohérente
    conv: fn(f64, &str) -> Option<f64>,
}

fn hz(v: f64, u: &str) -> Option<f64> {
    if u.starts_with("khz") { Some(v * 1e3) } else if v > 5.0 && v < 3000.0 { Some(v) } else { None }
}
fn ohm(v: f64, _u: &str) -> Option<f64> {
    (v > 0.5 && v < 100.0).then_some(v)
}
fn q(v: f64, _u: &str) -> Option<f64> {
    (v > 0.05 && v < 100.0).then_some(v)
}
fn vol(v: f64, u: &str) -> Option<f64> {
    if u.starts_with("m3") || u.starts_with("m³") { Some(v) } else if u.starts_with("ft") || u.starts_with("cu") { Some(v * 0.0283168) } else if u.starts_with("cm") { Some(v * 1e-6) } else { Some(v * 1e-3) }
}
fn mass(v: f64, u: &str) -> Option<f64> {
    if u.starts_with("kg") { Some(v) } else { Some(v * 1e-3) }
}
fn compl(v: f64, u: &str) -> Option<f64> {
    if u.starts_with("µm") || u.starts_with("um") || u.starts_with("μm") { Some(v * 1e-6) } else if u.starts_with("mm") { Some(v * 1e-3) } else if u.starts_with("m/n") { Some(v) } else { Some(v * 1e-3) }
}
fn area(v: f64, u: &str) -> Option<f64> {
    if u.starts_with("m2") || u.starts_with("m²") { Some(v) } else if u.starts_with("in") || u.starts_with("sq") { Some(v * 6.4516e-4) } else if u.starts_with("mm") { Some(v * 1e-6) } else { Some(v * 1e-4) }
}
fn tm(v: f64, _u: &str) -> Option<f64> {
    (v > 1.0 && v < 60.0).then_some(v)
}
fn ind(v: f64, u: &str) -> Option<f64> {
    if u.starts_with("µh") || u.starts_with("uh") || u.starts_with("μh") { Some(v * 1e-6) } else { Some(v * 1e-3) }
}
fn mm(v: f64, u: &str) -> Option<f64> {
    if u.starts_with("in") { Some(v * 0.0254) } else { Some(v * 1e-3) }
}
fn watt(v: f64, _u: &str) -> Option<f64> {
    (v >= 1.0 && v < 20000.0).then_some(v)
}
fn db(v: f64, _u: &str) -> Option<f64> {
    (v > 70.0 && v < 125.0).then_some(v)
}

const SPECS: &[Spec] = &[
    Spec { key: "fs", labels: r"fs|f0|fo|f\(s\)|resonance frequency|resonant frequency|fréquence de résonance", conv: hz },
    Spec { key: "re", labels: r"re|revc|r\(e\)|dc resistance|voice coil resistance|résistance dc|résistance de la bobine", conv: ohm },
    Spec { key: "qms", labels: r"qms|q\(ms\)", conv: q },
    Spec { key: "qes", labels: r"qes|q\(es\)", conv: q },
    Spec { key: "qts", labels: r"qts|q\(ts\)", conv: q },
    Spec { key: "vas", labels: r"vas|v\(as\)|equivalent (?:air )?volume", conv: vol },
    Spec { key: "mms", labels: r"mms|m\(ms\)|moving mass|masse mobile", conv: mass },
    Spec { key: "cms", labels: r"cms|c\(ms\)|compliance", conv: compl },
    Spec { key: "sd", labels: r"sd|s\(d\)|effective (?:piston |radiating )?area|surface émissive|surface effective", conv: area },
    Spec { key: "bl", labels: r"bl|b·l|b x l|force factor|bl product|facteur de force", conv: tm },
    Spec { key: "le", labels: r"le|lvc|l\(e\)|le ?\(1 ?khz\)|voice coil inductance|inductance", conv: ind },
    Spec { key: "xmax", labels: r"xmax|x\(max\)|linear excursion|max\.? linear excursion|excursion linéaire", conv: mm },
    Spec { key: "pe", labels: r"pe|aes power|power handling|rated power|continuous power|program power|puissance nominale|puissance rms|puissance aes", conv: watt },
    Spec { key: "sensitivity", labels: r"sensitivity|spl|efficiency|sensibilité|rendement", conv: db },
    Spec { key: "znom", labels: r"nominal impedance|impedance|impédance nominale|impédance", conv: ohm },
];

pub fn extract(text: &str) -> Extraction {
    let mut d = Driver { source: "datasheet (extraction auto, à vérifier)".into(), ..Default::default() };
    let mut found = vec![];
    let mut missing = vec![];
    for sp in SPECS {
        let pat = format!(
            r"(?im)(?:^|[^a-z0-9])(?:{})\b(?:[^0-9\n]{{0,40}}?)(\d+(?:[.,]\d+)?)\s*([a-zµμ³²/%·]*(?:/n)?)",
            sp.labels
        );
        let re = Regex::new(&pat).expect("regex");
        let mut got = None;
        for cap in re.captures_iter(text) {
            let num: f64 = match cap[1].replace(',', ".").parse() { Ok(v) => v, Err(_) => continue };
            let unit = cap.get(2).map(|m| m.as_str().to_lowercase()).unwrap_or_default();
            if let Some(v) = (sp.conv)(num, &unit) {
                got = Some((v, cap[0].trim().to_string()));
                break;
            }
        }
        match got {
            Some((v, raw)) => {
                set(&mut d, sp.key, v);
                found.push(Found { param: sp.key.into(), value: v, raw });
            }
            None => missing.push(sp.key.into()),
        }
    }
    Extraction { driver: d, found, missing }
}

fn set(d: &mut Driver, k: &str, v: f64) {
    match k {
        "fs" => d.fs = Some(v),
        "re" => d.re = Some(v),
        "qms" => d.qms = Some(v),
        "qes" => d.qes = Some(v),
        "qts" => d.qts = Some(v),
        "vas" => d.vas = Some(v),
        "mms" => d.mms = Some(v),
        "cms" => d.cms = Some(v),
        "sd" => d.sd = Some(v),
        "bl" => d.bl = Some(v),
        "le" => d.le = Some(v),
        "xmax" => d.xmax = Some(v),
        "pe" => d.pe = Some(v),
        "sensitivity" => d.sensitivity = Some(v),
        "znom" => d.znom = Some(v),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typical_datasheet() {
        let t = "THIELE-SMALL PARAMETERS\nResonance frequency  Fs   52.6 Hz\nDC resistance Re 5.7 Ω\nQms 14.08\nQes 0,67\nQts 0.64\nVas 100.3 l\nMms 105.5 g\nCms 0.09 mm/N\nBL 17.3 Tm\nLe 1.2 mH\nXmax 5.5 mm\nSd 887 cm²\nNominal impedance 8 Ω\nPower handling 300 W AES\nSensitivity 98 dB 1W/1m\n";
        let e = extract(t);
        let d = &e.driver;
        assert_eq!(d.fs, Some(52.6));
        assert_eq!(d.re, Some(5.7));
        assert_eq!(d.qes, Some(0.67));
        assert!((d.vas.unwrap() - 0.1003).abs() < 1e-6);
        assert!((d.mms.unwrap() - 0.1055).abs() < 1e-6);
        assert!((d.cms.unwrap() - 0.09e-3).abs() < 1e-9);
        assert!((d.sd.unwrap() - 0.0887).abs() < 1e-6);
        assert_eq!(d.bl, Some(17.3));
        assert!((d.le.unwrap() - 1.2e-3).abs() < 1e-9);
        assert!((d.xmax.unwrap() - 5.5e-3).abs() < 1e-9);
        assert_eq!(d.pe, Some(300.0));
        assert_eq!(d.sensitivity, Some(98.0));
        assert_eq!(d.znom, Some(8.0));
        assert!(e.missing.is_empty(), "{:?}", e.missing);
    }
}

//! Extraction locale des paramètres Thiele-Small depuis une datasheet.
//!
//! Entrée : mots positionnés (texte du PDF via `pdftotext -bbox-layout`, ou OCR `tesseract` pour les scans).
//! 1. Les mots sont regroupés en lignes visuelles (même hauteur sur la page), ce qui reconstitue les tableaux
//!    même quand libellé, valeur et unité sont dans des colonnes différentes.
//! 2. Pour chaque paramètre, on cherche les libellés connus (FR/EN/DE/IT/ES, symboles), puis les nombres
//!    de la ligne et leur unité (après le nombre, entre libellé et nombre, ou entre parenthèses).
//! 3. Les candidats sont notés (unité reconnue, plausibilité, longueur de la ligne) ; les autres valeurs
//!    de la ligne sont gardées comme alternatives (fiches 4 Ω / 8 Ω côte à côte).
//! 4. Contrôles de cohérence entre paramètres (Qts, Vas, Fs, Qes).
use crate::acoustics::{C0, RHO};
use crate::driver::Driver;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use std::sync::OnceLock;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub page: usize,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Alt {
    pub value: f64,
    pub raw: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Found {
    pub param: String,
    /// valeur en SI
    pub value: f64,
    /// ligne d'origine
    pub raw: String,
    pub page: usize,
    /// boîte englobante de la ligne (points PDF)
    pub bbox: [f64; 4],
    pub score: f64,
    pub alternatives: Vec<Alt>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub ok: bool,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Extraction {
    pub driver: Driver,
    pub found: Vec<Found>,
    pub missing: Vec<String>,
    pub checks: Vec<Check>,
}

/// Ligne visuelle reconstituée.
#[derive(Clone, Debug)]
struct Row {
    page: usize,
    words: Vec<Word>,
    bbox: [f64; 4],
}

impl Row {
    fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// Regroupe les mots en lignes (par page, centre vertical proche).
fn rows_of(words: &[Word]) -> Vec<Row> {
    let mut ws: Vec<Word> = words.iter().filter(|w| !w.text.trim().is_empty()).cloned().collect();
    ws.sort_by(|a, b| (a.page, ((a.y0 + a.y1) * 50.0) as i64).cmp(&(b.page, ((b.y0 + b.y1) * 50.0) as i64)));
    let mut rows: Vec<Row> = vec![];
    for w in ws {
        let yc = (w.y0 + w.y1) / 2.0;
        let h = (w.y1 - w.y0).max(1.0);
        let joined = rows.last_mut().filter(|r| {
            let ryc = (r.bbox[1] + r.bbox[3]) / 2.0;
            r.page == w.page && (yc - ryc).abs() < 0.45 * h.max(r.bbox[3] - r.bbox[1])
        });
        match joined {
            Some(r) => {
                r.bbox = [r.bbox[0].min(w.x0), r.bbox[1].min(w.y0), r.bbox[2].max(w.x1), r.bbox[3].max(w.y1)];
                r.words.push(w);
            }
            None => rows.push(Row { page: w.page, bbox: [w.x0, w.y0, w.x1, w.y1], words: vec![w] }),
        }
    }
    for r in rows.iter_mut() {
        r.words.sort_by(|a, b| a.x0.partial_cmp(&b.x0).unwrap());
    }
    rows
}

/// Mots à partir d'un texte simple (une ligne = une rangée), pour les tests et les fichiers .txt.
pub fn words_from_text(text: &str) -> Vec<Word> {
    let mut v = vec![];
    for (li, line) in text.lines().enumerate() {
        let mut x = 0.0;
        for tok in line.split_whitespace() {
            let w = tok.chars().count() as f64 * 5.0;
            v.push(Word { text: tok.into(), page: 1, x0: x, y0: li as f64 * 12.0, x1: x + w, y1: li as f64 * 12.0 + 10.0 });
            x += w + 5.0;
        }
    }
    v
}

// ---------------------------------------------------------------- paramètres

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Hz,
    Ohm,
    Q,
    Vol,
    Mass,
    Compl,
    Area,
    Diam,
    Bl,
    Ind,
    Len,
    Watt,
    Db,
}

struct Spec {
    key: &'static str,
    /// libellés (regex, minuscules) : symboles puis libellés en clair
    labels: &'static str,
    kind: Kind,
    /// plage plausible en SI
    range: (f64, f64),
}

const SPECS: &[Spec] = &[
    Spec { key: "fs", labels: r"fs|f\s?s|f0|fo|f\(s\)|f_s|fres|resonance\s+frequency|resonant\s+frequency|free[- ]air\s+resonance|fr[ée]quence\s+de\s+r[ée]sonance|resonanzfrequenz|frequenza\s+di\s+risonanza|frecuencia\s+de\s+resonancia", kind: Kind::Hz, range: (8.0, 3000.0) },
    Spec { key: "re", labels: r"re|revc|rdc|r\s?e|r\(e\)|dc\s+resistance|voice\s+coil\s+(?:dc\s+)?resistance|r[ée]sistance\s+(?:dc|continue|de\s+la\s+bobine|bobine)|gleichstromwiderstand|resistenza\s+(?:in\s+)?(?:dc|continua)|resistencia\s+(?:dc|de\s+la\s+bobina)", kind: Kind::Ohm, range: (0.5, 80.0) },
    Spec { key: "qms", labels: r"qms|q\s?ms|q\(ms\)|q_ms|mechanical\s+q|q\s+m[ée]canique", kind: Kind::Q, range: (0.3, 60.0) },
    Spec { key: "qes", labels: r"qes|q\s?es|q\(es\)|q_es|electrical\s+q|q\s+[ée]lectrique", kind: Kind::Q, range: (0.05, 10.0) },
    Spec { key: "qts", labels: r"qts|q\s?ts|q\(ts\)|q_ts|total\s+q|q\s+total", kind: Kind::Q, range: (0.05, 10.0) },
    Spec { key: "vas", labels: r"vas|v\s?as|v\(as\)|v_as|equivalent\s+(?:air\s+)?volume|equivalent\s+compliance\s+volume|volume\s+[ée]quivalent|[äa]quivalentvolumen|volume\s+equivalente|volumen\s+equivalente", kind: Kind::Vol, range: (1e-4, 3.0) },
    Spec { key: "mms", labels: r"mms|m\s?ms|m\(ms\)|m_ms|moving\s+mass|masse\s+mobile|bewegte\s+masse|schwingmasse|massa\s+mobile|masa\s+m[óo]vil", kind: Kind::Mass, range: (1e-3, 1.5) },
    Spec { key: "cms", labels: r"cms|c\s?ms|c\(ms\)|c_ms|(?:mechanical\s+)?compliance|compliance\s+(?:de\s+la\s+)?suspension|nachgiebigkeit|cedevolezza|compliancia", kind: Kind::Compl, range: (1e-6, 5e-3) },
    Spec { key: "sd", labels: r"sd|s\s?d|s\(d\)|s_d|effective\s+(?:piston\s+|radiating\s+|cone\s+)?area|piston\s+area|surface\s+(?:[ée]missive|effective|de\s+membrane)|membranfl[äa]che|area\s+(?:effettiva|del\s+cono)|[áa]rea\s+efectiva", kind: Kind::Area, range: (1e-4, 0.3) },
    Spec { key: "diam", labels: r"effective\s+diameter|piston\s+diameter|diam[eè]tre\s+effectif|effektiver\s+durchmesser|diametro\s+effettivo", kind: Kind::Diam, range: (0.01, 0.6) },
    Spec { key: "bl", labels: r"bl|b\s?l|b\s?[·x\*×]\s?l|b-l|bl\s+product|force\s+factor|facteur\s+de\s+force|antriebsfaktor|kraftfaktor|fattore\s+di\s+forza|factor\s+de\s+fuerza", kind: Kind::Bl, range: (0.5, 60.0) },
    Spec { key: "le", labels: r"le|lvc|l\s?e|l\(e\)|l_e|le\s*(?:@|at)?\s*1\s*khz|voice\s+coil\s+inductance|inductance(?:\s+de\s+la\s+bobine)?|induktivit[äa]t|induttanza|inductancia", kind: Kind::Ind, range: (1e-6, 0.02) },
    Spec { key: "xmax", labels: r"xmax|x\s?max|x\(max\)|x_max|linear\s+(?:excursion|coil\s+travel)|max(?:imum)?\.?\s+linear\s+excursion|d[ée]battement\s+(?:lin[ée]aire|max)|excursion\s+lin[ée]aire|hub\s+linear|escursione\s+lineare|excursi[óo]n\s+lineal", kind: Kind::Len, range: (1e-4, 0.05) },
    Spec { key: "pe", labels: r"pe|p\s?e|aes\s+power|power\s+handling(?:\s+\(aes\))?|rated\s+power|nominal\s+power|continuous\s+power|rms\s+power|power\s+capacity|puissance\s+(?:admissible|nominale|rms|aes)|belastbarkeit|nennbelastbarkeit|potenza\s+(?:nominale|aes|rms)|potencia\s+(?:nominal|aes|rms)", kind: Kind::Watt, range: (1.0, 20000.0) },
    Spec { key: "sensitivity", labels: r"sensitivity|spl\s*(?:1\s*w|2[.,]83)|efficiency|sensibilit[ée]|rendement|kennschalldruck|empfindlichkeit|sensibilit[àa]|sensibilidad", kind: Kind::Db, range: (70.0, 125.0) },
    Spec { key: "znom", labels: r"nominal\s+impedance|impedance(?:\s+nominal)?|z\s?nom|imp[ée]dance(?:\s+nominale)?|nennimpedanz|impedenza(?:\s+nominale)?|impedancia(?:\s+nominal)?", kind: Kind::Ohm, range: (1.0, 64.0) },
];

/// Libellés à éviter pour la puissance (crête, programme, musique).
fn bad_power_context(row: &str) -> bool {
    let r = row.to_lowercase();
    ["program", "peak", "crête", "crete", "music", "max power", "maximum power", "spitzen", "musik", "picco", "pico"].iter().any(|k| r.contains(k))
        && !["aes", "rms", "nominal", "continuous", "continu"].iter().any(|k| r.contains(k))
}

fn unit_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)^\(?\[?(khz|hz|mω|ω|ohms?|ohm|Ω|cu\.?\s?ft|ft3|ft³|ltrs?|litres?|liters?|l|dm3|dm³|cm3|cm³|m3|m³|kg|gr?|grams?|µm/n|μm/n|um/n|mm/n|m/n|cm2|cm²|m2|m²|mm2|mm²|sq\.?\s?in|in2|in²|mm|cm|in|inch|t[·\*x×]?m|n/a|wb/m|mh|µh|μh|uh|h|w|db|t\s?m)\]?\)?[:.,;]?$").unwrap()
    })
}

fn num_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // nombre, éventuellement collé à une unité (« 52.6Hz », « 5,5mm ») ; ± et ~ ignorés
    R.get_or_init(|| Regex::new(r"^[±~≈]?\+?(-?\d+(?:[.,]\d+)?)(?:[eE](-?\d+))?([a-zA-Zµμ³²Ω/·\*×\.]*)[:;,]?$").unwrap())
}

/// Convertit vers le SI selon le type ; None si l'unité est incompatible.
fn to_si(kind: Kind, v: f64, unit: &str) -> Option<f64> {
    let u = unit.to_lowercase().replace(['(', ')', '[', ']', ' ', '.'], "").replace('μ', "µ");
    let u = u.trim_end_matches([':', ';', ',']);
    match kind {
        Kind::Hz => match u {
            "khz" => Some(v * 1e3),
            "hz" | "" => Some(v),
            _ => None,
        },
        Kind::Ohm => match u {
            "ω" | "ohm" | "ohms" | "" => Some(v),
            "mω" => Some(v * 1e-3),
            _ => None,
        },
        Kind::Q => if u.is_empty() { Some(v) } else { None },
        Kind::Vol => match u {
            "l" | "ltr" | "ltrs" | "litre" | "litres" | "liter" | "liters" | "dm3" | "dm³" | "" => Some(v * 1e-3),
            "m3" | "m³" => Some(v),
            "cm3" | "cm³" => Some(v * 1e-6),
            "cuft" | "ft3" | "ft³" => Some(v * 0.0283168),
            _ => None,
        },
        Kind::Mass => match u {
            "g" | "gr" | "gram" | "grams" | "" => Some(v * 1e-3),
            "kg" => Some(v),
            _ => None,
        },
        Kind::Compl => match u {
            "mm/n" => Some(v * 1e-3),
            "µm/n" | "um/n" => Some(v * 1e-6),
            // unité absente (souvent perdue à l'OCR) : 50–2000 → µm/N, sinon mm/N
            "" => Some(if v >= 5.0 { v * 1e-6 } else { v * 1e-3 }),
            "m/n" => Some(v),
            _ => None,
        },
        Kind::Area => match u {
            "cm2" | "cm²" | "cm?" => Some(v * 1e-4),
            "m2" | "m²" | "m?" => Some(v),
            // unité absente : < 2 → m², sinon cm²
            "" => Some(if v < 2.0 { v } else { v * 1e-4 }),
            "mm2" | "mm²" => Some(v * 1e-6),
            "sqin" | "in2" | "in²" => Some(v * 6.4516e-4),
            _ => None,
        },
        Kind::Diam => match u {
            "mm" | "" => Some(v * 1e-3),
            "cm" => Some(v * 1e-2),
            "in" | "inch" => Some(v * 0.0254),
            _ => None,
        },
        Kind::Bl => match u {
            "tm" | "t·m" | "t*m" | "txm" | "t×m" | "n/a" | "wb/m" | "" => Some(v),
            _ => None,
        },
        Kind::Ind => match u {
            "mh" | "" => Some(v * 1e-3),
            "µh" | "uh" => Some(v * 1e-6),
            "h" => Some(v),
            _ => None,
        },
        Kind::Len => match u {
            "mm" | "" => Some(v * 1e-3),
            "cm" => Some(v * 1e-2),
            "in" | "inch" => Some(v * 0.0254),
            _ => None,
        },
        Kind::Watt => match u {
            "w" | "" => Some(v),
            _ => None,
        },
        Kind::Db => match u {
            "db" | "" => Some(v),
            _ => None,
        },
    }
}

fn is_unit(tok: &str) -> bool {
    unit_re().is_match(tok.trim())
}

struct Cand {
    value: f64,
    raw: String,
    page: usize,
    bbox: [f64; 4],
    score: f64,
    alts: Vec<Alt>,
}

/// Mots tolérés entre un libellé et sa valeur : symboles courts, connecteurs, autre libellé du même paramètre, parenthèses.
fn intervening_ok(t: &str, label: &Regex) -> bool {
    let t = t.trim();
    if t.chars().all(|c| !c.is_alphanumeric()) {
        return true; // =, :, -, ±, @, (, ...
    }
    if t.starts_with('(') || t.starts_with('[') || t.ends_with(')') || t.ends_with(']') {
        return true;
    }
    if label.is_match(t) {
        return true;
    }
    let letters = t.chars().filter(|c| c.is_alphabetic()).count();
    letters <= 3 && t.chars().count() <= 5
}

fn label_re(spec: &Spec) -> Regex {
    // le libellé doit être un mot entier (début de ligne/cellule ou séparateur avant, pas de lettre après)
    Regex::new(&format!(r"(?i)(?:^|[^\p{{L}}\d])(?:{})(?:[^\p{{L}}]|$)", spec.labels)).unwrap()
}

fn find_in_row(spec: &Spec, re: &Regex, row: &Row) -> Option<Cand> {
    let text = row.text();
    if spec.key == "pe" && bad_power_context(&text) {
        return None;
    }
    // « Mechanical Q factor  Qms  7.4 » : le libellé long est suivi d'un mot puis du symbole ;
    // on essaie chaque occurrence du libellé, de gauche à droite.
    re.find_iter(&text).find_map(|m| find_at(spec, re, row, &text, m))
}

fn find_at(spec: &Spec, re: &Regex, row: &Row, text: &str, m: regex::Match) -> Option<Cand> {
    // index du premier mot après le libellé
    let mut pos = 0usize;
    let mut first_after = row.words.len();
    for (i, w) in row.words.iter().enumerate() {
        if pos >= m.end().saturating_sub(1) {
            first_after = i;
            break;
        }
        pos += w.text.len() + 1;
    }
    // le libellé peut contenir une unité entre parenthèses : « Vas (l) », « Mms [g] »
    let label_unit = Regex::new(r"[\(\[]([^\)\]]{1,8})[\)\]]").unwrap().captures(&text[..m.end().min(text.len())]).map(|c| c[1].to_string());
    let toks: Vec<&str> = row.words[first_after.min(row.words.len())..].iter().map(|w| w.text.as_str()).collect();
    let mut cands: Vec<(f64, String)> = vec![];
    let mut pending_unit: Option<String> = None;
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i].trim_matches(|c: char| c == '=' || c == ':');
        if t.is_empty() {
            i += 1;
            continue;
        }
        if let Some(c) = num_re().captures(t) {
            let mut v: f64 = c[1].replace(',', ".").parse().unwrap_or(f64::NAN);
            if let Some(e) = c.get(2) {
                v *= 10f64.powi(e.as_str().parse().unwrap_or(0));
            }
            let glued = c.get(3).map(|m| m.as_str()).unwrap_or("");
            // unité : collée, puis mot suivant, puis unité vue avant le nombre, puis unité du libellé
            let mut unit = String::new();
            if !glued.is_empty() && is_unit(glued) {
                unit = glued.into();
            } else if i + 1 < toks.len() && is_unit(toks[i + 1]) {
                unit = toks[i + 1].into();
                // « T m », « cu ft », « sq in »
                if i + 2 < toks.len() && matches!(unit.to_lowercase().as_str(), "t" | "cu" | "sq") {
                    unit = format!("{}{}", unit, toks[i + 2]);
                }
            } else if let Some(u) = &pending_unit {
                unit = u.clone();
            } else if let Some(u) = &label_unit {
                if is_unit(u) {
                    unit = u.clone();
                }
            }
            if let Some(si) = to_si(spec.kind, v, &unit) {
                if si >= spec.range.0 && si <= spec.range.1 && v.is_finite() {
                    cands.push((si, format!("{} {}", t, unit).trim().to_string()));
                }
            }
            // « 35 - 40 » : on ignore la borne haute
            if i + 2 < toks.len() && (toks[i + 1] == "-" || toks[i + 1] == "–" || toks[i + 1] == "/") && num_re().is_match(toks[i + 2]) {
                i += 2;
            }
        } else if is_unit(t) {
            pending_unit = Some(t.into());
        } else if cands.is_empty() && !intervening_ok(t, re) {
            // un vrai mot entre le libellé et la valeur : c'est de la prose, pas une cellule de tableau
            return None;
        }
        i += 1;
    }
    if cands.is_empty() {
        return None;
    }
    // note : ligne courte = probablement une cellule de tableau ; unité explicite = fiable
    let has_unit = cands[0].1.split_whitespace().count() > 1 || cands[0].1.chars().any(|c| c.is_alphabetic());
    let mut score = 1.0;
    if has_unit {
        score += 1.0;
    }
    if row.words.len() <= 8 {
        score += 0.5;
    }
    if m.as_str().trim().len() <= 5 {
        score += 0.3; // symbole
    }
    if cands.len() == 1 {
        score += 0.2;
    }
    let (value, _) = cands[0].clone();
    let alts = cands.iter().skip(1).map(|(v, r)| Alt { value: *v, raw: r.clone() }).collect();
    Some(Cand { value, raw: text.to_string(), page: row.page, bbox: row.bbox, score, alts })
}

pub fn extract_words(words: &[Word]) -> Extraction {
    let rows = rows_of(words);
    let mut d = Driver { source: "datasheet (extraction automatique, à vérifier)".into(), ..Default::default() };
    let mut found = vec![];
    let mut missing = vec![];
    for spec in SPECS {
        let re = label_re(spec);
        let best = rows.iter().filter_map(|r| find_in_row(spec, &re, r)).max_by(|a, b| a.score.partial_cmp(&b.score).unwrap());
        match best {
            Some(c) => {
                set(&mut d, spec.key, c.value);
                found.push(Found { param: spec.key.into(), value: c.value, raw: c.raw, page: c.page, bbox: c.bbox, score: c.score, alternatives: c.alts });
            }
            None => {
                if spec.key != "diam" {
                    missing.push(spec.key.to_string());
                }
            }
        }
    }
    // Sd depuis le diamètre effectif
    if d.sd.is_none() {
        if let Some(f) = found.iter().find(|f| f.param == "diam") {
            d.sd = Some(PI * f.value * f.value / 4.0);
            missing.retain(|m| m != "sd");
        }
    }
    let checks = consistency(&d);
    Extraction { driver: d, found, missing, checks }
}

/// Version texte simple (fichier .txt, tests).
pub fn extract(text: &str) -> Extraction {
    extract_words(&words_from_text(text))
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

/// Contrôles croisés entre paramètres (une fiche cohérente passe tout à quelques % près).
pub fn consistency(d: &Driver) -> Vec<Check> {
    let mut v = vec![];
    let mut chk = |name: &str, a: f64, b: f64, tol: f64, how: &str| {
        let e = (a - b).abs() / b.abs().max(1e-12);
        v.push(Check {
            ok: e <= tol,
            message: if e <= tol { format!("{name} cohérent ({how})") } else { format!("{name} : {a:.4} lu, {b:.4} recalculé ({how}), écart {:.0} %", e * 100.0) },
        });
    };
    if let (Some(qts), Some(qms), Some(qes)) = (d.qts, d.qms, d.qes) {
        chk("Qts", qts, qms * qes / (qms + qes), 0.05, "Qms·Qes/(Qms+Qes)");
    }
    if let (Some(vas), Some(sd), Some(cms)) = (d.vas, d.sd, d.cms) {
        chk("Vas", vas, RHO * C0 * C0 * sd * sd * cms, 0.15, "ρc²·Sd²·Cms");
    }
    if let (Some(fs), Some(mms), Some(cms)) = (d.fs, d.mms, d.cms) {
        chk("Fs", fs, 1.0 / (2.0 * PI * (mms * cms).sqrt()), 0.10, "1/(2π√(Mms·Cms))");
    }
    if let (Some(qes), Some(fs), Some(mms), Some(re), Some(bl)) = (d.qes, d.fs, d.mms, d.re, d.bl) {
        chk("Qes", qes, 2.0 * PI * fs * mms * re / (bl * bl), 0.15, "2π·Fs·Mms·Re/Bl²");
    }
    v
}

// ---------------------------------------------------------------- lecture des sorties d'outils

/// Mots depuis la sortie XHTML de `pdftotext -bbox-layout` (coordonnées en points, origine en haut à gauche).
/// Renvoie aussi la taille des pages.
pub fn parse_bbox_xhtml(x: &str) -> (Vec<Word>, Vec<[f64; 2]>) {
    let page_re = Regex::new(r#"<page width="([\d.]+)" height="([\d.]+)">"#).unwrap();
    let word_re = Regex::new(r#"<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="([\d.]+)">([^<]*)</word>"#).unwrap();
    let mut words = vec![];
    let mut pages = vec![];
    // on découpe par page
    let mut starts: Vec<(usize, [f64; 2])> = page_re.captures_iter(x).map(|c| (c.get(0).unwrap().start(), [c[1].parse().unwrap_or(0.0), c[2].parse().unwrap_or(0.0)])).collect();
    starts.push((x.len(), [0.0, 0.0]));
    for k in 0..starts.len() - 1 {
        pages.push(starts[k].1);
        let seg = &x[starts[k].0..starts[k + 1].0];
        for c in word_re.captures_iter(seg) {
            let t = html_unescape(&c[5]);
            words.push(Word { text: t, page: k + 1, x0: c[1].parse().unwrap_or(0.0), y0: c[2].parse().unwrap_or(0.0), x1: c[3].parse().unwrap_or(0.0), y1: c[4].parse().unwrap_or(0.0) });
        }
    }
    (words, pages)
}

/// Mots depuis la sortie TSV de `tesseract … tsv` ; `scale` convertit les pixels en points.
pub fn parse_tesseract_tsv(tsv: &str, page: usize, scale: f64) -> Vec<Word> {
    let mut v = vec![];
    for line in tsv.lines().skip(1) {
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() < 12 || c[0] != "5" {
            continue;
        }
        let conf: f64 = c[10].parse().unwrap_or(-1.0);
        let text = c[11].trim();
        if text.is_empty() || conf < 20.0 {
            continue;
        }
        let (l, t, w, h): (f64, f64, f64, f64) = (c[6].parse().unwrap_or(0.0), c[7].parse().unwrap_or(0.0), c[8].parse().unwrap_or(0.0), c[9].parse().unwrap_or(0.0));
        v.push(Word { text: text.into(), page, x0: l * scale, y0: t * scale, x1: (l + w) * scale, y1: (t + h) * scale });
    }
    v
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn approx(a: Option<f64>, b: f64) -> bool {
        a.map(|a| (a - b).abs() <= b.abs() * 1e-6 + 1e-12).unwrap_or(false)
    }

    #[test]
    fn simple_list_en() {
        let t = "THIELE-SMALL PARAMETERS\nResonance frequency  Fs   52.6 Hz\nDC resistance Re 5.7 Ω\nQms 14.08\nQes 0,67\nQts 0.64\nVas 100.3 l\nMms 105.5 g\nCms 0.09 mm/N\nBL 17.3 Tm\nLe 1.2 mH\nXmax 5.5 mm\nSd 887 cm²\nNominal impedance 8 Ω\nPower handling 300 W AES\nProgram power 600 W\nSensitivity 98 dB 1W/1m\n";
        let e = extract(t);
        let d = &e.driver;
        assert!(approx(d.fs, 52.6) && approx(d.re, 5.7) && approx(d.qes, 0.67));
        assert!(approx(d.vas, 0.1003) && approx(d.mms, 0.1055) && approx(d.cms, 0.09e-3) && approx(d.sd, 0.0887));
        assert!(approx(d.bl, 17.3) && approx(d.le, 1.2e-3) && approx(d.xmax, 5.5e-3));
        assert!(approx(d.pe, 300.0), "pe {:?}", d.pe);
        assert!(approx(d.sensitivity, 98.0) && approx(d.znom, 8.0));
        assert!(e.missing.is_empty(), "{:?}", e.missing);
    }

    #[test]
    fn unit_before_value_and_label_units() {
        // colonnes « symbole | unité | valeur » et unités entre parenthèses
        let t = "Fs Hz 35\nRe Ω 5,4\nVas (l) 274\nMms [g] 215\nCms µm/N 131\nSd m² 0.122\nBl T m 26.5\nLe µH 2500\nXmax ± 12 mm\n";
        let d = extract(t).driver;
        assert!(approx(d.fs, 35.0), "fs {:?}", d.fs);
        assert!(approx(d.re, 5.4));
        assert!(approx(d.vas, 0.274), "vas {:?}", d.vas);
        assert!(approx(d.mms, 0.215));
        assert!(approx(d.cms, 131e-6), "cms {:?}", d.cms);
        assert!(approx(d.sd, 0.122));
        assert!(approx(d.bl, 26.5));
        assert!(approx(d.le, 2.5e-3));
        assert!(approx(d.xmax, 0.012), "xmax {:?}", d.xmax);
    }

    #[test]
    fn french_labels_and_glued_units() {
        let t = "Fréquence de résonance : 40Hz\nRésistance DC : 5,5Ω\nMasse mobile : 185g\nVolume équivalent : 208,3L\nFacteur de force : 23,8 T·m\nDébattement linéaire : 6mm\nPuissance nominale : 500W\nSensibilité : 96,6 dB\nDiamètre effectif : 403 mm\nQms 7,6\nQes 0,45\n";
        let e = extract(t);
        let d = &e.driver;
        assert!(approx(d.fs, 40.0) && approx(d.re, 5.5) && approx(d.mms, 0.185));
        assert!(approx(d.vas, 0.2083) && approx(d.bl, 23.8) && approx(d.xmax, 0.006) && approx(d.pe, 500.0));
        // Sd recalculé depuis le diamètre effectif
        assert!((d.sd.unwrap() - PI * 0.403 * 0.403 / 4.0).abs() < 1e-6);
    }

    #[test]
    fn two_versions_side_by_side() {
        let t = "Nominal impedance 4 Ω 8 Ω\nRe 2.9 5.6 Ω\nBl 17.1 24.0 Tm\n";
        let e = extract(t);
        assert!(approx(e.driver.re, 2.9));
        let f = e.found.iter().find(|f| f.param == "re").unwrap();
        assert_eq!(f.alternatives.len(), 1);
        assert!((f.alternatives[0].value - 5.6).abs() < 1e-9);
    }

    #[test]
    fn no_false_positive_from_prose() {
        // « Le » article français, « Re » sans valeur plausible
        let t = "Le haut-parleur 18 pouces est conçu pour 2 voies.\nRe: voir page 2\n";
        let d = extract(t).driver;
        assert!(d.le.is_none() || d.le.unwrap() < 0.02);
        assert!(d.re.is_none());
    }

    #[test]
    fn consistency_checks() {
        let t = "Fs 40 Hz\nQms 7.6\nQes 0.45\nQts 0.43\nMms 185 g\nCms 0.09 mm/N\nSd 1277 cm2\nVas 208 l\nRe 5.5\nBl 23.8\n";
        let e = extract(t);
        assert!(!e.checks.is_empty());
        // Qts : 7,6·0,45/8,05 = 0,425 → cohérent
        assert!(e.checks.iter().find(|c| c.message.starts_with("Qts")).unwrap().ok);
    }

    #[test]
    fn rows_from_scattered_table_cells() {
        // libellé à gauche, valeur dans une autre colonne (blocs différents) mais même ligne visuelle
        let w = |t: &str, x: f64, y: f64| Word { text: t.into(), page: 1, x0: x, y0: y, x1: x + 20.0, y1: y + 9.0 };
        let words = vec![w("Moving", 50.0, 100.0), w("mass", 80.0, 100.4), w("Mms", 200.0, 100.2), w("g", 300.0, 100.0), w("105.5", 400.0, 99.8), w("Vas", 200.0, 115.0), w("l", 300.0, 115.0), w("100.3", 400.0, 115.2)];
        let d = extract_words(&words).driver;
        assert!(approx(d.mms, 0.1055), "{:?}", d.mms);
        assert!(approx(d.vas, 0.1003));
    }
}

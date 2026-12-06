//! Mode chantier : fiche de fabrication et liste de débit d'un caisson simulé.
//! Boîte rectangulaire en panneaux d'épaisseur constante ; les côtés sont pleins, le dessus et le
//! dessous passent entre les côtés, l'avant et l'arrière entre les quatre. Valeurs à vérifier
//! sur plan avant découpe (pliage des pavillons à dessiner, découpe HP selon la notice).
use crate::driver::TsFull;
use crate::enclosure::{Enclosure, Flare};
use crate::system::Cabinet;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildOptions {
    /// épaisseur des panneaux (mm)
    #[serde(default = "t18")]
    pub thickness_mm: f64,
    /// masse volumique (kg/m³) : CP bouleau ≈ 680, CP peuplier ≈ 450, MDF ≈ 750
    #[serde(default = "rho_cp")]
    pub density: f64,
    #[serde(default = "mat")]
    pub material: String,
    /// plaque du commerce (mm)
    #[serde(default = "sheet")]
    pub sheet_mm: [f64; 2],
    /// renforts : part du volume intérieur occupée (%)
    #[serde(default = "brace")]
    pub bracing_pct: f64,
}
fn t18() -> f64 {
    18.0
}
fn rho_cp() -> f64 {
    680.0
}
fn mat() -> String {
    "contreplaqué bouleau".into()
}
fn sheet() -> [f64; 2] {
    [2500.0, 1250.0]
}
fn brace() -> f64 {
    3.0
}
impl Default for BuildOptions {
    fn default() -> Self {
        Self { thickness_mm: t18(), density: rho_cp(), material: mat(), sheet_mm: sheet(), bracing_pct: brace() }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Panel {
    pub name: String,
    pub qty: usize,
    /// longueur × largeur (mm)
    pub a_mm: f64,
    pub b_mm: f64,
    pub note: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct HornRow {
    pub segment: usize,
    pub length_mm: f64,
    pub s_in_cm2: f64,
    pub s_out_cm2: f64,
    /// hauteur de passage à largeur intérieure constante (mm)
    pub h_in_mm: f64,
    pub h_out_mm: f64,
    pub flare: String,
    pub part: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct BuildSheet {
    pub title: String,
    pub enclosure: String,
    pub material: String,
    pub thickness_mm: f64,
    pub external_mm: [f64; 3],
    pub internal_mm: [f64; 3],
    pub panels: Vec<Panel>,
    pub horn: Vec<HornRow>,
    pub items: Vec<(String, String)>,
    pub checks: Vec<String>,
    pub area_m2: f64,
    pub sheets: usize,
    pub weight_kg: f64,
}

/// Évent : (longueur physique, accord) à partir de la longueur ou de l'accord (mêmes corrections que le modèle).
fn port(vb: f64, area: f64, fb: Option<f64>, len: Option<f64>) -> (f64, f64) {
    use crate::acoustics::{C0, RHO};
    let c = vb / (RHO * C0 * C0);
    let a = (area / PI).sqrt();
    let end = 8.0 * RHO / (3.0 * PI * PI * a);
    let map = match (len, fb) {
        (Some(l), _) => RHO * (l + 0.85 * a) / area,
        (None, Some(f)) => (1.0 / ((2.0 * PI * f).powi(2) * c) - end).max(1e-3),
        _ => RHO * 0.2 / area,
    };
    let l = (map * area / RHO - 0.85 * a).max(0.0);
    let f = 1.0 / (2.0 * PI * ((map + end) * c).sqrt());
    (l, f)
}

fn r(v: f64) -> f64 {
    (v * 1000.0).round()
}

pub fn build_sheet(cab: &Cabinet, ts: Option<&TsFull>, o: &BuildOptions) -> BuildSheet {
    let t = o.thickness_mm / 1000.0;
    let n = cab.speaker.n_drivers.max(1) as f64;
    let mut ext = cab.size;
    let mut items: Vec<(String, String)> = vec![];
    let mut checks: Vec<String> = vec![];
    let mut horn = vec![];
    let mut extra: Vec<Panel> = vec![];
    // volume net demandé par le modèle (m³) et cloisons internes
    let (enc_name, v_need) = match &cab.speaker.enclosure {
        Enclosure::InfiniteBaffle => ("baffle plan / infini".to_string(), 0.0),
        Enclosure::Sealed { vb, .. } => {
            items.push(("Volume net (clos)".into(), format!("{:.1} L", vb * 1e3)));
            ("clos".into(), *vb)
        }
        Enclosure::Vented { vb, port_area, port_length, fb, .. } => {
            let (pl, f) = port(*vb, *port_area, *fb, *port_length);
            items.push(("Volume net".into(), format!("{:.1} L, accord {:.1} Hz", vb * 1e3, f)));
            let d = 2.0 * (port_area / PI).sqrt();
            items.push(("Évent (tube)".into(), format!("Ø intérieur {:.0} mm, longueur physique {:.0} mm (section {:.0} cm²)", d * 1e3, pl * 1e3, port_area * 1e4)));
            let port_vol = port_area * pl;
            ("bass-reflex".into(), vb + port_vol)
        }
        Enclosure::Bandpass4 { v_rear, v_front, port_area, fb, .. } => {
            let (pl, _) = port(*v_front, *port_area, Some(*fb), None);
            items.push(("Chambre close (arrière)".into(), format!("{:.1} L", v_rear * 1e3)));
            items.push(("Chambre accordée (avant)".into(), format!("{:.1} L, accord {:.1} Hz", v_front * 1e3, fb)));
            items.push(("Évent".into(), format!("section {:.0} cm², longueur physique {:.0} mm", port_area * 1e4, pl * 1e3)));
            ("passe-bande 4".into(), v_rear + v_front + port_area * pl)
        }
        Enclosure::FrontHorn { v_rear, v_front, segments } => {
            items.push(("Chambre arrière".into(), format!("{:.1} L", v_rear * 1e3)));
            items.push(("Chambre de gorge".into(), format!("{:.2} L", v_front * 1e3)));
            let vh: f64 = segments.iter().map(|s| s.length * (s.s_in + s.s_out) / 2.0).sum();
            for (i, s) in segments.iter().enumerate() {
                horn.push((i + 1, s.clone(), "pavillon".to_string()));
            }
            ("pavillon avant".into(), v_rear + v_front + vh)
        }
        Enclosure::TappedHorn { v_throat, segments_1, segments_2 } => {
            items.push(("Chambre de gorge (arrière HP)".into(), format!("{:.1} L", v_throat * 1e3)));
            let vh: f64 = segments_1.iter().chain(segments_2.iter()).map(|s| s.length * (s.s_in + s.s_out) / 2.0).sum();
            let mut k = 0;
            for s in segments_1 {
                k += 1;
                horn.push((k, s.clone(), "section 1 (entre les faces du HP)".to_string()));
            }
            for s in segments_2 {
                k += 1;
                horn.push((k, s.clone(), "section 2 (vers la bouche)".to_string()));
            }
            ("tapped horn".into(), v_throat + vh)
        }
    };
    // dimensions : celles du caisson si renseignées, sinon proportions 0,62 : 1 : 1,62 au volume demandé
    let v_gross_need = v_need * (1.0 + o.bracing_pct / 100.0) + ts.map(|t| t.sd * 0.08 * n).unwrap_or(0.0);
    if ext.iter().any(|v| *v <= 2.0 * t + 0.01) {
        let k = (v_gross_need.max(0.01) / (0.62 * 1.0 * 1.62)).cbrt();
        ext = [0.62 * k + 2.0 * t, k + 2.0 * t, 1.62 * k + 2.0 * t];
        checks.push("Dimensions extérieures absentes : proportions 0,62 : 1 : 1,62 proposées.".into());
    }
    let int = [ext[0] - 2.0 * t, ext[1] - 2.0 * t, ext[2] - 2.0 * t];
    let v_int = int[0] * int[1] * int[2];
    let v_drv = ts.map(|t| t.sd * 0.08 * n).unwrap_or(0.0); // ≈ volume du moteur et du saladier (ESTIMÉ)
    let v_net = v_int * (1.0 - o.bracing_pct / 100.0) - v_drv;
    items.push(("Volume intérieur brut".into(), format!("{:.1} L", v_int * 1e3)));
    items.push(("Volume net estimé".into(), format!("{:.1} L (renforts {:.0} %, HP ≈ {:.1} L estimé)", v_net * 1e3, o.bracing_pct, v_drv * 1e3)));
    if v_need > 0.0 {
        let ratio = v_net / v_need;
        if ratio < 0.97 {
            let k = (v_gross_need / v_int).cbrt();
            checks.push(format!(
                "⚠ Volume insuffisant : {:.1} L disponibles pour {:.1} L demandés. Agrandir d'environ {:.0} % par côté (ex. {:.0} × {:.0} × {:.0} mm extérieur).",
                v_net * 1e3, v_need * 1e3, (k - 1.0) * 100.0, r(int[0] * k + 2.0 * t), r(int[1] * k + 2.0 * t), r(int[2] * k + 2.0 * t)
            ));
        } else if ratio > 1.15 {
            checks.push(format!("Volume disponible {:.1} L pour {:.1} L demandés : prévoir des cloisons ou du remplissage (le pliage d'un pavillon occupe ce volume).", v_net * 1e3, v_need * 1e3));
        } else {
            checks.push(format!("✓ Volume cohérent : {:.1} L disponibles pour {:.1} L demandés.", v_net * 1e3, v_need * 1e3));
        }
    }
    // HP : découpe ≈ diamètre effectif × 1,08 (ESTIMÉ : vérifier la cote de découpe de la notice)
    if let Some(ts) = ts {
        let d = 2.0 * (ts.sd / PI).sqrt();
        items.push(("Découpe HP".into(), format!("{} × Ø ≈ {:.0} mm (Ø effectif {:.0} mm ; prendre la cote de la notice)", n as usize, d * 1.08 * 1e3, d * 1e3)));
        if ts.xmax > 0.0 {
            items.push(("Dégagement arrière".into(), format!("≥ {:.0} mm derrière la membrane (Xmax {:.1} mm + aération)", ts.xmax * 1e3 * 2.0 + 30.0, ts.xmax * 1e3)));
        }
    }
    let open_front = matches!(cab.speaker.enclosure, Enclosure::FrontHorn { .. } | Enclosure::TappedHorn { .. });
    let mut panels = vec![
        Panel { name: "Côtés".into(), qty: 2, a_mm: r(ext[2]), b_mm: r(ext[1]), note: "pleins (hauteur × profondeur)".into() },
        Panel { name: "Dessus / dessous".into(), qty: 2, a_mm: r(int[0]), b_mm: r(ext[1]), note: "entre les côtés".into() },
        Panel { name: "Arrière".into(), qty: 1, a_mm: r(int[0]), b_mm: r(int[2]), note: "entre côtés, dessus et dessous".into() },
    ];
    if !open_front {
        panels.push(Panel { name: "Face avant (baffle)".into(), qty: 1, a_mm: r(int[0]), b_mm: r(int[2]), note: "découpe HP et évent".into() });
    }
    match &cab.speaker.enclosure {
        Enclosure::Vented { vb, port_area, port_length, fb, .. } => {
            // évent en fente sur toute la largeur intérieure
            let (pl, _) = port(*vb, *port_area, *fb, *port_length);
            let h = port_area / int[0];
            extra.push(Panel { name: "Fente d'évent : cloison".into(), qty: 1, a_mm: r(int[0]), b_mm: r((pl - t).max(0.0)), note: format!("fente {:.0} × {:.0} mm (si évent en fente plutôt qu'en tube)", r(int[0]), r(h)) });
        }
        Enclosure::Bandpass4 { v_rear, .. } => {
            let d_rear = v_rear / (int[0] * int[2]);
            extra.push(Panel { name: "Cloison porte-HP".into(), qty: 1, a_mm: r(int[0]), b_mm: r(int[2]), note: format!("à {:.0} mm de l'arrière (chambre close)", r(d_rear)) });
        }
        Enclosure::FrontHorn { v_front, .. } => {
            extra.push(Panel { name: "Plaque porte-HP / chambre de gorge".into(), qty: 1, a_mm: r(int[0]), b_mm: r(int[2] * 0.5), note: format!("chambre de gorge {:.2} L à respecter", v_front * 1e3) });
        }
        _ => {}
    }
    // pavillon : parois à largeur intérieure constante
    let horn_rows: Vec<HornRow> = horn
        .iter()
        .map(|(i, s, part)| HornRow {
            segment: *i,
            length_mm: r(s.length),
            s_in_cm2: (s.s_in * 1e4 * 10.0).round() / 10.0,
            s_out_cm2: (s.s_out * 1e4 * 10.0).round() / 10.0,
            h_in_mm: r(s.s_in / int[0]),
            h_out_mm: r(s.s_out / int[0]),
            flare: match s.flare { Flare::Exp => "exponentiel", Flare::Con => "conique", Flare::Lin => "linéaire" }.into(),
            part: part.clone(),
        })
        .collect();
    if !horn_rows.is_empty() {
        let total: f64 = horn_rows.iter().map(|h| h.length_mm).sum();
        items.push(("Pavillon déplié".into(), format!("{:.0} mm de chemin, largeur intérieure {:.0} mm", total, r(int[0]))));
        for h in &horn_rows {
            extra.push(Panel { name: format!("Paroi de pavillon, segment {}", h.segment), qty: 1, a_mm: h.length_mm, b_mm: r(int[0]), note: format!("passage {:.0} → {:.0} mm ({})", h.h_in_mm, h.h_out_mm, h.flare) });
        }
        if horn_rows.iter().any(|h| h.h_in_mm > r(int[2]) || h.h_out_mm > r(int[2]) || h.h_out_mm > r(int[1])) {
            checks.push("⚠ Une section de passage dépasse la hauteur ou la profondeur intérieure : revoir la largeur ou le pliage.".into());
        }
        checks.push("Pliage à dessiner : les longueurs et sections ci-dessus sont dépliées. Les parois de pavillon sont comptées droites, à recouper selon les angles.".into());
    }
    panels.extend(extra);
    let area: f64 = panels.iter().map(|p| p.qty as f64 * p.a_mm * p.b_mm / 1e6).sum();
    let sheet_area = o.sheet_mm[0] * o.sheet_mm[1] / 1e6;
    let sheets = (area / (sheet_area * 0.8)).ceil().max(1.0) as usize; // 80 % d'utilisation
    let weight = area * t * o.density;
    checks.push(format!("Masse estimée des panneaux : {:.0} kg (sans HP ni quincaillerie).", weight));
    BuildSheet {
        title: cab.name.clone(),
        enclosure: enc_name,
        material: o.material.clone(),
        thickness_mm: o.thickness_mm,
        external_mm: [r(ext[0]), r(ext[1]), r(ext[2])],
        internal_mm: [r(int[0]), r(int[1]), r(int[2])],
        panels,
        horn: horn_rows,
        items,
        checks,
        area_m2: area,
        sheets,
        weight_kg: weight,
    }
}

/// Liste de débit au format CSV (séparateur « ; » pour les tableurs français).
pub fn cut_list_csv(b: &BuildSheet) -> String {
    let mut s = String::from("Pièce;Quantité;Longueur (mm);Largeur (mm);Épaisseur (mm);Remarque\n");
    for p in &b.panels {
        s.push_str(&format!("{};{};{:.0};{:.0};{:.0};{}\n", p.name, p.qty, p.a_mm, p.b_mm, b.thickness_mm, p.note));
    }
    s
}

/// Fiche complète en Markdown.
pub fn sheet_markdown(b: &BuildSheet, version: &str) -> String {
    let mut s = format!("# Fiche de fabrication — {} ({})\n\n", b.title, version);
    s.push_str(&format!("Type : **{}** · Matériau : {} {:.0} mm\n\n", b.enclosure, b.material, b.thickness_mm));
    s.push_str(&format!("Extérieur : **{:.0} × {:.0} × {:.0} mm** (largeur × profondeur × hauteur) · intérieur {:.0} × {:.0} × {:.0} mm\n\n", b.external_mm[0], b.external_mm[1], b.external_mm[2], b.internal_mm[0], b.internal_mm[1], b.internal_mm[2]));
    s.push_str("## Caractéristiques\n\n");
    for (k, v) in &b.items {
        s.push_str(&format!("- {k} : {v}\n"));
    }
    s.push_str("\n## Liste de débit\n\n| Pièce | Qté | Longueur | Largeur | Remarque |\n|---|---|---|---|---|\n");
    for p in &b.panels {
        s.push_str(&format!("| {} | {} | {:.0} | {:.0} | {} |\n", p.name, p.qty, p.a_mm, p.b_mm, p.note));
    }
    s.push_str(&format!("\nSurface totale {:.2} m² · {} plaque(s) {} · masse ≈ {:.0} kg\n", b.area_m2, b.sheets, b.material, b.weight_kg));
    if !b.horn.is_empty() {
        s.push_str("\n## Pavillon déplié\n\n| Seg. | Partie | Longueur (mm) | S entrée (cm²) | S sortie (cm²) | Passage (mm) | Profil |\n|---|---|---|---|---|---|---|\n");
        for h in &b.horn {
            s.push_str(&format!("| {} | {} | {:.0} | {:.1} | {:.1} | {:.0} → {:.0} | {} |\n", h.segment, h.part, h.length_mm, h.s_in_cm2, h.s_out_cm2, h.h_in_mm, h.h_out_mm, h.flare));
        }
    }
    s.push_str("\n## Contrôles\n\n");
    for c in &b.checks {
        s.push_str(&format!("- {c}\n"));
    }
    s.push_str("\n_Généré par soundsim depuis la simulation. Les cotes de découpe HP, le volume du moteur et le pliage sont ESTIMÉS : vérifier sur plan et sur la notice avant découpe._\n");
    s
}

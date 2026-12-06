//! Lecture d'un PDF de datasheet avec des outils locaux (poppler, tesseract) : texte positionné,
//! repli OCR pour les scans, aperçus PNG des pages.
use crate::datasheet::{parse_bbox_xhtml, parse_tesseract_tsv, Word};
use serde::Serialize;
use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, Serialize)]
pub struct PdfText {
    pub words: Vec<Word>,
    /// taille des pages (points)
    pub pages: Vec<[f64; 2]>,
    pub ocr: bool,
    pub text: String,
}

fn run(cmd: &mut Command) -> Result<Vec<u8>, String> {
    let out = cmd.output().map_err(|e| format!("{:?} indisponible : {e}", cmd.get_program()))?;
    if !out.status.success() {
        return Err(format!("{:?} : {}", cmd.get_program(), String::from_utf8_lossy(&out.stderr)));
    }
    Ok(out.stdout)
}

/// Langues OCR disponibles parmi fra, eng, deu, ita, spa.
fn ocr_langs() -> String {
    let have = Command::new("tesseract").arg("--list-langs").output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let l: Vec<&str> = ["eng", "fra", "deu", "ita", "spa"].into_iter().filter(|x| have.lines().any(|h| h.trim() == *x)).collect();
    if l.is_empty() { "eng".into() } else { l.join("+") }
}

pub fn read_pdf(pdf: &Path, workdir: &Path) -> Result<PdfText, String> {
    let x = run(Command::new("pdftotext").arg("-bbox-layout").arg(pdf).arg("-"))?;
    let (words, pages) = parse_bbox_xhtml(&String::from_utf8_lossy(&x));
    let real = words.iter().filter(|w| w.text.chars().any(|c| c.is_alphanumeric())).count();
    if real >= 15 {
        let text = String::from_utf8_lossy(&run(Command::new("pdftotext").arg("-layout").arg(pdf).arg("-"))?).to_string();
        return Ok(PdfText { words, pages, ocr: false, text });
    }
    // scan : OCR des 4 premières pages à 300 dpi
    std::fs::create_dir_all(workdir).map_err(|e| e.to_string())?;
    let prefix = workdir.join("ocr");
    run(Command::new("pdftoppm").args(["-r", "300", "-l", "4", "-gray", "-png"]).arg(pdf).arg(&prefix))?;
    let mut imgs: Vec<_> = std::fs::read_dir(workdir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).filter(|p| p.file_name().map(|n| n.to_string_lossy().starts_with("ocr")).unwrap_or(false)).collect();
    imgs.sort();
    let langs = ocr_langs();
    let scale = 72.0 / 300.0;
    let mut all = vec![];
    let mut text = String::new();
    let mut pages_out = vec![];
    for (k, img) in imgs.iter().enumerate() {
        let tsv = String::from_utf8_lossy(&run(Command::new("tesseract").arg(img).arg("-").args(["-l", &langs, "--psm", "6", "tsv"]))?).to_string();
        let ws = parse_tesseract_tsv(&tsv, k + 1, scale);
        text.push_str(&ws.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
        text.push('\n');
        all.extend(ws);
        pages_out.push(pages.get(k).copied().unwrap_or([595.0, 842.0]));
    }
    Ok(PdfText { words: all, pages: pages_out, ocr: true, text })
}

/// Aperçus PNG des premières pages (pour surligner les valeurs trouvées).
pub fn render_previews(pdf: &Path, dir: &Path, max_pages: usize) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    run(Command::new("pdftoppm").args(["-r", "90", "-l", &max_pages.to_string(), "-png"]).arg(pdf).arg(dir.join("page")))?;
    let mut v: Vec<String> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with("page") && n.ends_with(".png")).collect();
    v.sort();
    Ok(v)
}

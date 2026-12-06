//! Serveur web soundsim : API JSON + interface statique.
mod seed;

use axum::{
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Router,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use soundsim_core::{
    curves::parse_curve,
    datasheet,
    driver::Driver,
    fdtd::{self, Grid},
    freq::FreqGrid,
    stl::{Mesh, Placement},
    system::{self, FdtdSet, Project},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tower_http::{compression::CompressionLayer, services::ServeDir};

#[derive(Clone)]
struct AppState {
    data: PathBuf,
    jobs: Arc<Mutex<HashMap<String, Job>>>,
    /// un seul calcul FDTD à la fois
    fdtd_lock: Arc<tokio::sync::Semaphore>,
    /// cache des résultats FDTD chargés : projet → (empreinte, résultats)
    cache: Arc<Mutex<HashMap<String, (String, Arc<FdtdSet>)>>>,
}

#[derive(Clone, Serialize)]
struct Job {
    project: String,
    status: String,
    progress: f64,
    message: String,
}

type ApiResult = Result<Response, (StatusCode, String)>;

fn bad<E: std::fmt::Display>(e: E) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, e.to_string())
}

impl AppState {
    fn lib_path(&self) -> PathBuf {
        self.data.join("library.json")
    }
    fn proj_dir(&self, id: &str) -> Result<PathBuf, (StatusCode, String)> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(bad("identifiant invalide"));
        }
        Ok(self.data.join("projects").join(id))
    }
    fn library(&self) -> Vec<Driver> {
        std::fs::read(self.lib_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn save_library(&self, l: &[Driver]) -> std::io::Result<()> {
        std::fs::write(self.lib_path(), serde_json::to_vec_pretty(l)?)
    }
    fn load_project(&self, id: &str) -> Result<Project, (StatusCode, String)> {
        let b = std::fs::read(self.proj_dir(id)?.join("project.json")).map_err(|_| (StatusCode::NOT_FOUND, "projet introuvable".to_string()))?;
        let mut p: Project = serde_json::from_slice(&b).map_err(bad)?;
        p.migrate();
        // la bibliothèque fait foi pour les HP
        let lib = self.library();
        for d in lib {
            if !p.drivers.iter().any(|x| x.id == d.id) {
                p.drivers.push(d);
            } else if let Some(x) = p.drivers.iter_mut().find(|x| x.id == d.id) {
                *x = d;
            }
        }
        Ok(p)
    }
    fn save_project(&self, id: &str, p: &Project) -> Result<(), (StatusCode, String)> {
        let dir = self.proj_dir(id)?;
        std::fs::create_dir_all(&dir).map_err(bad)?;
        let mut p = p.clone();
        p.drivers.clear();
        std::fs::write(dir.join("project.json"), serde_json::to_vec_pretty(&p).map_err(bad)?).map_err(bad)
    }
    fn meshes(&self, id: &str, p: &Project) -> HashMap<String, Mesh> {
        let mut m = HashMap::new();
        let Ok(dir) = self.proj_dir(id) else { return m };
        for c in &p.cabinets {
            if let Some(f) = &c.stl {
                if let Ok(b) = std::fs::read(dir.join("files").join(f)) {
                    if let Ok(mesh) = Mesh::parse(&b) {
                        m.insert(f.clone(), mesh);
                    }
                }
            }
        }
        m
    }
    /// Résultats FDTD valides pour l'état géométrique actuel du projet.
    fn fdtd_for(&self, id: &str, p: &Project) -> Option<Arc<FdtdSet>> {
        if !p.fdtd.enabled {
            return None;
        }
        let fp = fingerprint(p);
        if let Some((f, s)) = self.cache.lock().unwrap().get(id) {
            if *f == fp {
                return Some(s.clone());
            }
        }
        let b = std::fs::read(self.proj_dir(id).ok()?.join("fdtd.msgpack")).ok()?;
        let (f, set): (String, FdtdSet) = rmp_serde::from_slice(&b).ok()?;
        if f != fp {
            return None;
        }
        let set = Arc::new(set);
        self.cache.lock().unwrap().insert(id.to_string(), (f, set.clone()));
        Some(set)
    }
}

/// Empreinte de tout ce qui change la propagation (positions, géométrie, environnement), pas les filtres ni les gains.
fn fingerprint(p: &Project) -> String {
    let geo: Vec<Value> = p
        .sources
        .iter()
        .filter(|s| s.enabled)
        .map(|s| {
            let c = p.cabinets.iter().find(|c| c.id == s.cabinet_id);
            json!([s.id, s.position, s.azimuth_deg, c.map(|c| (c.size, c.stl.clone()))])
        })
        .collect();
    let v = json!([geo, p.environment, p.fdtd, p.obstacles, p.audience, p.map_height, p.listeners.iter().map(|l| l.position).collect::<Vec<_>>()]);
    format!("{:x}", fxhash(v.to_string().as_bytes()))
}
fn fxhash(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for x in b {
        h ^= *x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();
    let data = PathBuf::from(std::env::var("SOUNDSIM_DATA").unwrap_or_else(|_| "./data".into()));
    let web = PathBuf::from(std::env::var("SOUNDSIM_WEB").unwrap_or_else(|_| "./web".into()));
    let threads: usize = std::env::var("SOUNDSIM_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    if threads > 0 {
        rayon::ThreadPoolBuilder::new().num_threads(threads).build_global().ok();
    }
    std::fs::create_dir_all(data.join("projects")).expect("dossier de données");
    let st = AppState { data: data.clone(), jobs: Default::default(), fdtd_lock: Arc::new(tokio::sync::Semaphore::new(1)), cache: Default::default() };
    if !st.lib_path().exists() {
        st.save_library(&seed::library()).unwrap();
    }
    if std::fs::read_dir(data.join("projects")).map(|mut d| d.next().is_none()).unwrap_or(true) {
        st.save_project("dub-plein-air", &seed::dub_project()).unwrap();
        st.save_project("dub-salle", &seed::room_project()).unwrap();
    }
    let api = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/gpu", get(gpu_ep))
        .route("/library", get(get_library).post(put_driver))
        .route("/library/{id}", axum::routing::delete(del_driver))
        .route("/library/{id}/ts", get(driver_ts))
        .route("/library/extract", post(extract_pdf))
        .route("/datasheets/{doc}/{name}", get(datasheet_file))
        .route("/library/preview", post(preview_driver))
        .route("/curve/parse", post(parse_curve_ep))
        .route("/hornresp/parse", post(hornresp_ep))
        .route("/projects", get(list_projects).post(create_project))
        .route("/projects/{id}", get(get_project).put(put_project).delete(del_project))
        .route("/projects/{id}/cabinet/{cid}", post(cabinet_ep))
        .route("/projects/{id}/points", post(points_ep))
        .route("/projects/{id}/map", post(map_ep))
        .route("/projects/{id}/ir", post(ir_ep))
        .route("/projects/{id}/align", post(align_ep))
        .route("/projects/{id}/build/{cid}", post(build_ep))
        .route("/projects/{id}/limits", post(limits_ep))
        .route("/projects/{id}/score", post(score_ep))
        .route("/projects/{id}/fdtd", post(fdtd_start).get(fdtd_status))
        .route("/projects/{id}/snapshots", get(snapshots_ep))
        .route("/projects/{id}/stl", post(upload_stl))
        .route("/projects/{id}/files/{name}", get(get_file))
        .route("/jobs/{id}", get(job_ep))
        .layer(DefaultBodyLimit::max(200 * 1024 * 1024));
    let app = Router::new()
        .nest("/api", api)
        .fallback_service(ServeDir::new(web).append_index_html_on_directories(true))
        .layer(CompressionLayer::new())
        .with_state(st);
    let addr = std::env::var("SOUNDSIM_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into());
    tracing::info!("soundsim {} sur http://{addr}", env!("CARGO_PKG_VERSION"));
    let l = tokio::net::TcpListener::bind(&addr).await.unwrap();
    axum::serve(l, app).await.unwrap();
}

// ---------- bibliothèque HP ----------

async fn get_library(State(st): State<AppState>) -> Json<Vec<Driver>> {
    Json(st.library())
}

async fn put_driver(State(st): State<AppState>, Json(mut d): Json<Driver>) -> ApiResult {
    if d.id.is_empty() {
        let base: String = format!("{}-{}", d.brand, d.model).to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        d.id = if base.trim_matches('-').is_empty() { uuid::Uuid::new_v4().to_string() } else { base };
    }
    let mut l = st.library();
    match l.iter_mut().find(|x| x.id == d.id) {
        Some(x) => *x = d.clone(),
        None => l.push(d.clone()),
    }
    st.save_library(&l).map_err(bad)?;
    let ts = d.complete();
    Ok(Json(json!({"driver": d, "ts": ts.as_ref().ok(), "error": ts.err()})).into_response())
}

async fn preview_driver(Json(d): Json<Driver>) -> ApiResult {
    let ts = d.complete();
    Ok(Json(json!({"ts": ts.as_ref().ok(), "error": ts.err()})).into_response())
}

async fn del_driver(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let mut l = st.library();
    l.retain(|d| d.id != id);
    st.save_library(&l).map_err(bad)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn driver_ts(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let d = st.library().into_iter().find(|d| d.id == id).ok_or((StatusCode::NOT_FOUND, "HP introuvable".into()))?;
    Ok(Json(d.complete().map_err(bad)?).into_response())
}

/// Dépôt d'une datasheet PDF (ou texte) → paramètres extraits, à valider.
/// Lecture 100 % locale d'une datasheet : texte positionné (poppler), OCR tesseract si scan,
/// aperçus PNG des pages pour l'affichage côte à côte avec les valeurs trouvées.
async fn extract_pdf(State(st): State<AppState>, mut mp: Multipart) -> ApiResult {
    while let Some(field) = mp.next_field().await.map_err(bad)? {
        let name = field.file_name().unwrap_or("datasheet").to_string();
        let bytes = field.bytes().await.map_err(bad)?;
        if !bytes.starts_with(b"%PDF") {
            // texte brut collé ou .txt
            let text = String::from_utf8_lossy(&bytes).to_string();
            let mut ex = datasheet::extract(&text);
            ex.driver.notes = format!("Importé depuis {name}");
            let ts = ex.driver.complete();
            return Ok(Json(json!({"extraction": ex, "ts": ts.as_ref().ok(), "error": ts.err(), "text": text.chars().take(20000).collect::<String>()})).into_response());
        }
        let doc = uuid::Uuid::new_v4().to_string();
        let dir = st.data.join("datasheets").join(&doc);
        std::fs::create_dir_all(&dir).map_err(bad)?;
        let pdf = dir.join("source.pdf");
        std::fs::write(&pdf, &bytes).map_err(bad)?;
        let (pdf2, dir2) = (pdf.clone(), dir.clone());
        let (t, previews) = tokio::task::spawn_blocking(move || {
            let t = soundsim_core::pdfread::read_pdf(&pdf2, &dir2.join("work"));
            let pv = soundsim_core::pdfread::render_previews(&pdf2, &dir2, 4).unwrap_or_default();
            let _ = std::fs::remove_dir_all(dir2.join("work"));
            (t, pv)
        }).await.map_err(bad)?;
        let t = t.map_err(|e| bad(format!("lecture du PDF impossible : {e}")))?;
        if t.words.is_empty() {
            return Err(bad("aucun texte lisible, même par OCR : saisir les paramètres à la main"));
        }
        let mut ex = datasheet::extract_words(&t.words);
        ex.driver.notes = format!("Importé depuis {name}{}", if t.ocr { " (OCR)" } else { "" });
        let ts = ex.driver.complete();
        return Ok(Json(json!({
            "extraction": ex, "ts": ts.as_ref().ok(), "error": ts.err(),
            "text": t.text.chars().take(20000).collect::<String>(),
            "doc": doc, "ocr": t.ocr, "pages": t.pages, "previews": previews,
        })).into_response());
    }
    Err(bad("aucun fichier reçu"))
}

async fn datasheet_file(State(st): State<AppState>, Path((doc, name)): Path<(String, String)>) -> ApiResult {
    if uuid::Uuid::parse_str(&doc).is_err() || name.contains('/') || name.contains("..") {
        return Err(bad("nom invalide"));
    }
    let b = std::fs::read(st.data.join("datasheets").join(&doc).join(&name)).map_err(|_| (StatusCode::NOT_FOUND, "fichier introuvable".to_string()))?;
    let ct = if name.ends_with(".png") { "image/png" } else if name.ends_with(".pdf") { "application/pdf" } else { "application/octet-stream" };
    Ok(([(axum::http::header::CONTENT_TYPE, ct)], b).into_response())
}

async fn parse_curve_ep(body: String) -> ApiResult {
    Ok(Json(parse_curve(&body).map_err(bad)?).into_response())
}

/// Import d'un enregistrement Hornresp (.txt) : géométrie + HP du fichier + interprétation proposée.
async fn hornresp_ep(body: axum::body::Bytes) -> ApiResult {
    let txt = String::from_utf8_lossy(&body);
    Ok(Json(soundsim_core::hornresp::parse(&txt).map_err(bad)?).into_response())
}

// ---------- projets ----------

async fn list_projects(State(st): State<AppState>) -> ApiResult {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(st.data.join("projects")) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if let Ok(b) = std::fs::read(e.path().join("project.json")) {
                if let Ok(p) = serde_json::from_slice::<Value>(&b) {
                    v.push(json!({"id": id, "name": p["name"], "env": p["environment"]["type"]}));
                }
            }
        }
    }
    v.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(Json(v).into_response())
}

#[derive(Deserialize)]
struct NewProject {
    name: String,
    /// "dub-plein-air", "dub-salle" ou id d'un projet à copier
    template: Option<String>,
}

async fn create_project(State(st): State<AppState>, Json(np): Json<NewProject>) -> ApiResult {
    let mut p = match np.template.as_deref() {
        Some("salle") => seed::room_project(),
        Some(t) if t != "plein-air" => st.load_project(t)?,
        _ => seed::dub_project(),
    };
    p.name = np.name;
    let id = uuid::Uuid::new_v4().simple().to_string()[..10].to_string();
    st.save_project(&id, &p)?;
    Ok(Json(json!({"id": id})).into_response())
}

async fn get_project(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let p = st.load_project(&id)?;
    let has_fdtd = st.fdtd_for(&id, &p).is_some();
    Ok(Json(json!({"project": p, "fdtd_valid": has_fdtd})).into_response())
}

async fn put_project(State(st): State<AppState>, Path(id): Path<String>, Json(p): Json<Project>) -> ApiResult {
    st.save_project(&id, &p)?;
    let p = st.load_project(&id)?;
    Ok(Json(json!({"ok": true, "fdtd_valid": st.fdtd_for(&id, &p).is_some()})).into_response())
}

async fn del_project(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    std::fs::remove_dir_all(st.proj_dir(&id)?).map_err(bad)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Deserialize)]
struct CabReq {
    project: Option<Project>,
    volts: Option<f64>,
    amp_vmax: Option<f64>,
    fmin: Option<f64>,
    fmax: Option<f64>,
}

async fn cabinet_ep(State(st): State<AppState>, Path((id, cid)): Path<(String, String)>, Json(r): Json<CabReq>) -> ApiResult {
    let p = match r.project {
        Some(mut p) => {
            p.drivers = st.library();
            p
        }
        None => st.load_project(&id)?,
    };
    let cab = p.cabinets.iter().find(|c| c.id == cid).ok_or((StatusCode::NOT_FOUND, "caisson introuvable".into()))?;
    let fr = FreqGrid::new(r.fmin.unwrap_or(10.0), r.fmax.unwrap_or(20000.0), 48).freqs();
    let resp = system::cabinet_response(&p, cab, &fr, r.volts.unwrap_or(2.83), r.amp_vmax).map_err(bad)?;
    let ts = p.drivers.iter().find(|d| d.id == cab.driver_id).and_then(|d| d.complete().ok());
    Ok(Json(json!({"response": resp, "ts": ts})).into_response())
}

async fn points_ep(State(st): State<AppState>, Path(id): Path<String>, body: Option<Json<Project>>) -> ApiResult {
    let p = match body {
        Some(Json(p)) => {
            let mut p = p;
            p.drivers = st.library();
            p
        }
        None => st.load_project(&id)?,
    };
    let fd = st.fdtd_for(&id, &p);
    let r = tokio::task::spawn_blocking(move || system::listener_responses(&p, fd.as_deref())).await.map_err(bad)?.map_err(bad)?;
    Ok(Json(r).into_response())
}

#[derive(Deserialize)]
struct MapReq {
    project: Option<Project>,
    freqs: Option<Vec<f64>>,
    bands: Option<Vec<(String, f64, f64)>>,
}

async fn map_ep(State(st): State<AppState>, Path(id): Path<String>, Json(r): Json<MapReq>) -> ApiResult {
    let p = match r.project {
        Some(mut p) => {
            p.drivers = st.library();
            p
        }
        None => st.load_project(&id)?,
    };
    let freqs = r.freqs.unwrap_or_else(|| vec![31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0, 10000.0, 12500.0, 16000.0]);
    let bands = r.bands.unwrap_or_else(|| p.bands());
    let fd = st.fdtd_for(&id, &p);
    let used_fdtd = fd.is_some();
    let m = tokio::task::spawn_blocking(move || system::spl_map(&p, fd.as_deref(), &freqs, &bands)).await.map_err(bad)?.map_err(bad)?;
    let enc = |v: &Vec<f32>| -> String {
        // dB × 10 en i16 (NaN → i16::MIN), base64
        let b: Vec<u8> = v.iter().flat_map(|x| (if x.is_finite() { (x * 10.0).round().clamp(-32000.0, 32000.0) as i16 } else { i16::MIN }).to_le_bytes()).collect();
        base64::engine::general_purpose::STANDARD.encode(b)
    };
    Ok(Json(json!({
        "z": m.z, "step": m.step, "nx": m.nx, "ny": m.ny, "freqs": m.freqs, "used_fdtd": used_fdtd,
        "spl": m.spl.iter().map(enc).collect::<Vec<_>>(),
        "bands": m.bands.iter().map(|(n, v)| json!({"name": n, "spl": enc(v)})).collect::<Vec<_>>(),
        "outputs": m.outputs.iter().map(|(id, v)| json!({"id": id, "spl": enc(v)})).collect::<Vec<_>>(),
    }))
    .into_response())
}

#[derive(serde::Deserialize)]
struct IrReq {
    project: Option<Project>,
    position: [f64; 3],
    listener: Option<usize>,
    #[serde(default = "fs48")]
    fs: f64,
}
fn fs48() -> f64 {
    48000.0
}

/// Réponse impulsionnelle en un point, pour écouter un morceau « depuis la piste » (convolution navigateur).
async fn ir_ep(State(st): State<AppState>, Path(id): Path<String>, Json(r): Json<IrReq>) -> ApiResult {
    let p = match r.project {
        Some(mut p) => {
            p.drivers = st.library();
            p
        }
        None => st.load_project(&id)?,
    };
    let fs = r.fs.clamp(22050.0, 96000.0);
    // longueur : trajet le plus long du domaine + réverbération (sources images) ≈ 2 × diagonale / c + 0,3 s
    let sz = p.environment.size();
    let diag = (sz[0] * sz[0] + sz[1] * sz[1] + sz[2] * sz[2]).sqrt();
    let secs = 2.0 * diag / soundsim_core::acoustics::C0 + 0.3;
    let n = ((secs * fs) as usize).next_power_of_two().clamp(16384, 262144);
    let fd = st.fdtd_for(&id, &p);
    let li = r.listener;
    let pos = r.position;
    let ir = tokio::task::spawn_blocking(move || system::point_ir(&p, fd.as_deref(), pos, li, fs, n)).await.map_err(bad)?.map_err(bad)?;
    let b: Vec<u8> = ir.iter().flat_map(|x| x.to_le_bytes()).collect();
    Ok(Json(json!({"fs": fs, "n": n, "ir": base64::engine::general_purpose::STANDARD.encode(b)})).into_response())
}

#[derive(serde::Deserialize)]
struct ToolReq {
    project: Option<Project>,
    /// points d'écoute retenus (vide = tous)
    #[serde(default)]
    listeners: Vec<usize>,
}
impl AppState {
    fn req_project(&self, id: &str, p: Option<Project>) -> Result<Project, (StatusCode, String)> {
        match p {
            Some(mut p) => {
                p.drivers = self.library();
                p.migrate();
                Ok(p)
            }
            None => self.load_project(id),
        }
    }
}

#[derive(serde::Deserialize)]
struct BuildReq {
    project: Option<Project>,
    #[serde(default)]
    options: soundsim_core::build::BuildOptions,
}

/// Mode chantier : fiche de fabrication, liste de débit (CSV) et fiche Markdown d'un caisson.
async fn build_ep(State(st): State<AppState>, Path((id, cid)): Path<(String, String)>, Json(r): Json<BuildReq>) -> ApiResult {
    let p = st.req_project(&id, r.project)?;
    let cab = p.cabinets.iter().find(|c| c.id == cid).ok_or_else(|| bad("caisson introuvable"))?;
    let ts = p.drivers.iter().find(|d| d.id == cab.driver_id).and_then(|d| d.complete().ok());
    let b = soundsim_core::build::build_sheet(cab, ts.as_ref(), &r.options);
    let md = soundsim_core::build::sheet_markdown(&b, &format!("soundsim {}", env!("CARGO_PKG_VERSION")));
    let csv = soundsim_core::build::cut_list_csv(&b);
    Ok(Json(json!({"sheet": b, "markdown": md, "csv": csv})).into_response())
}

/// Alignement automatique des voies (délais, polarités) aux points d'écoute.
async fn align_ep(State(st): State<AppState>, Path(id): Path<String>, Json(r): Json<ToolReq>) -> ApiResult {
    let p = st.req_project(&id, r.project)?;
    let fd = st.fdtd_for(&id, &p);
    let res = tokio::task::spawn_blocking(move || soundsim_core::tools::align(&p, fd.as_deref(), &r.listeners)).await.map_err(bad)?.map_err(bad)?;
    Ok(Json(res).into_response())
}

/// SPL max réel et seuils de limiteurs par voie.
async fn limits_ep(State(st): State<AppState>, Path(id): Path<String>, Json(r): Json<ToolReq>) -> ApiResult {
    let p = st.req_project(&id, r.project)?;
    let fd = st.fdtd_for(&id, &p);
    let res = tokio::task::spawn_blocking(move || soundsim_core::tools::limits(&p, fd.as_deref(), &r.listeners)).await.map_err(bad)?.map_err(bad)?;
    Ok(Json(res).into_response())
}

/// Score d'uniformité sur la piste (zones de public, sinon tout le sol) par bande.
async fn score_ep(State(st): State<AppState>, Path(id): Path<String>, Json(r): Json<ToolReq>) -> ApiResult {
    let p = st.req_project(&id, r.project)?;
    let fd = st.fdtd_for(&id, &p);
    let used_fdtd = fd.is_some();
    let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let freqs = vec![31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0, 10000.0, 12500.0, 16000.0];
        let bands = p.bands();
        let m = system::spl_map(&p, fd.as_deref(), &freqs, &bands)?;
        let mask = soundsim_core::tools::map_mask(&p, m.nx, m.ny, m.step);
        let u: Vec<_> = m.bands.iter().map(|(n, v)| soundsim_core::tools::uniformity(n, v, &mask)).collect();
        Ok(json!({"bands": u, "used_fdtd": used_fdtd, "zone": if p.audience.iter().any(|c| c.zone.is_some()) { "zones de public" } else { "tout le sol (hors 1 m autour des caissons)" }}))
    })
    .await
    .map_err(bad)?
    .map_err(bad)?;
    Ok(Json(res).into_response())
}

/// Matériel de calcul détecté (pour vérifier le passage de la Tesla P4 au conteneur).
async fn gpu_ep() -> ApiResult {
    let info = tokio::task::spawn_blocking(soundsim_core::fdtd_gpu::describe).await.map_err(bad)?;
    Ok(Json(info).into_response())
}

// ---------- FDTD ----------

async fn fdtd_status(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let p = st.load_project(&id)?;
    let size = p.environment.size();
    let dx = soundsim_core::acoustics::C0 / p.fdtd.fmax / p.fdtd.ppw;
    let cells = (size[0] / dx).ceil() * (size[1] / dx).ceil() * (size[2] / dx).ceil();
    let steps = p.fdtd.duration / (0.995 / 3f64.sqrt() * dx / soundsim_core::acoustics::C0);
    let n_src = p.sources.iter().filter(|s| s.enabled).count() as f64;
    let job = st.jobs.lock().unwrap().iter().find(|(_, j)| j.project == id && j.status == "en cours").map(|(k, j)| (k.clone(), j.clone()));
    Ok(Json(json!({
        "valid": st.fdtd_for(&id, &p).is_some(),
        "estimate": {"dx": dx, "cells_millions": cells / 1e6, "steps": steps.ceil(), "ram_mb": cells * 12.0 / 1e6,
                     "gupdates": cells * steps * n_src / 1e9},
        "job": job,
    }))
    .into_response())
}

async fn fdtd_start(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let p = st.load_project(&id)?;
    let job_id = uuid::Uuid::new_v4().simple().to_string();
    st.jobs.lock().unwrap().insert(job_id.clone(), Job { project: id.clone(), status: "en attente".into(), progress: 0.0, message: String::new() });
    let st2 = st.clone();
    let jid = job_id.clone();
    tokio::spawn(async move {
        let _permit = st2.fdtd_lock.clone().acquire_owned().await;
        let st3 = st2.clone();
        let jid2 = jid.clone();
        let id2 = id.clone();
        let res = tokio::task::spawn_blocking(move || -> Result<String, String> {
            let set_job = |status: &str, prog: f64, msg: String| {
                if let Some(j) = st3.jobs.lock().unwrap().get_mut(&jid2) {
                    j.status = status.into();
                    j.progress = prog;
                    j.message = msg;
                }
            };
            let meshes = st3.meshes(&id2, &p);
            let scene = system::fdtd_scene(&p, &meshes);
            let cfg = system::fdtd_config(&p);
            set_job("en cours", 0.0, "construction de la grille".into());
            let grid = Grid::build(&scene, &cfg)?;
            let srcs: Vec<_> = p.sources.iter().filter(|s| s.enabled).collect();
            let n = srcs.len().max(1) as f64;
            let mut set = FdtdSet::new();
            // sources au même endroit : un seul calcul
            let mut done: Vec<([f64; 3], String)> = vec![];
            for (k, s) in srcs.iter().enumerate() {
                if let Some((_, other)) = done.iter().find(|(pos, _)| pos.iter().zip(s.position.iter()).all(|(a, b)| (a - b).abs() < 1e-6)) {
                    let r = set[other].clone();
                    set.insert(s.id.clone(), r);
                    continue;
                }
                let msg = format!("source {}/{} : {} ({} × {} × {} cellules)", k + 1, srcs.len(), s.name, grid.nx, grid.ny, grid.nz);
                let r = fdtd::run(&grid, &cfg, s.position, &|f| set_job("en cours", (k as f64 + f) / n, msg.clone()));
                done.push((s.position, s.id.clone()));
                set.insert(s.id.clone(), r);
            }
            let fp = fingerprint(&p);
            let bytes = rmp_serde::to_vec(&(fp.clone(), &set)).map_err(|e| e.to_string())?;
            std::fs::write(st3.proj_dir(&id2).map_err(|e| e.1)?.join("fdtd.msgpack"), bytes).map_err(|e| e.to_string())?;
            let secs: f64 = set.values().map(|r| r.compute_seconds).sum();
            let dev = set.values().next().map(|r| r.device.clone()).unwrap_or_default();
            st3.cache.lock().unwrap().insert(id2.clone(), (fp, Arc::new(set)));
            Ok(format!("terminé en {secs:.0} s · {dev}"))
        })
        .await;
        let (status, msg) = match res {
            Ok(Ok(m)) => ("terminé", m),
            Ok(Err(e)) => ("erreur", e),
            Err(e) => ("erreur", e.to_string()),
        };
        if let Some(j) = st2.jobs.lock().unwrap().get_mut(&jid) {
            j.status = status.into();
            j.progress = 1.0;
            j.message = msg;
        }
    });
    Ok(Json(json!({"job": job_id})).into_response())
}

async fn job_ep(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let j = st.jobs.lock().unwrap().get(&id).cloned().ok_or((StatusCode::NOT_FOUND, "tâche inconnue".into()))?;
    Ok(Json(j).into_response())
}

/// Images de propagation (première source ou source donnée), quantifiées en i8.
async fn snapshots_ep(State(st): State<AppState>, Path(id): Path<String>, axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>) -> ApiResult {
    let p = st.load_project(&id)?;
    let set = st.fdtd_for(&id, &p).ok_or((StatusCode::NOT_FOUND, "pas de calcul 3D à jour : lancer le calcul ondulatoire".into()))?;
    let sid = q.get("source").cloned().or_else(|| p.sources.iter().find(|s| s.enabled).map(|s| s.id.clone())).unwrap_or_default();
    let r = set.get(&sid).ok_or((StatusCode::NOT_FOUND, "source inconnue".into()))?;
    let pl = r.planes.first().ok_or((StatusCode::NOT_FOUND, "aucun plan".into()))?;
    let maxv = r.snapshots.iter().flat_map(|f| f.iter()).fold(0f32, |m, v| m.max(v.abs()));
    // échelle logarithmique douce pour voir la décroissance
    let frames: Vec<String> = r
        .snapshots
        .iter()
        .map(|f| {
            let b: Vec<u8> = f.iter().map(|v| {
                let x = (v / maxv.max(1e-20)).clamp(-1.0, 1.0);
                let y = x.signum() * (1.0 + 40.0 * x.abs()).ln() / 41f32.ln();
                (y * 127.0) as i8 as u8
            }).collect();
            base64::engine::general_purpose::STANDARD.encode(b)
        })
        .collect();
    Ok(Json(json!({"source": sid, "nu": pl.nu, "nv": pl.nv, "du": pl.du, "frame_dt": r.snapshot_dt, "frames": frames, "z": pl.coord})).into_response())
}

// ---------- fichiers STL ----------

async fn upload_stl(State(st): State<AppState>, Path(id): Path<String>, mut mp: Multipart) -> ApiResult {
    let dir = st.proj_dir(&id)?.join("files");
    std::fs::create_dir_all(&dir).map_err(bad)?;
    while let Some(field) = mp.next_field().await.map_err(bad)? {
        let orig = field.file_name().unwrap_or("modele.stl").to_string();
        let bytes = field.bytes().await.map_err(bad)?;
        let mesh = Mesh::parse(&bytes).map_err(bad)?;
        let (lo, hi) = mesh.bounds();
        let safe: String = orig.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' }).collect();
        std::fs::write(dir.join(&safe), &bytes).map_err(bad)?;
        // aperçu des dimensions (en supposant des mm)
        let pl = Placement { scale: 0.001, rot_z_deg: 0.0, position: [0.0; 3] };
        let (_, hi_m) = mesh.placed(&pl).bounds();
        return Ok(Json(json!({"file": safe, "triangles": mesh.tris.len(), "bounds_raw": [lo, hi], "size_if_mm": hi_m})).into_response());
    }
    Err(bad("aucun fichier reçu"))
}

async fn get_file(State(st): State<AppState>, Path((id, name)): Path<(String, String)>) -> ApiResult {
    if name.contains('/') || name.contains("..") {
        return Err(bad("nom invalide"));
    }
    let b = std::fs::read(st.proj_dir(&id)?.join("files").join(&name)).map_err(|_| (StatusCode::NOT_FOUND, "fichier introuvable".to_string()))?;
    Ok(([(axum::http::header::CONTENT_TYPE, "application/octet-stream")], b).into_response())
}

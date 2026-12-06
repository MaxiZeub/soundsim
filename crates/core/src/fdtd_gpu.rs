//! FDTD sur GPU (wgpu / Vulkan, calcul en f32). Même schéma, mêmes tables et même post-traitement
//! que la version CPU (`fdtd::run_cpu`) : seuls la mise à jour du champ, l'injection de la source,
//! l'enregistrement des points, la DFT des plans et les images tournent sur la carte.
//!
//! SOUNDSIM_GPU : `auto` (défaut : GPU réel seulement), `force` (accepte un GPU logiciel, pour les tests),
//! `off` (CPU). SOUNDSIM_GPU_MEM_MB : mémoire GPU maximale utilisée (défaut 5500, Tesla P4 partagée).
use crate::fdtd::{finalize, FdtdConfig, FdtdResult, Grid, RunSetup};
use num_complex::Complex32;
use wgpu::util::DeviceExt;

const UPDATE: &str = r#"
struct P { nx: u32, ny: u32, nz: u32, l2: f32 };
@group(0) @binding(0) var<storage, read> pn: array<f32>;
@group(0) @binding(1) var<storage, read_write> po: array<f32>;
@group(0) @binding(2) var<storage, read> cls: array<u32>;
@group(0) @binding(3) var<storage, read> tab: array<vec4<f32>>;
@group(0) @binding(4) var<uniform> prm: P;
@compute @workgroup_size(32, 4, 2)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
    let x = g.x; let y = g.y; let z = g.z;
    if (x == 0u || y == 0u || z == 0u || x >= prm.nx - 1u || y >= prm.ny - 1u || z >= prm.nz - 1u) { return; }
    let plane = prm.nx * prm.ny;
    let i = z * plane + y * prm.nx + x;
    let c = (cls[i >> 1u] >> ((i & 1u) * 16u)) & 0xffffu;
    if (c == 0xffffu) { return; }
    let s = pn[i - 1u] + pn[i + 1u] + pn[i - prm.nx] + pn[i + prm.nx] + pn[i - plane] + pn[i + plane];
    if (c == 0u) {
        po[i] = (2.0 - 6.0 * prm.l2) * pn[i] + prm.l2 * s - po[i];
    } else {
        let t = tab[c];
        po[i] = (t.x * pn[i] + t.y * s + (t.z - 1.0) * po[i]) / (1.0 + t.z);
    }
}
"#;

// ctl = [n, steps, si, npts]
const INJECT: &str = r#"
@group(0) @binding(0) var<storage, read_write> p: array<f32>;
@group(0) @binding(1) var<storage, read_write> ctl: array<u32>;
@group(0) @binding(2) var<storage, read> exc: array<f32>;
@group(0) @binding(3) var<storage, read> pts: array<u32>;
@group(0) @binding(4) var<storage, read_write> ts: array<f32>;
@compute @workgroup_size(64)
fn main(@builtin(local_invocation_index) l: u32) {
    let n = ctl[0];
    let steps = ctl[1];
    let si = ctl[2];
    let npts = ctl[3];
    if (l == 0u) { p[si] = p[si] + exc[n]; }
    storageBarrier();
    for (var k = l; k < npts; k = k + 64u) { ts[k * steps + n] = p[pts[k]]; }
    storageBarrier();
    if (l == 0u) { ctl[0] = n + 1u; }
}
"#;

// d = [ncell, nf, dec, snap_every, ncell0, 0, 0, 0]
const DFT: &str = r#"
@group(0) @binding(0) var<storage, read> p: array<f32>;
@group(0) @binding(1) var<storage, read> ctl: array<u32>;
@group(0) @binding(2) var<storage, read> cells: array<u32>;
@group(0) @binding(3) var<storage, read> tw: array<vec2<f32>>;
@group(0) @binding(4) var<storage, read_write> acc: array<vec2<f32>>;
@group(0) @binding(5) var<uniform> d: array<vec4<u32>, 2>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let j = g.x + g.y * nw.x * 256u;
    let ncell = d[0].x; let nf = d[0].y; let dec = d[0].z;
    if (j >= ncell) { return; }
    let v = p[cells[j]];
    if (v == 0.0) { return; }
    let m = (ctl[0] - 1u) / dec;
    for (var k = 0u; k < nf; k = k + 1u) {
        acc[j * nf + k] = acc[j * nf + k] + tw[m * nf + k] * v;
    }
}
"#;

const SNAP: &str = r#"
@group(0) @binding(0) var<storage, read> p: array<f32>;
@group(0) @binding(1) var<storage, read> ctl: array<u32>;
@group(0) @binding(2) var<storage, read> cells: array<u32>;
@group(0) @binding(3) var<storage, read_write> snap: array<f32>;
@group(0) @binding(4) var<uniform> d: array<vec4<u32>, 2>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let j = g.x + g.y * nw.x * 256u;
    let ncell0 = d[1].x; let every = d[0].w;
    if (j >= ncell0) { return; }
    let s = (ctl[0] - 1u) / every;
    snap[s * ncell0 + j] = p[cells[j]];
}
"#;

fn mode() -> String {
    std::env::var("SOUNDSIM_GPU").unwrap_or_else(|_| "auto".into()).to_lowercase()
}

/// Nombre de groupes (x, y) pour couvrir `n` éléments par groupes de 256 (limite 65535 par axe).
fn groups_1d(n: usize) -> (u32, u32) {
    let g = n.div_ceil(256).max(1);
    if g <= 65535 { (g as u32, 1) } else { (65535, g.div_ceil(65535) as u32) }
}

/// Adaptateurs Vulkan vus par le serveur et choix effectif (diagnostic).
pub fn describe() -> serde_json::Value {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let list: Vec<serde_json::Value> = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()))
        .iter()
        .map(|a| {
            let i = a.get_info();
            serde_json::json!({"name": i.name, "type": format!("{:?}", i.device_type), "backend": format!("{:?}", i.backend), "driver": i.driver, "driver_info": i.driver_info})
        })
        .collect();
    let m = mode();
    let usable = list.iter().any(|a| a["type"] != "Cpu") || (m == "force" && !list.is_empty());
    serde_json::json!({"mode": m, "adapters": list, "fdtd_on_gpu": usable && m != "off" && m != "cpu"})
}

/// Renvoie Ok(None) si le GPU n'est pas à utiliser (désactivé, absent, logiciel ou mémoire insuffisante).
pub fn run_gpu(grid: &Grid, cfg: &FdtdConfig, src: [f64; 3], progress: &(dyn Fn(f64) + Sync)) -> Result<Option<FdtdResult>, String> {
    let m = mode();
    if m == "off" || m == "cpu" {
        return Ok(None);
    }
    let force = m == "force";
    let t0 = std::time::Instant::now();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })) {
        Ok(a) => a,
        Err(_) => return Ok(None),
    };
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu && !force {
        return Ok(None);
    }
    let lim = adapter.limits();
    let ncells = grid.nx * grid.ny * grid.nz;
    let su = RunSetup::new(grid, cfg, src);
    let nf = cfg.freqs.len();
    let cells: Vec<u32> = su.recs.iter().flat_map(|r| r.4.iter().map(|&c| c as u32)).collect();
    let ncell = cells.len();
    let ncell0 = su.recs.first().map(|r| r.4.len()).unwrap_or(0);
    let n_tw = su.steps.div_ceil(su.dec);
    let field_bytes = ncells as u64 * 4;
    let acc_bytes = (ncell * nf) as u64 * 8;
    let ts_bytes = (su.pts.len() * su.steps) as u64 * 4;
    let snap_bytes = (su.n_snap * ncell0) as u64 * 4;
    let total = 2 * field_bytes + field_bytes / 2 + acc_bytes + ts_bytes + snap_bytes + (n_tw * nf) as u64 * 8;
    let budget = std::env::var("SOUNDSIM_GPU_MEM_MB").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(5500) * 1_000_000;
    let max_bind = lim.max_storage_buffer_binding_size as u64;
    if total > budget || field_bytes.max(acc_bytes).max(ts_bytes).max(snap_bytes) > max_bind {
        return Err(format!("grille trop grande pour le GPU ({} Mo nécessaires, budget {} Mo, tampon max {} Mo)", total / 1_000_000, budget / 1_000_000, max_bind / 1_000_000));
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("soundsim-fdtd"),
        required_limits: wgpu::Limits { max_storage_buffer_binding_size: lim.max_storage_buffer_binding_size, max_buffer_size: lim.max_buffer_size, ..wgpu::Limits::default() },
        ..Default::default()
    }))
    .map_err(|e| e.to_string())?;

    use wgpu::BufferUsages as U;
    let storage = |label: &str, bytes: &[u8], extra: U| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytes, usage: U::STORAGE | extra });
    let zeros = |label: &str, size: u64, extra: U| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size.max(4), usage: U::STORAGE | U::COPY_SRC | extra, mapped_at_creation: false });
    let pa = zeros("pa", field_bytes, U::empty());
    let pb = zeros("pb", field_bytes, U::empty());
    // classes : 2 × u16 par mot
    let mut cls32 = vec![0u32; ncells.div_ceil(2)];
    for (i, &c) in grid.cls.iter().enumerate() {
        cls32[i >> 1] |= (c as u32) << ((i & 1) * 16);
    }
    let cls_b = storage("cls", bytemuck::cast_slice(&cls32), U::empty());
    let tab: Vec<[f32; 4]> = grid.table.iter().map(|t| [t[0], t[1], t[2], 0.0]).collect();
    let tab_b = storage("table", bytemuck::cast_slice(&tab), U::empty());
    #[repr(C)]
    #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
    struct Prm {
        nx: u32,
        ny: u32,
        nz: u32,
        l2: f32,
    }
    let prm = Prm { nx: grid.nx as u32, ny: grid.ny as u32, nz: grid.nz as u32, l2: (grid.lambda * grid.lambda) as f32 };
    let prm_b = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("prm"), contents: bytemuck::bytes_of(&prm), usage: U::UNIFORM });
    let ctl = [0u32, su.steps as u32, su.si as u32, su.pts.len() as u32];
    let ctl_b = storage("ctl", bytemuck::cast_slice(&ctl), U::empty());
    let exc_b = storage("exc", bytemuck::cast_slice(&su.exc), U::empty());
    let pts32: Vec<u32> = if su.pts.is_empty() { vec![0] } else { su.pts.iter().map(|&p| p as u32).collect() };
    let pts_b = storage("pts", bytemuck::cast_slice(&pts32), U::empty());
    let ts_b = zeros("ts", ts_bytes, U::empty());
    let cells_b = storage("cells", bytemuck::cast_slice(if cells.is_empty() { &[0u32][..] } else { &cells[..] }), U::empty());
    let tw: Vec<Complex32> = (0..n_tw).flat_map(|m| su.twiddles(m)).collect();
    let tw_flat: Vec<f32> = if tw.is_empty() { vec![0.0, 0.0] } else { tw.iter().flat_map(|c| [c.re, c.im]).collect() };
    let tw_b = storage("tw", bytemuck::cast_slice(&tw_flat), U::empty());
    let acc_b = zeros("acc", acc_bytes, U::empty());
    let snap_b = zeros("snap", snap_bytes, U::empty());
    let d = [ncell as u32, nf as u32, su.dec as u32, su.snap_every.min(u32::MAX as usize) as u32, ncell0 as u32, 0, 0, 0];
    let d_b = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("d"), contents: bytemuck::cast_slice(&d), usage: U::UNIFORM });

    let pipe = |src: &str, label: &str| {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(src.into()) });
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(label), layout: None, module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None })
    };
    let p_upd = pipe(UPDATE, "update");
    let p_inj = pipe(INJECT, "inject");
    let p_dft = pipe(DFT, "dft");
    let p_snap = pipe(SNAP, "snap");
    let bg = |p: &wgpu::ComputePipeline, bufs: &[&wgpu::Buffer]| {
        let entries: Vec<wgpu::BindGroupEntry> = bufs.iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p.get_bind_group_layout(0), entries: &entries })
    };
    // ping-pong : [0] lit A, écrit B (nouveau champ = B) ; [1] lit B, écrit A
    let upd = [bg(&p_upd, &[&pa, &pb, &cls_b, &tab_b, &prm_b]), bg(&p_upd, &[&pb, &pa, &cls_b, &tab_b, &prm_b])];
    let inj = [bg(&p_inj, &[&pb, &ctl_b, &exc_b, &pts_b, &ts_b]), bg(&p_inj, &[&pa, &ctl_b, &exc_b, &pts_b, &ts_b])];
    let dft = if ncell > 0 { Some([bg(&p_dft, &[&pb, &ctl_b, &cells_b, &tw_b, &acc_b, &d_b]), bg(&p_dft, &[&pa, &ctl_b, &cells_b, &tw_b, &acc_b, &d_b])]) } else { None };
    let snp = if su.n_snap > 0 { Some([bg(&p_snap, &[&pb, &ctl_b, &cells_b, &snap_b, &d_b]), bg(&p_snap, &[&pa, &ctl_b, &cells_b, &snap_b, &d_b])]) } else { None };
    let wg = ((grid.nx as u32).div_ceil(32), (grid.ny as u32).div_ceil(4), (grid.nz as u32).div_ceil(2));
    let g_dft = groups_1d(ncell);
    let g_snap = groups_1d(ncell0);
    let chunk = 32usize;
    let mut n = 0usize;
    while n < su.steps {
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: None });
            for k in n..(n + chunk).min(su.steps) {
                let ab = k % 2;
                pass.set_pipeline(&p_upd);
                pass.set_bind_group(0, &upd[ab], &[]);
                pass.dispatch_workgroups(wg.0, wg.1, wg.2);
                pass.set_pipeline(&p_inj);
                pass.set_bind_group(0, &inj[ab], &[]);
                pass.dispatch_workgroups(1, 1, 1);
                if k % su.dec == 0 {
                    if let Some(b) = &dft {
                        pass.set_pipeline(&p_dft);
                        pass.set_bind_group(0, &b[ab], &[]);
                        pass.dispatch_workgroups(g_dft.0, g_dft.1, 1);
                    }
                }
                if su.is_snap(k) {
                    if let Some(b) = &snp {
                        pass.set_pipeline(&p_snap);
                        pass.set_bind_group(0, &b[ab], &[]);
                        pass.dispatch_workgroups(g_snap.0, g_snap.1, 1);
                    }
                }
            }
        }
        queue.submit([enc.finish()]);
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).map_err(|e| e.to_string())?;
        n = (n + chunk).min(su.steps);
        progress(n as f64 / su.steps as f64);
    }
    // relecture
    let read = |b: &wgpu::Buffer, size: u64| -> Result<Vec<u8>, String> {
        if size == 0 {
            return Ok(vec![]);
        }
        let st = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: U::MAP_READ | U::COPY_DST, mapped_at_creation: false });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        enc.copy_buffer_to_buffer(b, 0, &st, 0, size);
        queue.submit([enc.finish()]);
        let sl = st.slice(..);
        sl.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).map_err(|e| e.to_string())?;
        let v = sl.get_mapped_range().map_err(|e| format!("{e:?}"))?.to_vec();
        st.unmap();
        Ok(v)
    };
    let acc_raw: Vec<f32> = bytemuck::cast_slice(&read(&acc_b, acc_bytes)?).to_vec();
    let ts_raw: Vec<f32> = bytemuck::cast_slice(&read(&ts_b, ts_bytes)?).to_vec();
    let snap_raw: Vec<f32> = bytemuck::cast_slice(&read(&snap_b, snap_bytes)?).to_vec();
    let mut accs = vec![];
    let mut off = 0;
    for r in &su.recs {
        let len = r.4.len() * nf;
        accs.push(acc_raw[off * 2..(off + len) * 2].chunks(2).map(|c| Complex32::new(c[0], c[1])).collect());
        off += len;
    }
    let pts_ts: Vec<Vec<f32>> = (0..su.pts.len()).map(|k| ts_raw[k * su.steps..(k + 1) * su.steps].to_vec()).collect();
    let snapshots: Vec<Vec<f32>> = (0..su.n_snap).map(|s| snap_raw[s * ncell0..(s + 1) * ncell0].to_vec()).collect();
    progress(1.0);
    let device_name = format!("GPU {} ({:?})", info.name, info.backend);
    Ok(Some(finalize(grid, cfg, su, src, accs, pts_ts, snapshots, t0, device_name)))
}

// soundsim — interface web (sans framework)
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';

const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const api = async (path, opts = {}) => {
  const o = { ...opts };
  if (o.json !== undefined) { o.method = o.method || 'POST'; o.headers = { 'content-type': 'application/json' }; o.body = JSON.stringify(o.json); delete o.json; }
  const r = await fetch('api' + path, o);
  if (!r.ok) throw new Error(await r.text());
  const ct = r.headers.get('content-type') || '';
  return ct.includes('json') ? r.json() : r.text();
};
const toast = (m, ms = 3500) => { const t = $('#toast'); t.textContent = m; t.style.display = 'block'; clearTimeout(toast.h); toast.h = setTimeout(() => t.style.display = 'none', ms); };
const esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const fmt = (v, d = 2) => v == null || !isFinite(v) ? '' : +(+v).toFixed(d);
const debounce = (f, ms) => { let h; return (...a) => { clearTimeout(h); h = setTimeout(() => f(...a), ms); }; };
const COLORS = ['#ff8a3d', '#4cc2ff', '#3fb950', '#d2a8ff', '#e3b341', '#ff6b81', '#7ee787', '#79c0ff', '#ffa657', '#a5d6ff'];

const S = { pid: null, project: null, library: [], dirty: false, fdtdValid: false, map: null, cab: null, drv: null };

// ---------------- onglets ----------------
$$('nav button').forEach(b => b.onclick = () => {
  $$('nav button').forEach(x => x.classList.toggle('active', x === b));
  $$('.tab').forEach(t => t.classList.toggle('active', t.id === 'tab-' + b.dataset.tab));
  if (b.dataset.tab === 'vue3d') { initThree(); resize3d(); if (!S.map) calcMap(); refreshFdtd(); renderPlaceBox(); musRefreshEar(); }
  if (b.dataset.tab === 'caissons') renderCabs();
  if (b.dataset.tab === 'hp') renderDrivers();
  if (b.dataset.tab === 'env') renderEnv();
  if (b.dataset.tab === 'outils') renderTools();
  window.dispatchEvent(new Event('resize'));
});

function markDirty() { if (typeof M !== 'undefined') { M.ir = null; M.irRef = null; } S.dirty = true; $('#dirty').textContent = 'modifié (non enregistré)'; recalcPoints(); S.map = null; }

// ---------------- projets ----------------
async function loadProjects(select) {
  const list = await api('/projects');
  $('#projSel').innerHTML = list.map(p => `<option value="${p.id}">${esc(p.name)}</option>`).join('');
  const id = select || localStorage.getItem('soundsim.pid') || list[0]?.id;
  if (id) { $('#projSel').value = id; await openProject(id); }
}
async function openProject(id) {
  const r = await api('/projects/' + id);
  S.pid = id; S.project = r.project; S.fdtdValid = r.fdtd_valid; S.dirty = false; S.map = null;
  localStorage.setItem('soundsim.pid', id);
  $('#dirty').textContent = r.fdtd_valid ? '3D à jour' : '';
  S.library = await api('/library');
  renderSources(); renderListenerSel(); recalcPoints(); renderCabs(); renderDrivers(); renderEnv();
  if ($('#tab-vue3d').classList.contains('active')) { calcMap(); refreshFdtd(); }
  build3dScene();
}
$('#projSel').onchange = e => openProject(e.target.value);
$('#saveProj').onclick = saveProject;
async function saveProject() {
  const r = await api('/projects/' + S.pid, { method: 'PUT', json: S.project });
  S.dirty = false; S.fdtdValid = r.fdtd_valid;
  $('#dirty').textContent = r.fdtd_valid ? 'enregistré · 3D à jour' : 'enregistré';
  toast('Projet enregistré');
}
$('#newProj').onclick = async () => {
  const name = prompt('Nom du nouveau projet ?', 'Nouveau projet');
  if (!name) return;
  const t = prompt('Modèle : "plein-air", "salle" ou "copie" (copie du projet ouvert)', 'copie');
  const template = t === 'copie' ? S.pid : t;
  if (S.dirty && t === 'copie') await saveProject();
  const r = await api('/projects', { json: { name, template } });
  await loadProjects(r.id);
};

// ---------------- graphes ----------------
function plot(el, xs, series, o = {}) {
  el.innerHTML = '';
  const w = el.clientWidth || 600, h = el.clientHeight || 320;
  const opts = {
    width: w, height: h,
    scales: { x: { distr: 3, log: 10 }, y: o.yrange ? { range: o.yrange } : { auto: true } },
    axes: [
      { stroke: '#8b95a5', grid: { stroke: '#2a313b' }, ticks: { stroke: '#2a313b' }, values: (u, v) => v.map(x => x >= 1000 ? (x / 1000) + 'k' : x), splits: () => [10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000].filter(f => f >= xs[0] && f <= xs[xs.length - 1]) },
      { stroke: '#8b95a5', grid: { stroke: '#2a313b' }, ticks: { stroke: '#2a313b' }, label: o.ylabel || '', size: 50 },
    ],
    series: [{ label: 'Hz', value: (u, v) => v == null ? '' : v.toFixed(v < 100 ? 1 : 0) }, ...series.map((s, i) => ({ label: s.label, stroke: s.color || COLORS[i % COLORS.length], width: s.width || 1.5, dash: s.dash, value: (u, v) => v == null ? '' : v.toFixed(1) }))],
    legend: { live: true },
    cursor: { drag: { x: true, y: false } },
  };
  const data = [xs, ...series.map(s => s.data.map(v => (v == null || !isFinite(v)) ? null : v))];
  const u = new uPlot(opts, data, el);
  el._u = u;
  return u;
}
window.addEventListener('resize', debounce(() => $$('.plot').forEach(el => el._u && el._u.setSize({ width: el.clientWidth, height: el._u.height })), 150));

// ---------------- sources / système ----------------
const ALIGN = { linkwitz_riley: 'LR', butterworth: 'BW', bessel: 'Bes' };
function getXo(src, type) { return src.filters.find(f => f.type === type); }
function setXo(src, type, fc, al, order) {
  const i = src.filters.findIndex(f => f.type === type);
  if (!fc) { if (i >= 0) src.filters.splice(i, 1); return; }
  const f = { type, fc: +fc, order: +order, alignment: al };
  if (i >= 0) src.filters[i] = f; else src.filters.push(f);
}
function xoCell(src, k, type) {
  const f = getXo(src, type) || {};
  const al = Object.entries(ALIGN).map(([v, l]) => `<option value="${v}" ${f.alignment === v ? 'selected' : ''}>${l}</option>`).join('');
  const ord = [1, 2, 3, 4, 6, 8].map(n => `<option ${f.order === n ? 'selected' : ''}>${n}</option>`).join('');
  const lab = type === 'highpass' ? 'HP' : 'LP';
  return `<input type="number" data-k="${k}" data-x="${type}" data-p="fc" value="${f.fc ?? ''}" placeholder="${lab} Hz" style="width:70px"><select data-k="${k}" data-x="${type}" data-p="al">${al}</select><select data-k="${k}" data-x="${type}" data-p="ord">${f.order ? '' : '<option selected>4</option>'}${ord}</select>`;
}
function renderSources() {
  const p = S.project, cabs = p.cabinets;
  const head = '<tr><th></th><th>Nom</th><th>Caisson</th><th>x</th><th>y</th><th>z (m)</th><th>Azimut°</th><th>Site°</th><th>Sortie</th><th>Gain dB</th><th>Délai ms</th><th>Inv.</th><th>V</th><th>V ampli max</th><th></th></tr>';
  const rows = p.sources.map((s, k) => `<tr>
    <td><input type="checkbox" data-k="${k}" data-f="enabled" ${s.enabled ? 'checked' : ''} title="active"></td>
    <td><input data-k="${k}" data-f="name" value="${esc(s.name)}" style="width:170px"></td>
    <td><select data-k="${k}" data-f="cabinet_id">${cabs.map(c => `<option value="${c.id}" ${c.id === s.cabinet_id ? 'selected' : ''}>${esc(c.name)}</option>`).join('')}</select></td>
    ${[0, 1, 2].map(i => `<td><input type="number" step="0.05" data-k="${k}" data-pos="${i}" value="${s.position[i]}" style="width:62px"></td>`).join('')}
    <td><input type="number" step="5" data-k="${k}" data-f="azimuth_deg" value="${s.azimuth_deg}" style="width:55px"></td>
    <td><input type="number" step="5" data-k="${k}" data-f="elevation_deg" value="${s.elevation_deg}" style="width:55px"></td>
    <td><select data-k="${k}" data-f="output_id"><option value="">— directe —</option>${(p.outputs || []).map(o => `<option value="${o.id}" ${o.id === s.output_id ? 'selected' : ''}>${esc(o.name)}</option>`).join('')}</select>${s.filters?.length ? ` <span class="pill" title="égalisation propre à ce caisson">+${s.filters.length} filtre(s)</span>` : ''}</td>
    <td><input type="number" step="0.5" data-k="${k}" data-f="gain_db" value="${s.gain_db}" style="width:58px"></td>
    <td><input type="number" step="0.1" data-k="${k}" data-f="delay_ms" value="${s.delay_ms}" style="width:58px"></td>
    <td><input type="checkbox" data-k="${k}" data-f="invert" ${s.invert ? 'checked' : ''}></td>
    <td><input type="number" step="0.1" data-k="${k}" data-f="volts" value="${s.volts}" style="width:58px"></td>
    <td><input type="number" step="1" data-k="${k}" data-f="amp_vmax" value="${s.amp_vmax ?? ''}" style="width:58px"></td>
    <td><button data-del="${k}" title="supprimer">✕</button></td></tr>`).join('');
  renderOutputs();
  $('#srcTable').innerHTML = head + rows;
  $$('#srcTable input, #srcTable select').forEach(el => el.onchange = () => {
    const s = p.sources[+el.dataset.k];
    if (el.dataset.pos) s.position[+el.dataset.pos] = +el.value;
    else if (el.dataset.x) {
      const row = $$(`[data-k="${el.dataset.k}"][data-x="${el.dataset.x}"]`, $('#srcTable'));
      const v = Object.fromEntries(row.map(r => [r.dataset.p, r.value]));
      setXo(s, el.dataset.x, v.fc, v.al, v.ord);
    } else {
      const f = el.dataset.f;
      if (el.type === 'checkbox') s[f] = el.checked;
      else if (el.type === 'number') s[f] = el.value === '' ? (f === 'amp_vmax' ? null : 0) : +el.value;
      else s[f] = f === 'output_id' ? (el.value || null) : el.value;
    }
    markDirty(); build3dScene();
  });
  $$('#srcTable [data-del]').forEach(b => b.onclick = () => { p.sources.splice(+b.dataset.del, 1); renderSources(); markDirty(); build3dScene(); });
}
// ---------------- processeur : sorties ----------------
const PEQ_TYPES = { peq: 'PEQ', low_shelf: 'Plateau grave', high_shelf: 'Plateau aigu', allpass: 'Passe-tout' };
function renderOutputs() {
  const p = S.project; p.outputs = p.outputs || [];
  const head = '<tr><th>Nom</th><th>Couleur</th><th>Passe-haut</th><th>Passe-bas</th><th>Égaliseurs</th><th>Gain dB</th><th>Délai ms</th><th>Inv.</th><th>Muet</th><th>Caissons</th><th></th></tr>';
  const rows = p.outputs.map((o, k) => {
    const eqs = o.filters.map((f, j) => ({ f, j })).filter(({ f }) => PEQ_TYPES[f.type]);
    return `<tr>
    <td><input data-k="${k}" data-f="name" value="${esc(o.name)}" style="width:120px"></td>
    <td><input type="color" data-k="${k}" data-f="color" value="${o.color || '#ff8a3d'}" style="width:36px;padding:0"></td>
    <td>${xoCell(o, k, 'highpass')}</td><td>${xoCell(o, k, 'lowpass')}</td>
    <td class="small">${eqs.map(({ f, j }) => `<span class="eq"><select data-k="${k}" data-eq="${j}" data-p="type">${Object.entries(PEQ_TYPES).map(([v, l]) => `<option value="${v}" ${f.type === v ? 'selected' : ''}>${l}</option>`).join('')}</select><input type="number" data-k="${k}" data-eq="${j}" data-p="fc" value="${f.fc ?? f.f ?? ''}" title="Hz" style="width:58px">${f.type === 'allpass' ? '' : `<input type="number" step="0.5" data-k="${k}" data-eq="${j}" data-p="gain_db" value="${f.gain_db ?? 0}" title="dB" style="width:48px">`}<input type="number" step="0.1" data-k="${k}" data-eq="${j}" data-p="q" value="${f.q ?? 0.7}" title="Q" style="width:44px"><button data-k="${k}" data-eqdel="${j}">✕</button></span>`).join('<br>')} <button data-eqadd="${k}" title="ajouter un égaliseur">+ EQ</button></td>
    <td><input type="number" step="0.5" data-k="${k}" data-f="gain_db" value="${o.gain_db}" style="width:58px"></td>
    <td><input type="number" step="0.1" data-k="${k}" data-f="delay_ms" value="${o.delay_ms}" style="width:58px"></td>
    <td><input type="checkbox" data-k="${k}" data-f="invert" ${o.invert ? 'checked' : ''}></td>
    <td><input type="checkbox" data-k="${k}" data-f="mute" ${o.mute ? 'checked' : ''}></td>
    <td class="small muted">${p.sources.filter(s => s.output_id === o.id).map(s => esc(s.name)).join(', ') || '—'}</td>
    <td><button data-odel="${k}" title="supprimer">✕</button></td></tr>`;
  }).join('');
  $('#outTable').innerHTML = head + rows;
  const T_ = $('#outTable');
  $$('input, select', T_).forEach(el => el.onchange = () => {
    const o = p.outputs[+el.dataset.k];
    if (el.dataset.x) {
      const row = $$(`[data-k="${el.dataset.k}"][data-x="${el.dataset.x}"]`, T_);
      const v = Object.fromEntries(row.map(r => [r.dataset.p, r.value]));
      setXo(o, el.dataset.x, v.fc, v.al, v.ord);
    } else if (el.dataset.eq) {
      const f = o.filters[+el.dataset.eq], k = el.dataset.p;
      if (k === 'type') { f.type = el.value; if (el.value === 'allpass') { f.order = 2; delete f.gain_db; } else f.gain_db = f.gain_db ?? 0; renderOutputs(); }
      else f[k] = +el.value;
    } else {
      const f = el.dataset.f;
      if (el.type === 'checkbox') o[f] = el.checked;
      else if (el.type === 'number') o[f] = el.value === '' ? 0 : +el.value;
      else o[f] = el.value;
    }
    markDirty();
  });
  $$('[data-eqadd]', T_).forEach(b => b.onclick = () => { p.outputs[+b.dataset.eqadd].filters.push({ type: 'peq', fc: 100, gain_db: 0, q: 1 }); renderOutputs(); markDirty(); });
  $$('[data-eqdel]', T_).forEach(b => b.onclick = () => { p.outputs[+b.dataset.k].filters.splice(+b.dataset.eqdel, 1); renderOutputs(); markDirty(); });
  $$('[data-odel]', T_).forEach(b => b.onclick = () => {
    const o = p.outputs[+b.dataset.odel];
    p.sources.forEach(s => { if (s.output_id === o.id) s.output_id = null; });
    p.outputs.splice(+b.dataset.odel, 1); renderSources(); markDirty();
  });
}
$('#addOut').onclick = () => {
  const p = S.project; p.outputs = p.outputs || [];
  p.outputs.push({ id: 'o' + Date.now().toString(36), name: 'Sortie ' + (p.outputs.length + 1), filters: [], gain_db: 0, delay_ms: 0, invert: false, mute: false, color: COLORS[p.outputs.length % COLORS.length] });
  renderSources(); markDirty();
};
$('#addSrc').onclick = () => {
  const p = S.project, last = p.sources[p.sources.length - 1];
  p.sources.push({ id: 's' + Date.now().toString(36), name: 'Nouvelle source', cabinet_id: p.cabinets[0]?.id || '', position: last ? [...last.position] : [1, 1, 0.5], azimuth_deg: 0, elevation_deg: 0, volts: 2.83, amp_vmax: null, filters: [], output_id: last?.output_id ?? null, gain_db: 0, delay_ms: 0, invert: false, enabled: true });
  renderSources(); markDirty(); build3dScene();
};
function renderListenerSel() {
  const cur = $('#lisSel').value;
  $('#lisSel').innerHTML = S.project.listeners.map((l, i) => `<option value="${i}">${esc(l.name)}</option>`).join('');
  if (cur && +cur < S.project.listeners.length) $('#lisSel').value = cur;
}
$('#lisSel').onchange = () => drawPoint();
$('#showPer').onchange = () => drawPoint();
const recalcPoints = debounce(async () => {
  try {
    S.points = await api(`/projects/${S.pid}/points`, { json: S.project });
    drawPoint();
  } catch (e) { $('#pointInfo').textContent = 'Erreur : ' + e.message; }
}, 300);
function drawPoint() {
  const r = S.points?.[+$('#lisSel').value || 0];
  if (!r) return;
  const series = [{ label: 'Total', data: r.total_spl, color: '#ffffff', width: 2.2 }];
  if ($('#showPer').checked) r.sources.forEach(([n, d], i) => series.push({ label: n, data: d, color: COLORS[i % COLORS.length], width: 1 }));
  const mx = Math.max(...r.total_spl.filter(isFinite));
  plot($('#plotPoint'), r.freqs, series, { ylabel: 'dB SPL', yrange: [Math.floor(mx / 5) * 5 - 45, Math.ceil(mx / 5) * 5 + 5] });
  const fd = S.fdtdValid && !S.dirty ? `<span class="ok">ondulatoire 3D sous ${S.project.fdtd.fmax * 0.6} Hz</span>` : '<span class="warn">analytique seul (lancer le calcul 3D pour les basses)</span>';
  $('#pointInfo').innerHTML = `Point ${esc(r.name)} (${r.position.map(v => fmt(v, 2)).join(', ')} m) · ${fd} · toutes les valeurs sont SIMULÉES, à valider avec UMIK-1 + REW.`;
}

// ---------------- bibliothèque HP ----------------
const DF = [ // clé, libellé, unité, facteur SI → affichage
  ['re', 'Re', 'Ω', 1], ['le', 'Le', 'mH', 1e3], ['bl', 'Bl', 'T·m', 1], ['fs', 'Fs', 'Hz', 1], ['qms', 'Qms', '', 1], ['qes', 'Qes', '', 1], ['qts', 'Qts', '', 1],
  ['mms', 'Mms', 'g', 1e3], ['cms', 'Cms', 'mm/N', 1e3], ['sd', 'Sd', 'cm²', 1e4], ['vas', 'Vas', 'L', 1e3], ['xmax', 'Xmax', 'mm', 1e3], ['pe', 'Pe', 'W', 1], ['sensitivity', 'Sensibilité', 'dB 1 W/1 m', 1], ['znom', 'Impédance nominale', 'Ω', 1],
];
function renderDrivers() {
  $('#drvList').innerHTML = S.library.map(d => `<li data-id="${d.id}" class="${S.drv?.id === d.id ? 'sel' : ''}">${esc(d.brand)} ${esc(d.model)}<span class="k">${esc(d.kind)} · ${esc(d.source)}</span></li>`).join('');
  $$('#drvList li').forEach(li => li.onclick = () => { S.drv = structuredClone(S.library.find(d => d.id === li.dataset.id)); S.drvFound = null; renderDrivers(); });
  renderDrvEdit();
}
$('#addDrv').onclick = () => { S.drv = { id: '', brand: '', model: '', kind: '', notes: '', source: 'saisie manuelle' }; S.drvFound = null; renderDrivers(); };
$('#pdfIn').onchange = async e => {
  const f = e.target.files[0]; if (!f) return;
  const fd = new FormData(); fd.append('file', f);
  toast('Lecture de la datasheet…');
  try {
    const r = await api('/library/extract', { method: 'POST', body: fd });
    S.drv = { ...r.extraction.driver, id: '', brand: '', model: f.name.replace(/\.pdf$/i, ''), kind: '' };
    S.drvFound = r.extraction; S.drvText = r.text; S.drvDoc = r.doc ? { id: r.doc, pages: r.pages, previews: r.previews, ocr: r.ocr } : null;
    toast(`${r.extraction.found.length} paramètres trouvés${r.ocr ? ' (OCR)' : ''}, ${r.extraction.missing.length} manquants : vérifie avant d'enregistrer`, 6000);
    renderDrivers();
  } catch (err) { toast('Erreur : ' + err.message, 6000); }
  e.target.value = '';
};
async function renderDrvEdit() {
  const d = S.drv, el = $('#drvEdit');
  if (!d) { el.innerHTML = '<p class="muted">Choisis un HP, saisis-en un nouveau, ou dépose une datasheet PDF : les paramètres Thiele-Small sont extraits automatiquement puis tu les vérifies.</p>'; return; }
  const found = new Set((S.drvFound?.found || []).map(f => f.param));
  el.innerHTML = `<h3>${d.id ? 'Modifier' : 'Nouveau HP'} ${S.drvFound ? '<span class="pill">extrait du PDF : vert = trouvé</span>' : ''}</h3>
  <div class="grid">
    <label>Marque<input class="w" data-s="brand" value="${esc(d.brand)}"></label>
    <label>Modèle<input class="w" data-s="model" value="${esc(d.model)}"></label>
    <label>Type<input class="w" data-s="kind" value="${esc(d.kind)}" placeholder='18" sub, 12" médium…'></label>
    <label>Origine des données<input class="w" data-s="source" value="${esc(d.source)}"></label>
    ${DF.map(([k, l, u, f]) => `<label>${l} <span class="unit">${u}</span><input type="number" step="any" class="w ${found.has(k) ? 'found' : ''}" data-n="${k}" value="${d[k] != null ? +(d[k] * f).toPrecision(5) : ''}"></label>`).join('')}
  </div>
  <label class="muted small">Notes<input class="w" data-s="notes" value="${esc(d.notes)}"></label>
  <p><button id="drvSave" class="primary">Enregistrer dans la bibliothèque</button> ${d.id ? '<button id="drvDel">Supprimer</button>' : ''}
  <label class="file" style="display:inline-block">Courbe de réponse (.frd / export REW)<input type="file" id="frdIn"></label>
  <label class="file" style="display:inline-block">Courbe d'impédance (.zma)<input type="file" id="zmaIn"></label></p>
  <div id="drvTs" class="small"></div>
  <div id="drvPlot" class="plot small"></div>
  ${S.drvFound ? `<h3>Valeurs trouvées</h3>
    <div class="dsview">
      <table class="dstab">${S.drvFound.found.map((f, i) => `<tr data-fi="${i}"><td><b>${f.param}</b></td><td><code>${esc(f.raw)}</code>${f.alternatives?.length ? `<br><span class="small muted">autres valeurs : ${f.alternatives.map((a, j) => `<a href="#" data-alt="${i}:${j}">${esc(a.raw)}</a>`).join(' · ')}</span>` : ''}</td></tr>`).join('')}</table>
      ${S.drvDoc ? `<div class="dspages">${S.drvDoc.previews.map((img, k) => `<div class="dspage" data-page="${k + 1}"><img src="api/datasheets/${S.drvDoc.id}/${img}" alt="page ${k + 1}">${S.drvFound.found.map((f, i) => {
        if (f.page !== k + 1) return '';
        const [pw, ph] = S.drvDoc.pages[k] || [595, 842], b = f.bbox;
        return `<span class="dsbox" data-fi="${i}" title="${esc(f.param + ' : ' + f.raw)}" style="left:${b[0] / pw * 100}%;top:${b[1] / ph * 100}%;width:${(b[2] - b[0]) / pw * 100}%;height:${(b[3] - b[1]) / ph * 100}%"></span>`;
      }).join('')}</div>`).join('')}</div>` : ''}
    </div>
    ${(S.drvFound.checks || []).map(c => `<p class="small ${c.ok ? 'ok' : 'warn'}">${c.ok ? '✓' : '⚠'} ${esc(c.message)}</p>`).join('')}
    <p class="warn small">Manquants : ${S.drvFound.missing.join(', ') || 'aucun'}</p><details><summary class="muted">Texte lu${S.drvDoc?.ocr ? ' (OCR)' : ''}</summary><pre class="ds">${esc(S.drvText)}</pre></details>` : ''}`;
  const read = () => {
    $$('[data-s]', el).forEach(i => d[i.dataset.s] = i.value);
    DF.forEach(([k, , , f]) => { const v = $(`[data-n="${k}"]`, el).value; d[k] = v === '' ? null : +v / f; });
  };
  $$('input', el).forEach(i => i.onchange = () => { read(); showTs(); });
  const hl = i => $$('[data-fi]', el).forEach(x => x.classList.toggle('hl', x.dataset.fi === String(i)));
  $$('[data-fi]', el).forEach(x => { x.onmouseenter = () => hl(x.dataset.fi); x.onclick = () => { hl(x.dataset.fi); $(`.dsbox[data-fi="${x.dataset.fi}"]`, el)?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }); }; });
  $$('[data-alt]', el).forEach(a => a.onclick = ev => {
    ev.preventDefault();
    const [i, j] = a.dataset.alt.split(':').map(Number), f = S.drvFound.found[i], alt = f.alternatives[j];
    f.alternatives[j] = { value: f.value, raw: f.raw }; f.value = alt.value; f.raw = alt.raw; d[f.param] = alt.value;
    renderDrvEdit();
  });
  $('#drvSave').onclick = async () => {
    read();
    const r = await api('/library', { json: d });
    S.library = await api('/library'); S.drv = r.driver; S.drvFound = null;
    toast(r.error ? 'Enregistré, mais incomplet : ' + r.error : 'HP enregistré'); renderDrivers();
  };
  if ($('#drvDel')) $('#drvDel').onclick = async () => { if (!confirm('Supprimer ce HP ?')) return; await api('/library/' + d.id, { method: 'DELETE' }); S.library = await api('/library'); S.drv = null; renderDrivers(); };
  const curveIn = (id, key) => $(id).onchange = async e => {
    const f = e.target.files[0]; if (!f) return;
    try { d[key] = await api('/curve/parse', { method: 'POST', body: await f.text() }); toast('Courbe importée (pense à enregistrer)'); drawDrv(); } catch (err) { toast('Erreur : ' + err.message); }
  };
  curveIn('#frdIn', 'frd'); curveIn('#zmaIn', 'zma');
  const showTs = async () => {
    // calcul local des paramètres dérivés via le serveur (sans enregistrer)
    const tmp = { ...d, frd: null, zma: null };
    try {
      const r = await api('/library/preview', { json: tmp });
      $('#drvTs').innerHTML = r.ts ? `Calculé : Qts ${fmt(r.ts.qts, 3)} · Qes ${fmt(r.ts.qes, 3)} · Vas ${fmt(r.ts.vas * 1e3, 1)} L · Mms ${fmt(r.ts.mms * 1e3, 1)} g · Sd ${fmt(r.ts.sd * 1e4, 0)} cm² · Bl ${fmt(r.ts.bl, 2)} · EBP ${fmt(r.ts.ebp, 0)} · sensibilité théorique ${fmt(r.ts.spl_283, 1)} dB / 2,83 V (demi-espace)` : `<span class="warn">Incomplet : ${esc(r.error)}</span>`;
    } catch (e) { }
  };
  const drawDrv = () => {
    const pe = $('#drvPlot');
    if (d.frd) plot(pe, d.frd.freqs, [{ label: 'Réponse (dB)', data: d.frd.mag }], { ylabel: 'dB' });
    else if (d.zma) plot(pe, d.zma.freqs, [{ label: '|Z| (Ω)', data: d.zma.mag }], { ylabel: 'Ω' });
    else pe.innerHTML = '';
  };
  showTs(); drawDrv();
}

// ---------------- caissons ----------------
const ENC = {
  infinite_baffle: { label: 'Baffle infini', f: [] },
  sealed: { label: 'Clos', f: [['vb', 'Volume', 'L', 1e3], ['ql', 'Pertes QL', '', 1]] },
  vented: { label: 'Bass-reflex', f: [['vb', 'Volume', 'L', 1e3], ['port_area', 'Section évent', 'cm²', 1e4], ['fb', 'Accord Fb', 'Hz', 1], ['port_length', 'ou longueur évent', 'cm', 100], ['ql', 'Pertes QL', '', 1]] },
  bandpass4: { label: 'Passe-bande 4e ordre', f: [['v_rear', 'Chambre AR', 'L', 1e3], ['v_front', 'Chambre AV', 'L', 1e3], ['port_area', 'Section évent', 'cm²', 1e4], ['fb', 'Accord', 'Hz', 1], ['ql', 'Pertes QL', '', 1]] },
  front_horn: { label: 'Pavillon avant', f: [['v_rear', 'Chambre AR', 'L', 1e3], ['v_front', 'Chambre AV', 'L', 1e3]] },
  tapped_horn: { label: 'Tapped horn (pavillon replié, arrière à la gorge)', f: [['v_throat', 'Chambre de gorge', 'L', 1e3]] },
};
const FL = { exp: 'exponentiel', con: 'conique', lin: 'section linéaire' };
function segTable(key, segs, title) {
  return `<h3>${title}</h3><table><tr><th>Longueur cm</th><th>Section entrée cm²</th><th>Section sortie cm²</th><th>Évasement</th><th></th></tr>
    ${segs.map((s, i) => `<tr><td><input type="number" step="any" data-sk="${key}" data-seg="${i}" data-k="length" data-f="100" value="${fmt(s.length * 100, 1)}"></td><td><input type="number" step="any" data-sk="${key}" data-seg="${i}" data-k="s_in" data-f="1e4" value="${fmt(s.s_in * 1e4, 0)}"></td><td><input type="number" step="any" data-sk="${key}" data-seg="${i}" data-k="s_out" data-f="1e4" value="${fmt(s.s_out * 1e4, 0)}"></td>
    <td><select data-sk="${key}" data-seg="${i}" data-k="flare">${Object.entries(FL).map(([f, l]) => `<option value="${f}" ${s.flare === f ? 'selected' : ''}>${l}</option>`).join('')}</select></td><td><button data-sk="${key}" data-segdel="${i}">✕</button></td></tr>`).join('')}</table><button data-segadd="${key}">Ajouter un tronçon</button>`;
}
function renderCabs() {
  const p = S.project; if (!p) return;
  if (!S.cab || !p.cabinets.find(c => c.id === S.cab)) S.cab = p.cabinets[0]?.id;
  $('#cabList').innerHTML = p.cabinets.map(c => `<li data-id="${c.id}" class="${c.id === S.cab ? 'sel' : ''}">${esc(c.name)}<span class="k">${c.measured ? 'courbe mesurée/fiche' : ENC[c.speaker.enclosure.type]?.label} · ${esc(S.library.find(d => d.id === c.driver_id)?.model || '')}</span></li>`).join('');
  $$('#cabList li').forEach(li => li.onclick = () => { S.cab = li.dataset.id; renderCabs(); });
  renderCabEdit();
}
$('#addCab').onclick = () => {
  const id = 'c' + Date.now().toString(36);
  S.project.cabinets.push({ id, name: 'Nouveau caisson', driver_id: S.library[0]?.id || '', speaker: { enclosure: { type: 'vented', vb: 0.1, port_area: 0.02, fb: 45, ql: 7 }, n_drivers: 1, wiring: 'parallel' }, size: [0.6, 0.6, 0.8], stl: null, notes: '', measured: null });
  S.cab = id; markDirty(); renderCabs();
};
function renderCabEdit() {
  const c = S.project.cabinets.find(c => c.id === S.cab), el = $('#cabEdit');
  if (!c) { el.innerHTML = ''; return; }
  const e = c.speaker.enclosure, def = ENC[e.type];
  el.innerHTML = `<div class="grid">
    <label>Nom<input class="w" data-c="name" value="${esc(c.name)}"></label>
    <label>HP<select data-c="driver_id">${S.library.map(d => `<option value="${d.id}" ${d.id === c.driver_id ? 'selected' : ''}>${esc(d.brand)} ${esc(d.model)}</option>`).join('')}</select></label>
    <label>Nombre de HP<input type="number" min="1" data-sp="n_drivers" value="${c.speaker.n_drivers}"></label>
    <label>Câblage<select data-sp="wiring"><option value="parallel" ${c.speaker.wiring === 'parallel' ? 'selected' : ''}>parallèle</option><option value="series" ${c.speaker.wiring === 'series' ? 'selected' : ''}>série</option></select></label>
    <label>Type<select data-etype>${Object.entries(ENC).map(([k, v]) => `<option value="${k}" ${k === e.type ? 'selected' : ''}>${v.label}</option>`).join('')}</select></label>
    ${def.f.map(([k, l, u, f]) => `<label>${l} <span class="unit">${u}</span><input type="number" step="any" data-e="${k}" data-f="${f}" value="${e[k] != null ? +(e[k] * f).toPrecision(5) : ''}"></label>`).join('')}
    ${['Largeur', 'Profondeur', 'Hauteur'].map((l, i) => `<label>${l} <span class="unit">cm</span><input type="number" step="0.1" data-size="${i}" value="${fmt(c.size[i] * 100, 1)}"></label>`).join('')}
  </div>
  ${e.type === 'front_horn' ? segTable('segments', e.segments, 'Pavillon (de la gorge à la bouche)') : ''}
  ${e.type === 'tapped_horn' ? segTable('segments_1', e.segments_1, "Section 1 : de la gorge (arrière du HP) jusqu'au point où débouche l'avant du HP") + segTable('segments_2', e.segments_2, "Section 2 : de l'avant du HP jusqu'à la bouche") : ''}
  <p class="small">${c.measured ? `<span class="ok">Réponse imposée par une courbe (${c.measured.freqs.length} points) : le modèle TS est ignoré.</span> <button id="measDel">Retirer la courbe</button>` : ''}
  <label class="file" style="display:inline-block">Remplacer par une courbe mesurée (.frd, REW, 2,83 V / 1 m)<input type="file" id="measIn"></label>
  <label class="file" style="display:inline-block">Importer la géométrie d'un fichier Hornresp (.txt)<input type="file" id="hrIn" accept=".txt"></label>
  <label class="file" style="display:inline-block">Modèle 3D STL (obstacle pour le calcul 3D)<input type="file" id="stlIn" accept=".stl"></label> ${c.stl ? `<span class="pill">${esc(c.stl)}</span>` : ''}</p>
  <label class="muted small">Notes<input class="w" data-c="notes" value="${esc(c.notes)}"></label>
  <p>Tension <input type="number" id="cabV" value="2.83" step="0.1"> V · ampli max <input type="number" id="cabVmax" placeholder="V RMS"> V <button id="cabSim" class="primary">Simuler</button> <span id="cabInfo" class="small"></span></p>
  <div id="buildBox"></div>`;
  const upd = () => { markDirty(); simCab(); };
  $$('[data-c]', el).forEach(i => i.onchange = () => { c[i.dataset.c] = i.value; upd(); if (i.dataset.c === 'name') renderCabs(); });
  $$('[data-sp]', el).forEach(i => i.onchange = () => { c.speaker[i.dataset.sp] = i.type === 'number' ? +i.value : i.value; upd(); });
  $$('[data-e]', el).forEach(i => i.onchange = () => { e[i.dataset.e] = i.value === '' ? null : +i.value / +i.dataset.f; upd(); });
  $$('[data-size]', el).forEach(i => i.onchange = () => { c.size[+i.dataset.size] = +i.value / 100; markDirty(); build3dScene(); });
  $('[data-etype]', el).onchange = ev => {
    const t = ev.target.value, n = { type: t };
    const dflt = { sealed: { vb: 0.08, ql: 7 }, vented: { vb: 0.12, port_area: 0.03, fb: 45, ql: 7 }, bandpass4: { v_rear: 0.06, v_front: 0.08, port_area: 0.03, fb: 60, ql: 7 }, front_horn: { v_rear: 0.05, v_front: 0.004, segments: [{ length: 0.6, s_in: 0.05, s_out: 0.3, flare: 'exp' }] }, tapped_horn: { v_throat: 0.02, segments_1: [{ length: 2.0, s_in: 0.06, s_out: 0.2, flare: 'lin' }], segments_2: [{ length: 0.3, s_in: 0.2, s_out: 0.5, flare: 'con' }] } }[t] || {};
    c.speaker.enclosure = { ...n, ...dflt }; renderCabEdit(); upd();
  };
  $$('[data-seg]', el).forEach(i => i.onchange = () => { const s = e[i.dataset.sk][+i.dataset.seg]; s[i.dataset.k] = i.dataset.k === 'flare' ? i.value : +i.value / +i.dataset.f; upd(); });
  $$('[data-segdel]', el).forEach(b => b.onclick = () => { e[b.dataset.sk].splice(+b.dataset.segdel, 1); renderCabEdit(); upd(); });
  $$('[data-segadd]', el).forEach(b => b.onclick = () => { const a = e[b.dataset.segadd], l = a[a.length - 1]; a.push({ length: 0.2, s_in: l ? l.s_out : 0.05, s_out: (l ? l.s_out : 0.05) * 2, flare: 'exp' }); renderCabEdit(); upd(); });
  if ($('#measDel')) $('#measDel').onclick = () => { c.measured = null; renderCabEdit(); upd(); };
  $('#measIn').onchange = async ev => { const f = ev.target.files[0]; if (!f) return; try { c.measured = await api('/curve/parse', { method: 'POST', body: await f.text() }); renderCabEdit(); upd(); } catch (err) { toast('Erreur : ' + err.message); } };
  $('#hrIn').onchange = async ev => {
    const f = ev.target.files[0]; if (!f) return;
    try {
      const r = await api('/hornresp/parse', { method: 'POST', body: await f.arrayBuffer() });
      c.speaker.enclosure = r.enclosure;
      c.notes = `Géométrie Hornresp « ${r.comment} » (${r.interpretation}). ` + (c.notes || '');
      toast(`Hornresp : ${r.segments.length} segments, ${r.interpretation}. HP du caisson conservé.`);
      renderCabEdit(); upd();
    } catch (err) { toast('Erreur Hornresp : ' + err.message); }
  };
  $('#stlIn').onchange = async ev => {
    const f = ev.target.files[0]; if (!f) return;
    const fd = new FormData(); fd.append('file', f);
    try {
      const r = await api(`/projects/${S.pid}/stl`, { method: 'POST', body: fd });
      c.stl = r.file;
      const s = r.size_if_mm;
      if (confirm(`STL : ${r.triangles} triangles, ${fmt(s[0] * 100, 1)} × ${fmt(s[1] * 100, 1)} × ${fmt(s[2] * 100, 1)} cm (si en mm). Utiliser ces dimensions ?`)) c.size = [s[0], s[1], s[2]];
      renderCabEdit(); markDirty(); build3dScene();
    } catch (err) { toast('Erreur STL : ' + err.message); }
  };
  $('#cabSim').onclick = simCab;
  showBuild(c);
  simCab();
}
const simCab = debounce(async () => {
  const c = S.project.cabinets.find(c => c.id === S.cab); if (!c) return;
  try {
    const vmax = $('#cabVmax')?.value;
    const r = await api(`/projects/${S.pid}/cabinet/${c.id}`, { json: { project: S.project, volts: +($('#cabV')?.value || 2.83), amp_vmax: vmax ? +vmax : null, fmin: 15, fmax: 20000 } });
    const x = r.response;
    plot($('#plotCabSpl'), x.freqs, [{ label: `SPL à ${x.volts} V`, data: x.spl, width: 2 }, { label: 'SPL max (Xmax, Pe, ampli)', data: x.spl_max, color: '#ff6b81', dash: [6, 4] }], { ylabel: 'dB SPL 1 m', yrange: [Math.min(...x.spl.filter(isFinite)) < 60 ? 60 : 70, 145] });
    plot($('#plotCabZ'), x.freqs, [{ label: '|Z| Ω', data: x.z_mag, color: '#4cc2ff' }], { ylabel: 'Ω' });
    plot($('#plotCabX'), x.freqs, [{ label: 'Débattement mm', data: x.excursion_mm, color: '#3fb950' }, ...(r.ts?.xmax ? [{ label: 'Xmax', data: x.freqs.map(() => r.ts.xmax * 1e3), color: '#ff6b81', dash: [4, 4] }] : []), ...(x.port_velocity.some(v => v > 0) ? [{ label: 'Vitesse évent m/s', data: x.port_velocity, color: '#e3b341' }] : [])], { ylabel: 'mm' });
    const band = (lo, hi) => { const v = x.spl.filter((_, i) => x.freqs[i] >= lo && x.freqs[i] <= hi); return v.reduce((a, b) => a + b, 0) / v.length; };
    const zm = Math.min(...x.z_mag.filter(isFinite));
    $('#cabInfo').innerHTML = r.ts ? `Qts ${fmt(r.ts.qts, 2)} · Fs ${fmt(r.ts.fs, 1)} Hz · |Z| mini ${fmt(zm, 1)} Ω · <span class="muted">simulé</span>` : '<span class="muted">courbe imposée</span>';
  } catch (e) { $('#cabInfo').innerHTML = `<span class="warn">${esc(e.message)}</span>`; }
}, 250);

// ---------------- lieu / environnement ----------------
function renderEnv() {
  const p = S.project; if (!p) return;
  const e = p.environment, el = $('#envEdit');
  const faces = ['Mur gauche (x=0)', 'Mur droit', 'Mur avant (y=0, côté sono)', 'Mur arrière', 'Sol', 'Plafond'];
  el.innerHTML = `<h3>Lieu</h3><div class="grid">
    <label>Type<select id="envType"><option value="outdoor" ${e.type === 'outdoor' ? 'selected' : ''}>Plein air</option><option value="room" ${e.type === 'room' ? 'selected' : ''}>Salle</option></select></label>
    ${['Largeur x', 'Profondeur y', 'Hauteur z'].map((l, i) => `<label>${l} <span class="unit">m</span><input type="number" step="0.5" data-sz="${i}" value="${e.size[i]}"></label>`).join('')}
    <label>Température <span class="unit">°C</span><input type="number" data-ev="temp_c" value="${e.temp_c}"></label>
    <label>Humidité <span class="unit">%</span><input type="number" data-ev="rh" value="${e.rh}"></label>
    ${e.type === 'outdoor' ? `<label>Absorption du sol <span class="unit">0 = béton, 0,3 = herbe</span><input type="number" step="0.05" data-ev="ground_absorption" value="${e.ground_absorption}"></label>` : `<label>Ordre des réflexions (images) <span class="unit">2–6</span><input type="number" min="0" max="8" data-ev="ism_order" value="${e.ism_order}"></label>`}
  </div>
  ${e.type === 'room' ? `<h3>Parois (coefficient d'absorption 0–1, vide = ouverte)</h3><div class="grid">${faces.map((f, i) => `<label>${f}<input type="number" step="0.05" min="0" max="1" data-face="${i}" value="${e.absorption[i] ?? ''}"></label>`).join('')}</div>
  <p class="muted small">Repères : béton/brique 0,02–0,05 · plâtre 0,05–0,1 · bois 0,1–0,15 · public debout 0,3–0,5 · rideaux lourds 0,4–0,6 (moyennes, indépendantes de la fréquence dans cette version).</p>` : '<p class="muted small">Le domaine est la zone simulée ; ses bords sont ouverts (absorbants) sauf le sol.</p>'}
  <h3>Position du sound system</h3>
  <p class="muted small">Point de référence : centre des faces avant de tous les caissons. Orientation 0° = le système tire vers le fond (y croissant), 90° = vers la droite (x croissant). La disposition des caissons entre eux est conservée.</p>
  <div class="grid">
    <label>x <span class="unit">m</span><input type="number" step="0.1" data-sys="x" value="${fmt(sysPose(p).x, 2)}"></label>
    <label>y <span class="unit">m</span><input type="number" step="0.1" data-sys="y" value="${fmt(sysPose(p).y, 2)}"></label>
    <label>Orientation <span class="unit">°</span><input type="number" step="5" data-sys="az" value="${sysPose(p).az}"></label>
    <label>Écart au mur <span class="unit">m</span><input type="number" step="0.1" id="sysGap" value="${S.sysGap ?? 0.5}"></label>
  </div>
  <p>Coller contre : <button data-wall="front">mur avant</button> <button data-wall="back">mur arrière</button> <button data-wall="left">mur gauche</button> <button data-wall="right">mur droit</button> <button data-wall="center">centrer</button>
  <span class="muted small">· Dans « Carte 3D », tu peux aussi glisser les caissons à la souris.</span></p>
  <h3>Public</h3>
  <p class="muted small">Zones remplies (grille légèrement irrégulière) ou personnes placées une à une (<b>Ctrl + clic</b> sur la carte 3D). Calcul 3D : chaque personne est un bloc absorbant 40 × 25 cm jusqu'aux épaules. Hautes fréquences : atténuation du son rasant au-dessus des têtes (≈ 0,15 dB/m au-dessus de 1 kHz, estimé) et sol de salle plus absorbant.</p>
  <table>${(p.audience || []).map((c, i) => `<tr><td><input data-cr="${i}" data-k="name" value="${esc(c.name || '')}" style="width:90px"></td>
    ${c.zone ? ['x0', 'y0', 'x1', 'y1'].map((l, j) => `<td>${l}<input type="number" step="0.5" data-cr="${i}" data-z="${j}" value="${c.zone[j]}" style="width:56px"></td>`).join('') : '<td colspan="4" class="muted small">personnes placées</td>'}
    <td>pers./m²<input type="number" step="0.5" min="0.1" max="6" data-cr="${i}" data-k="density" value="${c.density}" style="width:52px" ${c.zone ? '' : 'disabled'}></td>
    <td>taille m<input type="number" step="0.05" data-cr="${i}" data-k="height" value="${c.height}" style="width:52px"></td>
    <td>absorption<input type="number" step="0.05" min="0" max="1" data-cr="${i}" data-k="absorption" value="${c.absorption}" style="width:52px"></td>
    <td class="small muted">${crowdPeople(c).length} pers.</td><td><button data-crdel="${i}">✕</button></td></tr>`).join('')}</table>
  <button id="addCrowd">Ajouter une zone de public</button>
  <h3>Carte et calcul 3D</h3><div class="grid">
    <label>Hauteur d'écoute <span class="unit">m</span><input type="number" step="0.1" data-p="map_height" value="${p.map_height}"></label>
    <label>Pas de la carte <span class="unit">m</span><input type="number" step="0.05" data-p="map_step" value="${p.map_step}"></label>
    <label>FDTD : fréquence max <span class="unit">Hz</span><input type="number" step="10" data-fd="fmax" value="${p.fdtd.fmax}"></label>
    <label>FDTD : points / longueur d'onde<input type="number" step="1" data-fd="ppw" value="${p.fdtd.ppw}"></label>
    <label>FDTD : durée simulée <span class="unit">s</span><input type="number" step="0.05" data-fd="duration" value="${p.fdtd.duration}"></label>
    <label>Images d'animation<input type="number" step="10" data-fd="snapshots" value="${p.fdtd.snapshots}"></label>
    <label>Caissons = obstacles<select data-fdb="cabinets_as_obstacles"><option value="true" ${p.fdtd.cabinets_as_obstacles ? 'selected' : ''}>oui</option><option value="false" ${!p.fdtd.cabinets_as_obstacles ? 'selected' : ''}>non</option></select></label>
    <label>Calcul 3D activé<select data-fdb="enabled"><option value="true" ${p.fdtd.enabled ? 'selected' : ''}>oui</option><option value="false" ${!p.fdtd.enabled ? 'selected' : ''}>non</option></select></label>
  </div>
  <h3>Points d'écoute</h3><table>${p.listeners.map((l, i) => `<tr><td><input data-li="${i}" data-k="name" value="${esc(l.name)}"></td>${[0, 1, 2].map(j => `<td><input type="number" step="0.5" data-li="${i}" data-j="${j}" value="${l.position[j]}"></td>`).join('')}<td><button data-ldel="${i}">✕</button></td></tr>`).join('')}</table>
  <button id="addLis">Ajouter un point</button>
  <h3>Obstacles (scène, bar, murs…)</h3><p class="muted small">Blocs rigides pris en compte par le calcul 3D. min / max en m.</p>
  <table>${p.obstacles.filter(o => o.kind === 'cuboid').map((o, i) => `<tr><td>min</td>${[0, 1, 2].map(j => `<td><input type="number" step="0.1" data-ob="${i}" data-m="min" data-j="${j}" value="${o.min[j]}"></td>`).join('')}<td>max</td>${[0, 1, 2].map(j => `<td><input type="number" step="0.1" data-ob="${i}" data-m="max" data-j="${j}" value="${o.max[j]}"></td>`).join('')}<td><button data-obdel="${i}">✕</button></td></tr>`).join('')}</table>
  <button id="addOb">Ajouter un bloc</button>`;
  $('#envType').onchange = ev => {
    const t = ev.target.value;
    p.environment = t === 'room' ? { type: 'room', size: e.size, absorption: [0.1, 0.1, 0.1, 0.2, 0.05, 0.2], temp_c: e.temp_c, rh: e.rh, ism_order: 3 } : { type: 'outdoor', size: e.size, ground_absorption: 0.1, temp_c: e.temp_c, rh: e.rh };
    renderEnv(); markDirty(); build3dScene();
  };
  const ch = f => ev => { f(ev.target); markDirty(); build3dScene(); };
  $$('[data-sys]', el).forEach(i => i.onchange = () => {
    const v = Object.fromEntries($$('[data-sys]', el).map(x => [x.dataset.sys, +String(x.value).replace(',', '.')]));
    setSysPose(p, v.x, v.y, v.az); afterMove();
  });
  $('#sysGap').onchange = e => S.sysGap = +e.target.value;
  p.audience = p.audience || [];
  $$('[data-cr]', el).forEach(i => i.onchange = () => {
    const c = p.audience[+i.dataset.cr];
    if (i.dataset.z) c.zone[+i.dataset.z] = +i.value; else c[i.dataset.k] = i.dataset.k === 'name' ? i.value : +i.value;
    renderEnv(); markDirty(); build3dScene();
  });
  $$('[data-crdel]', el).forEach(b => b.onclick = () => { p.audience.splice(+b.dataset.crdel, 1); renderEnv(); markDirty(); build3dScene(); });
  $('#addCrowd').onclick = () => {
    const [X, Y] = e.size, ps = sysPose(p);
    // devant le système (orientation 0°) : de 3 m devant les caissons jusqu'à 2 m du fond
    const y0 = Math.min(Y - 3, ps.y + 3), zone = [Math.max(1, X * 0.15), y0, Math.min(X - 1, X * 0.85), Math.max(y0 + 2, Y - 2)].map(v => Math.round(v * 2) / 2);
    p.audience.push({ name: 'Public ' + (p.audience.length + 1), zone, density: 2, positions: [], height: 1.75, absorption: 0.5 });
    renderEnv(); markDirty(); build3dScene();
  };
  $$('[data-wall]', el).forEach(b => b.onclick = () => { placeAgainst(p, b.dataset.wall, S.sysGap ?? 0.5); afterMove(); });
  $$('[data-sz]', el).forEach(i => i.onchange = ch(t => e.size[+t.dataset.sz] = +t.value));
  $$('[data-ev]', el).forEach(i => i.onchange = ch(t => e[t.dataset.ev] = +t.value));
  $$('[data-face]', el).forEach(i => i.onchange = ch(t => e.absorption[+t.dataset.face] = t.value === '' ? null : +t.value));
  $$('[data-p]', el).forEach(i => i.onchange = ch(t => p[t.dataset.p] = +t.value));
  $$('[data-fd]', el).forEach(i => i.onchange = ch(t => p.fdtd[t.dataset.fd] = +t.value));
  $$('[data-fdb]', el).forEach(i => i.onchange = ch(t => p.fdtd[t.dataset.fdb] = t.value === 'true'));
  $$('[data-li]', el).forEach(i => i.onchange = ch(t => { const l = p.listeners[+t.dataset.li]; if (t.dataset.k) l.name = t.value; else l.position[+t.dataset.j] = +t.value; renderListenerSel(); }));
  $$('[data-ldel]', el).forEach(b => b.onclick = () => { p.listeners.splice(+b.dataset.ldel, 1); renderEnv(); renderListenerSel(); markDirty(); build3dScene(); });
  $('#addLis').onclick = () => { p.listeners.push({ name: 'Point ' + (p.listeners.length + 1), position: [e.size[0] / 2, e.size[1] / 2, 1.6] }); renderEnv(); renderListenerSel(); markDirty(); build3dScene(); };
  const cub = p.obstacles.filter(o => o.kind === 'cuboid');
  $$('[data-ob]', el).forEach(i => i.onchange = ch(t => cub[+t.dataset.ob][t.dataset.m][+t.dataset.j] = +t.value));
  $$('[data-obdel]', el).forEach(b => b.onclick = () => { p.obstacles.splice(p.obstacles.indexOf(cub[+b.dataset.obdel]), 1); renderEnv(); markDirty(); build3dScene(); });
  $('#addOb').onclick = () => { p.obstacles.push({ kind: 'cuboid', min: [1, 1, 0], max: [3, 2, 1], material: 0 }); renderEnv(); markDirty(); build3dScene(); };
}

// ---------------- public ----------------
const U64 = (1n << 64n) - 1n;
function crowdPeople(c) {
  const v = (c.positions || []).map(q => [...q]);
  if (c.zone) {
    const [x0, y0, x1, y1] = c.zone, xa = Math.min(x0, x1), xb = Math.max(x0, x1), ya = Math.min(y0, y1), yb = Math.max(y0, y1);
    const d = Math.min(6, Math.max(0.05, c.density)), sp = 1 / Math.sqrt(d);
    const nx = Math.max(1, Math.floor((xb - xa) / sp)), ny = Math.max(1, Math.floor((yb - ya) / sp));
    const ox = xa + (xb - xa - (nx - 1) * sp) / 2, oy = ya + (yb - ya - (ny - 1) * sp) / 2;
    for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) {
      const h = (((BigInt(i) * 73856093n) & U64) ^ ((BigInt(j) * 19349663n) & U64)) * 0x9E3779B97F4A7C15n & U64;
      const jx = Number((h >> 11n) % 1000n) / 1000 - 0.5, jy = Number((h >> 31n) % 1000n) / 1000 - 0.5;
      v.push([ox + i * sp + jx * sp * 0.5, oy + j * sp + jy * sp * 0.5]);
    }
  }
  return v;
}
function addCrowdMeshes() {
  const p = S.project, all = (p.audience || []).flatMap(c => crowdPeople(c).map(q => [q, c.height || 1.75]));
  if (!all.length) return;
  const body = new THREE.InstancedMesh(new THREE.CylinderGeometry(0.17, 0.2, 1, 10), new THREE.MeshStandardMaterial({ color: 0x7d8796 }), all.length);
  const head = new THREE.InstancedMesh(new THREE.SphereGeometry(0.11, 10, 8), new THREE.MeshStandardMaterial({ color: 0x9aa4b2 }), all.length);
  const m = new THREE.Matrix4(), rot = new THREE.Matrix4().makeRotationX(Math.PI / 2);
  all.forEach(([q, h], i) => {
    const hb = h * 0.83;
    m.makeScale(1, hb, 1).premultiply(rot).setPosition(q[0], q[1], hb / 2); body.setMatrixAt(i, m);
    m.makeTranslation(q[0], q[1], h - 0.11); head.setMatrixAt(i, m);
  });
  T.group.add(body, head);
}

// ---------------- placement du sound system ----------------
// Le « système » = toutes les sources. Position = centre des faces avant, orientation = azimut commun.
function sysPose(p) {
  const src = p.sources.filter(s => s.enabled).length ? p.sources.filter(s => s.enabled) : p.sources;
  if (!src.length) return { x: 0, y: 0, az: 0 };
  return { x: src.reduce((a, s) => a + s.position[0], 0) / src.length, y: src.reduce((a, s) => a + s.position[1], 0) / src.length, az: src[0].azimuth_deg || 0 };
}
function moveSources(list, dx, dy) { list.forEach(s => { s.position[0] = +(s.position[0] + dx).toFixed(3); s.position[1] = +(s.position[1] + dy).toFixed(3); }); }
function rotateSources(list, deg, cx, cy) {
  const t = deg * Math.PI / 180, c = Math.cos(t), sn = Math.sin(t);
  list.forEach(s => {
    const dx = s.position[0] - cx, dy = s.position[1] - cy;
    s.position[0] = +(cx + dx * c + dy * sn).toFixed(3); s.position[1] = +(cy - dx * sn + dy * c).toFixed(3);
    s.azimuth_deg = Math.round(((s.azimuth_deg + deg + 540) % 360) - 180);
  });
}
function setSysPose(p, x, y, az) {
  const cur = sysPose(p);
  if (az != null && az !== cur.az) rotateSources(p.sources, az - cur.az, cur.x, cur.y);
  const now = sysPose(p);
  moveSources(p.sources, x - now.x, y - now.y);
}
// profondeur max des caissons (pour coller le système contre un mur)
const sysDepth = p => Math.max(0.3, ...p.sources.map(s => p.cabinets.find(c => c.id === s.cabinet_id)?.size[1] || 0));
function placeAgainst(p, wall, gap) {
  const [X, Y] = p.environment.size, d = sysDepth(p) + gap;
  const pose = { front: [X / 2, d, 0], back: [X / 2, Y - d, 180], left: [d, Y / 2, 90], right: [X - d, Y / 2, -90], center: [X / 2, Y / 2, null] }[wall];
  setSysPose(p, ...pose);
}
function afterMove() { markDirty(); renderSources(); if ($('#tab-env')?.classList.contains('active')) renderEnv(); build3dScene(); renderPlaceBox(); }
function renderPlaceBox() {
  const el = $('#placeBox'); if (!el || !S.project) return;
  const p = S.project, ps = sysPose(p), sel = T.sel != null ? p.sources[T.sel] : null;
  el.innerHTML = `<h3>Placement</h3>
    <p class="muted small">Glisse un caisson pour le déplacer, <b>Maj + glisser</b> (ou la case ci-dessous) pour déplacer tout le système. Les points d'écoute (sphères blanches) se déplacent aussi. <b>Ctrl + clic</b> ajoute une personne au public.</p>
    <p class="small"><label style="display:inline"><input type="checkbox" id="dragAll" style="width:auto" ${T.dragAll ? "checked" : ""}> déplacer tout le système</label></p>
    <p class="small">Système : x ${fmt(ps.x, 2)} m · y ${fmt(ps.y, 2)} m · orientation ${ps.az}°
    <br><button data-rot="-15">⟲ 15°</button> <button data-rot="15">⟳ 15°</button> <button data-rot="180">↻ 180°</button></p>
    ${sel ? `<p class="small">Sélection : <b>${esc(sel.name)}</b> — x ${fmt(sel.position[0], 2)} · y ${fmt(sel.position[1], 2)} · azimut ${sel.azimuth_deg}°
      <br><button data-srot="-15">⟲ 15°</button> <button data-srot="15">⟳ 15°</button></p>` : ''}`;
  $('#dragAll').onchange = e => T.dragAll = e.target.checked;
  $$('[data-rot]', el).forEach(b => b.onclick = () => { const c = sysPose(p); rotateSources(p.sources, +b.dataset.rot, c.x, c.y); afterMove(); });
  $$('[data-srot]', el).forEach(b => b.onclick = () => { sel.azimuth_deg = Math.round(((sel.azimuth_deg + +b.dataset.srot + 540) % 360) - 180); afterMove(); });
}

// ---------------- vue 3D ----------------
const T = {};
window.__ss = { S, T };
function initThree() {
  if (T.renderer) return;
  const el = $('#three');
  T.renderer = new THREE.WebGLRenderer({ antialias: true });
  T.renderer.setPixelRatio(window.devicePixelRatio);
  el.appendChild(T.renderer.domElement);
  T.scene = new THREE.Scene(); T.scene.background = new THREE.Color(0x0c0f13);
  T.camera = new THREE.PerspectiveCamera(50, 1, 0.1, 1000); T.camera.up.set(0, 0, 1);
  T.controls = new OrbitControls(T.camera, T.renderer.domElement);
  T.scene.add(new THREE.AmbientLight(0xffffff, 0.7));
  const dl = new THREE.DirectionalLight(0xffffff, 1.2); dl.position.set(10, -20, 30); T.scene.add(dl);
  T.group = new THREE.Group(); T.scene.add(T.group);
  setupDrag();
  const loop = () => { requestAnimationFrame(loop); T.anim?.tick(); T.controls.update(); T.renderer.render(T.scene, T.camera); };
  loop();
  window.addEventListener('resize', resize3d);
  build3dScene(true);
}
// glisser-déposer des caissons / points d'écoute sur le plan horizontal de l'objet saisi
function setupDrag() {
  const dom = T.renderer.domElement, ray = new THREE.Raycaster(), ndc = new THREE.Vector2();
  const aim = ev => {
    const r = dom.getBoundingClientRect();
    ndc.set(((ev.clientX - r.left) / r.width) * 2 - 1, -((ev.clientY - r.top) / r.height) * 2 + 1);
    ray.setFromCamera(ndc, T.camera);
  };
  const hitPlane = (ev, z) => {
    aim(ev);
    const pt = new THREE.Vector3();
    return ray.ray.intersectPlane(new THREE.Plane(new THREE.Vector3(0, 0, 1), -z), pt) ? pt : null;
  };
  let drag = null;
  dom.addEventListener('pointerdown', ev => {
    if (!S.project || ev.button !== 0) return;
    if (ev.ctrlKey || ev.metaKey) {
      const pt = hitPlane(ev, 0);
      if (pt) {
        const p = S.project; p.audience = p.audience || [];
        let c = p.audience.find(c => !c.zone);
        if (!c) { c = { name: 'Personnes placées', zone: null, density: 2, positions: [], height: 1.75, absorption: 0.5 }; p.audience.push(c); }
        c.positions.push([+pt.x.toFixed(2), +pt.y.toFixed(2)]);
        markDirty(); build3dScene();
      }
      ev.preventDefault(); return;
    }
    if (ev.altKey) {
      const pt = hitPlane(ev, S.project.map_height);
      if (pt) { M.clickPos = [+pt.x.toFixed(2), +pt.y.toFixed(2), S.project.map_height]; musRefreshEar(); $('#musEar').value = 'c'; if (M.ctx) loadIr(); }
      ev.preventDefault(); return;
    }
    aim(ev);
    const hit = ray.intersectObjects(T.group.children.filter(o => o.userData.kind), false)[0];
    if (!hit) return;
    const { kind, i } = hit.object.userData, p = S.project;
    const z = kind === 'src' ? p.sources[i].position[2] : p.listeners[i].position[2];
    const start = hitPlane(ev, z); if (!start) return;
    const all = kind === 'src' && (ev.shiftKey || T.dragAll);
    if (kind === 'src') T.sel = i;
    const items = kind === 'lis' ? [p.listeners[i]] : all ? p.sources : [p.sources[i]];
    drag = { z, last: start, items, moved: false, objs: T.group.children.filter(o => o.userData.kind === kind && (kind === 'lis' ? o.userData.i === i : all || o.userData.i === i)) };
    T.controls.enabled = false; dom.setPointerCapture(ev.pointerId);
    ev.preventDefault();
  });
  dom.addEventListener('pointermove', ev => {
    if (!drag) return;
    const pt = hitPlane(ev, drag.z); if (!pt) return;
    const dx = pt.x - drag.last.x, dy = pt.y - drag.last.y;
    const [X, Y] = S.project.environment.size;
    drag.items.forEach(it => { it.position[0] = Math.min(X, Math.max(0, it.position[0] + dx)); it.position[1] = Math.min(Y, Math.max(0, it.position[1] + dy)); });
    drag.objs.forEach(o => { o.position.x += dx; o.position.y += dy; });
    drag.last = pt; drag.moved = true;
  });
  const end = () => {
    if (!drag) return;
    // pas de 5 cm
    drag.items.forEach(it => { it.position[0] = Math.round(it.position[0] * 20) / 20; it.position[1] = Math.round(it.position[1] * 20) / 20; });
    const moved = drag.moved; drag = null; T.controls.enabled = true;
    if (moved) { afterMove(); renderListenerSel(); } else { build3dScene(); renderPlaceBox(); }
  };
  dom.addEventListener('pointerup', end); dom.addEventListener('pointercancel', end);
}
function resize3d() {
  if (!T.renderer) return;
  const el = $('#three'), w = el.clientWidth, h = el.clientHeight;
  T.renderer.setSize(w, h); T.camera.aspect = w / h; T.camera.updateProjectionMatrix();
}
function build3dScene(resetCam) {
  if (!T.group || !S.project) return;
  const p = S.project, e = p.environment, [X, Y, Z] = e.size;
  T.group.clear();
  // sol
  const g = new THREE.Mesh(new THREE.PlaneGeometry(X, Y), new THREE.MeshStandardMaterial({ color: 0x1d2430 }));
  g.position.set(X / 2, Y / 2, -0.01); T.group.add(g);
  // volume
  const box = new THREE.LineSegments(new THREE.EdgesGeometry(new THREE.BoxGeometry(X, Y, Z)), new THREE.LineBasicMaterial({ color: e.type === 'room' ? 0x8b95a5 : 0x3a4350 }));
  box.position.set(X / 2, Y / 2, Z / 2); T.group.add(box);
  // caissons
  p.sources.forEach((s, i) => {
    const c = p.cabinets.find(c => c.id === s.cabinet_id); if (!c) return;
    const [w, d, h] = c.size;
    const m = new THREE.Mesh(new THREE.BoxGeometry(w, d, h), new THREE.MeshStandardMaterial({ color: s.enabled ? new THREE.Color(COLORS[i % COLORS.length]) : 0x444444, transparent: true, opacity: 0.85 }));
    const az = s.azimuth_deg * Math.PI / 180;
    m.rotation.z = -az;
    m.position.set(s.position[0] - Math.sin(az) * d / 2, s.position[1] - Math.cos(az) * d / 2, s.position[2]);
    m.userData = { kind: 'src', i };
    if (T.sel === i) { m.material.emissive = new THREE.Color(0x555555); }
    T.group.add(m);
  });
  p.obstacles.filter(o => o.kind === 'cuboid').forEach(o => {
    const s = [0, 1, 2].map(j => o.max[j] - o.min[j]);
    const m = new THREE.Mesh(new THREE.BoxGeometry(...s), new THREE.MeshStandardMaterial({ color: 0x6e7681 }));
    m.position.set(...[0, 1, 2].map(j => (o.max[j] + o.min[j]) / 2)); T.group.add(m);
  });
  addCrowdMeshes();
  p.listeners.forEach((l, i) => {
    const m = new THREE.Mesh(new THREE.SphereGeometry(0.25, 16, 12), new THREE.MeshStandardMaterial({ color: 0xffffff }));
    m.position.set(...l.position); m.userData = { kind: 'lis', i }; T.group.add(m);
  });
  if (S.map) addMapMesh();
  if (resetCam || !T.camInit) { T.camera.position.set(X / 2 + X * 0.2, -Y * 0.6, Math.max(X, Y) * 0.7); T.controls.target.set(X / 2, Y / 2, 0); T.camInit = true; }
}
// palette « turbo » approchée
function turbo(t) {
  t = Math.min(1, Math.max(0, t));
  const r = 34.61 + t * (1172.33 - t * (10793.56 - t * (33300.12 - t * (38394.49 - t * 14825.05))));
  const g = 23.31 + t * (557.33 + t * (1225.33 - t * (3574.96 - t * (1073.77 + t * 707.56))));
  const b = 27.2 + t * (3211.1 - t * (15327.97 - t * (27814 - t * (22569.18 - t * 6838.66))));
  return [r, g, b].map(v => Math.max(0, Math.min(255, Math.round(v))));
}
const b64i16 = s => { const b = atob(s), a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i); return new Int16Array(a.buffer); };
const b64i8 = s => { const b = atob(s), a = new Int8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = (b.charCodeAt(i) << 24) >> 24; return a; };
async function calcMap() {
  if (!S.project) return;
  $('#mapInfo').textContent = 'calcul…';
  try {
    const t0 = performance.now();
    S.map = await api(`/projects/${S.pid}/map`, { json: { project: S.project } });
    const opts = S.map.bands.map((b, i) => `<option value="b${i}">${esc(b.name)}</option>`).concat(S.map.freqs.map((f, i) => `<option value="f${i}">${f >= 1000 ? f / 1000 + ' kHz' : f + ' Hz'}</option>`));
    const cur = $('#mapSel').value;
    $('#mapSel').innerHTML = opts.join('');
    $('#mapSel').value = cur && $(`#mapSel option[value="${cur}"]`) ? cur : 'b4';
    $('#mapInfo').innerHTML = `${S.map.nx} × ${S.map.ny} points, ${((performance.now() - t0) / 1000).toFixed(1)} s · ${S.map.used_fdtd ? '<span class="ok">basses fréquences en ondulatoire 3D</span>' : '<span class="warn">analytique (sources images) seul</span>'}`;
    addMapMesh();
  } catch (e) { $('#mapInfo').textContent = 'Erreur : ' + e.message; }
}
$('#mapCalc').onclick = calcMap;
$('#mapSel').onchange = addMapMesh; $('#mapRange').onchange = addMapMesh;
function addMapMesh() {
  if (!T.group || !S.map) return;
  T.anim?.stop();
  if (T.mapMesh) T.group.remove(T.mapMesh);
  const m = S.map, sel = $('#mapSel').value || 'b4';
  const arr = b64i16(sel[0] === 'b' ? m.bands[+sel.slice(1)].spl : m.spl[+sel.slice(1)]);
  let mx = -1e9; for (const v of arr) if (v !== -32768) mx = Math.max(mx, v / 10);
  const range = +$('#mapRange').value, lo = mx - range;
  const data = new Uint8Array(m.nx * m.ny * 4);
  arr.forEach((v, i) => { if (v === -32768) return; const c = turbo((v / 10 - lo) / range); data.set([...c, 230], i * 4); });
  const tex = new THREE.DataTexture(data, m.nx, m.ny, THREE.RGBAFormat); tex.needsUpdate = true; tex.magFilter = THREE.LinearFilter;
  T.mapMesh = new THREE.Mesh(new THREE.PlaneGeometry(m.nx * m.step, m.ny * m.step), new THREE.MeshBasicMaterial({ map: tex, transparent: true, side: THREE.DoubleSide }));
  T.mapMesh.position.set(m.nx * m.step / 2, m.ny * m.step / 2, m.z);
  T.group.add(T.mapMesh);
  const stops = Array.from({ length: 11 }, (_, i) => `rgb(${turbo(i / 10).join(',')}) ${i * 10}%`).join(',');
  $('#colorbar').style.background = `linear-gradient(90deg, ${stops})`;
  let lbl = $('#colorbarLbl'); if (!lbl) { lbl = document.createElement('div'); lbl.id = 'colorbarLbl'; $('#colorbar').after(lbl); }
  lbl.innerHTML = `<span>${lo.toFixed(0)} dB</span><span>${(lo + range / 2).toFixed(0)}</span><span>${mx.toFixed(0)} dB SPL</span>`;
}
// ---------------- musique : carte animée par voie + écoute en un point ----------------
// Chaque sortie du processeur est rejouée dans le navigateur avec des biquads équivalents ;
// son niveau instantané (rapporté au niveau moyen du morceau et à la part de bruit rose qui
// passe dans la bande) pondère la carte de cette sortie. Somme énergétique des sorties.
const M = { ctx: null, buf: null, src: null, t0: 0, off: 0, playing: false, an: [], ir: null, irRef: null, conv: null };
window.__ss.M = M;
const bwQs = n => Array.from({ length: Math.floor(n / 2) }, (_, k) => 1 / (2 * Math.cos(Math.PI * (2 * k + 1) / (2 * n))));
function biquadsFor(ctx, f) {
  const mk = (type, fc, q, g) => { const b = ctx.createBiquadFilter(); b.type = type; b.frequency.value = Math.min(fc, ctx.sampleRate / 2 - 100); if (q != null) b.Q.value = q; if (g != null) b.gain.value = g; return b; };
  if (f.type === 'highpass' || f.type === 'lowpass') {
    const n = f.order || 4;
    let qs = [];
    if (f.alignment === 'linkwitz_riley') { const h = bwQs(n / 2); qs = [...h, ...h]; if ((n / 2) % 2) qs.push(0.5, 0.5); }
    else { qs = bwQs(n); if (n % 2) qs.push(0.5); }
    // Web Audio : pour lowpass/highpass, Q est exprimé en dB (résonance)
    return qs.map(q => mk(f.type, f.fc, 20 * Math.log10(q)));
  }
  if (f.type === 'peq') return [mk('peaking', f.fc, f.q ?? 1, f.gain_db ?? 0)];
  if (f.type === 'low_shelf') return [mk('lowshelf', f.fc, null, f.gain_db ?? 0)];
  if (f.type === 'high_shelf') return [mk('highshelf', f.fc, null, f.gain_db ?? 0)];
  if (f.type === 'allpass') return [mk('allpass', f.fc, f.q ?? 0.707)];
  return [];
}
function buildAnalysers() {
  const ctx = M.ctx, p = S.project;
  M.an.forEach(a => a.input.disconnect());
  const outs = (p.outputs || []).filter(o => !o.mute && p.sources.some(s => s.enabled && s.output_id === o.id));
  const fr = new Float32Array(Array.from({ length: 120 }, (_, i) => 20 * Math.pow(1000, i / 119)));
  M.an = outs.map(o => {
    const chain = o.filters.flatMap(f => biquadsFor(ctx, f));
    const input = ctx.createGain(), an = ctx.createAnalyser(); an.fftSize = 2048;
    let node = input; chain.forEach(b => { node.connect(b); node = b; }); node.connect(an);
    // l'analyseur doit être tiré par la destination pour être traité (gain nul)
    if (!M.sink) { M.sink = ctx.createGain(); M.sink.gain.value = 0; M.sink.connect(ctx.destination); }
    an.connect(M.sink);
    // part du bruit rose (moyenne en log f) qui traverse la chaîne
    const mag = new Float32Array(fr.length).fill(1), tmp = new Float32Array(fr.length), ph = new Float32Array(fr.length);
    chain.forEach(b => { b.getFrequencyResponse(fr, tmp, ph); tmp.forEach((v, i) => mag[i] *= v); });
    const frac = mag.reduce((a, v) => a + v * v, 0) / fr.length;
    return { id: o.id, name: o.name, color: o.color, input, an, frac: Math.max(frac, 1e-6), lvl: -60, buf: new Float32Array(an.fftSize) };
  });
}
async function loadIr() {
  const v = $('#musEar').value;
  M.ir = null;
  if (v === '') { wireOutput(); return; }
  const p = S.project, li = v.startsWith('l') ? +v.slice(1) : null;
  const pos = li != null ? p.listeners[li].position : M.clickPos;
  $('#musInfo').textContent = 'calcul de la réponse au point…';
  try {
    const r = await api(`/projects/${S.pid}/ir`, { json: { project: p, position: pos, listener: li, fs: M.ctx.sampleRate } });
    const b = atob(r.ir), u8 = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) u8[i] = b.charCodeAt(i);
    const ir = new Float32Array(u8.buffer);
    const e = Math.sqrt(ir.reduce((a, x) => a + x * x, 0));
    // une référence commune à tous les points : les écarts de niveau entre points restent audibles
    if (!M.irRef) M.irRef = e || 1;
    const ab = M.ctx.createBuffer(1, ir.length, r.fs); ab.copyToChannel(ir.map(x => x / M.irRef), 0);
    M.ir = ab;
    $('#musInfo').textContent = `écoute au point (${pos.map(x => fmt(x, 1)).join(', ')}) : ${fmt(20 * Math.log10(e / M.irRef), 1)} dB par rapport au premier point écouté`;
  } catch (err) { $('#musInfo').textContent = 'Erreur : ' + err.message; }
  wireOutput();
}
function wireOutput() {
  if (!M.src) return;
  if (M.out) { try { M.src.disconnect(M.out); } catch { } }
  M.out?.disconnect();
  const lim = M.ctx.createDynamicsCompressor(); lim.threshold.value = -3; lim.ratio.value = 20; lim.connect(M.ctx.destination);
  if (M.ir) { const c = M.ctx.createConvolver(); c.normalize = false; c.buffer = M.ir; c.connect(lim); M.out = c; }
  else { const g = M.ctx.createGain(); g.connect(lim); M.out = g; }
  M.src.connect(M.out);
}
function musRefreshEar() {
  const p = S.project, cur = $('#musEar').value;
  $('#musEar').innerHTML = '<option value="">directe (sans salle)</option>' + p.listeners.map((l, i) => `<option value="l${i}">${esc(l.name)}</option>`).join('') + (M.clickPos ? `<option value="c">point cliqué (${M.clickPos.slice(0, 2).map(x => fmt(x, 1)).join(', ')})</option>` : '');
  $('#musEar').value = [...$('#musEar').options].some(o => o.value === cur) ? cur : '';
}
$('#musEar').onchange = () => { if (M.ctx) loadIr(); };
$('#musIn').onchange = async ev => {
  const f = ev.target.files[0]; if (!f) return;
  M.ctx = M.ctx || new AudioContext();
  $('#musInfo').textContent = 'décodage…';
  try {
    M.buf = await M.ctx.decodeAudioData(await f.arrayBuffer());
    // niveau moyen du morceau (mono)
    let e = 0, n = 0;
    for (let c = 0; c < M.buf.numberOfChannels; c++) { const d = M.buf.getChannelData(c); for (let i = 0; i < d.length; i += 4) { e += d[i] * d[i]; n++; } }
    M.rms = Math.sqrt(e / n) || 1e-4; M.off = 0; M.name = f.name;
    $('#musPlay').disabled = false;
    $('#musInfo').textContent = `${f.name} · ${fmt(M.buf.duration / 60, 0)} min ${fmt(M.buf.duration % 60, 0)} s`;
    musRefreshEar();
  } catch (err) { $('#musInfo').textContent = 'Format non lu par le navigateur : ' + err.message; }
};
function musStop() {
  if (!M.playing) return;
  M.off += M.ctx.currentTime - M.t0; M.src.onended = null; M.src.stop(); M.src.disconnect(); M.src = null; M.playing = false;
  $('#musPlay').textContent = '▶ Lecture';
  if (T.anim === M.anim) { T.anim = null; addMapMesh(); }
}
$('#musPlay').onclick = async () => {
  if (M.playing) { musStop(); return; }
  if (!S.map) await calcMap();
  if (!S.map?.outputs?.length) { toast("La carte n'a pas de contribution par sortie : recalcule-la."); return; }
  await M.ctx.resume();
  buildAnalysers();
  M.src = M.ctx.createBufferSource(); M.src.buffer = M.buf;
  M.an.forEach(a => M.src.connect(a.input));
  if ($('#musEar').value && !M.ir) await loadIr(); else wireOutput();
  if (M.off >= M.buf.duration) M.off = 0;
  M.src.start(0, M.off); M.t0 = M.ctx.currentTime; M.playing = true;
  M.src.onended = () => { M.off = 0; musStop(); };
  $('#musPlay').textContent = '⏸ Pause';
  startMusicMap();
};
function startMusicMap() {
  T.anim?.stop();
  const m = S.map, nc = m.nx * m.ny;
  const maps = M.an.map(a => { const o = m.outputs.find(o => o.id === a.id); if (!o) return null; const d = b64i16(o.spl), e = new Float32Array(nc); for (let i = 0; i < nc; i++) e[i] = d[i] === -32768 ? 0 : Math.pow(10, d[i] / 100); return e; });
  // échelle de couleurs fixe : carte moyenne (somme des sorties) + 6 dB de marge pour les pics
  let mx = -1e9; for (let i = 0; i < nc; i++) { let e = 0; maps.forEach(mp => { if (mp) e += mp[i]; }); if (e > 0) mx = Math.max(mx, 10 * Math.log10(e)); }
  const range = +$('#mapRange').value, hi = mx + 6, lo = hi - range;
  const data = new Uint8Array(nc * 4);
  const tex = new THREE.DataTexture(data, m.nx, m.ny, THREE.RGBAFormat); tex.magFilter = THREE.LinearFilter;
  if (T.mapMesh) T.group.remove(T.mapMesh);
  T.mapMesh = new THREE.Mesh(new THREE.PlaneGeometry(m.nx * m.step, m.ny * m.step), new THREE.MeshBasicMaterial({ map: tex, transparent: true, side: THREE.DoubleSide }));
  T.mapMesh.position.set(m.nx * m.step / 2, m.ny * m.step / 2, m.z); T.group.add(T.mapMesh);
  let lbl = $('#colorbarLbl'); if (lbl) lbl.innerHTML = `<span>${lo.toFixed(0)} dB</span><span>${(lo + range / 2).toFixed(0)}</span><span>${hi.toFixed(0)} dB SPL</span>`;
  let last = performance.now();
  M.anim = {
    stop() { if (T.anim === M.anim) T.anim = null; },
    tick() {
      const now = performance.now(), dt = Math.min(0.1, (now - last) / 1000); last = now;
      const vol = +$('#musVol').value;
      const g = M.an.map((a, j) => {
        a.an.getFloatTimeDomainData(a.buf);
        let e = 0; for (const x of a.buf) e += x * x;
        const db = 10 * Math.log10(e / a.buf.length / (M.rms * M.rms * a.frac) + 1e-9) + vol;
        // attaque 20 ms, retombée 250 ms
        const tau = db > a.lvl ? 0.02 : 0.25; a.lvl += (db - a.lvl) * (1 - Math.exp(-dt / tau));
        return maps[j] ? Math.pow(10, a.lvl / 10) : 0;
      });
      let peak = -1e9;
      for (let i = 0; i < nc; i++) {
        let e = 0; for (let j = 0; j < g.length; j++) if (g[j]) e += g[j] * maps[j][i];
        if (e <= 0) { data[i * 4 + 3] = 0; continue; }
        const L = 10 * Math.log10(e); if (L > peak) peak = L;
        const c = turbo((L - lo) / range); data[i * 4] = c[0]; data[i * 4 + 1] = c[1]; data[i * 4 + 2] = c[2]; data[i * 4 + 3] = 230;
      }
      tex.needsUpdate = true;
      $('#musLevel').innerHTML = M.an.map(a => `<span style="color:${a.color}">${esc(a.name)} ${fmt(a.lvl, 0)} dB</span>`).join(' · ') + ` · <b>max piste ${fmt(peak, 0)} dB SPL</b>`;
    },
  };
  T.anim = M.anim;
}


// ---------------- outils : alignement, limiteurs, subs, A/B, export ----------------
const dl = (name, text, type = 'text/plain') => { const a = document.createElement('a'); a.href = URL.createObjectURL(new Blob([text], { type: type + ';charset=utf-8' })); a.download = name; a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 2000); };
const slug = s => String(s || 'projet').normalize('NFD').replace(/[̀-ͯ]/g, '').replace(/[^a-zA-Z0-9]+/g, '_').replace(/^_|_$/g, '');
const lisChecks = id => `<span class="small">${S.project.listeners.map((l, i) => `<label style="display:inline;margin-right:8px"><input type="checkbox" class="${id}" value="${i}" checked style="width:auto"> ${esc(l.name)}</label>`).join('')}</span>`;
const lisSel = id => $$('.' + id).filter(c => c.checked).map(c => +c.value);
const outName = id => (S.project.outputs || []).find(o => o.id === id)?.name || id;
function renderTools() {
  if (!S.project) return;
  renderAlign(); renderLimits(); renderSubs(); renderAB(); renderExport();
}
function renderAlign() {
  const el = $('#toolAlign');
  el.innerHTML = `<h3>Alignement automatique des voies</h3>
  <p class="muted small">De la voie la plus grave à la plus aiguë : délai et polarité de chaque sortie qui donnent la meilleure sommation autour de la coupure (±¾ d'octave), en moyenne sur les points d'écoute cochés. Les délais sont ramenés à ≥ 0. Résultat SIMULÉ : à confirmer en mesure (REW).</p>
  <p>Points : ${lisChecks('alLis')}</p>
  <button id="alRun" class="primary">Calculer</button> <span id="alInfo" class="small"></span>
  <div id="alRes"></div>`;
  $('#alRun').onclick = async () => {
    $('#alInfo').textContent = 'calcul…';
    try {
      const r = await api(`/projects/${S.pid}/align`, { json: { project: S.project, listeners: lisSel('alLis') } });
      S.align = r; $('#alInfo').textContent = '';
      $('#alRes').innerHTML = `<table><tr><th>Sortie</th><th>Coupure</th><th>Délai</th><th>Polarité</th><th>Phase à la coupure</th><th>Sommation à la coupure</th></tr>${r.map(a => `<tr><td>${esc(a.name)}</td><td>${a.xover_hz ? fmt(a.xover_hz, 0) + ' Hz' : 'référence'}</td>
        <td>${fmt(a.delay_before_ms, 2)} → <b>${fmt(a.delay_ms, 2)} ms</b></td><td>${a.invert_before ? 'inversée' : 'normale'} → <b>${a.invert ? 'inversée' : 'normale'}</b></td>
        <td>${a.phase_before_deg == null ? '' : `${fmt(a.phase_before_deg, 0)}° → <b>${fmt(a.phase_after_deg, 0)}°</b>`}</td>
        <td>${a.sum_before_db == null ? '' : `${fmt(a.sum_before_db, 1)} → <b>${fmt(a.sum_after_db, 1)} dB</b>`}</td></tr>`).join('')}</table>
        <p class="muted small">Sommation : 0 dB = les deux voies parfaitement en phase à la coupure ; −6 dB ou moins = annulation.</p>
        <button id="alApply">Appliquer au processeur</button>`;
      $('#alApply').onclick = () => {
        r.forEach(a => { const o = S.project.outputs.find(o => o.id === a.id); if (o) { o.delay_ms = a.delay_ms; o.invert = a.invert; } });
        markDirty(); renderSources(); if (typeof renderOutputs === 'function') renderOutputs(); renderExport(); toast('Délais et polarités appliqués (pense à enregistrer)');
      };
    } catch (e) { $('#alInfo').textContent = 'Erreur : ' + e.message; }
  };
}
function renderLimits() {
  const el = $('#toolLimits'), p = S.project;
  el.innerHTML = `<h3>SPL max réel et limiteurs</h3>
  <p class="muted small">Pour chaque caisson et chaque fréquence : tension max = la plus petite entre excursion (Xmax), tenue thermique (Pe) et ampli (V ampli max, onglet Système). Chaque voie monte jusqu'au premier caisson en limite (sinus, cas le plus défavorable). Gain d'ampli facultatif pour obtenir le seuil en dBu.</p>
  <table><tr><th>Sortie</th><th>Gain ampli (dB)</th></tr>${(p.outputs || []).map((o, i) => `<tr><td>${esc(o.name)}</td><td><input type="number" step="0.5" data-ag="${i}" value="${o.amp_gain_db ?? ''}" placeholder="ex. 32" style="width:90px"></td></tr>`).join('')}</table>
  <p>Points : ${lisChecks('limLis')}</p>
  <button id="limRun" class="primary">Calculer</button> <span id="limInfo" class="small"></span>
  <div id="limRes"></div><div id="limPlot" class="plot small"></div>`;
  $$('[data-ag]', el).forEach(i => i.onchange = () => { p.outputs[+i.dataset.ag].amp_gain_db = i.value === '' ? null : +i.value; markDirty(); });
  $('#limRun').onclick = async () => {
    $('#limInfo').textContent = 'calcul…';
    try {
      const r = await api(`/projects/${S.pid}/limits`, { json: { project: p, listeners: lisSel('limLis') } });
      S.limits = r; $('#limInfo').textContent = '';
      $('#limRes').innerHTML = `<table><tr><th>Sortie</th><th>Marge</th><th>Seuil limiteur</th><th>Caissons : tension max, limite</th></tr>${r.outputs.map(o => `<tr><td>${esc(o.name)}</td>
        <td>${o.headroom_db == null ? '—' : `<b>${o.headroom_db >= 0 ? '+' : ''}${fmt(o.headroom_db, 1)} dB</b>`}</td>
        <td>${o.threshold_dbu == null ? (o.sources[0] ? `${fmt(o.sources[0].v_rms, 1)} V RMS / ${fmt(o.sources[0].v_peak, 1)} V crête en sortie d'ampli` : '—') : `<b>${fmt(o.threshold_dbu, 1)} dBu</b> en sortie processeur`}</td>
        <td class="small">${o.sources.map(s => `${esc(s.name)} : ${fmt(s.v_rms, 1)} V (≈ ${fmt(s.watts, 0)} W), ${esc(s.cause)} à ${fmt(s.limit_hz, 0)} Hz`).join('<br>')}${o.warnings.length ? `<br><span class="warn">${o.warnings.map(esc).join('<br>')}</span>` : ''}</td></tr>`).join('')}</table>
        <p class="muted small">Marge = combien on peut monter chaque voie au-dessus des réglages actuels. Seuil = niveau RMS sinus ; pour un limiteur crête, ajouter 3 dB. Tenue thermique avec Pe du constructeur (programme musical : environ 3 dB de mieux). ESTIMÉ.</p>
        <label>Point <select id="limPt">${r.points.map((q, i) => `<option value="${i}">${esc(q[0])}</option>`).join('')}</select></label>`;
      const draw = () => { const k = +$('#limPt').value; plot($('#limPlot'), r.freqs, [{ label: 'SPL max (limiteurs)', data: r.points[k][1], color: '#ff6b81', width: 2 }, { label: 'réglages actuels', data: r.points_now[k][1], color: '#8b95a5' }], { ylabel: 'dB SPL' }); };
      $('#limPt').onchange = draw; draw();
    } catch (e) { $('#limInfo').textContent = 'Erreur : ' + e.message; }
  };
}
// générateur de configurations de subs
function renderSubs() {
  const el = $('#toolSubs'), p = S.project;
  const low = [...(p.outputs || [])].sort((a, b) => (a.filters.find(f => f.type === 'lowpass')?.fc ?? 2e4) - (b.filters.find(f => f.type === 'lowpass')?.fc ?? 2e4))[0];
  el.innerHTML = `<h3>Configurations de subs</h3>
  <p class="muted small">Agit sur la position, l'orientation, le délai et la polarité <b>propres à chaque caisson</b> (onglet Système), sans toucher au processeur. Le premier caisson coché sert de référence.</p>
  <p class="small">${p.sources.map((s, i) => `<label style="display:inline;margin-right:8px"><input type="checkbox" class="subPick" value="${i}" style="width:auto" ${s.output_id && s.output_id === low?.id ? 'checked' : ''}> ${esc(s.name)}</label>`).join('')}</p>
  <div class="grid">
    <label>Configuration<select id="subType"><option value="cardio">Cardioïde (1 caisson sur 2 retourné)</option><option value="endfire">End-fire (en ligne vers le public)</option><option value="arc">Arc électronique (ligne droite, délais en arc)</option><option value="line">Ligne droite, sans délai</option></select></label>
    <label>Écart <span class="unit">m</span><input type="number" step="0.05" id="subD" value="0.85"></label>
    <label>Fréquence visée <span class="unit">Hz</span><input type="number" step="1" id="subF" value="63"></label>
    <label>Ouverture de l'arc <span class="unit">° (arc)</span><input type="number" step="5" id="subA" value="60"></label>
  </div>
  <p class="small" id="subHelp"></p>
  <button id="subGo" class="primary">Appliquer</button> <button id="subUndo" disabled>Annuler</button>`;
  const help = () => {
    const t = $('#subType').value, f = +$('#subF').value;
    $('#subHelp').innerHTML = {
      cardio: `Caissons empilés ou côte à côte, un sur deux tourné vers l'arrière, reculé de l'écart, inversé et retardé de écart / c. Écart conseillé ≈ λ/4 à la fréquence visée = <b>${fmt(343 / f / 4, 2)} m</b>. Gain : −15 à −25 dB derrière (scène) autour de cette fréquence.`,
      endfire: `Caissons alignés vers le public, chacun retardé du temps de vol jusqu'au dernier (écart / c par rang). Écart conseillé ≈ λ/4 = <b>${fmt(343 / f / 4, 2)} m</b>. Forte directivité vers l'avant, encombrant en profondeur.`,
      arc: `Caissons en ligne droite (écart entre centres), délais qui imitent un arc de l'ouverture choisie : couverture plus large et plus régulière qu'une ligne droite (pas de « power alley » aussi marqué).`,
      line: `Caissons côte à côte à l'écart choisi, tous en phase : remet à zéro délais et polarités propres.`,
    }[t];
  };
  ['subType', 'subF'].forEach(id => $('#' + id).onchange = help); help();
  $('#subGo').onclick = () => {
    const idx = $$('.subPick').filter(c => c.checked).map(c => +c.value);
    if (idx.length < 2) { toast('Coche au moins 2 caissons'); return; }
    S.subUndo = structuredClone(idx.map(i => p.sources[i]));
    S.subUndoIdx = idx;
    const t = $('#subType').value, d = +$('#subD').value, c = 343;
    const ref = p.sources[idx[0]], az = (ref.azimuth_deg || 0) * Math.PI / 180;
    const fwd = [Math.sin(az), Math.cos(az)], side = [Math.cos(az), -Math.sin(az)];
    const n = idx.length, put = (s, along, across) => { s.position[0] = +(ref.position[0] + fwd[0] * along + side[0] * across).toFixed(3); s.position[1] = +(ref.position[1] + fwd[1] * along + side[1] * across).toFixed(3); s.position[2] = ref.position[2]; };
    idx.forEach((i, k) => {
      const s = p.sources[i]; s.invert = false; s.delay_ms = 0; s.azimuth_deg = ref.azimuth_deg;
      if (t === 'cardio') {
        const back = k % 2 === 1, pair = Math.floor(k / 2), np = Math.ceil(n / 2);
        put(s, back ? -d : 0, (pair - (np - 1) / 2) * (S.project.cabinets.find(c => c.id === s.cabinet_id)?.size[0] || 0.7));
        if (back) { s.azimuth_deg = Math.round(((ref.azimuth_deg + 180 + 540) % 360) - 180); s.invert = true; s.delay_ms = +(d / c * 1000).toFixed(2); }
      } else if (t === 'endfire') {
        put(s, -k * d, 0);
        s.delay_ms = +((n - 1 - k) * d / c * 1000).toFixed(2);
      } else {
        const x = (k - (n - 1) / 2) * d;
        put(s, 0, x);
        if (t === 'arc') {
          // arc virtuel : rayon tel que la ligne sous-tende l'ouverture choisie
          const L = (n - 1) * d, half = (+$('#subA').value / 2) * Math.PI / 180, R = half > 0 ? L / 2 / Math.sin(half) : 1e9;
          const sag = R - Math.sqrt(Math.max(0, R * R - x * x));
          s.delay_ms = +(sag / c * 1000).toFixed(2);
        }
      }
    });
    // ramène les délais propres à ≥ 0
    const m = Math.min(...idx.map(i => p.sources[i].delay_ms)); idx.forEach(i => p.sources[i].delay_ms = +(p.sources[i].delay_ms - m).toFixed(2));
    $('#subUndo').disabled = false;
    markDirty(); renderSources(); build3dScene(); renderExport(); toast('Configuration appliquée : voir la Carte 3D (et relancer le calcul 3D pour les basses)');
  };
  $('#subUndo').onclick = () => { S.subUndoIdx.forEach((i, k) => p.sources[i] = S.subUndo[k]); $('#subUndo').disabled = true; markDirty(); renderSources(); build3dScene(); renderExport(); };
}
// comparaison A/B
function scenarioOf(p) { const c = structuredClone(p); delete c.scenarios; delete c.drivers; return c; }
function renderAB() {
  const el = $('#toolAB'), p = S.project; p.scenarios = p.scenarios || [];
  el.innerHTML = `<h3>Comparaison de scénarios</h3>
  <p class="muted small">Mémorise l'état actuel (positions, processeur, lieu, public…) comme scénario A ou B, puis compare l'uniformité sur la piste : zones de public si définies, sinon tout le sol. Les scénarios sont enregistrés avec le projet.</p>
  <table>${['A', 'B'].map((k, i) => `<tr><td><b>${k}</b></td><td>${p.scenarios[i] ? esc(p.scenarios[i].scenario_name || '') + ` <span class="muted small">${esc(p.scenarios[i].saved_at || '')}</span>` : '<span class="muted">vide</span>'}</td>
    <td><button data-abs="${i}">Mémoriser l'état actuel</button> ${p.scenarios[i] ? `<button data-abl="${i}">Recharger</button>` : ''}</td></tr>`).join('')}</table>
  <button id="abRun" class="primary" ${p.scenarios.length < 2 || !p.scenarios[0] || !p.scenarios[1] ? 'disabled' : ''}>Comparer A et B</button> <button id="abNow">Score de l'état actuel</button> <span id="abInfo" class="small"></span>
  <div id="abRes"></div>`;
  $$('[data-abs]', el).forEach(b => b.onclick = () => {
    const name = prompt('Nom du scénario', ['A', 'B'][+b.dataset.abs] + ' : ' + new Date().toLocaleTimeString('fr-FR', { hour: '2-digit', minute: '2-digit' }));
    if (name == null) return;
    const sc = scenarioOf(p); sc.scenario_name = name; sc.saved_at = new Date().toLocaleString('fr-FR');
    p.scenarios[+b.dataset.abs] = sc; markDirty(); renderAB();
  });
  $$('[data-abl]', el).forEach(b => b.onclick = () => {
    const sc = structuredClone(p.scenarios[+b.dataset.abl]); delete sc.scenario_name; delete sc.saved_at;
    const keep = { scenarios: p.scenarios, drivers: p.drivers };
    S.project = Object.assign(sc, keep); markDirty();
    renderSources(); renderListenerSel(); renderCabs(); renderEnv(); build3dScene(); renderTools(); toast('Scénario rechargé (non enregistré)');
  });
  const score = async sc => api(`/projects/${S.pid}/score`, { json: { project: Object.assign(structuredClone(sc), { drivers: [], scenarios: [] }) } });
  const table = (cols) => {
    const bands = cols[0].r.bands.map(b => b.band);
    return `<table><tr><th>Bande</th><th>Indicateur</th>${cols.map(c => `<th>${esc(c.name)}</th>`).join('')}</tr>${bands.map((b, k) => {
      const v = cols.map(c => Object.assign({ spread: c.r.bands[k].p95 - c.r.bands[k].p5 }, c.r.bands[k]));
      const line = (lab, key, d, higher) => {
        const vals = v.map(x => x[key]), best = higher ? Math.max(...vals) : Math.min(...vals);
        return `<td>${lab}</td>${vals.map(x => `<td class="${cols.length > 1 && x === best ? 'ok' : ''}">${fmt(x, d)}</td>`).join('')}`;
      };
      return `<tr><td rowspan="4"><b>${esc(b)}</b></td>${line('dans ±3 dB (%)', 'within3', 0, true)}</tr><tr>${line('écart-type (dB)', 'std', 1, false)}</tr><tr>${line('écart p5–p95 (dB)', 'spread', 1, false)}</tr><tr>${line('niveau médian (dB SPL)', 'median', 1, true)}</tr>`;
    }).join('')}</table>
    <p class="muted small">Zone : ${esc(cols[0].r.zone)}. ${cols[0].r.used_fdtd ? 'Basses fréquences en ondulatoire 3D (projet enregistré).' : 'Analytique seul.'} En vert : le meilleur. Le score principal est la part de la surface à ±3 dB de la médiane. SIMULÉ.</p>`;
  };
  $('#abNow').onclick = async () => { $('#abInfo').textContent = 'calcul…'; try { const r = await score(p); $('#abInfo').textContent = ''; $('#abRes').innerHTML = table([{ name: 'actuel', r }]); } catch (e) { $('#abInfo').textContent = 'Erreur : ' + e.message; } };
  $('#abRun').onclick = async () => {
    $('#abInfo').textContent = 'calcul…';
    try {
      const [a, b] = await Promise.all([score(p.scenarios[0]), score(p.scenarios[1])]);
      $('#abInfo').textContent = '';
      const g = k => a.bands[k].within3 - b.bands[k].within3, gl = a.bands.length - 1;
      $('#abRes').innerHTML = `<p><b>${Math.abs(g(gl)) < 2 ? 'Équivalents' : (g(gl) > 0 ? 'A' : 'B') + ' plus uniforme'}</b> sur l'ensemble (${fmt(a.bands[gl].within3, 0)} % contre ${fmt(b.bands[gl].within3, 0)} % de la surface à ±3 dB).</p>` + table([{ name: 'A : ' + (p.scenarios[0].scenario_name || ''), r: a }, { name: 'B : ' + (p.scenarios[1].scenario_name || ''), r: b }]);
    } catch (e) { $('#abInfo').textContent = 'Erreur : ' + e.message; }
  };
}
// export des réglages
function exportRows() {
  const p = S.project, rows = [];
  const fdesc = f => {
    const al = { linkwitz_riley: 'Linkwitz-Riley', butterworth: 'Butterworth', bessel: 'Bessel' };
    switch (f.type) {
      case 'highpass': case 'lowpass': return [f.type === 'highpass' ? 'Passe-haut' : 'Passe-bas', f.fc, '', '', `${al[f.alignment] || f.alignment} ${f.order * 6} dB/oct (ordre ${f.order})`];
      case 'peq': return ['Égaliseur paramétrique', f.fc, f.gain_db, f.q, ''];
      case 'low_shelf': return ['Plateau grave', f.fc, f.gain_db, '', ''];
      case 'high_shelf': return ['Plateau aigu', f.fc, f.gain_db, '', ''];
      case 'allpass': return ['Passe-tout', f.fc, '', f.q ?? '', `ordre ${f.order}`];
      case 'gain': return ['Gain', '', f.db, '', ''];
      case 'delay_ms': return ['Délai', '', '', '', `${f.ms} ms`];
      case 'invert': return ['Inversion', '', '', '', ''];
      default: return [f.type, '', '', '', ''];
    }
  };
  (p.outputs || []).forEach(o => {
    const lim = S.limits?.outputs.find(l => l.id === o.id);
    rows.push({ out: o.name, what: 'Sortie', fc: '', gain: o.gain_db, q: '', info: `délai ${fmt(o.delay_ms, 2)} ms · polarité ${o.invert ? 'inversée' : 'normale'}${o.mute ? ' · MUETTE' : ''}` });
    o.filters.forEach(f => { const [w, fc, g, q, info] = fdesc(f); rows.push({ out: o.name, what: w, fc, gain: g, q, info }); });
    if (lim && lim.headroom_db != null) rows.push({ out: o.name, what: 'Limiteur (RMS)', fc: '', gain: '', q: '', info: lim.threshold_dbu != null ? `${fmt(lim.threshold_dbu, 1)} dBu sortie processeur` : `${fmt(lim.sources[0]?.v_rms, 1)} V RMS / ${fmt(lim.sources[0]?.v_peak, 1)} V crête en sortie d'ampli` });
  });
  p.sources.filter(s => s.enabled && (s.delay_ms || s.invert || s.gain_db || s.filters?.length)).forEach(s => {
    rows.push({ out: 'Caisson ' + s.name, what: 'Réglage propre', fc: '', gain: s.gain_db, q: '', info: `délai ${fmt(s.delay_ms, 2)} ms · polarité ${s.invert ? 'inversée' : 'normale'} · sortie ${outName(s.output_id)}` });
    (s.filters || []).forEach(f => { const [w, fc, g, q, info] = fdesc(f); rows.push({ out: 'Caisson ' + s.name, what: w, fc, gain: g, q, info }); });
  });
  return rows;
}
function renderExport() {
  const el = $('#toolExport');
  el.innerHTML = `<h3>Export des réglages du processeur</h3>
  <p class="muted small">Filtres, gains, délais, polarités et seuils de limiteurs (si calculés ci-dessus) de chaque sortie, plus les réglages propres aux caissons (subs cardioïdes…). Format neutre, à recopier dans n'importe quel processeur.</p>
  <button id="exCsv">Tableau CSV</button> <button id="exTxt">Fiche texte</button> <button id="exJson">JSON</button>
  <div id="exPrev" class="scroll"></div>`;
  const rows = exportRows();
  $('#exPrev').innerHTML = `<table><tr><th>Sortie</th><th>Élément</th><th>Fréquence (Hz)</th><th>Gain (dB)</th><th>Q</th><th>Détail</th></tr>${rows.map(r => `<tr><td>${esc(r.out)}</td><td>${esc(r.what)}</td><td>${r.fc === '' ? '' : fmt(r.fc, 1)}</td><td>${r.gain === '' || r.gain == null ? '' : fmt(r.gain, 1)}</td><td>${r.q === '' ? '' : fmt(r.q, 2)}</td><td>${esc(r.info)}</td></tr>`).join('')}</table>`;
  const name = slug(S.project.name) + '_reglages_' + new Date().toISOString().slice(0, 10);
  $('#exCsv').onclick = () => dl(name + '.csv', '﻿Sortie;Élément;Fréquence (Hz);Gain (dB);Q;Détail\n' + exportRows().map(r => [r.out, r.what, r.fc, r.gain, r.q, r.info].map(v => String(v ?? '').replace(/;/g, ',').replace(/\./g, typeof v === 'number' ? ',' : '.')).join(';')).join('\n'), 'text/csv');
  $('#exTxt').onclick = () => {
    const rs = exportRows(); let cur = '', t = `Réglages processeur — ${S.project.name}\nExport soundsim du ${new Date().toLocaleString('fr-FR')} (valeurs SIMULÉES, à valider en mesure)\n`;
    rs.forEach(r => { if (r.out !== cur) { cur = r.out; t += `\n== ${cur} ==\n`; } t += `  ${r.what}${r.fc !== '' ? ' ' + fmt(r.fc, 1) + ' Hz' : ''}${r.gain !== '' && r.gain != null ? ' ' + fmt(r.gain, 1) + ' dB' : ''}${r.q !== '' ? ' Q ' + fmt(r.q, 2) : ''}${r.info ? ' — ' + r.info : ''}\n`; });
    dl(name + '.txt', t);
  };
  $('#exJson').onclick = () => dl(name + '.json', JSON.stringify({ project: S.project.name, exported: new Date().toISOString(), outputs: S.project.outputs, sources: S.project.sources.map(s => ({ name: s.name, output: outName(s.output_id), delay_ms: s.delay_ms, invert: s.invert, gain_db: s.gain_db, filters: s.filters })), limiters: S.limits?.outputs ?? null }, null, 2), 'application/json');
}

// ---------------- mode chantier ----------------
function mdToHtml(md) {
  const lines = md.split('\n'); let h = '', inT = false, inL = false;
  const inl = s => esc(s).replace(/\*\*(.+?)\*\*/g, '<b>$1</b>').replace(/_(.+?)_$/g, '<i>$1</i>');
  for (const l of lines) {
    if (l.startsWith('|')) { if (/^\|[-| ]+\|$/.test(l)) continue; const c = l.slice(1, -1).split('|').map(x => x.trim()); h += (inT ? '' : '<table>') + '<tr>' + c.map(x => `<td>${inl(x)}</td>`).join('') + '</tr>'; inT = true; continue; }
    if (inT) { h += '</table>'; inT = false; }
    if (l.startsWith('- ')) { h += (inL ? '' : '<ul>') + `<li>${inl(l.slice(2))}</li>`; inL = true; continue; }
    if (inL) { h += '</ul>'; inL = false; }
    if (l.startsWith('## ')) h += `<h3>${inl(l.slice(3))}</h3>`; else if (l.startsWith('# ')) h += `<h3>${inl(l.slice(2))}</h3>`; else if (l.trim()) h += `<p>${inl(l)}</p>`;
  }
  return h + (inT ? '</table>' : '') + (inL ? '</ul>' : '');
}
async function showBuild(c) {
  const el = $('#buildBox'); if (!el) return;
  const o = S.buildOpt || (S.buildOpt = { thickness_mm: 18, density: 680, material: 'contreplaqué bouleau', bracing_pct: 3 });
  el.innerHTML = `<h3>Mode chantier</h3><div class="grid">
    <label>Épaisseur <span class="unit">mm</span><input type="number" step="1" id="bdT" value="${o.thickness_mm}"></label>
    <label>Matériau<select id="bdM">${[['contreplaqué bouleau', 680], ['contreplaqué peuplier', 450], ['MDF', 750], ['OSB', 620]].map(([n, d]) => `<option value="${n}|${d}" ${o.material === n ? 'selected' : ''}>${n} (${d} kg/m³)</option>`).join('')}</select></label>
    <label>Renforts <span class="unit">% du volume</span><input type="number" step="0.5" id="bdB" value="${o.bracing_pct}"></label></div>
    <p><button id="bdGo" class="primary">Générer la fiche</button> <button id="bdMd" disabled>Télécharger la fiche (.md)</button> <button id="bdCsv" disabled>Liste de débit (.csv)</button></p><div id="bdOut"></div>`;
  $('#bdGo').onclick = async () => {
    const [m, d] = $('#bdM').value.split('|');
    Object.assign(o, { thickness_mm: +$('#bdT').value, material: m, density: +d, bracing_pct: +$('#bdB').value });
    try {
      const r = await api(`/projects/${S.pid}/build/${c.id}`, { json: { project: S.project, options: o } });
      $('#bdOut').innerHTML = `<div class="sheet">${mdToHtml(r.markdown)}</div>`;
      const base = slug(c.name) + '_fiche_fabrication';
      $('#bdMd').disabled = false; $('#bdCsv').disabled = false;
      $('#bdMd').onclick = () => dl(base + '.md', r.markdown, 'text/markdown');
      $('#bdCsv').onclick = () => dl(base + '_debit.csv', '﻿' + r.csv, 'text/csv');
    } catch (e) { $('#bdOut').textContent = 'Erreur : ' + e.message; }
  };
}
async function refreshFdtd() {
  if (!S.pid) return;
  const r = await api(`/projects/${S.pid}/fdtd`);
  const e = r.estimate;
  if (!S.gpu) S.gpu = await api('/gpu').catch(() => ({ fdtd_on_gpu: false, adapters: [] }));
  const gpu = S.gpu.fdtd_on_gpu, gname = (S.gpu.adapters.find(a => a.type !== 'Cpu') || S.gpu.adapters[0] || {}).name;
  // débits estimés : Xeon E5-2697 v2 ≈ 0,6 G mises à jour/s ; Tesla P4 ≈ 3 G/s (à confirmer en mesure)
  const rate = gpu ? 3 : 0.6;
  $('#fdtdEst').innerHTML = `Grille ${fmt(e.dx * 100, 1)} cm · ${fmt(e.cells_millions, 1)} M cellules · ${fmt(e.ram_mb, 0)} Mo · ${fmt(e.steps, 0)} pas · ${fmt(e.gupdates, 0)} G mises à jour (≈ ${fmt(e.gupdates / rate, 0)} s, estimé) · calcul sur <b>${gpu ? 'GPU ' + esc(gname || '') : 'CPU'}</b> · ${r.valid ? '<span class="ok">résultat à jour</span>' : '<span class="warn">pas de résultat à jour</span>'}`;
  $('#animSrc').innerHTML = S.project.sources.filter(s => s.enabled).map(s => `<option value="${s.id}">${esc(s.name)}</option>`).join('');
  if (r.job) pollJob(r.job[0]);
}
$('#fdtdRun').onclick = async () => {
  if (S.dirty) await saveProject();
  const r = await api(`/projects/${S.pid}/fdtd`, { method: 'POST' });
  pollJob(r.job);
};
async function pollJob(id) {
  $('#fdtdProg').hidden = false; $('#fdtdRun').disabled = true;
  for (;;) {
    const j = await api('/jobs/' + id);
    $('#fdtdProg').value = j.progress; $('#fdtdMsg').textContent = `${j.status} · ${j.message}`;
    if (j.status === 'terminé' || j.status === 'erreur') break;
    await new Promise(r => setTimeout(r, 1500));
  }
  $('#fdtdProg').hidden = true; $('#fdtdRun').disabled = false;
  const r = await api('/projects/' + S.pid); S.fdtdValid = r.fdtd_valid;
  refreshFdtd(); calcMap(); recalcPoints();
}
$('#animBtn').onclick = async () => {
  try {
    const sid = $('#animSrc').value;
    const r = await api(`/projects/${S.pid}/snapshots?source=${encodeURIComponent(sid)}`);
    playAnim(r);
  } catch (e) { toast(e.message); }
};
function playAnim(r) {
  T.anim?.stop();
  if (T.mapMesh) T.mapMesh.visible = false;
  const frames = r.frames.map(b64i8), n = r.nu * r.nv;
  const data = new Uint8Array(n * 4);
  const tex = new THREE.DataTexture(data, r.nu, r.nv, THREE.RGBAFormat); tex.magFilter = THREE.LinearFilter;
  const mesh = new THREE.Mesh(new THREE.PlaneGeometry(r.nu * r.du, r.nv * r.du), new THREE.MeshBasicMaterial({ map: tex, transparent: true, side: THREE.DoubleSide }));
  mesh.position.set(r.nu * r.du / 2, r.nv * r.du / 2, r.z + 0.01); T.group.add(mesh);
  let k = 0, last = 0;
  T.anim = {
    tick() {
      const now = performance.now(); if (now - last < 60) return; last = now;
      const f = frames[k % frames.length];
      for (let i = 0; i < n; i++) { const v = f[i] / 127; const a = Math.abs(v); data[i * 4] = v > 0 ? 255 : 255 * (1 - a); data[i * 4 + 1] = 255 * (1 - a) * 0.9; data[i * 4 + 2] = v < 0 ? 255 : 255 * (1 - a); data[i * 4 + 3] = Math.min(255, 40 + a * 400); }
      tex.needsUpdate = true;
      $('#mapInfo').textContent = `propagation : t = ${(k % frames.length * r.frame_dt * 1000).toFixed(1)} ms (rouge = surpression, bleu = dépression)`;
      k++;
    },
    stop() { T.group.remove(mesh); T.anim = null; if (T.mapMesh) T.mapMesh.visible = true; },
  };
}

loadProjects().catch(e => toast('Serveur injoignable : ' + e.message, 8000));

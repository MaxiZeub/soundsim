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
  if (b.dataset.tab === 'vue3d') { initThree(); resize3d(); if (!S.map) calcMap(); refreshFdtd(); }
  if (b.dataset.tab === 'caissons') renderCabs();
  if (b.dataset.tab === 'hp') renderDrivers();
  if (b.dataset.tab === 'env') renderEnv();
  window.dispatchEvent(new Event('resize'));
});

function markDirty() { S.dirty = true; $('#dirty').textContent = 'modifié (non enregistré)'; recalcPoints(); S.map = null; }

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
  const head = '<tr><th></th><th>Nom</th><th>Caisson</th><th>x</th><th>y</th><th>z (m)</th><th>Azimut°</th><th>Site°</th><th>Passe-haut</th><th>Passe-bas</th><th>Gain dB</th><th>Délai ms</th><th>Inv.</th><th>V</th><th>V ampli max</th><th></th></tr>';
  const rows = p.sources.map((s, k) => `<tr>
    <td><input type="checkbox" data-k="${k}" data-f="enabled" ${s.enabled ? 'checked' : ''} title="active"></td>
    <td><input data-k="${k}" data-f="name" value="${esc(s.name)}" style="width:170px"></td>
    <td><select data-k="${k}" data-f="cabinet_id">${cabs.map(c => `<option value="${c.id}" ${c.id === s.cabinet_id ? 'selected' : ''}>${esc(c.name)}</option>`).join('')}</select></td>
    ${[0, 1, 2].map(i => `<td><input type="number" step="0.05" data-k="${k}" data-pos="${i}" value="${s.position[i]}" style="width:62px"></td>`).join('')}
    <td><input type="number" step="5" data-k="${k}" data-f="azimuth_deg" value="${s.azimuth_deg}" style="width:55px"></td>
    <td><input type="number" step="5" data-k="${k}" data-f="elevation_deg" value="${s.elevation_deg}" style="width:55px"></td>
    <td>${xoCell(s, k, 'highpass')}</td><td>${xoCell(s, k, 'lowpass')}</td>
    <td><input type="number" step="0.5" data-k="${k}" data-f="gain_db" value="${s.gain_db}" style="width:58px"></td>
    <td><input type="number" step="0.1" data-k="${k}" data-f="delay_ms" value="${s.delay_ms}" style="width:58px"></td>
    <td><input type="checkbox" data-k="${k}" data-f="invert" ${s.invert ? 'checked' : ''}></td>
    <td><input type="number" step="0.1" data-k="${k}" data-f="volts" value="${s.volts}" style="width:58px"></td>
    <td><input type="number" step="1" data-k="${k}" data-f="amp_vmax" value="${s.amp_vmax ?? ''}" style="width:58px"></td>
    <td><button data-del="${k}" title="supprimer">✕</button></td></tr>`).join('');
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
      else s[f] = el.value;
    }
    markDirty(); build3dScene();
  });
  $$('#srcTable [data-del]').forEach(b => b.onclick = () => { p.sources.splice(+b.dataset.del, 1); renderSources(); markDirty(); build3dScene(); });
}
$('#addSrc').onclick = () => {
  const p = S.project, last = p.sources[p.sources.length - 1];
  p.sources.push({ id: 's' + Date.now().toString(36), name: 'Nouvelle source', cabinet_id: p.cabinets[0]?.id || '', position: last ? [...last.position] : [1, 1, 0.5], azimuth_deg: 0, elevation_deg: 0, volts: 2.83, amp_vmax: null, filters: [], gain_db: 0, delay_ms: 0, invert: false, enabled: true });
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
    S.drvFound = r.extraction; S.drvText = r.text;
    toast(`${r.extraction.found.length} paramètres trouvés, ${r.extraction.missing.length} manquants : vérifie avant d'enregistrer`, 6000);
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
  ${S.drvFound ? `<h3>Extraits trouvés</h3><table>${S.drvFound.found.map(f => `<tr><td>${f.param}</td><td><code>${esc(f.raw)}</code></td></tr>`).join('')}</table>
    <p class="warn small">Manquants : ${S.drvFound.missing.join(', ') || 'aucun'}</p><details><summary class="muted">Texte du PDF</summary><pre class="ds">${esc(S.drvText)}</pre></details>` : ''}`;
  const read = () => {
    $$('[data-s]', el).forEach(i => d[i.dataset.s] = i.value);
    DF.forEach(([k, , , f]) => { const v = $(`[data-n="${k}"]`, el).value; d[k] = v === '' ? null : +v / f; });
  };
  $$('input', el).forEach(i => i.onchange = () => { read(); showTs(); });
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
  <label class="file" style="display:inline-block">Modèle 3D STL (obstacle pour le calcul 3D)<input type="file" id="stlIn" accept=".stl"></label> ${c.stl ? `<span class="pill">${esc(c.stl)}</span>` : ''}</p>
  <label class="muted small">Notes<input class="w" data-c="notes" value="${esc(c.notes)}"></label>
  <p>Tension <input type="number" id="cabV" value="2.83" step="0.1"> V · ampli max <input type="number" id="cabVmax" placeholder="V RMS"> V <button id="cabSim" class="primary">Simuler</button> <span id="cabInfo" class="small"></span></p>`;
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

// ---------------- vue 3D ----------------
const T = {};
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
  const loop = () => { requestAnimationFrame(loop); T.anim?.tick(); T.controls.update(); T.renderer.render(T.scene, T.camera); };
  loop();
  window.addEventListener('resize', resize3d);
  build3dScene(true);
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
    T.group.add(m);
  });
  p.obstacles.filter(o => o.kind === 'cuboid').forEach(o => {
    const s = [0, 1, 2].map(j => o.max[j] - o.min[j]);
    const m = new THREE.Mesh(new THREE.BoxGeometry(...s), new THREE.MeshStandardMaterial({ color: 0x6e7681 }));
    m.position.set(...[0, 1, 2].map(j => (o.max[j] + o.min[j]) / 2)); T.group.add(m);
  });
  p.listeners.forEach(l => {
    const m = new THREE.Mesh(new THREE.SphereGeometry(0.2, 16, 12), new THREE.MeshStandardMaterial({ color: 0xffffff }));
    m.position.set(...l.position); T.group.add(m);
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
async function refreshFdtd() {
  if (!S.pid) return;
  const r = await api(`/projects/${S.pid}/fdtd`);
  const e = r.estimate;
  $('#fdtdEst').innerHTML = `Grille ${fmt(e.dx * 100, 1)} cm · ${fmt(e.cells_millions, 1)} M cellules · ${fmt(e.ram_mb, 0)} Mo · ${fmt(e.steps, 0)} pas · ${fmt(e.gupdates, 0)} G mises à jour (≈ ${fmt(e.gupdates / 0.6, 0)} s sur le serveur, estimé) · ${r.valid ? '<span class="ok">résultat à jour</span>' : '<span class="warn">pas de résultat à jour</span>'}`;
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

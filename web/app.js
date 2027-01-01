/* Kve — UI (vanilla JS, no dependencies) */
"use strict";

const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

const COLORS = {
  red: { get label() { return t("Rouge"); }, css: "var(--c-red)", light: false },
  white: { get label() { return t("Blanc"); }, css: "var(--c-white)", light: true },
  rose: { get label() { return t("Rosé"); }, css: "var(--c-rose)", light: true },
  sparkling: { get label() { return t("Effervescent"); }, css: "var(--c-sparkling)", light: true },
  sweet: { get label() { return t("Liquoreux"); }, css: "var(--c-sweet)", light: true },
  fortified: { get label() { return t("Muté"); }, css: "var(--c-fortified)", light: false },
};
const MATURITY = {
  wait: { get label() { return t("Patience"); }, get short() { return t("À attendre"); } },
  ready: { get label() { return t("Prête"); }, get short() { return t("Prête"); } },
  peak: { get label() { return t("Apogée"); }, get short() { return t("Apogée"); } },
  soon: { get label() { return t("À boire vite"); }, get short() { return t("À boire vite"); } },
  past: { get label() { return t("Passée ?"); }, get short() { return t("Passée"); } },
  unknown: { get label() { return t("Garde inconnue"); }, get short() { return t("?"); } },
};

let S = { zones: [], wines: [], bottles: [], tastings: [], year: new Date().getFullYear() };
let ui = { caveFilter: "all", moving: null, listQuery: "", listFilter: "all", listSort: "garde", showGone: false, pairing: null };
const wineById = (id) => S.wines.find((w) => w.id === id);

/* ---------- API ---------- */
let AUTH = { mode: "none", setup: false, user: null };
async function api(path, method = "GET", body) {
  // fetch() rejects with a TypeError when the server cannot be reached at all: say that in words.
  const r = await fetch(path, { method, headers: body ? { "Content-Type": "application/json" } : {}, body: body ? JSON.stringify(body) : undefined })
    .catch(() => { throw new Error(t("Le serveur ne répond pas. Vérifie que Kve tourne et que tu es sur le bon réseau.")); });
  const data = await r.json().catch(() => ({}));
  // Session expired or revoked: back to the sign-in screen.
  if (r.status === 401 && !path.startsWith("/api/auth")) { AUTH.user = null; showAuth(); }
  if (!r.ok) throw Object.assign(new Error(t(data.error || `Erreur ${r.status}`)), { status: r.status });
  return data;
}
async function reload() { S = await api("/api/state"); }
// Runs a change sent by a button: no second tap while it runs, and a failure is always said.
async function send(btn, change) {
  btn.disabled = true;
  try { await change(); } catch (e) { toast(e.message, true); }
  btn.disabled = false;
}

function toast(msg, err = false) {
  const t = $("#toast");
  t.textContent = msg;
  t.className = "toast on" + (err ? " err" : "");
  clearTimeout(toast.t);
  toast.t = setTimeout(() => (t.className = "toast"), err ? 6000 : 2600);
}

// Our own confirm(): the browser's one can be blocked for good, and looks foreign. Resolves to true or false.
// `more`: HTML shown under the text.
function ask(title, text, action, { danger = false, more = "" } = {}) {
  const d = $("#ask");
  d.innerHTML = `<h2 id="askTitle">${esc(title)}</h2>${text ? `<p>${esc(text)}</p>` : ""}${more}
    <form method="dialog" class="actions"><button class="btn" value="">${t("Annuler")}</button><button class="btn ${danger ? "wine" : "primary"}" value="ok">${esc(action)}</button></form>`;
  d.returnValue = "";
  d.showModal();
  return new Promise((done) => (d.onclose = () => done(d.returnValue === "ok")));
}
$("#ask").onclick = (e) => { if (e.target === e.currentTarget) e.currentTarget.close(""); };

/* ---------- Drinking window ---------- */
function maturity(w, year = S.year) {
  if (!w.drink_from || !w.drink_until) return "unknown";
  if (year < w.drink_from) return "wait";
  if (year > w.drink_until) return "past";
  if (year >= w.drink_until - (w.drink_until - w.drink_from > 4 ? 1 : 0) && w.drink_until - w.drink_from > 1) return "soon";
  if (w.drink_peak && Math.abs(year - w.drink_peak) <= 1) return "peak";
  return "ready";
}
const PRIORITY = { past: 0, soon: 1, peak: 2, ready: 3, wait: 4, unknown: 5 };

// Default rules (years after the vintage: from, peak, until). The AI can refine them on request.
const GARDE_RULES = [
  [/bordeaux|médoc|medoc|pauillac|margaux|saint[- ]?julien|saint[- ]?est[eè]phe|pessac|graves|pomerol|saint[- ]?[ée]milion/i, { red: [6, 12, 22], white: [2, 5, 10], sweet: [6, 20, 45] }],
  [/sauternes|barsac|loupiac|tokaj|tokaji/i, { sweet: [6, 20, 45], white: [6, 20, 45] }],
  [/bourgogne|burgundy|c[ôo]te de nuits|c[ôo]te de beaune|gevrey|chambertin|vosne|pommard|volnay|nuits|chablis|meursault|puligny|chassagne|beaune|mercurey|givry/i, { red: [4, 8, 15], white: [3, 6, 12] }],
  [/beaujolais|morgon|fleurie|moulin[- ]?[àa][- ]?vent|brouilly|juli[ée]nas|chiroubles|r[ée]gni[ée]/i, { red: [1, 3, 7] }],
  [/c[ôo]te[- ]r[ôo]tie|hermitage|cornas|saint[- ]?joseph|crozes/i, { red: [5, 10, 18], white: [3, 6, 12] }],
  [/rh[ôo]ne|ch[âa]teauneuf|gigondas|vacqueyras|lirac|ventoux|cairanne|rasteau/i, { red: [3, 7, 14], white: [1, 3, 6] }],
  [/loire|chinon|bourgueil|saumur|sancerre|pouilly|vouvray|savenni[èe]res|muscadet|anjou|montlouis/i, { red: [2, 5, 10], white: [2, 5, 12], sweet: [5, 15, 35] }],
  [/alsace|riesling|gew[üu]rz|pinot gris/i, { white: [2, 6, 14], sweet: [4, 12, 30] }],
  [/champagne/i, { sparkling: [3, 8, 18] }],
  [/languedoc|roussillon|corbi[èe]res|minervois|pic saint|faug[èe]res|bandol|provence|cahors|madiran|sud[- ]ouest/i, { red: [3, 7, 14] }],
  [/barolo|barbaresco|brunello|amarone/i, { red: [7, 14, 25] }],
  [/rioja|ribera|priorat|chianti|toscan|bolgheri/i, { red: [4, 9, 18] }],
  [/porto|port|banyuls|maury|rivesaltes|xer[eè]s|sherry|madeira|mad[èe]re/i, { fortified: [3, 15, 40], sweet: [3, 15, 40] }],
];
const GARDE_DEFAULT = { red: [3, 6, 10], white: [1, 3, 6], rose: [0, 1, 2], sparkling: [0, 2, 4], sweet: [4, 12, 30], fortified: [2, 10, 30] };

function guessGarde(w) {
  const base = Number(w.vintage) || S.year;
  const hay = [w.appellation, w.region, w.name, w.grapes].filter(Boolean).join(" ");
  let rule = null;
  for (const [re, by] of GARDE_RULES) if (re.test(hay) && by[w.color]) { rule = by[w.color]; break; }
  rule = rule || GARDE_DEFAULT[w.color] || GARDE_DEFAULT.red;
  if (!w.vintage) return { drink_from: S.year, drink_peak: S.year + Math.min(rule[1] - rule[0], 2), drink_until: S.year + Math.max(rule[2] - rule[0], 2) };
  return { drink_from: base + rule[0], drink_peak: base + rule[1], drink_until: base + rule[2] };
}

/* ---------- Small renderers ---------- */
const STAR = `<svg class="star" viewBox="0 0 24 24" aria-hidden="true"><path d="m12 2.8 2.8 5.9 6.4.9-4.7 4.5 1.2 6.4L12 17.4l-5.7 3.1 1.2-6.4L2.8 9.6l6.4-.9z"/></svg>`;
const wc = (w) => COLORS[w.color]?.css || COLORS.red.css;
// The producer leads, as on a wine list; the cuvée follows in the subtitle (« Les Pucelles » alone says little).
const wineTitle = (w) => w.producer || w.name || w.appellation || t("Vin sans nom");
const wineSub = (w) => [w.producer ? w.name : null, w.appellation || w.region, w.vintage || t("NM")].filter(Boolean).join(" · ");
const badge = (w) => { const m = maturity(w); return `<span class="badge m-${m}">${MATURITY[m].label}</span>`; };
const sizeLabel = (ml) => (ml >= 1000 ? `${(ml / 1000).toLocaleString(LOCALE())} L` : `${(ml / 10).toLocaleString(LOCALE())} cl`);
const slotName = (z, r, c) => `${String.fromCharCode(65 + r)}${c + 1}`;
const currency = () => S.currency || "EUR";
const money = (v) => new Intl.NumberFormat(LOCALE(), { style: "currency", currency: currency(), maximumFractionDigits: 0 }).format(v || 0);
// Converted prices keep more decimals than a price has.
const cents = (v) => (v ? Math.round(v * 100) / 100 : v);
const currencySign = () => new Intl.NumberFormat(LOCALE(), { style: "currency", currency: currency() }).formatToParts(0).find((p) => p.type === "currency").value;
// Shop prices come from a French shop: always in euros.
const moneyExact = (v) => new Intl.NumberFormat(LOCALE(), { style: "currency", currency: "EUR" }).format(v);
// A date without a time is a local day: `new Date("2027-01-01")` alone would be midnight UTC, the day before in America.
const localDay = (d) => new Date(String(d).length === 10 ? `${d}T00:00:00` : d);
const today = () => { const d = new Date(); return [d.getFullYear(), d.getMonth() + 1, d.getDate()].map((n) => String(n).padStart(2, "0")).join("-"); };
const fmtDate = (d) => localDay(d).toLocaleDateString(LOCALE(), { day: "numeric", month: "long", year: "numeric" });

// The logo moon, for empty states. Each call gets its own gradient id: a gradient
// defined in a hidden SVG (the sidebar brand on phones) does not paint elsewhere.
let moonSeq = 0;
function moonArt(size = 44) {
  const id = `moon${++moonSeq}`;
  return `<svg class="moon-art" width="${size}" height="${size}" viewBox="0 0 100 100" aria-hidden="true"><defs><linearGradient id="${id}" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#f6c77d"/><stop offset=".45" stop-color="#d9566e"/><stop offset="1" stop-color="#6e1a2b"/></linearGradient></defs><path fill="url(#${id})" fill-rule="evenodd" d="M100 50a50 50 0 1 1-100 0a50 50 0 1 1 100 0ZM71.39 39.39a32 32 0 1 1-64 0a32 32 0 1 1 64 0Z"/></svg>`;
}
function bottleArt(w, size = 46) {
  const c = w ? wc(w) : "var(--c-red)";
  return `<svg class="bottle-art" width="${size * 0.5}" height="${size}" viewBox="0 0 30 90" aria-hidden="true">
    <path d="M12 2h6v18c0 4 8 8 8 18v46a4 4 0 0 1-4 4H8a4 4 0 0 1-4-4V38c0-10 8-14 8-18z" fill="${c}" stroke="rgba(255,255,255,.18)"/>
    <rect x="11" y="1" width="8" height="9" rx="1.5" fill="#2a1d18"/>
    <rect x="6" y="48" width="18" height="22" rx="2" fill="rgba(244,236,221,.88)"/>
    <path d="M8 40c0-6 4-10 6-12" stroke="rgba(255,255,255,.35)" stroke-width="2" fill="none" stroke-linecap="round"/></svg>`;
}

function slotHTML(b, attrs = "", tag = "button") {
  const w = b && wineById(b.wine_id);
  if (!w) return `<${tag} class="slot empty" ${attrs}></${tag}>`;
  const m = maturity(w);
  const yr = w.vintage ? `'${String(w.vintage).slice(-2)}` : t("NM");
  const label = esc(`${wineTitle(w)} ${w.vintage || t("NM")} · ${MATURITY[m].label}`);
  return `<${tag} class="slot full ${COLORS[w.color]?.light ? "light" : ""} m-${m}" style="--wc:${wc(w)}" aria-label="${label}" ${attrs}><span class="yr" aria-hidden="true">${yr}</span></${tag}>`;
}

/* ---------- Bottle preview on hover (mouse and keyboard, never on touch) ---------- */
const canHover = matchMedia("(hover: hover) and (pointer: fine)");

function peekHTML(b, w) {
  const z = S.zones.find((x) => x.id === b.zone_id);
  const where = z ? `${esc(z.name)} · ${slotName(z, b.row, b.col)}` : t("À ranger");
  const m = maturity(w);
  const span = w.drink_from && w.drink_until ? `${w.drink_from} – ${w.drink_until}${w.drink_peak ? " · " + t("apogée {y}", { y: w.drink_peak }) : ""}` : "";
  return `<div class="eyebrow">${where}</div>
    <b>${esc(wineTitle(w))}</b><small>${esc(wineSub(w))}</small>
    <div class="peek-foot">${badge(w)}${span ? `<span>${span}</span>` : ""}</div>
    <div class="peek-count">${w.in_cellar} ${pl(w.in_cellar, "bouteille", "bouteilles")}</div>`;
}

function showPeek(el) {
  const b = S.bottles.find((x) => String(x.id) === el.dataset.bottle);
  const w = b && wineById(b.wine_id);
  if (!w) return;
  let p = $("#peek");
  if (!p) { p = document.createElement("div"); p.id = "peek"; p.className = "peek"; p.setAttribute("aria-hidden", "true"); document.body.append(p); }
  p.innerHTML = peekHTML(b, w);
  p.style.setProperty("--wc", wc(w));
  p.classList.add("on");
  // Above the bottle, centred on it; below when there is no room above.
  const r = el.getBoundingClientRect(), pw = p.offsetWidth, ph = p.offsetHeight;
  const x = Math.max(8, Math.min(r.left + r.width / 2 - pw / 2, innerWidth - pw - 8));
  const y = r.top - ph - 10 >= 8 ? r.top - ph - 10 : r.bottom + 10;
  p.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
}
const hidePeek = () => $("#peek")?.classList.remove("on");
addEventListener("scroll", hidePeek, { passive: true });

// A smooth path through the points that never overshoots them (monotone cubic).
function smoothPath(pts) {
  const d = pts.slice(1).map((p, i) => (p[1] - pts[i][1]) / (p[0] - pts[i][0]));
  const m = pts.map((_, i) => (i === 0 || i === pts.length - 1 || d[i - 1] * d[i] <= 0 ? 0 : (2 * d[i - 1] * d[i]) / (d[i - 1] + d[i])));
  return `M${pts[0].join(" ")}` + pts.slice(1).map(([x, y], i) => {
    const [x0, y0] = pts[i], h = (x - x0) / 3;
    return `C${x0 + h} ${y0 + m[i] * h} ${x - h} ${y - m[i + 1] * h} ${x} ${y}`;
  }).join("");
}

function gardeSVG(w) {
  const { drink_from: f, drink_peak: p, drink_until: u } = w;
  if (!f || !u) return `<p class="muted">${t("Pas de fenêtre de garde renseignée.")}</p>`;
  const start = Math.min(Number(w.vintage) || f - 2, f - 1, S.year), end = Math.max(u + 2, S.year + 1);
  const W = 340, x = (y) => 10 + ((y - start) / (end - start)) * (W - 20);
  const pk = Math.min(Math.max(p || Math.round((f + u) / 2), f), u);
  const today = S.year + (new Date().getMonth() / 12);
  const ticks = [];
  const step = end - start > 30 ? 10 : end - start > 14 ? 5 : end - start > 7 ? 2 : 1;
  for (let y = Math.ceil(start / step) * step; y <= end; y += step) ticks.push(y);
  const id = `g${w.id || 0}`, top = 26, base = 100, edge = 76;
  const curve = u >= f ? smoothPath([[x(start), base], [x(f), edge], [x(pk + 0.5), top], [x(u + 1), edge], [x(end), base]].filter((q, i, a) => !i || q[0] > a[i - 1][0])) : "";
  return `<svg viewBox="0 0 ${W} 134" role="img" aria-label="${t("Fenêtre de garde {a} à {b}", { a: f, b: u })}">
    <defs><linearGradient id="${id}" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="var(--brass)" stop-opacity=".28"/><stop offset="1" stop-color="var(--brass)" stop-opacity="0"/></linearGradient>
      <clipPath id="${id}c"><rect x="${x(f)}" y="0" width="${Math.max(x(u + 1) - x(f), 4)}" height="${base}"/></clipPath></defs>
    <path d="${curve}" fill="none" stroke="var(--muted)" stroke-opacity=".45" stroke-width="2" stroke-linecap="round"/>
    <g clip-path="url(#${id}c)"><path d="${curve}V${base}H${x(start)}Z" fill="url(#${id})"/><path d="${curve}" fill="none" stroke="var(--brass)" stroke-width="3"/></g>
    <line x1="${x(today)}" x2="${x(today)}" y1="${top}" y2="${base}" stroke="var(--ink)" stroke-width="1.5"/>
    <circle cx="${x(pk + 0.5)}" cy="${top}" r="6" fill="var(--brass)" stroke="var(--card)" stroke-width="3"/>
    <text x="${x(pk + 0.5)}" y="12" text-anchor="middle" font-size="11.5" fill="var(--ink)" font-weight="600">${t("apogée {y}", { y: pk })}</text>
    <text x="${x(today)}" y="114" text-anchor="middle" font-size="10.5" fill="var(--ink)" font-weight="600">${t("aujourd'hui")}</text>
    ${ticks.map((y) => `<text x="${x(y + 0.5)}" y="130" text-anchor="middle" font-size="10" fill="var(--muted)">${y}</text>`).join("")}
  </svg>`;
}

/* ---------- Router ---------- */
const routes = {
  "": renderHome, cave: renderCave, vins: renderList, vin: renderWine, carnet: renderJournal, reglages: renderSettings,
};
// `quiet`: redraw the same page in place (no entrance fade, which would flash the page blank).
async function route(quiet = false) {
  if (!AUTH.user) return showAuth();
  hidePeek();
  const [name, arg] = location.hash.replace(/^#\/?/, "").split("/");
  const fn = routes[name] || renderHome;
  renderUserTab();
  $$(".tabbar a").forEach((a) => a.classList.toggle("on", a.dataset.tab === (name || "home") || (name === "vin" && a.dataset.tab === "vins")));
  if (name !== "cave") ui.moving = null;
  // Same page drawn again: the filters and the racks stay where they were scrolled.
  const strips = () => $$(".chips, .rack", $("#view")), kept = route.last === location.hash ? strips().map((el) => el.scrollLeft) : [];
  route.last = location.hash;
  $("#view").classList.toggle("still", quiet);
  $("#view").innerHTML = fn(arg);
  strips().forEach((el, i) => { if (kept[i]) el.scrollLeft = kept[i]; });
  if (!quiet) { $("#view").style.animation = "none"; void $("#view").offsetHeight; $("#view").style.animation = ""; }
  bindView(name, arg);
  followPrices();
}
window.addEventListener("hashchange", () => { SHEET_ENTRY = false; closeSheet(); route(); window.scrollTo(0, 0); });

/* ---------- Peak curve of the cellar (home page) ---------- */
const isReady = (w, year) => ["ready", "peak", "soon"].includes(maturity(w, year));
const readyIn = (wines, year) => wines.filter((w) => isReady(w, year)).reduce((s, w) => s + w.in_cellar, 0);

// One point per year, from this year to the last drinking window (30 years at most).
function apexData(wines) {
  const last = Math.max(0, ...wines.map((w) => (w.drink_from && w.drink_until) || 0));
  if (last < S.year) return null;
  const end = Math.min(Math.max(last + 1, S.year + 5), S.year + 30);
  const counts = Array.from({ length: end - S.year + 1 }, (_, i) => readyIn(wines, S.year + i));
  const max = Math.max(1, ...counts);
  return { end, counts, pts: counts.map((n, i) => [(i / (end - S.year)) * 100, 96 - (n / max) * 88]) };
}
function apexHTML(wines, total, stats) {
  const d = apexData(wines), n = readyIn(wines, S.year);
  const head = `<div><div class="apex-n"><b id="apexN">${n}</b><span>/ ${total}</span></div>
    <p class="apex-when"><span id="apexWord"></span> <b id="apexY">${S.year}</b></p><p class="apex-who" id="apexWho"></p>
    <button type="button" class="link" id="apexSee">${t("Voir ces vins")}</button></div>`;
  if (!d) return `<section class="apex">${head}${stats}</section>`;
  const span = d.end - S.year, step = span > 12 ? 5 : span > 7 ? 2 : 1;
  const ticks = Array.from({ length: span + 1 }, (_, i) => S.year + i)
    .filter((y) => y === S.year || y === d.end || (y % step === 0 && y - S.year > span * 0.15 && d.end - y > span * 0.15));
  const path = smoothPath(d.pts);
  return `<section class="apex">${head}
    <div class="apex-chart"><div class="apex-plot" id="apexPlot" style="--x:0%;--y:${d.pts[0][1]}%">
      <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true"><defs><linearGradient id="apexFill" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="var(--brass)" stop-opacity=".26"/><stop offset="1" stop-color="var(--brass)" stop-opacity="0"/></linearGradient></defs>
        <path d="${path}V100H0Z" fill="url(#apexFill)"/><path class="line" d="${path}"/></svg>
      <i class="apex-cur"></i>
      <input type="range" id="apexRange" min="${S.year}" max="${d.end}" value="${S.year}" aria-label="${t("Année")}"></div>
    <div class="apex-x" aria-hidden="true">${ticks.map((y) => `<span style="--x:${((y - S.year) / span) * 100}%">${y}</span>`).join("")}</div></div>${stats}</section>`;
}
// Where a wine's bottles are: « 5 bouteilles · A2, A3, A4 +2 · Casier ».
function whereIs(w) {
  const mine = S.bottles.filter((b) => b.wine_id === w.id), loose = mine.filter((b) => !b.zone_id).length;
  const zones = S.zones.map((z) => [z, mine.filter((b) => b.zone_id === z.id)]).filter(([, bs]) => bs.length).map(([z, bs]) =>
    `<b>${bs.slice(0, 3).map((b) => slotName(z, b.row, b.col)).join(", ")}${bs.length > 3 ? ` +${bs.length - 3}` : ""}</b> · ${esc(z.name)}`);
  if (loose) zones.push(t("À ranger ({n})", { n: loose }));
  return zones.join(" · ");
}
// One line per wine: colour dot, producer, details and places, then status and deadline.
const wineLine = (w, status, when) => `<a class="wrow" href="#/vin/${w.id}"><i class="dot" style="--wc:${wc(w)}"></i>
    <span class="wmain"><b>${esc(wineTitle(w))}</b><small>${esc(wineSub(w))}</small><small class="where">${w.in_cellar} ${t("btl")} · ${whereIs(w)}</small></span>
    <span class="wside">${status}<small>${when}</small></span></a>`;

// The wines behind a year of the curve: those ready that year, then those whose window closes before it.
function openYear(year) {
  const wines = S.wines.filter((w) => w.in_cellar > 0).sort((a, b) => (a.drink_until || 9999) - (b.drink_until || 9999));
  const ready = wines.filter((w) => isReady(w, year)), before = wines.filter((w) => maturity(w, year) === "past");
  const n = readyIn(wines, year), nb = before.reduce((s, w) => s + w.in_cellar, 0);
  const list = (ws, y) => `<div class="wlist">${ws.map((w) => wineLine(w, `<span class="badge m-${maturity(w, y)}">${MATURITY[maturity(w, y)].label}</span>`, t("jusqu'à {y}", { y: w.drink_until }))).join("")}</div>`;
  openSheet(`<h2>${n} ${pl(n, "prête à boire en", "prêtes à boire en")} ${year}</h2>
    ${ready.length ? list(ready, year) : `<p class="sub">${t("Aucune bouteille prête cette année-là.")}</p>`}
    ${before.length ? `<h2 class="section">${t("À boire avant {y}", { y: year })} <small>${nb} ${pl(nb, "bouteille", "bouteilles")}</small></h2>
      <p class="sub">${t("Leur fenêtre de garde se ferme avant.")}</p>${list(before, S.year)}` : ""}`);
}
function bindApex() {
  if (!$("#apexN")) return;
  const wines = S.wines.filter((w) => w.in_cellar > 0), d = apexData(wines), plot = $("#apexPlot"), range = $("#apexRange");
  const show = (year) => {
    const n = readyIn(wines, year), word = pl(n, "prête à boire en", "prêtes à boire en");
    const peak = wines.filter((w) => maturity(w, year) === "peak").map(wineTitle);
    const who = peak.length ? t("À leur apogée : {l}", { l: peak.slice(0, 3).join(", ") + (peak.length > 3 ? ` +${peak.length - 3}` : "") }) : t("Aucun vin à son apogée cette année-là.");
    $("#apexN").textContent = n; $("#apexWord").textContent = word; $("#apexY").textContent = year; $("#apexWho").textContent = who;
    if (!range) return;
    const [x, y] = d.pts[year - S.year];
    plot.style.setProperty("--x", `${x}%`); plot.style.setProperty("--y", `${y}%`);
    range.value = year;
    range.setAttribute("aria-valuetext", `${year} : ${n} ${pl(n, "bouteille", "bouteilles")}`);
  };
  show(S.year);
  $("#apexSee").onclick = () => openYear(Number($("#apexY").textContent));
  if (!range) return;
  range.oninput = () => show(Number(range.value));
  // A click or a tap opens the year; dragging along the curve only moves it.
  let x0 = 0, y0 = S.year, moved = false;
  range.onpointerdown = (e) => { x0 = e.clientX; y0 = Number($("#apexY").textContent); moved = false; };
  range.onpointermove = (e) => { if (Math.abs(e.clientX - x0) >= 8) moved = true; };
  // The browser took the gesture to scroll the page: the year goes back to what it was.
  range.onpointercancel = () => show(y0);
  const tap = () => { if (!moved) openYear(Number(range.value)); };
  range.onclick = (e) => { if (e.pointerType !== "touch") tap(); };
  // Browsers send no click for a tap on a slider. The delay keeps the tap itself from reaching the backdrop.
  range.onpointerup = (e) => { if (e.pointerType === "touch") setTimeout(tap, 60); };
  range.onkeydown = (e) => { if (e.key === "Enter") openYear(Number(range.value)); };
  // With a mouse, the curve follows the pointer and comes back to this year when it leaves.
  plot.onpointermove = (e) => {
    if (e.pointerType !== "mouse") return;
    const r = plot.getBoundingClientRect();
    show(S.year + Math.round(Math.min(Math.max((e.clientX - r.left) / r.width, 0), 1) * (d.end - S.year)));
  };
  plot.onpointerleave = (e) => { if (e.pointerType === "mouse" && !$("#sheet").classList.contains("on")) show(S.year); };
}

/* ---------- Shop prices ---------- */
// Shop prices are in euros: they are added to the others when the rate from the euro is known.
const shopCounts = () => S.prices && S.reference === "EUR";
const priceAsk = (w) => S.prices && w.in_cellar > 0 && w.suggested_url;
const pricePending = (w) => S.prices && w.in_cellar > 0 && !w.price_checked_at;
function pricesLine(wines) {
  const found = wines.filter((w) => w.market_price).length, wait = wines.filter(pricePending).length, ask = wines.filter(priceAsk);
  return t(shopCounts() ? "Prix en magasin trouvé pour {a} vins sur {b}. Pour les autres : prix d'achat, s'il est connu."
    : "Prix en magasin trouvé pour {a} vins sur {b}. Ils sont en euros : ils ne comptent pas dans la valeur de la cave.", { a: found, b: wines.length })
    + (wait ? ` ${t("Encore {n} à chercher.", { n: wait })}` : "")
    + (ask.length ? ` <button type="button" class="link" data-review>${pl(ask.length, "{n} vin à confirmer", "{n} vins à confirmer")}</button>` : "");
}
// While the server is still looking, the page fills in by itself, unless something is open or being typed.
function followPrices() {
  clearTimeout(followPrices.t);
  if (!S.wines.some(pricePending)) return;
  followPrices.t = setTimeout(async () => {
    const busy = () => document.hidden || $("#sheet").classList.contains("on") || ui.moving || /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName);
    if (busy()) return followPrices();
    try { await reload(); } catch { return; }
    if (busy()) followPrices(); else route(true);
  }, 8000);
}

/* ---------- Home ---------- */
function renderHome() {
  const inCellar = S.wines.filter((w) => w.in_cellar > 0);
  const total = inCellar.reduce((s, w) => s + w.in_cellar, 0);
  const value = inCellar.reduce((s, w) => s + ((shopCounts() && w.market_price * S.rate) || w.price || 0) * w.in_cellar, 0);
  const prio = inCellar.filter((w) => ["past", "soon", "peak"].includes(maturity(w))).sort((a, b) => PRIORITY[maturity(a)] - PRIORITY[maturity(b)] || (a.drink_until || 9999) - (b.drink_until || 9999));
  const next = inCellar.filter((w) => maturity(w) === "wait").sort((a, b) => a.drink_from - b.drink_from).slice(0, 6);
  const h = new Date().getHours();
  const hello = t(h < 6 ? "Bonne nuit" : h < 18 ? "Bonjour" : "Bonsoir");

  const byColor = Object.keys(COLORS).map((c) => [c, inCellar.filter((w) => w.color === c).reduce((s, w) => s + w.in_cellar, 0)]).filter(([, n]) => n);
  const byRegion = {};
  inCellar.forEach((w) => { const k = w.region || w.appellation || t("Autre"); byRegion[k] = (byRegion[k] || 0) + w.in_cellar; });
  const regions = Object.entries(byRegion).sort((a, b) => b[1] - a[1]).slice(0, 6);
  const maxR = Math.max(1, ...regions.map((r) => r[1]));

  const card = (w) => wineLine(w, badge(w), t("jusqu'à {y}", { y: w.drink_until ?? "?" }));

  return `
  <div class="top home-top"><div><div class="eyebrow">${hello}</div><h1 class="title">${t("Ma cave")}</h1></div>
    <a class="icon-btn home-settings${AUTH.user?.username ? " has-avatar" : ""}" href="#/reglages" aria-label="${t("Réglages")}">${AUTH.user?.username ? avatarHTML(AUTH.user) : `<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/></svg>`}</a></div>

  ${total === 0 ? "" : apexHTML(inCellar, total, `<div class="stats">
    <div class="stat"><b>${total}</b><span>${pl(total, "bouteille", "bouteilles")}</span></div>
    <div class="stat"><b>${inCellar.length}</b><span>${pl(inCellar.length, "référence", "références")}</span></div>
    <div class="stat"><b>${money(value)}</b><span>${t(inCellar.some((w) => shopCounts() && w.market_price) ? "valeur estimée" : "prix d'achat")}</span></div>
  </div>`)}
  ${S.prices && total ? `<p class="sub hint">${pricesLine(inCellar)}</p>` : ""}

  ${total === 0 ? `<div class="empty mt">${bottleArt(null, 64)}<b>${t("Ta cave est vide")}</b>${t(S.ai ? "Scanne l'étiquette de ta première bouteille" : "Ajoute ta première bouteille")} ${t("avec le bouton")} <b style="display:inline;font:inherit;color:var(--brass)">+</b>.
    <div class="actions" style="max-width:360px;margin:16px auto 0">${S.ai ? `<button class="btn primary" id="emptyScan">${t("Scanner une étiquette")}</button>` : ""}<button class="btn${S.ai ? "" : " primary"}" id="emptyManual">${t("Saisir à la main")}</button></div></div>` : `
  <div class="home-grid"><div class="home-main">
  ${S.ai ? `<section class="tonight">
    <h2>${t("Qu'est-ce qu'on mange ?")}</h2>
    <div class="sub">${t("L'IA choisit dans <i>ta</i> cave, de préférence ce qui est à son apogée.")}</div>
    <form id="pairForm"><input type="text" id="dish" placeholder="${t("Magret, raclette, sushis…")}" autocomplete="off" value="${esc(ui.pairing?.dish || "")}">
      <button class="btn ai" id="pairBtn" type="submit">${t("Accorder")}</button></form>
    <div id="pairOut">${pairingHTML()}</div>
  </section>` : ""}

  ${stockShort().length ? `<h2 class="section">${t("À racheter")}</h2><div class="wlist">${stockShort().map((r) => {
    const w = r.wine_id ? wineById(r.wine_id) : null;
    const dot = w ? wc(w) : r.color && COLORS[r.color] ? COLORS[r.color].css : "var(--line)";
    const inner = `<i class="dot" style="--wc:${dot}"></i><span class="wmain"><b>${esc(stockLabel(r))}</b><small>${t("garder au moins {n}", { n: r.min_qty })}</small></span>
      <span class="wside"><b class="stock-count">${t("{a} sur {b}", { a: r.have, b: r.min_qty })}</b><small>${t("en cave")}</small></span>`;
    return w ? `<a class="wrow" href="#/vin/${w.id}">${inner}</a>` : `<div class="wrow">${inner}</div>`;
  }).join("")}</div>` : ""}

  <h2 class="section">${t("À boire en priorité")} <small>${prio.length ? prio.length + " " + pl(prio.length, "vin", "vins") : ""}</small></h2>
  ${prio.length ? `<div class="wlist">${prio.map(card).join("")}</div>` : `<div class="empty">${t("Rien d'urgent : aucune bouteille à son apogée ou en fin de garde.")}</div>`}

  ${next.length ? `<h2 class="section">${t("Bientôt prêtes")}</h2><div class="wlist">${next.map((w) => wineLine(w,
      `<span class="badge m-wait">${t("dès {y}", { y: w.drink_from })}</span>`, pl(w.drink_from - S.year, "encore {n} an", "encore {n} ans"))).join("")}</div>` : ""}

  </div><aside class="home-side">
  <h2 class="section">${t("Répartition")}</h2>
  <div class="card">
    <div class="split-bar">${byColor.map(([c, n]) => `<i style="--wc:${COLORS[c].css};width:${(n / total) * 100}%"></i>`).join("")}</div>
    <div class="legend">${byColor.map(([c, n]) => `<span><i class="dot" style="--wc:${COLORS[c].css}"></i>${COLORS[c].label} ${n}</span>`).join("")}</div>
    <div class="bars">${regions.map(([r, n]) => `<div class="row"><span>${esc(r)}</span><div class="track"><i style="width:${(n / maxR) * 100}%"></i></div><b>${n}</b></div>`).join("")}</div>
  </div></aside></div>`}`;
}

function pairingHTML() {
  const p = ui.pairing;
  if (!p || !p.result) return "";
  const picks = p.result.picks.map((x) => { const w = wineById(x.wine_id); return w ? `<a class="pick" href="#/vin/${w.id}"><i class="dot" style="--wc:${wc(w)}"></i><div><b>${esc(wineTitle(w))} ${w.vintage || ""}</b><p>${esc(x.why)}</p></div></a>` : ""; }).join("");
  return `<div class="picks">${picks || `<p class="sub">${t("Aucun vin de la cave ne convient vraiment.")}</p>`}</div>${p.result.tip ? `<div class="tip">${esc(p.result.tip)}</div>` : ""}`;
}

/* ---------- Cellar (map) ---------- */
// The filters of the plan and of the wine list. « Prêtes » counts the same wines as the peak curve.
function filterMatch(w, f) {
  if (f === "all") return true;
  if (f === "ready") return isReady(w, S.year);
  if (f === "soon") return ["soon", "past"].includes(maturity(w));
  if (f === "wait") return maturity(w) === "wait";
  return w.color === f;
}
function renderCave() {
  const placed = S.bottles.filter((b) => b.zone_id);
  const loose = S.bottles.filter((b) => !b.zone_id);
  const presentColors = [...new Set(S.bottles.map((b) => wineById(b.wine_id)?.color))].filter(Boolean);
  const chips = [["all", t("Toutes")], ["ready", t("Prêtes")], ["soon", t("À boire vite")], ["wait", t("À attendre")], ...presentColors.map((c) => [c, COLORS[c].label])];
  const mv = ui.moving && S.bottles.find((b) => b.id === ui.moving);
  return `
  <div class="top"><div><h1 class="title">${t("La cave")}</h1><div class="count-line">${S.bottles.length} ${pl(S.bottles.length, "bouteille", "bouteilles")} · ${S.zones.reduce((s, z) => s + z.rows * z.cols, 0)} ${t("places")}</div></div>
    <button class="icon-btn" id="caveSetup" aria-label="${t("Configurer la cave")}"><svg viewBox="0 0 24 24"><path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M20 18h0"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="18" cy="18" r="2"/></svg></button></div>
  ${mv ? `<div class="banner"><span>${t("Touche la nouvelle place de « {w} »", { w: esc(wineTitle(wineById(mv.wine_id))) })}</span><button id="cancelMove">${t("Annuler")}</button></div>` : ""}
  <div class="chips">${chips.map(([k, l]) => `<button class="chip ${ui.caveFilter === k ? "on" : ""}" data-filter="${k}">${COLORS[k] ? `<i class="dot" style="--wc:${COLORS[k].css}"></i>` : ""}${l}</button>`).join("")}</div>
  ${loose.length ? `<div class="tray"><div class="tray-head"><b>${t("À ranger ({n})", { n: loose.length })}</b><button class="btn small" id="autoPlace">${t("Ranger automatiquement")}</button></div>
    <div class="tray-list">${loose.map((b) => slotHTML(b, `data-bottle="${b.id}"`).replace('class="slot', `class="slot ${ui.moving === b.id ? "sel" : ""}`)).join("")}</div>
    <p class="sub" style="margin:10px 0 0">${t("Touche une bouteille puis sa place.")}</p></div>` : ""}
  <div class="zones">${S.zones.map((z) => zoneHTML(z, placed)).join("")}</div>
  <div class="legend-m">${["wait", "ready", "peak", "soon", "past"].map((m) => `<span class="m-${m}"><i></i>${MATURITY[m].short}</span>`).join("")}</div>
  ${placed.length > 1 ? `<div class="actions"><button class="btn ghost wide" id="tidy">${t("Remettre la cave en ordre")}</button></div>` : ""}`;
}
// `cell(r, c, b)`: draws a slot in place of the default one (the slot picker).
function zoneHTML(z, placed, cell) {
  const at = {};
  // Only bottles inside the zone: in the setup preview, a smaller draft leaves some outside.
  placed.filter((b) => b.zone_id === z.id && b.row < z.rows && b.col < z.cols).forEach((b) => (at[`${b.row}-${b.col}`] = b));
  const n = Object.keys(at).length;
  let cells = `<span class="lbl row"></span>` + Array.from({ length: z.cols }, (_, c) => `<span class="lbl">${c + 1}</span>`).join("");
  for (let r = 0; r < z.rows; r++) {
    cells += `<span class="lbl row">${String.fromCharCode(65 + r)}</span>`;
    for (let c = 0; c < z.cols; c++) {
      const b = at[`${r}-${c}`];
      const w = b && wineById(b.wine_id);
      const cls = [w && !filterMatch(w, ui.caveFilter) ? "dim" : "", b && ui.moving === b.id ? "sel" : "", ui.moving && !b ? "target" : ""].join(" ");
      cells += cell ? cell(r, c, b) : b ? slotHTML(b, `data-bottle="${b.id}" data-zone="${z.id}" data-r="${r}" data-c="${c}"`).replace('class="slot', `class="slot ${cls}`)
        : `<button class="slot empty ${cls}" data-zone="${z.id}" data-r="${r}" data-c="${c}" aria-label="${t("Place {s} vide", { s: slotName(z, r, c) })}"></button>`;
    }
    if (z.kind === "shelves") cells += `<span></span><span class="shelf-line"></span>`;
  }
  const gap = z.cols > 10 ? 4 : z.cols > 7 ? 6 : 9;
  return `<section class="zone" data-zone-id="${z.id}"><div class="zone-head"><h2>${esc(z.name)}</h2><span>${n}/${z.rows * z.cols}</span></div>
    <div class="rack ${z.kind === "shelves" ? "shelves" : ""}" style="--cols:${z.cols};--gap:${gap}px${z.cols > 8 ? ";--min:40px" : ""}">${cells}</div></section>`;
}

/* ---------- List ---------- */
function renderList() {
  // Every word must match, in any order, accents aside. A search also looks through the finished wines, listed last.
  const words = plain(ui.listQuery).split(/[\s'’-]+/).filter(Boolean);
  let ws = S.wines.filter((w) => ui.showGone || words.length || w.in_cellar > 0);
  if (words.length) ws = ws.filter((w) => {
    const hay = plain([w.name, w.producer, w.appellation, w.region, w.grapes, w.vintage, w.country].join(" "));
    return words.every((x) => hay.includes(x));
  });
  ws = ws.filter((w) => filterMatch(w, ui.listFilter));
  const sorts = {
    garde: (a, b) => PRIORITY[maturity(a)] - PRIORITY[maturity(b)] || (a.drink_until || 9e3) - (b.drink_until || 9e3),
    vintage: (a, b) => (a.vintage || 9e3) - (b.vintage || 9e3),
    recent: (a, b) => b.created_at.localeCompare(a.created_at),
    name: (a, b) => wineTitle(a).localeCompare(wineTitle(b), LANG),
    rating: (a, b) => (b.avg_rating || 0) - (a.avg_rating || 0),
  };
  const goneLast = (a, b) => (words.length && !ui.showGone ? !a.in_cellar - !b.in_cellar : 0);
  ws.sort((a, b) => goneLast(a, b) || sorts[ui.listSort](a, b));
  const chips = [["all", t("Tous")], ["ready", t("Prêts")], ["soon", t("À boire vite")], ["wait", t("À attendre")], ...Object.entries(COLORS).map(([k, v]) => [k, v.label])];
  return `
  <div class="top"><div><h1 class="title">${t("Les vins")}</h1><div class="count-line">${S.wines.filter((w) => w.in_cellar > 0).length} ${t("références")}</div></div>
    <div style="display:flex;gap:8px;flex-wrap:wrap;justify-content:flex-end">${S.ai ? `<button class="btn small primary" id="scanAdd"><svg viewBox="0 0 24 24"><path d="M4 8h3l2-3h6l2 3h3v11H4z"/><circle cx="12" cy="13" r="3.5"/></svg>${t(isDesktop() ? "Importer une photo" : "Scanner")}</button>` : ""}
    <button class="btn small${S.ai ? " compact" : ""}" id="manualAdd" title="${t("Saisir à la main")}"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 20h4L19 9l-4-4L4 16z"/></svg><span class="lbl">${t("Saisir à la main")}</span></button></div></div>
  <div class="search"><svg viewBox="0 0 24 24"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>
    <input type="search" id="q" aria-label="${t("Rechercher un vin")}" placeholder="${t("Domaine, appellation, cépage, millésime…")}" value="${esc(ui.listQuery)}"></div>
  <div class="chips">${chips.map(([k, l]) => `<button class="chip ${ui.listFilter === k ? "on" : ""}" data-lf="${k}">${COLORS[k] ? `<i class="dot" style="--wc:${COLORS[k].css}"></i>` : ""}${l}</button>`).join("")}</div>
  <div class="sortline"><label class="toggle" style="gap:8px"><input type="checkbox" id="gone" ${ui.showGone ? "checked" : ""}> ${t("Inclure les vins terminés")}</label>
    <select id="sort" aria-label="${t("Trier")}">${[["garde", "Par urgence"], ["vintage", "Par millésime"], ["recent", "Ajout récent"], ["name", "Par nom"], ["rating", "Par note"]].map(([k, l]) => `<option value="${k}" ${ui.listSort === k ? "selected" : ""}>${t(l)}</option>`).join("")}</select></div>
  <div class="list" id="list">${ws.length ? ws.map(rowWine).join("") : (S.wines.length ? `<div class="empty">${t("Aucun vin ne correspond.")}</div>` : `<div class="empty">${moonArt()}${t("Aucun vin pour l'instant.")}</div>`)}</div>`;
}
function rowWine(w) {
  return `<a class="row-wine ${w.in_cellar ? "" : "gone"}" href="#/vin/${w.id}">
    <div class="thumb">${w.photo ? `<img src="/photos/${w.photo}" alt="" loading="lazy">` : bottleArt(w, 44)}</div>
    <div class="main"><b>${esc(wineTitle(w))}</b><small>${esc(wineSub(w))}</small>
      <small>${w.grapes ? esc(w.grapes) : COLORS[w.color]?.label || ""}${w.avg_rating ? ` · ${STAR}${w.avg_rating}/20` : ""}</small>${w.in_cellar ? `<small class="where">${whereIs(w)}</small>` : ""}</div>
    <div class="side"><div class="count">${w.in_cellar}<small> ${t("btl")}</small></div>${badge(w)}</div></a>`;
}

/* ---------- Wine page ---------- */
function marketFact(w) {
  const out = (v) => `<div><span>${t("Prix en magasin")}</span>${v}</div>`;
  if (w.market_price) return out(`<b>${moneyExact(w.market_price)}</b> <a class="link" href="${esc(w.market_url)}" target="_blank" rel="noopener noreferrer">${t("Voir la page")}</a>
    <span>${t(w.market_in_stock ? "relevé le {d}" : "épuisé, dernier prix relevé le {d}", { d: fmtDate(w.market_date) })}</span>`);
  if (!w.in_cellar || priceAsk(w)) return "";
  return out(`<b>${t(w.price_checked_at ? "Pas trouvé" : "Recherche en cours…")}</b>`);
}
// The doubtful wines one after the other, with what was answered so far.
function openPriceReview() {
  const list = S.wines.filter(priceAsk), said = [];
  const marks = () => `<div class="rv-marks" aria-hidden="true">${list.map((_, i) => `<i class="${said[i] === undefined ? (i === said.length ? "now" : "") : said[i] ? "yes" : "no"}">${said[i] === undefined ? "" : said[i] ? "✓" : "✕"}</i>`).join("")}</div>`;
  const art = (w) => `<span class="rv-art">${w.photo ? `<img src="/photos/${w.photo}" alt="">` : bottleArt(w, 44)}</span>`;
  const draw = (html) => { $("#sheetBody").innerHTML = `<div class="rv">${html}</div>`; };
  const next = () => {
    const w = list[said.length];
    if (!w) return end();
    draw(`<div class="eyebrow">${t("{a} sur {b}", { a: said.length + 1, b: list.length })}</div><h2>${t("C'est le même vin ?")}</h2>${marks()}
      <div class="rv-card"><div class="rv-side">${art(w)}<div><small>${t("Dans ta cave")}</small><b>${esc(wineTitle(w))} ${w.vintage || ""}</b><span>${esc([w.appellation, w.region].filter(Boolean).join(" · "))}</span></div></div>
        <div class="rv-side market"><div><small>${t("En magasin")}</small><b>${esc(w.suggested_name || t("Vin sans nom"))}</b><span>${moneyExact(w.suggested_price)} · <a class="link" href="${esc(w.suggested_url)}" target="_blank" rel="noopener noreferrer">${t("Voir la page")}</a></span></div></div>
        <div class="rv-stamp" role="status"></div></div>
      <div class="actions"><button type="button" class="btn" data-say="">${t("Non")}</button><button type="button" class="btn primary" data-say="1">${t("Oui, c'est lui")}</button></div>`);
    const root = $(".rv"), buttons = $$("[data-say]", root);
    buttons.forEach((b) => b.onclick = async () => {
      const yes = !!b.dataset.say;
      buttons.forEach((x) => (x.disabled = true));
      try { await api(`/api/wines/${w.id}/suggestion`, "PUT", { url: w.suggested_url, ok: yes }); }
      catch (e) { buttons.forEach((x) => (x.disabled = false)); return toast(e.message, true); }
      said.push(yes);
      $(".rv-marks", root).outerHTML = marks();
      $(".rv-stamp", root).textContent = t(yes ? "Oui" : "Non");
      $(".rv-card", root).classList.add(yes ? "yes" : "no");
      setTimeout(() => root.isConnected && next(), 650);
    });
  };
  const end = () => {
    draw(`<h2>${t("C'est tout vu")}</h2>${marks()}<div class="rv-end">${list.map((w, i) => `<div><span><b>${esc(wineTitle(w))} ${w.vintage || ""}</b><small>${esc(w.suggested_name || "")}</small></span><em class="${said[i] ? "yes" : "no"}">${said[i] ? moneyExact(w.suggested_price) : t("Non")}</em></div>`).join("")}</div>
      ${said.includes(false) ? `<p class="sub">${t("Pour les « non », Kve cherche une autre page.")}</p>` : ""}
      <div class="actions"><button type="button" class="btn primary" id="rvEnd">${t("Fermer")}</button></div>`);
    $("#rvEnd").onclick = () => closeSheet();
  };
  openSheet("", next);
  $("#sheet").setAttribute("aria-label", t("C'est le même vin ?"));
  SHEET_ONCLOSE = async () => { if (!said.length) return; try { await reload(); } catch { return; } route(true); };
}
function suggestionHTML(w) {
  return `<section class="card mt"><div class="fieldset-title" style="margin:0 0 6px">${t("C'est celui-ci ?")}</div>
    <p style="margin:0"><b>${esc(w.suggested_name || t("Vin sans nom"))}</b> · ${moneyExact(w.suggested_price)}</p>
    <p class="sub" style="margin:4px 0 0">${t("Kve n'est pas sûr que ce soit ton vin.")} <a class="link" href="${esc(w.suggested_url)}" target="_blank" rel="noopener noreferrer">${t("Voir la page")}</a></p>
    <div class="actions"><button class="btn primary" data-suggest="1">${t("Oui, c'est lui")}</button><button class="btn" data-suggest="">${t("Non")}</button></div></section>`;
}
function renderWine(id) {
  const w = wineById(Number(id));
  if (!w) return `<a class="back" href="#/vins">‹ ${t("Les vins")}</a><div class="empty">${t("Ce vin n'existe plus.")}</div>`;
  const bottles = S.bottles.filter((b) => b.wine_id === w.id);
  const tastings = S.tastings.filter((t) => t.wine_id === w.id);
  const zone = (id) => S.zones.find((z) => z.id === id);
  // Tap a fact to copy it (a long press to select text is clumsy on a phone).
  const fact = (label, v, wide, copy) => (v || v === 0 ? `<div class="${wide ? "wide" : ""}"><span>${t(label)}</span>${copy
    ? `<button type="button" class="copyable" data-copy="${esc(v)}" title="${t("Copier")}">${esc(v)}</button>` : `<b>${esc(v)}</b>`}</div>` : "");
  const m = maturity(w), twins = twinsOf(w).length;
  const verdict = {
    wait: pl(w.drink_from - S.year, "Encore {n} an de patience.", "Encore {n} ans de patience."),
    ready: t("Prêt à boire, sans urgence."), peak: t("À son apogée : c'est le moment."),
    soon: t("À boire avant fin {y}.", { y: w.drink_until }), past: t("Fenêtre dépassée : à ouvrir sans tarder."), unknown: "",
  }[m];
  return `
  <a class="back" href="#/vins"><svg viewBox="0 0 24 24"><path d="m15 18-6-6 6-6"/></svg>${t("Les vins")}</a>
  <div class="wine-layout">
  <div class="hero">
    <div class="art" style="--wc:${wc(w)}">${w.photo ? `<img src="/photos/${w.photo}" alt="${t("Étiquette")}">` : bottleArt(w, 110)}</div>
    <div><div class="eyebrow"><i class="dot" style="--wc:${wc(w)}"></i>${COLORS[w.color]?.label} · ${w.vintage || t("Non millésimé")}</div>
      <h1><button type="button" class="copyable" data-copy="${esc([wineTitle(w), w.vintage].filter(Boolean).join(" "))}" title="${t("Copier")}">${esc(wineTitle(w))}</button></h1><div class="prod">${esc([w.producer ? w.name : null, w.appellation].filter(Boolean).join(" — "))}</div>
      <div class="badges">${badge(w)}${w.avg_rating ? `<span class="score">${STAR}${w.avg_rating}/20</span>` : ""}</div>
      <button type="button" class="link wine-share" id="shareWine">${t(navigator.share ? "Partager la fiche" : "Copier la fiche")}</button></div>
  </div>

  <div class="wine-where">
  ${twins ? `<div class="ai-note mt">${pl(twins, "Une autre fiche décrit le même vin.", "{n} autres fiches décrivent le même vin.")}
    <br><button type="button" class="link" id="mergeWine">${t("Fusionner les fiches")}</button></div>` : ""}
  <h2 class="section">${t("Dans la cave")} <small>${bottles.length} ${pl(bottles.length, "bouteille", "bouteilles")}</small></h2>
  ${bottles.length ? `<button class="btn wine open-one" id="drinkBtn"><svg viewBox="0 0 24 24"><path d="M8 3h8l-1 7a3 3 0 0 1-6 0zM12 13v8M8 21h8"/></svg>${t("Ouvrir une bouteille")}</button>` : ""}
  ${bottles.length ? `<div class="locs">${bottles.map((b) => `<button class="loc" data-bottle="${b.id}">${slotHTML(b, "", "span")}${b.zone_id ? `${esc(zone(b.zone_id)?.name)} · <b>${slotName(null, b.row, b.col)}</b>` : t("À ranger")}</button>`).join("")}</div>` : `<p class="sub">${t("Plus aucune bouteille en cave.")}</p>`}
  <div class="actions">
    <button class="btn" id="addBottles"><svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg>${t("Bouteilles")}</button>
    <button class="btn" id="editWine"><svg viewBox="0 0 24 24"><path d="M4 20h4L19 9l-4-4L4 16z"/></svg>${t("Modifier")}</button>
  </div>
  ${(() => { const r = (S.stock || []).find((x) => x.wine_id === w.id);
    return `<p class="stock-line">${r ? `${t("Stock minimum : {n}", { n: r.min_qty })}${r.have < r.min_qty ? ` · <b>${t("à racheter")}</b>` : ""}` : ""}<button type="button" class="link" id="stockWine">${t(r ? "Modifier" : "Garder un stock minimum")}</button></p>`; })()}
  </div>

  <div class="wine-about">
  <section class="garde card mt"><div class="fieldset-title" style="margin:0 0 6px">${t("Fenêtre de garde")} <small class="muted" style="font:500 12px var(--sans)">${t(["ai", "claude"].includes(w.garde_source) ? "estimée par l'IA" : w.garde_source === "manual" ? "saisie" : "règle générale")}</small></div>
    ${gardeSVG(w)}<div class="garde-note">${verdict} ${w.drink_from ? t("Boire de <b>{a}</b> à <b>{b}</b>.", { a: w.drink_from, b: w.drink_until }) : ""}</div></section>

  ${priceAsk(w) ? suggestionHTML(w) : ""}
  <div class="facts">
    ${fact("Domaine", w.producer, false, true)}${fact("Appellation", w.appellation, false, true)}${fact("Région", [w.region, w.country].filter(Boolean).join(", "), false, true)}
    ${fact("Cépages", w.grapes, false, true)}${fact("Format", sizeLabel(w.size_ml || 750))}
    ${fact(S.prices ? "Prix d'achat" : "Prix", w.price ? money(w.price) : null)}${S.prices ? marketFact(w) : ""}${fact("Acheté", [w.purchased_from, w.purchased_at && fmtDate(w.purchased_at)].filter(Boolean).join(" · "))}
    ${fact("Notes", w.notes, true)}
  </div>
  </div>

  <div class="wine-past">
  <h2 class="section">${t("Dégustations")} <small>${tastings.length || ""}</small></h2>
  ${tastings.length ? `<div class="list">${tastings.map((t) => tastingHTML(t, false)).join("")}</div>` : `<p class="sub">${t("Pas encore goûté. Tes notes apparaîtront ici à chaque bouteille ouverte.")}</p>`}
  <div class="actions"><button class="btn ghost danger wide" id="delWine">${t("Supprimer ce vin")}</button></div></div></div>`;
}
const editTastingButton = (id) => `<button type="button" class="link edit-tasting" data-tasting="${id}">${t("Modifier")}</button>`;
function tastingHTML(t, withWine = true) {
  const w = wineById(t.wine_id);
  const tag = withWine ? "a" : "div";
  return `<${tag} class="tasting"${withWine ? ` href="#/vin/${t.wine_id}"` : ""}>
    <div class="th"><b>${withWine && w ? esc(wineTitle(w)) + (w.vintage ? " " + w.vintage : "") : fmtDate(t.date)}</b>${t.rating != null ? `<span class="score">${esc(t.rating)}/20</span>` : ""}</div>
    ${t.notes ? `<p>${esc(t.notes)}</p>` : ""}
    <div class="meta">${[withWine ? fmtDate(t.date) : null, t.food, t.occasion].filter(Boolean).map(esc).join(" · ")}</div>${withWine ? "" : editTastingButton(t.id)}</${tag}>`;
}

/* ---------- Journal ---------- */
function renderJournal() {
  const ts = S.tastings;
  const rated = ts.filter((t) => t.rating != null);
  const avg = rated.length ? (rated.reduce((s, t) => s + t.rating, 0) / rated.length).toFixed(1) : "–";
  const best = [...rated].sort((a, b) => b.rating - a.rating)[0];
  let last = "", out = "";
  for (const t of ts) {
    const mth = localDay(t.date).toLocaleDateString(LOCALE(), { month: "long", year: "numeric" });
    if (mth !== last) { out += `<div class="month">${mth}</div>`; last = mth; }
    out += tastingHTML(t);
  }
  return `<h1 class="title">${t("Le carnet")}</h1>
  <div class="stats">
    <div class="stat"><b>${ts.length}</b><span>${pl(ts.length, "bouteille", "bouteilles")} ${pl(ts.length, "ouverte", "ouvertes")}</span></div>
    <div class="stat accent"><b>${avg}</b><span>${t("note moyenne")}</span></div>
    <div class="stat"><b>${best ? esc(wineTitle(wineById(best.wine_id) || {})) : "–"}</b><span>${t("coup de cœur")}</span></div></div>
  ${renderTaste()}
  ${renderShopping()}
  ${ts.length ? `<h2 class="section">${t("Dégustations")}</h2><div class="journal">${out}</div>` : `<div class="empty mt">${moonArt()}<b>${t("Rien encore")}</b>${t("Quand tu ouvres une bouteille, note-la ici : date, note, plat, impressions.")}</div>`}`;
}

/* ---------- Taste profile (« Ce que tu aimes ») ---------- */
// Computed by the server from the journal, or from the cellar while fewer than 3 bottles are rated.
function renderTaste() {
  const p = S.taste;
  if (!p) return "";
  const pr = p.prefs || {};
  const said = pr.likes?.length || pr.avoids?.length || pr.colors?.length || pr.budget != null || pr.style;
  const empty = p.source === "empty" && !said;
  const head = `<h2 class="section">${t("Ce que tu aimes")} <button class="btn small ghost" id="tasteEdit">${t(empty ? "Trois questions" : "Ajuster")}</button></h2>`;
  // A single line, not a second empty card under the journal's own.
  if (empty) return `${head}<p class="taste-note">${t("Pas encore de profil. Note tes prochaines bouteilles, ou réponds à trois questions pour commencer.")}</p>`;
  const list = (xs) => xs.map(esc).join(", ");
  const colors = (pr.colors?.length ? pr.colors : p.colors).filter((c) => COLORS[c]);
  const avoid = [...new Set([...(pr.avoids || []), ...p.avoid])];
  const budget = pr.budget != null ? t("jusqu'à {m} la bouteille", { m: money(pr.budget) })
    : p.price ? t("{a} en général, jusqu'à {b}", { a: money(p.price.median), b: money(p.price.high) }) : "";
  const rows = [
    [t("Régions"), list(p.regions)],
    [t("Appellations"), list(p.appellations)],
    [t("Cépages"), list(p.grapes)],
    [t(p.regions.length || p.appellations.length || p.grapes.length ? "Tu aimes aussi" : "Tu aimes"), list(pr.likes || [])],
    [t("Couleurs"), colors.map((c) => `<span class="tc"><i class="dot" style="--wc:${COLORS[c].css}"></i>${COLORS[c].label}</span>`).join("")],
    [t("Tu évites"), list(avoid)],
    [t("Budget"), budget],
    [t("Envie"), pr.style ? t(pr.style === "adventurous" ? "plutôt aventureux" : "plutôt classique") : ""],
    [t("Coups de cœur"), p.favorites.map((f) => `<button class="fav" data-wine="${f.wine_id}">${esc(wineTitle(wineById(f.wine_id) || { producer: f.label }))}<small>${f.rating}/20</small></button>`).join("")],
  ].filter(([, v]) => v);
  const note = p.source === "journal" ? t("D'après tes {n} dégustations notées.", { n: p.rated })
    : p.source === "cellar" ? t("D'après ta cave. Note tes prochaines bouteilles pour l'affiner.")
    : t("D'après tes réponses. Note tes prochaines bouteilles pour l'affiner.");
  return `${head}<dl class="taste">${rows.map(([k, v]) => `<div><dt>${k}</dt><dd>${v}</dd></div>`).join("")}</dl><p class="taste-note">${note}</p>`;
}

/* ---------- Minimum stock (« À racheter ») ---------- */
function stockLabel(r) {
  const w = r.wine_id ? wineById(r.wine_id) : null;
  const base = w ? [wineTitle(w), w.vintage].filter(Boolean).join(" ")
    : [r.appellation, r.region, r.color && COLORS[r.color] ? COLORS[r.color].label.toLowerCase() : null].filter(Boolean).join(", ");
  const label = r.ready_only ? t("{w}, prêts à boire", { w: base }) : base;
  return label.charAt(0).toUpperCase() + label.slice(1);
}
const stockShort = () => (S.stock || []).filter((r) => r.have < r.min_qty);

// Wine rule (from the wine page) or style rule (from Settings), new or existing.
function openStockRule(rule) {
  const r = { min_qty: 2, ready_only: false, ...rule };
  const forWine = !!r.wine_id;
  let qty = r.min_qty, color = r.color || "";
  openSheet(`<div class="eyebrow">${t("Stock minimum")}</div><h2>${forWine ? esc(stockLabel({ ...r, ready_only: false })) : t(r.id ? "Modifier la règle" : "Nouvelle règle")}</h2>
    <div class="sub">${t("Kve te prévient sur l'accueil quand la cave passe en dessous.")}</div>
    <form class="form mt" id="stockForm">
      ${forWine ? "" : `<div class="fieldset-title">${t("Couleur")}</div>
      <div class="seg">${Object.entries(COLORS).map(([k, v]) => `<button type="button" data-c="${k}" aria-pressed="${color === k}" class="${color === k ? "on" : ""}"><i class="dot" style="--wc:${v.css}"></i>${v.label}</button>`).join("")}</div>
      <div class="grid2"><label class="f">${t("Appellation")}<input type="text" name="appellation" value="${esc(r.appellation || "")}" placeholder="${t("Chablis")}"></label>
        <label class="f">${t("Région")}<input type="text" name="region" value="${esc(r.region || "")}" placeholder="${t("Bourgogne")}"></label></div>
      <label class="toggle">${t("Seulement les bouteilles prêtes à boire")}<input type="checkbox" name="ready" ${r.ready_only ? "checked" : ""}></label>`}
      <div class="toggle">${t("Garder au moins")}<div class="stepper"><button type="button" data-s="-1" aria-label="${t("Moins")}">−</button><output id="minq">${qty}</output><button type="button" data-s="1" aria-label="${t("Plus")}">+</button></div></div>
      <button class="btn primary" type="submit">${t("Enregistrer")}</button>
      ${r.id ? `<button class="btn ghost danger" type="button" id="stockDel">${t("Supprimer la règle")}</button>` : ""}</form>`, (el) => {
    const f = $("#stockForm", el);
    $$("[data-s]", f).forEach((b) => b.onclick = () => { qty = Math.max(1, Math.min(99, qty + Number(b.dataset.s))); $("#minq", f).textContent = qty; });
    $$("[data-c]", f).forEach((b) => b.onclick = () => {
      color = color === b.dataset.c ? "" : b.dataset.c;
      $$("[data-c]", f).forEach((x) => { x.classList.toggle("on", x.dataset.c === color); x.setAttribute("aria-pressed", x.dataset.c === color); });
    });
    const done = async (msg) => { await reload(); closeSheet(); route(); toast(t(msg)); };
    f.onsubmit = (e) => {
      e.preventDefault();
      const body = forWine ? { wine_id: r.wine_id, min_qty: qty }
        : { appellation: f.appellation.value, region: f.region.value, color: color || null, ready_only: f.ready.checked, min_qty: qty };
      if (!forWine && !body.appellation.trim() && !body.region.trim() && !body.color) return toast(t("Choisis au moins une couleur, une appellation ou une région"), true);
      send($("[type=submit]", f), async () => { await api(r.id ? `/api/stock/${r.id}` : "/api/stock", r.id ? "PUT" : "POST", body); await done("Règle enregistrée"); });
    };
    $("#stockDel", f)?.addEventListener("click", (e) => send(e.currentTarget, async () => { await api(`/api/stock/${r.id}`, "DELETE"); await done("Règle supprimée"); }));
  });
}

/* ---------- Shopping list (« À acheter ») ---------- */
const SHOP_KINDS = { safe: "valeur sûre", discovery: "découverte", keeper: "pour la garde" };
const SHOP_MODES = { taste: "Selon mes goûts", discovery: "Découverte" };
const SHOP_DISTANCES = { 1: "un peu", 2: "franchement", 3: "totalement" };
const SHOP_ITEMS = 6;

function shopItemHTML(it) {
  const c = COLORS[it.color];
  const title = it.name && it.appellation ? `${it.name}, ${it.appellation}` : it.name || it.appellation;
  const sub = [it.producers, it.vintages, it.region && it.region !== it.appellation ? it.region : null].filter(Boolean).map(esc).join(" · ");
  const meta = [t(SHOP_KINDS[it.kind] || it.kind), it.price ? t("env. {p}", { p: it.price }) : null,
    it.drink_from && it.drink_until ? t("à boire {a}–{b}", { a: it.drink_from, b: it.drink_until }) : null].filter(Boolean).map((m) => `<span>${esc(m)}</span>`).join(" · ");
  const actions = it.status === "bought"
    ? `<span class="state">${t("Acheté")}</span>${it.wine_id && wineById(it.wine_id) ? `<a href="#/vin/${it.wine_id}">${t("Voir le vin")}</a>` : ""}<button type="button" data-shop="${it.id}" data-st="todo">${t("Annuler")}</button>`
    : it.status === "no"
      ? `<span class="state">${t("Pas pour moi")}</span><button type="button" data-shop="${it.id}" data-st="todo">${t("Annuler")}</button>`
      : `<button type="button" data-buy="${it.id}">${t("Acheté")}</button><button type="button" data-shop="${it.id}" data-st="no">${t("Pas pour moi")}</button>`;
  return `<li class="shop-item ${it.status === "todo" ? "" : "is-" + it.status}">
    <div class="th">${c ? `<i class="dot" style="--wc:${c.css}"></i>` : ""}<b>${esc(title)}</b></div>
    ${sub ? `<div class="sub">${sub}</div>` : ""}
    ${it.why ? `<p class="why">${esc(it.why)}</p>` : ""}
    <div class="meta">${meta}</div>
    <div class="shop-act">${actions}</div></li>`;
}

// « Bought »: the add form opens pre-filled from the proposal; saving links the new wine to it.
function buyShopItem(it) {
  const vintage = Number((String(it.vintages || "").match(/\b(19|20)\d{2}\b/) || [])[0]) || "";
  const prefill = {
    producer: (it.producers || "").split(",")[0].trim(), name: it.name || "", appellation: it.appellation || "",
    region: it.region || "", country: it.country || "", color: COLORS[it.color] ? it.color : "red", vintage,
    drink_from: it.drink_from || "", drink_until: it.drink_until || "",
    notes: it.why ? t("Sommelier : {w}", { w: it.why }) : "",
  };
  openWineForm(null, null, null, { prefill, shopItem: it.id });
}

const shopHow = (l) => [t(SHOP_MODES[l.mode] || l.mode), l.mode === "discovery" && l.distance ? t(SHOP_DISTANCES[l.distance]) : null, l.novelties ? t("nouveautés") : null].filter(Boolean).join(" · ");

// One list: its proposals, then the note, « copy / share » and « replace the rejected ones ».
function shopListBody(l) {
  const todo = l.items.filter((i) => i.status === "todo").length;
  const missing = SHOP_ITEMS - l.items.filter((i) => i.status !== "no").length;
  const refill = S.ai && missing > 0 && l.items.some((i) => i.status === "no");
  return `<ol class="shop">${l.items.map(shopItemHTML).join("")}</ol>
    <div class="shop-foot"><p class="taste-note">${t("Les prix et les fenêtres de garde sont des estimations de l'IA.")}</p>
      <div class="shop-btns">${refill ? `<button type="button" class="btn small ghost" data-refill="${l.id}">${t(missing > 1 ? "Remplacer les {n} vins écartés" : "Remplacer le vin écarté", { n: missing })}</button>` : ""}
      ${todo ? `<button type="button" class="btn small" data-share="${l.id}">${t(navigator.share ? "Partager la liste" : "Copier la liste")}</button>` : ""}</div></div>`;
}

function renderShopping() {
  const lists = S.shopping || [];
  const cur = lists[0];
  if (!S.ai && !cur) return "";
  const head = `<h2 class="section">${t("À acheter")}${S.ai ? ` <button class="btn small ghost" id="shopNew">${t(cur ? "Nouvelle liste" : "Me proposer des vins")}</button>` : ""}</h2>`;
  if (!cur) return `${head}<p class="taste-note">${t("Six vins à acheter, choisis d'après ce que tu aimes. Un seul appel à l'IA, seulement quand tu le demandes.")}</p>`;
  // Older lists open in a sheet, over the current one, so several can be checked in a row.
  const past = lists.length > 1 ? `<div class="shop-past"><div class="month">${t("Listes précédentes")}</div><ul>${lists.slice(1).map((l) => {
    const bought = l.items.filter((i) => i.status === "bought").length;
    const total = l.items.filter((i) => i.status !== "no").length;
    return `<li><button type="button" data-list="${l.id}"><span>${fmtDate(l.created_at)}</span><span>${esc(shopHow(l))}</span><span>${t("{a} sur {b} achetés", { a: bought, b: total })}</span></button></li>`;
  }).join("")}</ul></div>` : "";
  return `${head}<div class="month">${t("Liste du {d}", { d: fmtDate(cur.created_at) })} · ${esc(shopHow(cur))}</div>
    ${shopListBody(cur)}
    ${past}`;
}

function openShopList(id) {
  const l = (S.shopping || []).find((x) => x.id === id);
  if (!l) return closeSheet();
  openSheet(`<div class="eyebrow">${t("Liste du {d}", { d: fmtDate(l.created_at) })}</div><h2>${esc(shopHow(l))}</h2>
    <div class="shop-sheet">${shopListBody(l)}</div>`, (el) => bindShopActions(el, () => openShopList(id)));
}

// Buttons of a list, on the page or in a sheet. `again` redraws the sheet after a change.
function bindShopActions(root, again) {
  const refresh = async () => { await reload(); route(); again && again(); };
  const item = (id) => (S.shopping || []).flatMap((l) => l.items).find((i) => i.id === Number(id));
  $$("[data-buy]", root).forEach((b) => b.onclick = () => { const it = item(b.dataset.buy); if (it) buyShopItem(it); });
  $$("[data-shop]", root).forEach((b) => b.onclick = async () => {
    try { await api(`/api/shopping/items/${b.dataset.shop}`, "PUT", { status: b.dataset.st }); await refresh(); }
    catch (err) { toast(err.message, true); }
  });
  $$("[data-share]", root).forEach((b) => b.onclick = () => {
    const l = (S.shopping || []).find((x) => x.id === Number(b.dataset.share));
    if (l) shareText(shopText(l), t("À acheter"), t("Liste copiée"));
  });
  $$("[data-refill]", root).forEach((b) => b.onclick = async () => {
    b.disabled = true; b.textContent = t("Je regarde ton carnet…");
    try { await api(`/api/shopping/${b.dataset.refill}/refill`, "POST", { lang: LANG }); await refresh(); }
    catch (err) { toast(err.message, true); b.disabled = false; b.textContent = t("Réessayer"); }
  });
}

// Plain text for the wine merchant or the shop aisle: only what is still to buy.
function shopText(l) {
  const items = l.items.filter((i) => i.status === "todo");
  const lines = items.map((it, n) => {
    const title = it.name && it.appellation ? `${it.name}, ${it.appellation}` : it.name || it.appellation;
    const head = [title, it.producers, it.vintages, it.price ? t("env. {p}", { p: it.price }) : null].filter(Boolean).join(" — ");
    return `${n + 1}. ${head}${it.why ? `\n   ${it.why}` : ""}`;
  });
  return `${t("À acheter")} — ${t("Liste du {d}", { d: fmtDate(l.created_at) })}\n\n${lines.join("\n")}`;
}

// Share sheet when there is one (https only), else a copy. Must run from the click, before any await.
async function shareText(text, title, copied) {
  if (!navigator.share) return copyText(text, copied);
  try { await navigator.share({ title, text }); } catch (err) { if (err?.name !== "AbortError") copyFallback(text, copied); }
}

// Clipboard API where it exists. Over plain http on a phone it does not: the old copy command
// still works there, and if even that fails the text is shown, selected, ready to copy by hand.
async function copyText(text, copied) {
  if (navigator.clipboard?.writeText) {
    try { await navigator.clipboard.writeText(text); toast(copied); return; } catch { /* fall back below */ }
  }
  copyFallback(text, copied);
}
function copyFallback(text, copied) {
  const ta = document.createElement("textarea");
  ta.value = text; ta.readOnly = true; ta.className = "copy-buffer";
  document.body.appendChild(ta);
  ta.focus({ preventScroll: true }); ta.setSelectionRange(0, text.length);
  let ok = false;
  try { ok = document.execCommand("copy"); } catch { ok = false; }
  ta.remove();
  if (ok) return toast(copied);
  openSheet(`<h2>${t("Sélectionne le texte et copie-le")}</h2>
    <textarea class="copy-box" readonly rows="12">${esc(text)}</textarea>`, (el) => { const box = $(".copy-box", el); box.focus(); box.select(); });
}

// A wine as text, to send to a friend: what it is, when to drink it, what I thought of it.
function wineText(w) {
  const tastings = S.tastings.filter((x) => x.wine_id === w.id && x.rating != null);
  const best = tastings.sort((a, b) => b.rating - a.rating)[0];
  return [
    [wineTitle(w), w.vintage].filter(Boolean).join(" "),
    [w.producer ? w.name : null, w.appellation, [w.region, w.country].filter(Boolean).join(", ")].filter(Boolean).join(" — "),
    w.grapes ? t("Cépages : {g}", { g: w.grapes }) : null,
    w.drink_from && w.drink_until ? t("À boire de {a} à {b}", { a: w.drink_from, b: w.drink_until }) : null,
    best ? `${t("Ma note : {n}/20", { n: best.rating })}${best.notes ? ` — ${best.notes}` : ""}` : null,
  ].filter(Boolean).join("\n");
}

function openShopping() {
  let mode = "taste", distance = 2;
  const seg = (attr, opts, cur) => Object.entries(opts).map(([k, l]) => `<button type="button" data-${attr}="${k}" aria-pressed="${String(k) === String(cur)}" class="${String(k) === String(cur) ? "on" : ""}">${t(l)}</button>`).join("");
  openSheet(`<h2>${t("Me proposer des vins")}</h2>
    <div class="sub">${t("L'IA part de ton profil et de ta cave, et propose six vins à acheter.")}</div>
    <form class="form mt" id="shopForm">
      <div class="seg two">${seg("m", SHOP_MODES, mode)}</div>
      <p class="hint" id="modeHint"></p>
      <div id="distWrap" class="stack" hidden><div class="fieldset-title">${t("Jusqu'où sortir de mes habitudes")}</div>
        <div class="seg">${seg("d", Object.fromEntries(Object.entries(SHOP_DISTANCES).map(([k, v]) => [k, v.charAt(0).toUpperCase() + v.slice(1)])), distance)}</div></div>
      ${S.ai_web ? `<label class="toggle">${t("Nouveautés (cuvées récentes, vérifiées sur le web)")}<input type="checkbox" name="novelties"></label>` : ""}
      <button class="btn wine" type="submit">${t("Proposer six vins")}</button>
      <div id="shopWait" class="shop-wait" hidden>${moonArt(36)}<span>${t("Je regarde ton carnet…")}</span></div></form>`, (el) => {
    const f = $("#shopForm", el);
    const hints = { taste: "Des vins proches de ce que tu aimes déjà.", discovery: "Des vins qui sortent de tes habitudes, choisis à partir de ce que tu aimes." };
    const sync = () => {
      $$("[data-m]", f).forEach((b) => { b.classList.toggle("on", b.dataset.m === mode); b.setAttribute("aria-pressed", b.dataset.m === mode); });
      $$("[data-d]", f).forEach((b) => { b.classList.toggle("on", Number(b.dataset.d) === distance); b.setAttribute("aria-pressed", Number(b.dataset.d) === distance); });
      $("#distWrap", f).hidden = mode !== "discovery";
      $("#modeHint", f).textContent = t(hints[mode]);
    };
    $$("[data-m]", f).forEach((b) => b.onclick = () => { mode = b.dataset.m; sync(); });
    $$("[data-d]", f).forEach((b) => b.onclick = () => { distance = Number(b.dataset.d); sync(); });
    sync();
    f.onsubmit = async (e) => {
      e.preventDefault();
      const btn = $("button[type=submit]", f);
      btn.disabled = true; $("#shopWait", f).hidden = false;
      try {
        await api("/api/shopping", "POST", { mode, distance, novelties: !!f.novelties?.checked, lang: LANG });
        await reload(); closeSheet(); route();
        $("#shopNew")?.scrollIntoView({ block: "start", behavior: "smooth" });
      } catch (err) { toast(err.message, true); btn.disabled = false; $("#shopWait", f).hidden = true; }
    };
  });
}

function openTaste() {
  const pr = S.taste?.prefs || {};
  let colors = new Set(pr.colors || []), style = pr.style || "";
  openSheet(`<h2>${t("Ajuster mon profil")}</h2>
    <div class="sub">${t("Le carnet fait le reste : chaque bouteille notée affine le profil.")}</div>
    <form class="form mt" id="tasteForm">
      <div class="fieldset-title">${t("Couleurs préférées")}</div>
      <div class="seg">${Object.entries(COLORS).map(([k, v]) => `<button type="button" data-c="${k}" aria-pressed="${colors.has(k)}" class="${colors.has(k) ? "on" : ""}"><i class="dot" style="--wc:${v.css}"></i>${v.label}</button>`).join("")}</div>
      <label class="f">${t("Budget par bouteille ({c})", { c: currencySign() })}<input type="number" name="budget" inputmode="decimal" min="0" step="1" value="${pr.budget == null ? "" : Math.round(pr.budget)}" placeholder="${t("Sans limite")}"></label>
      <div class="fieldset-title">${t("Plutôt…")}</div>
      <div class="seg two">${[["classic", "Classique"], ["adventurous", "Aventureux"]].map(([k, l]) => `<button type="button" data-s="${k}" aria-pressed="${style === k}" class="${style === k ? "on" : ""}">${t(l)}</button>`).join("")}</div>
      <label class="f">${t("J'aime (appellations, cépages, régions)")}<input type="text" name="likes" value="${esc((pr.likes || []).join(", "))}" placeholder="${t("Syrah, Jura, Champagne")}"></label>
      <label class="f">${t("J'évite")}<input type="text" name="avoids" value="${esc((pr.avoids || []).join(", "))}" placeholder="${t("Sauvignon blanc, vins boisés")}"></label>
      <button class="btn wine" type="submit">${t("Enregistrer")}</button></form>`, (el) => {
    const f = $("#tasteForm", el);
    $$("[data-c]", f).forEach((b) => b.onclick = () => {
      const k = b.dataset.c;
      colors.has(k) ? colors.delete(k) : colors.add(k);
      b.classList.toggle("on", colors.has(k)); b.setAttribute("aria-pressed", colors.has(k));
    });
    $$("[data-s]", f).forEach((b) => b.onclick = () => {
      style = style === b.dataset.s ? "" : b.dataset.s;
      $$("[data-s]", f).forEach((x) => { x.classList.toggle("on", x.dataset.s === style); x.setAttribute("aria-pressed", x.dataset.s === style); });
    });
    f.onsubmit = async (e) => {
      e.preventDefault();
      await api("/api/taste", "PUT", { likes: f.likes.value, avoids: f.avoids.value, colors: [...colors], budget: f.budget.value, style });
      await reload(); closeSheet(); route();
      toast(t("Profil enregistré"));
    };
  });
}

/* ---------- Settings ---------- */
// The rate to convert the prices to `to`: null to leave the amounts as they are, false if the user gives up.
async function askRate(to) {
  if (to === S.reference || (!S.wines.some((w) => w.price) && !S.taste?.prefs?.budget)) return null;
  const { rate } = await api(`/api/rate/${to}`);
  const yes = await ask(t("Convertir tes prix en {c} ?", { c: to }),
    t(rate ? "Taux du jour. Si tes montants sont déjà dans cette devise, vide le champ : ils ne changeront pas." : "Taux introuvable pour le moment : saisis-le, ou laisse vide pour garder les montants tels quels."), t("Changer"),
    { more: `<label class="f mt">${t("1 {a} en {b}", { a: S.reference, b: to })}<input type="number" id="askRate" inputmode="decimal" step="any" min="0" value="${rate ? Number(rate.toPrecision(6)) : ""}"></label>` });
  return yes ? Number($("#askRate").value) || null : false;
}
function currencies() {
  const codes = new Set([...(Intl.supportedValuesOf?.("currency") || ["EUR", "CHF", "GBP", "USD", "CAD", "AUD", "SEK", "NOK", "DKK", "JPY"]), currency()]);
  const names = new Intl.DisplayNames([LOCALE()], { type: "currency" });
  return [...codes].map((c) => [c, names.of(c)]).sort((a, b) => a[1].localeCompare(b[1], LOCALE()));
}
function renderSettings() {
  return `<div class="narrow">
  <div class="top"><div><h1 class="title">${t("Réglages")}</h1></div></div>
  ${S.ai_error ? `<div class="card mt" style="border-color:var(--m-soon)"><b>${t("IA désactivée")}</b>
    <p class="sub" style="margin:6px 0 0">${esc(S.ai_error)}</p>
    <p class="sub" style="margin:6px 0 0">${t(S.ai_from_env ? "Corrige la configuration (docker-compose.yml ou variables d'environnement), puis redémarre Kve." : "Choisis de nouveau le fournisseur ci-dessous.")}</p></div>` : ""}
  ${renderAccount()}
  <h2 class="section">${t("La cave")}</h2>
  <p class="sub">${t("Les casiers et les clayettes se règlent depuis la page de la cave, avec un aperçu en direct.")}</p>
  <div class="actions"><a class="btn wide" href="#/cave/config"><svg viewBox="0 0 24 24"><path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="18" cy="18" r="2"/></svg>${t("Configurer la cave")}</a></div>
  <h2 class="section">${t("Stock minimum")}</h2>
  <p class="sub">${t("Ce que tu veux toujours avoir en cave. Quand il en manque, l'accueil te le dit.")}</p>
  ${(S.stock || []).length ? `<div class="stock-rules">${S.stock.map((r) => `<button type="button" class="stock-rule" data-rule="${r.id}"><span>${esc(stockLabel(r))}</span><span class="${r.have < r.min_qty ? "low" : ""}">${t("{a} sur {b}", { a: r.have, b: r.min_qty })}</span></button>`).join("")}</div>` : ""}
  <div class="actions"><button class="btn wide" id="addRule"><svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg>${t("Ajouter une règle")}</button></div>
  <h2 class="section">${t("IA")}</h2>
  <p class="sub">${t(S.ai ? "Elle est activée : lecture des étiquettes, accords et sommelier." : "Facultative : elle lit les étiquettes, propose des accords et des vins à acheter.")}</p>
  ${S.ai_from_env ? `<p class="sub hint">${t("Configurée par le serveur (variables KVE_AI_…) : elle se change là-bas.")}</p>`
    : AUTH.mode !== "local" || AUTH.user?.is_admin ? `<div class="actions"><button class="btn wide" id="aiSetup">${t(S.ai ? "Modifier" : "Configurer l'IA")}</button></div>`
    : `<p class="sub hint">${t("Seul un administrateur peut la configurer.")}</p>`}
  <h2 class="section">${t("Prix en magasin")}</h2>
  <p class="sub">${t("Kve cherche le prix de tes vins sur wineandco.com, à chaque ajout puis chaque semaine. Seules les pages de tes vins sont consultées.")}</p>
  <label class="toggle mt">${t("Chercher les prix")}<input type="checkbox" id="pricesOn" ${S.prices ? "checked" : ""}></label>
  ${S.prices ? `<p class="sub hint">${pricesLine(S.wines.filter((w) => w.in_cellar > 0))}</p>` : ""}
  <h2 class="section">${t("Devise")}</h2>
  <p class="sub">${t("Celle des prix que tu saisis. Quand tu en changes, Kve les convertit au taux du jour.")}${S.reference !== currency() ? ` ${t("Toujours depuis ta devise de référence : 1 {a} = {r} {b}.", { a: S.reference, r: S.rate.toLocaleString(LOCALE(), { maximumSignificantDigits: 5 }), b: currency() })}` : ""}</p>
  <select id="currency" class="mt" aria-label="${t("Devise")}">${currencies().map(([c, name]) => `<option value="${c}" ${c === currency() ? "selected" : ""}>${esc(name)} (${c})</option>`).join("")}</select>
  <h2 class="section">${t("Langue")}</h2>
  <div class="seg" id="langs" style="grid-template-columns:1fr 1fr">${Object.entries(LANGS).map(([k, l]) => `<button type="button" data-lang="${k}" class="${LANG === k ? "on" : ""}">${l}</button>`).join("")}</div>
  <h2 class="section">${t("Données")}</h2>
  <div class="actions"><button class="btn ghost wide" id="exportCsv">${t("Exporter la cave (CSV, tableur)")}</button>
    <a class="btn ghost wide" href="/api/export" download="kve-export.json">${t("Exporter toutes les données (JSON)")}</a>
    <button class="btn ghost wide" id="importBtn">${t("Importer un fichier")}</button></div>
  <p class="sub hint">${t("Import : CSV, CellarTracker, Vivino ou export Kve.")}</p>
  <input type="file" id="importFile" accept=".csv,.tsv,.txt,.json,text/csv,application/json" hidden>
  <p class="sub mt">Kve, version ${esc(S.version)}</p></div>`;
}

// `url`: address filled in for the user; `ask`: the fields to show.
const AI_CHOICES = {
  none: { label: "Aucune", provider: "none", ask: [] },
  claude: { label: "Claude Code", provider: "claude_cli", ask: [], help: "Utilise le programme claude installé à côté de Kve, connecté à ton compte." },
  anthropic: { label: "Anthropic (Claude)", provider: "anthropic", ask: ["key", "model"], help: "La clé se crée sur console.anthropic.com. Sans modèle, Kve prend celui par défaut." },
  deepseek: { label: "DeepSeek", provider: "openai_compat", url: "https://api.deepseek.com", model: "deepseek-flash", ask: ["key", "model"], help: "La clé se crée sur platform.deepseek.com." },
  ollama: { label: "Ollama", provider: "openai_compat", url: "http://host.docker.internal:11434/v1", model: "qwen2.5vl", ask: ["url", "model"], help: "Gratuit, sur ta machine. Sans Docker, remplace host.docker.internal par localhost." },
  other: { label: "Autre (compatible OpenAI)", provider: "openai_compat", ask: ["url", "key", "model"], help: "OpenRouter, Mistral… : l'adresse, le modèle et la clé donnés par le service." },
};
function aiChoice(s) {
  if (s.provider !== "openai_compat") return { none: "none", claude_cli: "claude" }[s.provider] || s.provider;
  return s.base_url === AI_CHOICES.deepseek.url ? "deepseek" : /:11434\b/.test(s.base_url) ? "ollama" : "other";
}
async function openAiSetup() {
  let saved;
  try { saved = await api("/api/ai/settings"); } catch (e) { return toast(e.message, true); }
  const current = aiChoice(saved);
  const fields = (k) => {
    const c = AI_CHOICES[k], mine = k === current, has = (f) => c.ask.includes(f);
    return `${c.help ? `<p class="sub">${t(c.help)}</p>` : ""}
      ${has("url") ? `<label class="f">${t("Adresse de l'API")}<input type="text" name="base_url" inputmode="url" autocapitalize="off" autocorrect="off" spellcheck="false" value="${esc((mine && saved.base_url) || c.url || "")}" placeholder="https://…/v1"></label>` : ""}
      ${has("key") ? `<label class="f">${t("Clé de l'API")}<input type="password" name="api_key" autocomplete="off" placeholder="${mine && saved.key_hint != null ? esc(t("Enregistrée (…{k}). Vide : on la garde.", { k: saved.key_hint })) : ""}"></label>` : ""}
      ${has("model") ? `<label class="f">${t("Modèle")}<input type="text" name="model" autocapitalize="off" autocorrect="off" spellcheck="false" value="${esc((mine && saved.model) || c.model || "")}" placeholder="${k === "anthropic" ? t("Par défaut") : ""}"></label>
        <p class="sub hint">${t("Pour lire les étiquettes, le modèle doit accepter les images.")}</p>` : ""}`;
  };
  openSheet(`<h2>${t("IA")}</h2>
    <div class="sub">${t("Une photo ou la liste de tes vins ne part vers le fournisseur que quand tu appuies sur un bouton.")}</div>
    <form class="form mt" id="aiForm">
      <label class="f">${t("Fournisseur")}<select name="choice">${Object.entries(AI_CHOICES).filter(([k]) => k !== "claude" || saved.claude || current === k).map(([k, c]) => `<option value="${k}" ${k === current ? "selected" : ""}>${t(c.label)}</option>`).join("")}</select></label>
      <div class="form" id="aiFields">${fields(current)}</div>
      <button class="btn ghost" type="button" id="aiTest">${t("Tester (un petit appel)")}</button>
      <button class="btn primary" type="submit">${t("Enregistrer")}</button></form>`, (el) => {
    const f = $("#aiForm", el), test = $("#aiTest", f);
    const body = () => {
      const c = AI_CHOICES[f.choice.value], v = (n) => f.elements[n]?.value.trim() || null;
      return { provider: c.provider, base_url: v("base_url") || c.url || null, api_key: v("api_key"), model: v("model") };
    };
    const show = () => { $("#aiFields", f).innerHTML = fields(f.choice.value); test.hidden = f.choice.value === "none"; };
    show();
    f.choice.onchange = show;
    test.onclick = () => send(test, async () => { toast(t("Test en cours…")); await api("/api/ai/settings/test", "POST", body()); toast(t("L'IA répond")); });
    f.onsubmit = (e) => {
      e.preventDefault();
      send($("[type=submit]", f), async () => { await api("/api/ai/settings", "PUT", body()); await reload(); closeSheet(); route(true); toast(t("C'est noté")); });
    };
  });
}

// Account photo, or the initial on the wine colour.
function avatarHTML(u, cls = "") {
  return u.avatar
    ? `<img class="avatar ${cls}" src="/photos/${esc(u.avatar)}" alt="" aria-hidden="true">`
    : `<span class="avatar ${cls}" aria-hidden="true">${esc((u.username || "?").slice(0, 1).toUpperCase())}</span>`;
}

// Square JPEG cut from the centre of the picture (account photo).
function squareJpeg(file, size) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => {
      const side = Math.min(img.width, img.height);
      const c = document.createElement("canvas");
      c.width = c.height = Math.min(size, side);
      const ctx = c.getContext("2d");
      ctx.fillStyle = "#fff"; ctx.fillRect(0, 0, c.width, c.height);
      ctx.drawImage(img, (img.width - side) / 2, (img.height - side) / 2, side, side, 0, 0, c.width, c.height);
      URL.revokeObjectURL(img.src);
      resolve(c.toDataURL("image/jpeg", 0.88));
    };
    img.onerror = () => reject(new Error(t("Image illisible")));
    img.src = URL.createObjectURL(file);
  });
}

// Sidebar entry at the bottom: who is signed in, and the way to the settings from every page.
function renderUserTab() {
  const el = $("#tabUser");
  if (!el) return;
  const name = AUTH.user?.username;
  el.setAttribute("aria-label", t("Réglages"));
  el.innerHTML = name
    ? `${avatarHTML(AUTH.user)}<span class="who"><b>${esc(name)}</b><small>${t("Réglages")}</small></span>`
    : `<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="3"/><path d="M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1"/></svg><span>${t("Réglages")}</span>`;
}

/* ---------- Sign-in ---------- */
function showAuth() {
  closeSheet();
  // Signed out: nothing of the cellar stays in the page.
  S = { zones: [], wines: [], bottles: [], tastings: [], year: new Date().getFullYear() };
  $("#tabbar").hidden = true;
  const setup = AUTH.setup;
  $("#view").innerHTML = `<div class="auth"><img src="icon.svg" alt="" width="56" height="56">
    <h1 class="title">${t(setup ? "Bienvenue" : "Connexion")}</h1>
    <p class="sub">${t(setup ? "Crée le compte administrateur de ta cave. Tu pourras ensuite ajouter les autres membres du foyer dans les réglages." : "Connecte-toi pour ouvrir ta cave.")}</p>
    <form class="card form mt" id="authForm">
      <label class="f">${t("Nom d'utilisateur")}<input type="text" name="username" autocomplete="username" autocapitalize="none" required></label>
      <label class="f">${t("Mot de passe")}<input type="password" name="password" autocomplete="${setup ? "new-password" : "current-password"}" minlength="${setup ? 8 : 1}" required></label>
      <button class="btn primary" type="submit">${t(setup ? "Créer le compte" : "Se connecter")}</button></form></div>`;
  const f = $("#authForm");
  f.onsubmit = async (e) => {
    e.preventDefault();
    try {
      const r = await api(setup ? "/api/auth/setup" : "/api/auth/login", "POST", { username: f.username.value, password: f.password.value });
      AUTH = { ...AUTH, setup: false, user: r.user };
      $("#tabbar").hidden = false;
      await reload(); route();
    } catch (err) { toast(err.message, true); }
  };
  f.username.focus();
}

function renderAccount() {
  if (AUTH.mode !== "local" || !AUTH.user) return "";
  return `<h2 class="section">${t("Compte")}</h2>
  <div class="card form" id="account"><div class="account-head">${avatarHTML(AUTH.user, "big")}
      <div><b>${esc(AUTH.user.username)}</b><small>${t(AUTH.user.is_admin ? "Administrateur" : "Membre du foyer")}</small>
        <div class="account-photo"><button type="button" class="btn small" data-avatar>${t(AUTH.user.avatar ? "Changer la photo" : "Ajouter une photo")}</button>
          ${AUTH.user.avatar ? `<button type="button" class="btn small ghost" data-noavatar>${t("Retirer")}</button>` : ""}</div></div>
      <input type="file" id="avatarFile" accept="image/*" hidden></div>
    <div class="grid2"><label class="f">${t("Mot de passe actuel")}<input type="password" name="current" autocomplete="current-password"></label>
      <label class="f">${t("Nouveau mot de passe")}<input type="password" name="new" autocomplete="new-password" minlength="8"></label></div>
    <div class="grid2"><button class="btn" data-pw>${t("Changer le mot de passe")}</button><button class="btn danger" data-logout>${t("Se déconnecter")}</button></div></div>
  ${AUTH.user.is_admin ? `<h2 class="section">${t("Membres du foyer")}</h2><div class="list" id="users"><p class="sub">${t("Chargement…")}</p></div>
  <form class="card form mt" id="addUser"><div class="grid2"><label class="f">${t("Nom")}<input type="text" name="username" autocapitalize="none" required></label>
      <label class="f">${t("Mot de passe")}<input type="password" name="password" autocomplete="new-password" minlength="8" required></label></div>
    <label class="toggle">${t("Administrateur")}<input type="checkbox" name="is_admin"></label>
    <button class="btn" type="submit">${t("Ajouter un membre")}</button></form>` : ""}`;
}

async function bindAccount() {
  const acc = $("#account");
  if (!acc) return;
  const setAvatar = async (photo) => {
    AUTH.user = await api("/api/auth/avatar", "PUT", { photo });
    route();
  };
  $("[data-avatar]", acc).onclick = () => { const i = $("#avatarFile"); i.value = ""; i.click(); };
  $("#avatarFile").onchange = async (e) => {
    const file = e.target.files[0];
    if (!file) return;
    try {
      const { photo } = await api("/api/photo", "POST", { data: await squareJpeg(file, 320) });
      await setAvatar(photo);
      toast(t("Photo enregistrée"));
    } catch (err) { toast(err.message, true); }
  };
  $("[data-noavatar]", acc)?.addEventListener("click", () => setAvatar(null).catch((err) => toast(err.message, true)));
  $("[data-logout]", acc).onclick = (e) => send(e.currentTarget, async () => { await api("/api/auth/logout", "POST", {}); AUTH.user = null; showAuth(); });
  $("[data-pw]", acc).onclick = async () => {
    try {
      await api("/api/auth/password", "POST", { current: $("[name=current]", acc).value, new: $("[name=new]", acc).value });
      $("[name=current]", acc).value = $("[name=new]", acc).value = ""; toast(t("Mot de passe changé"));
    } catch (e) { toast(e.message, true); }
  };
  const list = $("#users");
  if (!list) return;
  const draw = async () => {
    const users = await api("/api/users");
    list.innerHTML = users.map((u) => `<div class="card" style="display:flex;align-items:center;justify-content:space-between;gap:10px">
      <span><b>${esc(u.username)}</b>${u.is_admin ? ` <small class="muted">${t("admin")}</small>` : ""}</span>
      ${u.id === AUTH.user.id ? `<small class="muted">${t("toi")}</small>` : `<button class="btn small danger" data-deluser="${u.id}">${t("Supprimer")}</button>`}</div>`).join("");
    $$("[data-deluser]", list).forEach((b) => b.onclick = async () => {
      if (!await ask(t("Supprimer ce membre ?"), t("Il sera déconnecté."), t("Supprimer"), { danger: true })) return;
      try { await api(`/api/users/${b.dataset.deluser}`, "DELETE"); draw(); } catch (e) { toast(e.message, true); }
    });
  };
  draw().catch((e) => toast(e.message, true));
  const f = $("#addUser");
  f.onsubmit = async (e) => {
    e.preventDefault();
    try {
      await api("/api/users", "POST", { username: f.username.value, password: f.password.value, is_admin: f.is_admin.checked });
      f.reset(); toast(t("Membre ajouté")); draw();
    } catch (err) { toast(err.message, true); }
  };
}

/* ---------- Import ---------- */
// Importable fields and recognised column names (CellarTracker, Vivino, FR/EN spreadsheets), by preference.
const IMPORT_FIELDS = [
  ["producer", "Domaine / producteur", ["producer", "winery", "domaine", "producteur", "chateau"]],
  ["name", "Cuvée", ["wine name", "cuvee", "designation", "wine", "name", "nom", "vin"]],
  ["vintage", "Millésime", ["vintage", "millesime", "annee", "year"]],
  ["color", "Couleur", ["color", "colour", "couleur", "wine type", "type"]],
  ["appellation", "Appellation", ["appellation", "subregion", "aoc"]],
  ["region", "Région", ["region"]],
  ["country", "Pays", ["country", "pays"]],
  ["grapes", "Cépages", ["varietal", "mastervarietal", "grapes", "grape", "cepages", "cepage"]],
  ["size_ml", "Contenance", ["size", "bottle size", "contenance", "format"]],
  ["price", "Prix", ["price", "wine price", "prix", "valuation", "cost"]],
  ["quantity", "Quantité en cave", ["quantity", "user cellar count", "qty", "quantite", "bouteilles", "count"]],
  ["drink_from", "Boire à partir de", ["beginconsume", "drink from", "drinking window", "boire a partir de", "garde debut"]],
  ["drink_until", "Boire jusqu'à", ["endconsume", "drink until", "drinking window", "boire jusqu'a", "garde fin"]],
  ["purchased_from", "Acheté chez", ["store", "purchased from", "achete chez", "caviste", "fournisseur"]],
  ["notes", "Notes", ["personal note", "notes", "note", "your review", "commentaire"]],
];
const plain = (x) => String(x ?? "").normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase().trim();

/* ---------- CSV export ---------- */
// One row per wine still in the cellar. The headers are names the importer recognises, so the file comes back in as is.
const CSV_COLUMNS = [
  ["Producer", (w) => w.producer], ["Name", (w) => w.name], ["Vintage", (w) => w.vintage], ["Color", (w) => w.color],
  ["Appellation", (w) => w.appellation], ["Region", (w) => w.region], ["Country", (w) => w.country], ["Grapes", (w) => w.grapes],
  ["Size", (w) => (w.size_ml ? `${w.size_ml} ml` : "")], ["Price", (w) => cents(w.price)], ["Quantity", (w) => w.in_cellar],
  ["Drink from", (w) => w.drink_from], ["Drink until", (w) => w.drink_until], ["Purchased from", (w) => w.purchased_from], ["Notes", (w) => w.notes],
];
function cellarCSV(wines) {
  const cell = (v) => {
    let x = String(v ?? "");
    if (/^[=+@\t\r]/.test(x)) x = "'" + x; // a spreadsheet would run a cell starting with = + or @ as a formula
    return /[",;\r\n]/.test(x) ? `"${x.replace(/"/g, '""')}"` : x;
  };
  const rows = wines.filter((w) => w.in_cellar > 0).map((w) => CSV_COLUMNS.map(([, get]) => cell(get(w))).join(","));
  // BOM: Excel otherwise reads the accents as Latin-1.
  return "\uFEFF" + [CSV_COLUMNS.map(([h]) => h).join(","), ...rows].join("\r\n") + "\r\n";
}
function downloadCSV() {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([cellarCSV(S.wines)], { type: "text/csv;charset=utf-8" }));
  a.download = `kve-${today()}.csv`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

// Excel often saves a CSV in the Windows encoding, or in UTF-16: read as UTF-8, its accents would be lost.
async function fileText(file) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return new TextDecoder("utf-16le").decode(bytes);
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return new TextDecoder("utf-16be").decode(bytes);
  try { return new TextDecoder("utf-8", { fatal: true }).decode(bytes); }
  catch { return new TextDecoder("windows-1252").decode(bytes); }
}
function parseCSV(text) {
  text = text.replace(/^\uFEFF/, "");
  const head = text.split(/\r?\n/, 1)[0];
  const sep = [",", ";", "\t"].map((c) => [c, head.split(c).length]).sort((a, b) => b[1] - a[1])[0][0];
  const rows = []; let row = [], field = "", quoted = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') { field += '"'; i++; }
      else if (c === '"') quoted = false;
      else field += c;
    } else if (c === '"') quoted = true;
    else if (c === sep) { row.push(field); field = ""; }
    else if (c === "\n" || c === "\r") {
      if (c === "\r" && text[i + 1] === "\n") i++;
      row.push(field); field = ""; rows.push(row); row = [];
    } else field += c;
  }
  if (field || row.length) { row.push(field); rows.push(row); }
  return rows.filter((r) => r.some((v) => v.trim()));
}

const IMPORT_NORM = {
  color: (v) => {
    const x = plain(v);
    if (/(rose|rosado)/.test(x)) return "rose";
    if (/(sparkling|effervescent|champagne|mousseux|petillant|cava|prosecco|cremant)/.test(x)) return "sparkling";
    if (/(sweet|dessert|liquoreux|moelleux)/.test(x)) return "sweet";
    if (/(fortified|porto|port|mute|sherry|xeres)/.test(x)) return "fortified";
    if (/(white|blanc|bianco|blanco)/.test(x)) return "white";
    return "red";
  },
  vintage: (v) => { const n = parseInt(String(v).match(/\d{4}/)?.[0], 10); return n >= 1800 && n <= 2100 ? n : null; },
  size_ml: (v) => {
    const x = plain(v), n = parseFloat(x.replace(",", "."));
    if (/magnum/.test(x)) return 1500;
    if (isNaN(n)) return null;
    if (/ml/.test(x)) return Math.round(n);
    if (/cl/.test(x)) return Math.round(n * 10);
    if (/l\b|litre|liter/.test(x) || n < 10) return Math.round(n * 1000);
    return n < 100 ? Math.round(n * 10) : Math.round(n);
  },
  // « 1 250,00 € », « $1,250.00 », « 12,50 »: the last separator marks the cents, unless it only groups thousands.
  price: (v) => {
    const x = String(v).replace(/[^\d,.-]/g, "").replace(/^[,.]+|[,.]+$/g, "");
    const at = Math.max(x.lastIndexOf(","), x.lastIndexOf("."));
    if (at < 0) return isNaN(parseFloat(x)) ? null : parseFloat(x);
    const whole = x.slice(0, at), cents = x.slice(at + 1), mixed = x.includes(",") && x.includes(".");
    const thousands = !mixed && (/[,.]/.test(whole) || (cents.length === 3 && Number(whole) !== 0));
    const n = parseFloat(whole.replace(/[,.]/g, "") + (thousands ? "" : ".") + cents);
    return isNaN(n) ? null : n;
  },
  quantity: (v) => { const n = parseInt(v, 10); return isNaN(n) ? 1 : Math.max(0, n); },
  drink_from: (v) => { const y = String(v).match(/\d{4}/g); return y ? +y[0] : null; },
  drink_until: (v) => { const y = String(v).match(/\d{4}/g); return y ? +y[y.length - 1] : null; },
};

async function startImport(file) {
  const text = await fileText(file);
  if (/\.json$/i.test(file.name) || text.trimStart().startsWith("{")) {
    let data;
    try { data = JSON.parse(text); } catch { return toast(t("Fichier JSON illisible"), true); }
    if (!await ask(t("Ajouter à ta cave les {n} vins de cet export ?", { n: (data.wines || []).length }), "", t("Ajouter"))) return;
    try {
      const r = await api("/api/import/apogee", "POST", data);
      await reload(); route(); toast(t("{w} vins et {b} bouteilles importés", { w: r.wines, b: r.bottles }));
    } catch (e) { toast(e.message, true); }
    return;
  }
  const rows = parseCSV(text);
  if (rows.length < 2) return toast(t("Aucune ligne trouvée dans ce fichier"), true);
  const [headers, ...data] = rows;
  const keys = headers.map(plain);
  const guess = (syn) => { for (const s of syn) { const i = keys.indexOf(s); if (i >= 0) return i; } return -1; };
  const options = (sel) => `<option value="-1">${t("— ignorer —")}</option>` + headers.map((h, i) => `<option value="${i}" ${i === sel ? "selected" : ""}>${esc(h)}</option>`).join("");
  openSheet(`<div class="eyebrow">${t("Import")}</div><h2>${esc(file.name)}</h2>
    <p class="sub">${data.length} ${pl(data.length, "ligne", "lignes")}. ${t("Associe chaque information à une colonne du fichier (les colonnes connues sont déjà choisies).")}</p>
    <form class="form mt" id="mapForm">${IMPORT_FIELDS.map(([k, label, syn]) => `<label class="f">${t(label)}<select name="${k}">${options(guess(syn))}</select></label>`).join("")}
      <p class="sub" id="mapPreview"></p>
      <button class="btn primary" type="submit">${t("Importer")}</button></form>`, (el) => {
    const f = $("#mapForm", el);
    const build = () => data.map((r) => {
      const w = {};
      IMPORT_FIELDS.forEach(([k]) => {
        const i = +f[k].value;
        if (i < 0) return;
        const raw = (r[i] ?? "").trim();
        if (!raw && k !== "quantity") return;
        w[k] = IMPORT_NORM[k] ? IMPORT_NORM[k](raw) : raw;
      });
      return w;
    }).filter((w) => w.producer || w.name || w.appellation);
    const preview = () => {
      const wines = build(), n = wines.reduce((s, w) => s + (w.quantity ?? 1), 0);
      $("#mapPreview", el).textContent = t("{w} vins et {b} bouteilles seront ajoutés. Les lignes sans domaine, cuvée ni appellation sont ignorées.", { w: wines.length, b: n });
    };
    f.onchange = preview; preview();
    f.onsubmit = (e) => {
      e.preventDefault();
      send($("[type=submit]", f), async () => {
        const r = await api("/api/import/wines", "POST", { wines: build() });
        closeSheet(); await reload(); route(); toast(t("{w} vins et {b} bouteilles importés", { w: r.wines, b: r.bottles }));
      });
    };
  });
}

/* ---------- Bindings ---------- */
function bindView(name, arg) {
  const v = $("#view");
  if (name === "" || name === undefined) {
    bindApex();
    $("#emptyScan")?.addEventListener("click", () => startScan());
    $("#emptyManual")?.addEventListener("click", () => openWineForm(null));
    $("#pairForm")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const dish = $("#dish").value.trim();
      if (!dish) return;
      const btn = $("#pairBtn");
      btn.disabled = true; btn.innerHTML = `<span class="spinner"></span>`;
      $("#pairOut").innerHTML = `<p class="sub" style="margin-top:12px">${t("L'IA parcourt ta cave… (~15 s)")}</p>`;
      try { ui.pairing = { dish, result: await api("/api/ai/pairing", "POST", { dish, lang: LANG }) }; $("#pairOut").innerHTML = pairingHTML(); }
      catch (err) { $("#pairOut").innerHTML = ""; toast(err.message, true); }
      btn.disabled = false; btn.textContent = t("Accorder");
    });
  }
  if (name === "cave") {
    $("#caveSetup").onclick = openCaveSetup;
    // #/cave/config (from the settings page) opens the panel straight away.
    if (arg === "config") { history.replaceState(null, "", "#/cave"); openCaveSetup(); }
    $$("[data-filter]").forEach((c) => c.onclick = () => { ui.caveFilter = c.dataset.filter; route(); });
    $("#tidy")?.addEventListener("click", (e) => send(e.currentTarget, openTidy));
    $("#cancelMove")?.addEventListener("click", () => { ui.moving = null; route(); });
    $("#autoPlace")?.addEventListener("click", (e) => send(e.currentTarget, async () => { await api("/api/bottles/autoplace", "POST", {}); await reload(); route(); toast(t("Bouteilles rangées")); }));
    $$(".slot", v).forEach((s) => s.onclick = () => { hidePeek(); onSlot(s); });
    $$(".slot.full", v).forEach((s) => {
      s.onmouseenter = () => canHover.matches && showPeek(s);
      s.onmouseleave = hidePeek;
      s.onfocus = () => s.matches(":focus-visible") && showPeek(s);
      s.onblur = hidePeek;
    });
  }
  if (name === "vins") {
    const q = $("#q");
    q.oninput = () => { ui.listQuery = q.value; const pos = q.selectionStart; route(); const n = $("#q"); n.focus(); n.setSelectionRange(pos, pos); };
    $$("[data-lf]").forEach((c) => c.onclick = () => { ui.listFilter = c.dataset.lf; route(); });
    $("#sort").onchange = (e) => { ui.listSort = e.target.value; route(); };
    $("#gone").onchange = (e) => { ui.showGone = e.target.checked; route(); };
    $("#manualAdd").onclick = () => openWineForm(null);
    $("#scanAdd")?.addEventListener("click", openAddChooser);
  }
  $("[data-review]")?.addEventListener("click", openPriceReview);
  if (name === "vin") {
    const w = wineById(Number(arg));
    if (!w) return;
    $$("[data-suggest]").forEach((b) => b.onclick = () => send(b, async () => {
      await api(`/api/wines/${w.id}/suggestion`, "PUT", { url: w.suggested_url, ok: !!b.dataset.suggest });
      await reload(); route(true); toast(t("C'est noté"));
    }));
    $("#mergeWine")?.addEventListener("click", async (e) => {
      const btn = e.currentTarget, twins = twinsOf(w), all = [w, ...twins];
      const more = `<ul class="ask-list">${all.map((x) => `<li>${x.photo ? `<img src="/photos/${x.photo}" alt="">` : `<span>${bottleArt(x, 30)}</span>`}
        <div><b>${esc(wineTitle(x))}</b><small>${esc(wineSub(x))}</small><small>${x.in_cellar} ${t("btl")}${x.in_cellar ? ` · ${whereIs(x)}` : ""}</small></div></li>`).join("")}</ul>`;
      if (!await ask(t("Fusionner ces {n} fiches ?", { n: all.length }), t("Tout ira sur une seule fiche. Les bouteilles gardent leur place et les dégustations sont conservées. C'est définitif."), t("Fusionner"), { more })) return;
      send(btn, async () => {
        try { for (const x of twins) await api(`/api/wines/${w.id}/merge`, "POST", { from: x.id }); }
        finally { await reload(); route(); }
        toast(t("Fiches fusionnées"));
      });
    });
    $("#drinkBtn")?.addEventListener("click", () => openDrink(w));
    $("#addBottles").onclick = () => openAddBottles(w);
    $("#editWine").onclick = () => openWineForm(w);
    $$("[data-copy]").forEach((b) => b.onclick = () => copyText(b.dataset.copy, t("Copié")));
    $("#shareWine").onclick = () => shareText(wineText(w), wineTitle(w), t("Fiche copiée"));
    $("#stockWine").onclick = () => openStockRule((S.stock || []).find((x) => x.wine_id === w.id) || { wine_id: w.id });
    $("#delWine").onclick = async (e) => {
      const btn = e.currentTarget;
      if (!await ask(t("Supprimer « {w} » ?", { w: wineTitle(w) }), t("Ses bouteilles et ses dégustations seront supprimées aussi."), t("Supprimer"), { danger: true })) return;
      send(btn, async () => { await api(`/api/wines/${w.id}`, "DELETE"); await reload(); location.hash = "#/vins"; toast(t("Vin supprimé")); });
    };
    $$("[data-tasting]").forEach((b) => b.onclick = () => openTasting(w, S.tastings.find((x) => x.id === Number(b.dataset.tasting))));
    $$(".loc").forEach((l) => l.onclick = () => openBottle(S.bottles.find((b) => b.id === Number(l.dataset.bottle))));
  }
  if (name === "carnet") {
    $$("[data-wine]").forEach((t) => t.onclick = () => (location.hash = `#/vin/${t.dataset.wine}`));
    $("#tasteEdit")?.addEventListener("click", openTaste);
    $("#shopNew")?.addEventListener("click", openShopping);
    $$("[data-list]").forEach((b) => b.onclick = () => openShopList(Number(b.dataset.list)));
    bindShopActions($("#view"));
  }
  if (name === "reglages") {
    bindAccount();
    $("#exportCsv").onclick = downloadCSV;
    $("#addRule").onclick = () => openStockRule({});
    $("#aiSetup")?.addEventListener("click", openAiSetup);
    $("#currency").onchange = (e) => send(e.target, async () => {
      const to = e.target.value;
      try {
        const rate = await askRate(to);
        if (rate === false) { e.target.value = currency(); return; }
        await api("/api/settings", "PUT", { currency: to, rate });
      } catch (err) { e.target.value = currency(); throw err; }
      await reload(); route(true); toast(t("C'est noté"));
    });
    $("#pricesOn").onchange = (e) => {
      const box = e.target;
      box.blur();
      send(box, async () => {
        try { await api("/api/prices", "PUT", { enabled: box.checked }); } catch (err) { box.checked = !box.checked; throw err; }
        await reload(); route(true);
      });
    };
    $$("[data-rule]").forEach((b) => b.onclick = () => openStockRule(S.stock.find((r) => r.id === Number(b.dataset.rule))));
    $("#importBtn").onclick = () => { const i = $("#importFile"); i.value = ""; i.click(); };
    $("#importFile").onchange = (e) => e.target.files[0] && startImport(e.target.files[0]);
    $$("[data-lang]").forEach((b) => b.onclick = () => { try { localStorage.setItem("apogee.lang", b.dataset.lang); } catch {} setLang(b.dataset.lang); route(); });
  }
}

async function onSlot(el) {
  const bid = el.dataset.bottle ? Number(el.dataset.bottle) : null;
  const hasPlace = el.dataset.zone !== undefined;
  if (ui.moving) {
    if (bid === ui.moving) { ui.moving = null; return route(); }
    if (!hasPlace) { ui.moving = bid; return route(); } // pick another bottle from the tray
    try { await api(`/api/bottles/${ui.moving}/move`, "POST", { zone_id: Number(el.dataset.zone), row: Number(el.dataset.r), col: Number(el.dataset.c) }); }
    catch (e) { return toast(e.message, true); }
    ui.moving = null; await reload(); route(); toast(t(bid ? "Bouteilles échangées" : "Bouteille déplacée"));
    return;
  }
  if (bid && !hasPlace) { ui.moving = bid; return route(); } // « to place » tray
  if (bid) return openBottle(S.bottles.find((b) => b.id === bid));
  openWineForm(null, { zone_id: Number(el.dataset.zone), row: Number(el.dataset.r), col: Number(el.dataset.c) });
}

/* ---------- Guided tidy-up ---------- */
const CRITERIA = {
  stage: ["Quand la boire", "les plus pressées d'abord, celles qui attendent à la fin"],
  color: ["Couleur", "rouges, rosés, blancs, bulles, liquoreux, puis mutés"],
  region: ["Région", "par ordre alphabétique"],
  producer: ["Domaine", "par ordre alphabétique"],
  vintage: ["Millésime", "du plus vieux au plus jeune"],
};
const ORDERS = {
  "": ["Par ressemblance", "Kve met côte à côte les vins proches : le même vin d'abord, puis la couleur, la garde et la région. Les rouges et les blancs partent chacun d'un bout."],
  "stage,color,region": ["À boire d'abord", "Ce qu'il faut ouvrir bientôt est en haut à gauche, ce qui doit attendre est en bas. Ensuite par couleur, puis par région."],
  "color,region,producer": ["Par couleur", "Les rouges, puis les rosés, les blancs, les bulles… Dans chaque couleur, par région, puis par domaine."],
  "region,producer,stage": ["Par région", "Une région après l'autre. Dans chaque région, par domaine, puis les plus pressées d'abord."],
  own: ["Sur mesure", "Tu choisis les critères et leur ordre."],
};
// Each move is saved as soon as it is made, and the server works out what is left from where the bottles are:
// stopping and coming back later needs nothing more.
async function openTidy() {
  let started = [];
  const left = () => api("/api/tidy", "POST", { started });
  let { moves } = await left();
  const placeOf = (b) => { const z = S.zones.find((x) => x.id === b.zone_id); return `${slotName(z, b.row, b.col)}${S.zones.length > 1 ? ` (${esc(z.name)})` : ""}`; };
  const bottle = (id) => S.bottles.find((b) => b.id === id);
  const at = (m) => S.bottles.find((b) => b.zone_id === m.zone_id && b.row === m.row && b.col === m.col);
  const still = (r, c, b) => slotHTML(b, "", "span");
  const custom = new Set();
  // What the zone is sorted by: a ready-made order, or criteria picked one after the other.
  const orderHTML = (z) => {
    const by = z.sort_by || "", own = custom.has(z.id) || !(by in ORDERS), now = own ? "own" : by, list = by.split(",").filter(Boolean);
    return `<details class="modes"><summary><span><small>${t("Rangement de cette zone")}</small><b>${t(ORDERS[now][0])}</b></span><em>${t("Changer")}</em></summary>
      ${Object.entries(ORDERS).map(([k, [name, why]]) => `<button type="button" class="${k === now ? "on" : ""}" aria-pressed="${k === now}" data-order="${k}" data-zone="${z.id}"><b>${t(name)}</b><small>${t(why)}</small></button>`).join("")}</details>
      ${own ? `<div class="picks" data-picks="${z.id}">${Object.entries(CRITERIA).map(([k, [name]]) => { const n = list.indexOf(k) + 1; return `<button type="button" class="chip ${n ? "on" : ""}" aria-pressed="${!!n}" data-by="${k}">${n ? `<b>${n}</b>` : ""}${t(name)}</button>`; }).join("")}</div>
      ${list.length ? `<ol class="sub">${list.map((k) => `<li><b>${t(CRITERIA[k][0])}</b> : ${t(CRITERIA[k][1])}</li>`).join("")}</ol>` : ""}
      <p class="sub">${t("Touche les critères dans l'ordre : le premier fait les groupes, le suivant range à l'intérieur.")}</p>` : `<p class="sub">${t(ORDERS[now][1])}</p>`}`;
  };
  const setOrder = async (id, by) => {
    try { await api(`/api/zones/${id}/order`, "PUT", { by }); await reload(); ({ moves } = await left()); } catch (e) { toast(e.message, true); }
    redraw(true);
  };
  // The panel stays where it was scrolled.
  const redraw = (after) => { const top = $("#sheet").scrollTop; plan(after); $("#sheet").scrollTop = top; };
  const good = () => `<h2>${t("Ta cave est en ordre")}</h2><div class="sub">${t("Chaque bouteille est à sa place.")}</div>
    <div class="form mt"><button class="btn primary" type="button" id="tidyEnd">${t("Fermer")}</button></div>`;

  function plan(after) {
    const target = new Map(moves.map((m) => [m.bottle_id, m]));
    const shown = after ? S.bottles.map((b) => ({ ...b, ...target.get(b.id) })) : S.bottles;
    const zones = S.zones.filter((z) => S.bottles.some((b) => b.zone_id === z.id));
    $("#sheetBody").innerHTML = `<h2>${t("Remettre la cave en ordre")}</h2>
      <div class="sub">${moves.length ? `${moves.length} ${pl(moves.length, "bouteille à déplacer", "bouteilles à déplacer")}. ${t("Aucune ne bouge tant que tu ne commences pas.")}` : t("Rien à déplacer : elle est déjà en ordre.")}</div>
      <div class="tidy-top"><div class="seg two">${[[false, "Avant"], [true, "Après"]].map(([k, l]) => `<button type="button" data-after="${k ? 1 : ""}" aria-pressed="${after === k}" class="${after === k ? "on" : ""}">${t(l)}</button>`).join("")}</div></div>
      <div class="tidy mt">${zones.map((z) => zoneHTML(z, shown, still) + orderHTML(z)).join("")}</div>
      <p class="sub">${t("Chaque bouteille reste dans sa zone. Les prochaines que tu ajoutes suivront le même rangement.")}</p>
      <div class="form tidy-foot"><button class="btn primary" type="button" id="tidyGo" ${moves.length ? "" : "disabled"}>${t("Commencer")}</button></div>`;
    $$("[data-order]").forEach((o) => o.onclick = () => {
      const id = Number(o.dataset.zone), own = o.dataset.order === "own";
      own ? custom.add(id) : custom.delete(id);
      own ? redraw(after) : setOrder(id, o.dataset.order.split(",").filter(Boolean));
    });
    $$("[data-by]").forEach((c) => c.onclick = () => {
      const id = Number(c.parentElement.dataset.picks), k = c.dataset.by;
      const list = (S.zones.find((z) => z.id === id).sort_by || "").split(",").filter(Boolean);
      custom.add(id);
      setOrder(id, list.includes(k) ? list.filter((x) => x !== k) : [...list, k]);
    });
    $$("[data-after]").forEach((b) => b.onclick = () => redraw(!!b.dataset.after));
    $("#tidyGo").onclick = () => { started = [...new Set(moves.map((m) => m.zone_id))]; step(moves[0].bottle_id); };
  }

  function step(id) {
    const m = moves.find((x) => x.bottle_id === id), b = bottle(id), other = at(m);
    const z = S.zones.find((x) => x.id === m.zone_id), w = wineById(b.wine_id);
    const movable = new Set(moves.map((x) => x.bottle_id));
    const cell = (r, c, x) => {
      const cls = x?.id === id ? "sel" : r === m.row && c === m.col ? "goal" : x && !movable.has(x.id) ? "dim" : "";
      return (x && movable.has(x.id) ? slotHTML(x, `type="button" data-take="${x.id}"`) : slotHTML(x, "", "span")).replace('class="slot', `class="slot ${cls}`);
    };
    $("#sheetBody").innerHTML = `<div class="tidy-step"><div class="eyebrow">${t("Encore {n}", { n: moves.length })}</div><h2>${esc(wineTitle(w))} ${w.vintage || ""}</h2>
      <p>${t("Prends-la en {a}, pose-la en {b}.", { a: `<b>${placeOf(b)}</b>`, b: `<b>${placeOf(m)}</b>` })}
      ${other ? t("« {w} », qui s'y trouve, va en {a}.", { w: esc(wineTitle(wineById(other.wine_id))), a: `<b>${placeOf(b)}</b>` }) : ""}</p>
      <div class="tidy mt">${zoneHTML(z, S.bottles, cell)}</div>
      <p class="sub">${t("Tu peux toucher une autre bouteille pour commencer par elle.")}</p>
      <div class="form tidy-foot"><button class="btn primary" type="button" id="tidyDone">${t("C'est fait")}</button>
        <button class="btn ghost" type="button" id="tidyStop">${t("Continuer plus tard")}</button></div></div>`;
    $("#sheet").scrollTop = 0;
    $$("[data-take]").forEach((s) => s.onclick = () => step(Number(s.dataset.take)));
    $("#tidyStop").onclick = () => closeSheet();
    $("#tidyDone").onclick = (e) => send(e.currentTarget, async () => {
      await api(`/api/bottles/${id}/move`, "POST", { zone_id: m.zone_id, row: m.row, col: m.col });
      await reload();
      ({ moves } = await left());
      route(true);
      if (moves.length) step(moves[0].bottle_id);
      else { $("#sheetBody").innerHTML = good(); $("#tidyEnd").onclick = () => closeSheet(); }
      $("#tidyDone")?.focus({ preventScroll: true });
      $("#sheet").scrollTop = 0;
    });
  }

  openSheet("", () => plan(true));
  $("#sheet").setAttribute("aria-label", t("Remettre la cave en ordre"));
}

/* ---------- Cellar setup (side panel) ---------- */
// Changes stay drafts until « Enregistrer »: the panel and the plan behind it show them live.
const ZONE_MAX = 30;
let ZDRAFT = {};
// The plan behind shows unsaved drafts: it must be redrawn when the panel closes.
let ZPREVIEWED = false;
const zoneNow = (z) => ({ ...z, ...ZDRAFT[z.id] });
const zoneDirty = (z) => ["name", "kind", "rows", "cols"].some((k) => zoneNow(z)[k] !== z[k]);
const zoneLost = (z) => { const n = zoneNow(z); return S.bottles.filter((b) => b.zone_id === z.id && (b.row >= n.rows || b.col >= n.cols)).length; };

// Small map of the zone: places kept, places added, and bottles that would leave it.
function zoneMiniHTML(z) {
  const n = zoneNow(z);
  const R = Math.max(z.rows, n.rows), C = Math.max(z.cols, n.cols);
  const at = {};
  S.bottles.filter((b) => b.zone_id === z.id).forEach((b) => (at[`${b.row}-${b.col}`] = b));
  let cells = "";
  for (let r = 0; r < R; r++) {
    for (let c = 0; c < C; c++) {
      const b = at[`${r}-${c}`], w = b && wineById(b.wine_id);
      const inside = r < n.rows && c < n.cols;
      const cls = !inside ? (b ? "lost" : "gone") : r >= z.rows || c >= z.cols ? "new" : b ? "full" : "";
      cells += `<i class="${cls}"${w ? ` style="--wc:${wc(w)}"` : ""}></i>`;
    }
  }
  return `<div class="zmini${n.kind === "shelves" ? " shelves" : ""}" style="--cols:${C}" aria-hidden="true">${cells}</div>`;
}

function zoneEditHTML(z) {
  const n = zoneNow(z), lost = zoneLost(z), shelves = n.kind === "shelves";
  const used = S.bottles.filter((b) => b.zone_id === z.id).length;
  const step = (k, label) => `<div class="zstep"><span>${label}</span><div class="stepper">
      <button type="button" data-step="${k}" data-d="-1" aria-label="${t("{l} : moins", { l: label })}" ${n[k] <= 1 ? "disabled" : ""}>−</button>
      <output aria-live="polite">${n[k]}</output>
      <button type="button" data-step="${k}" data-d="1" aria-label="${t("{l} : plus", { l: label })}" ${n[k] >= ZONE_MAX ? "disabled" : ""}>+</button></div></div>`;
  return `<section class="zedit" data-zedit="${z.id}">
    <div class="zedit-head"><input type="text" name="name" value="${esc(n.name)}" aria-label="${t("Nom")}" maxlength="60">
      <button type="button" class="icon-btn" data-zdel aria-label="${t("Supprimer la zone")}"><svg viewBox="0 0 24 24"><path d="M4 7h16M9.5 7V4.5h5V7M6.5 7l1 13h9l1-13"/></svg></button></div>
    <div class="seg two"><button type="button" data-kind="grid" class="${shelves ? "" : "on"}">${t("Casier (grille)")}</button><button type="button" data-kind="shelves" class="${shelves ? "on" : ""}">${t("Clayettes")}</button></div>
    <div class="steppers">${step("rows", t(shelves ? "Clayettes" : "Lignes"))}${step("cols", t(shelves ? "Bouteilles par clayette" : "Colonnes"))}</div>
    ${zoneMiniHTML(z)}
    <p class="zedit-note${lost ? " warn" : ""}">${lost ? t("{n} bouteille(s) iront dans « À ranger ».", { n: lost }) : t("{p} places, {b} occupées", { p: n.rows * n.cols, b: used })}</p>
    <div class="grid2 zedit-foot" ${zoneDirty(z) ? "" : "hidden"}><button type="button" class="btn ghost" data-zreset>${t("Annuler")}</button><button type="button" class="btn primary" data-zsave>${t("Enregistrer")}</button></div>
  </section>`;
}

function caveSetupHTML() {
  return `<h2>${t("Configurer la cave")}</h2>
  <p class="sub">${t("Une zone = un casier (grille) ou une cave électrique (clayettes). Les places sont nommées A1, A2… (ligne, colonne).")}</p>
  <div class="zedits">${S.zones.length ? S.zones.map(zoneEditHTML).join("") : `<div class="empty">${t("Aucune zone pour l'instant.")}</div>`}</div>
  <div class="sheet-actions"><button type="button" class="btn wide" id="addZone"><svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg>${t("Ajouter une zone")}</button></div>`;
}

// The plan behind the panel, with the drafts applied.
function previewZone(z) {
  const sec = $(`#view .zone[data-zone-id="${z.id}"]`);
  ZPREVIEWED = true;
  if (sec) sec.outerHTML = zoneHTML(zoneNow(z), S.bottles.filter((b) => b.zone_id));
}
function renderBehind() {
  if (!location.hash.startsWith("#/cave")) return;
  route(true);
  ZPREVIEWED = false;
  S.zones.forEach((z) => ZDRAFT[z.id] && previewZone(z));
}

function openCaveSetup() {
  ZDRAFT = {};
  ZPREVIEWED = false;
  openSheet(caveSetupHTML(), bindCaveSetup);
  document.body.classList.add("side-open");
  $("#backdrop").classList.add("clear");
  SHEET_ONCLOSE = () => {
    ZDRAFT = {};
    document.body.classList.remove("side-open");
    if (!ZPREVIEWED || !location.hash.startsWith("#/cave")) return;
    ZPREVIEWED = false;
    route(true);
    $("#caveSetup")?.focus({ preventScroll: true });
  };
}
function refreshCaveSetup() { $("#sheetBody").innerHTML = caveSetupHTML(); bindCaveSetup($("#sheetBody")); }
function bindCaveSetup(el) {
  $$("[data-zedit]", el).forEach(bindZoneEdit);
  $("#addZone", el).onclick = (e) => send(e.currentTarget, async () => {
    await api("/api/zones", "POST", { name: t("Cave électrique"), kind: "shelves", rows: 8, cols: 12 });
    await reload(); refreshCaveSetup(); renderBehind();
    $$("[data-zedit]").pop()?.scrollIntoView({ behavior: "smooth", block: "nearest" });
    toast(t("Zone ajoutée"));
  });
}
function bindZoneEdit(sec) {
  const z = S.zones.find((x) => x.id === Number(sec.dataset.zedit));
  const redraw = (focus) => {
    const hadFocus = sec.contains(document.activeElement);
    sec.outerHTML = zoneEditHTML(z);
    const fresh = $(`[data-zedit="${z.id}"]`);
    bindZoneEdit(fresh);
    const f = focus && $(focus, fresh);
    if (hadFocus) (f && !f.disabled ? f : $("[data-step]:not(:disabled)", fresh))?.focus();
    previewZone(z);
  };
  const set = (patch, focus) => { ZDRAFT[z.id] = { ...ZDRAFT[z.id], ...patch }; redraw(focus); };
  $("[name=name]", sec).oninput = (e) => {
    ZDRAFT[z.id] = { ...ZDRAFT[z.id], name: e.target.value };
    $(".zedit-foot", sec).hidden = !zoneDirty(z);
    $("[data-zsave]", sec).disabled = !e.target.value.trim();
    previewZone(z);
  };
  $$("[data-step]", sec).forEach((b) => b.onclick = () => {
    const k = b.dataset.step, d = b.dataset.d;
    set({ [k]: Math.min(ZONE_MAX, Math.max(1, zoneNow(z)[k] + Number(d))) }, `[data-step="${k}"][data-d="${d}"]`);
  });
  $$("[data-kind]", sec).forEach((b) => b.onclick = () => set({ kind: b.dataset.kind }, `[data-kind="${b.dataset.kind}"]`));
  $("[data-zreset]", sec).onclick = () => { delete ZDRAFT[z.id]; redraw(); };
  $("[data-zsave]", sec).onclick = async () => {
    const n = zoneNow(z), lost = zoneLost(z);
    if (lost && !await ask(t("Réduire cette zone ?"), t("{n} bouteille(s) sortiront de la zone et iront dans « À ranger ».", { n: lost }), t("Réduire"))) return;
    try { await api(`/api/zones/${z.id}`, "PUT", { name: n.name.trim(), kind: n.kind, rows: n.rows, cols: n.cols }); }
    catch (e) { return toast(e.message, true); }
    delete ZDRAFT[z.id];
    await reload(); refreshCaveSetup(); renderBehind();
    toast(t("« {z} » enregistrée", { z: n.name.trim() }));
  };
  $("[data-zdel]", sec).onclick = async () => {
    if (!await ask(t("Supprimer cette zone ?"), t("Ses bouteilles iront dans « À ranger »."), t("Supprimer"), { danger: true })) return;
    try { await api(`/api/zones/${z.id}`, "DELETE"); } catch (e) { return toast(e.message, true); }
    delete ZDRAFT[z.id];
    await reload(); refreshCaveSetup(); renderBehind();
  };
}

/* ---------- Sheets ---------- */
// Element focused before the sheet opened: it gets the focus back when the sheet closes.
let SHEET_OPENER = null;
// Run once when the open panel closes (then forgotten): a panel that changed the page behind it tidies up.
let SHEET_ONCLOSE = null;
// Tells whether the open panel holds something typed that closing would lose.
let SHEET_DIRTY = null;
// Set by a panel opened from another one: closing it goes back there.
let SHEET_BACK = null;
// An open panel has its own history entry, so that Back closes it instead of leaving the page.
let SHEET_ENTRY = false;
function openSheet(html, bind) {
  PASTE_TARGET = null;
  SHEET_ONCLOSE = SHEET_DIRTY = SHEET_BACK = null;
  $("#backdrop").classList.remove("clear");
  if (!$("#sheet").classList.contains("on")) SHEET_OPENER = document.activeElement;
  if (!SHEET_ENTRY) { history.pushState({ sheet: true }, ""); SHEET_ENTRY = true; }
  $("#sheetBody").innerHTML = html;
  $("#sheet").setAttribute("aria-label", $("h2", $("#sheetBody"))?.textContent || "");
  $("#sheet").scrollTop = 0;
  $("#backdrop").classList.add("on"); $("#sheet").classList.add("on");
  $("#view").inert = $("#tabbar").inert = true;
  bind && bind($("#sheetBody"));
  // Keyboard users land in the sheet; on a phone, focusing a field would open the keyboard, so the sheet itself takes it.
  $("#sheet").focus({ preventScroll: true });
}
// `next`: the page to go to, which takes the place of the panel in the history.
function closeSheet(next) {
  PASTE_TARGET = null;
  const open = $("#sheet").classList.contains("on"), entry = SHEET_ENTRY;
  $("#backdrop").classList.remove("on"); $("#sheet").classList.remove("on");
  $("#view").inert = $("#tabbar").inert = false;
  if (open && SHEET_OPENER && document.contains(SHEET_OPENER)) SHEET_OPENER.focus({ preventScroll: true });
  SHEET_OPENER = null;
  const done = SHEET_ONCLOSE;
  SHEET_ONCLOSE = SHEET_DIRTY = SHEET_BACK = null;
  SHEET_ENTRY = false;
  if (next && next !== location.hash) location.replace(next);
  else if (entry) history.back();
  if (open && done) done();
}
// Closing by hand: asks first when something typed would be lost (false: still open while asking).
function dismissSheet() {
  if (SHEET_DIRTY?.()) {
    ask(t("Fermer sans enregistrer ?"), t("Ce que tu as saisi sera perdu."), t("Fermer"), { danger: true }).then((ok) => { if (ok) { SHEET_DIRTY = null; dismissSheet(); } });
    return false;
  }
  if (SHEET_BACK) { SHEET_BACK(); return true; }
  closeSheet();
  return true;
}
window.addEventListener("popstate", () => {
  const asking = $("#ask").open;
  if (asking) $("#ask").close(""); // Back answers no
  if (!SHEET_ENTRY) return;
  if (asking) return history.pushState({ sheet: true }, "");
  SHEET_ENTRY = false; // Back has already left the panel's entry
  if (!dismissSheet()) { history.pushState({ sheet: true }, ""); SHEET_ENTRY = true; }
});
// A link in the panel leads to a page: Back from there returns to the page behind the panel.
$("#sheetBody").addEventListener("click", (e) => {
  const a = e.target.closest('a[href^="#"]');
  if (!a || e.metaKey || e.ctrlKey || e.shiftKey) return;
  e.preventDefault();
  closeSheet(a.getAttribute("href"));
});
$("#sheetClose").onclick = dismissSheet;
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !$("#ask").open && $("#sheet").classList.contains("on")) { e.preventDefault(); dismissSheet(); } }); // or the same key would close the question it opens

// Phone: pull the sheet down to close it, like iOS sheets. Only when it is scrolled to the top,
// so pulling down inside a long form still scrolls it. On a computer the sheet is a side panel.
(() => {
  const sheet = $("#sheet");
  let y0 = null, t0 = 0, dy = 0;
  const reset = () => { sheet.style.transition = ""; sheet.style.transform = ""; sheet.style.opacity = ""; y0 = null; dy = 0; };
  sheet.addEventListener("touchstart", (e) => {
    if (matchMedia("(min-width: 1024px)").matches || e.touches.length !== 1 || sheet.scrollTop > 0) return;
    y0 = e.touches[0].clientY; t0 = performance.now(); dy = 0;
  }, { passive: true });
  sheet.addEventListener("touchmove", (e) => {
    if (y0 === null) return;
    dy = e.touches[0].clientY - y0;
    if (dy <= 0 || sheet.scrollTop > 0) { if (dy < 0) reset(); return; }
    e.preventDefault();
    sheet.style.transition = "none";
    sheet.style.transform = `translate(-50%, ${dy}px)`;
  }, { passive: false });
  sheet.addEventListener("touchend", () => {
    if (y0 === null) return;
    const fast = dy > 40 && dy / Math.max(1, performance.now() - t0) > 0.6;
    const far = dy > Math.min(140, sheet.offsetHeight * 0.25);
    reset();
    if (fast || far) dismissSheet();
  });
  sheet.addEventListener("touchcancel", reset);
})();
$("#backdrop").onclick = dismissSheet;

function openBottle(b) {
  const w = wineById(b.wine_id), z = S.zones.find((z) => z.id === b.zone_id);
  openSheet(`<div class="bottle-head">${slotHTML(b, "", "span")}<div><div class="eyebrow">${z ? esc(z.name) + " · " + slotName(z, b.row, b.col) : t("À ranger")}</div>
      <h2>${esc(wineTitle(w))}</h2><div class="sub">${esc(wineSub(w))}</div></div></div>
    <div class="mt">${badge(w)}</div>
    <div class="garde">${gardeSVG(w)}</div>
    <div class="sheet-actions">
      <button class="btn wine" data-a="drink">${t("Ouvrir cette bouteille")}</button>
      <div class="grid2"><button class="btn" data-a="move">${t("Déplacer")}</button><a class="btn" href="#/vin/${w.id}">${t("Voir la fiche")}</a></div>
      ${b.zone_id ? `<button class="btn ghost" data-a="unplace">${t("Retirer de sa place (à ranger)")}</button>` : ""}
    </div>`, (el) => {
    $("[data-a=drink]", el).onclick = () => openDrink(w, b);
    $("[data-a=move]", el).onclick = () => { ui.moving = b.id; const here = location.hash === "#/cave"; closeSheet("#/cave"); if (here) route(); };
    $("[data-a=unplace]", el)?.addEventListener("click", (e) => send(e.currentTarget, async () => { await api(`/api/bottles/${b.id}/move`, "POST", { zone_id: null }); await reload(); closeSheet(); route(); }));
  });
}

// The note given to a bottle: shared by « open a bottle », « drink it now » and the correction of a tasting.
const tastingFields = () => `<div class="range unrated"><div class="val" id="rv">${t("Sans note")}</div><input type="range" name="rating" aria-label="${t("Note sur 20")}" min="0" max="20" step="0.5" value="15"></div>
      <label class="f">${t("Impressions")}<textarea name="notes" placeholder="${t("Nez, bouche, finale, évolution…")}"></textarea></label>
      <div class="grid2"><label class="f">${t("Plat")}<input type="text" name="food" placeholder="${t("Côte de bœuf")}"></label>
        <label class="f">${t("Occasion")}<input type="text" name="occasion" placeholder="${t("Dîner entre amis")}"></label></div>
      <label class="f">${t("Date")}<input type="date" name="date" value="${today()}"></label>`;
function bindTasting(f, old) {
  let rated = false;
  const showRating = (n) => {
    f.rating.removeAttribute("aria-valuetext");
    $(".range", f).classList.remove("unrated");
    $("#rv", f).innerHTML = `${Number(n)}<small>/20</small>`;
  };
  // No rating is saved until the slider has been touched.
  f.rating.setAttribute("aria-valuetext", t("Sans note"));
  f.rating.oninput = f.rating.onclick = () => { rated = true; showRating(f.rating.value); };
  if (old) {
    ["notes", "food", "occasion"].forEach((k) => (f[k].value = old[k] ?? ""));
    f.date.value = old.date.slice(0, 10);
    if (old.rating != null) { f.rating.value = old.rating; showRating(old.rating); }
  }
  return {
    dirty: () => rated || [f.notes, f.food, f.occasion].some((i) => i.value.trim()),
    value: () => ({ rating: rated ? f.rating.value : old?.rating ?? null, notes: f.notes.value, food: f.food.value, occasion: f.occasion.value, date: f.date.value }),
  };
}
const bottlePlace = (x) => { const z = S.zones.find((z) => z.id === x.zone_id); return z ? `<b>${slotName(z, x.row, x.col)}</b> · ${esc(z.name)}` : t("À ranger"); };
const whichBottle = (bs, b) => `<fieldset class="which"><legend>${t("Quelle bouteille ?")}</legend><div class="locs">${bs.map((x) =>
  `<label class="loc"><input type="radio" name="bottle" value="${x.id}"${x === b ? " checked" : ""}><span>${bottlePlace(x)}</span></label>`).join("")}</div></fieldset>`;

function openDrink(w, bottle) {
  const bs = S.bottles.filter((b) => b.wine_id === w.id);
  let b = bottle || bs.find((x) => !x.zone_id) || bs[0];
  if (!b) return;
  const pick = !bottle && bs.length > 1;
  openSheet(`<div class="eyebrow">${t("Ouvrir une bouteille")}</div><h2>${esc(wineTitle(w))}</h2><div class="sub">${esc(wineSub(w))}${pick ? "" : ` · ${bottlePlace(b)}`}</div>
    <form class="form mt" id="drinkForm">
      ${pick ? whichBottle(bs, b) : ""}
      ${tastingFields()}
      <label class="toggle">${t("Offerte (pas de dégustation)")}<input type="checkbox" name="gifted"></label>
      <button class="btn wine" type="submit">${t("Valider")}</button></form>`, (el) => {
    const f = $("#drinkForm", el);
    const note = bindTasting(f);
    $$("[name=bottle]", f).forEach((i) => (i.onchange = () => (b = bs.find((x) => x.id === Number(i.value)))));
    SHEET_DIRTY = note.dirty;
    f.gifted.onchange = () => $$("textarea, input[type=range], [name=food], [name=occasion]", f).forEach((i) => (i.disabled = f.gifted.checked));
    f.onsubmit = (e) => {
      e.preventDefault();
      send($("[type=submit]", f), async () => {
        await api(`/api/bottles/${b.id}/drink`, "POST", { ...note.value(), gifted: f.gifted.checked });
        await reload(); closeSheet(); route();
        toast(t(f.gifted.checked ? "Bouteille offerte 🎁" : "Santé ! 🍷 Ajoutée au carnet"));
      });
    };
  });
}

// Corrects a tasting already in the journal. The bottle itself stays out of the cellar.
function openTasting(w, old) {
  openSheet(`<div class="eyebrow">${t("Modifier la dégustation")}</div><h2>${esc(wineTitle(w))}</h2><div class="sub">${esc(wineSub(w))}</div>
    <form class="form mt" id="tastingForm">
      ${tastingFields()}
      <button class="btn wine" type="submit">${t("Enregistrer")}</button>
      <button class="btn ghost danger" type="button" id="delTasting">${t("Supprimer la dégustation")}</button></form>`, (el) => {
    const f = $("#tastingForm", el);
    const note = bindTasting(f, old);
    f.date.required = true;
    const before = JSON.stringify(note.value());
    SHEET_DIRTY = () => JSON.stringify(note.value()) !== before;
    const done = async (msg) => { await reload(); closeSheet(); route(); toast(msg); };
    f.onsubmit = (e) => {
      e.preventDefault();
      send($("[type=submit]", f), async () => { await api(`/api/tastings/${old.id}`, "PUT", note.value()); await done(t("Dégustation mise à jour")); });
    };
    $("#delTasting", f).onclick = async (e) => {
      const btn = e.currentTarget;
      if (!await ask(t("Supprimer cette dégustation ?"), t("La bouteille ne reviendra pas en cave."), t("Supprimer"), { danger: true })) return;
      send(btn, async () => { await api(`/api/tastings/${old.id}`, "DELETE"); await done(t("Dégustation supprimée")); });
    };
  });
}

// « Place »: automatic, or slots tapped on the plan of the cellar, one per bottle.
// `wine()`: what the server needs to say where the automatic ones will go (null while the wine has no name).
const SLOT_WHY = {
  wine: () => t("avec les mêmes bouteilles"), appellation: (w) => t("à côté de tes {x}", { x: w.appellation }), region: (w) => t("à côté de tes {x}", { x: w.region }),
  color: (w) => ({ red: t("avec tes rouges"), white: t("avec tes blancs"), rose: t("avec tes rosés"), sparkling: t("avec tes effervescents"), sweet: t("avec tes liquoreux"), fortified: t("avec tes mutés") }[w.color]),
};
const placeName = (p) => slotName(null, p.row, p.col) + (S.zones.length > 1 ? ` · ${S.zones.find((z) => z.id === p.zone_id)?.name}` : "");
// `series`: the bottle is one of a series; `taken` are the slots chosen for the others, `suggest` asks for all of them.
function placePicker(box, picks, qty, wine, auto = () => true, series = null) {
  let open = !!series, hint = null, timer = 0, asked = 0;
  const same = (p, z, r, c) => p.zone_id === z && p.row === r && p.col === c;
  const draw = () => {
    picks.length = Math.min(picks.length, qty());
    const rest = qty() - picks.length, placed = S.bottles.filter((b) => b.zone_id);
    const next = auto() && hint ? hint.places : [], full = auto() && hint && !next.length;
    const list = picks.length ? picks : next.slice(0, 3), more = picks.length ? rest : Math.max(0, next.length - 3);
    const label = list.length ? list.map(placeName).join(", ") + (more ? ` + ${more}` : "") : t(auto() && !full ? "Automatique" : "À ranger");
    const why = picks.length ? "" : full ? t("Plus de place libre") : next.length ? [t("Automatique"), hint.why && SLOT_WHY[hint.why](hint.wine)].filter(Boolean).join(", ") : "";
    const at = document.activeElement, back = box.contains(at) && (at.dataset.zone ? `.slot[data-zone="${at.dataset.zone}"][data-r="${at.dataset.r}"][data-c="${at.dataset.c}"]` : ".place-line");
    const x = $$(".rack", box).map((k) => k.scrollLeft);
    box.innerHTML = `<button type="button" class="place-line" aria-expanded="${open}"><span>${t("Place")}</span><b>${esc(label)}${why ? `<small>${esc(why)}</small>` : ""}</b><svg viewBox="0 0 24 24" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg></button>
      ${open ? `<p class="sub">${t(qty() > 1 ? "Touche une place libre par bouteille." : "Touche une place libre.")}${qty() > 1 ? " " + t(auto() ? "Les autres seront rangées automatiquement." : "Les autres iront dans « À ranger ».") : ""}</p>
      ${S.zones.map((z) => zoneHTML(z, placed, (r, c, b) => {
        if (b) return slotHTML(b, "", "span").replace('class="slot', 'class="slot dim');
        if (series?.taken.some((p) => same(p, z.id, r, c))) return `<span class="slot empty dim"></span>`;
        const i = picks.findIndex((p) => same(p, z.id, r, c)), s = slotName(z, r, c);
        return `<button type="button" class="slot empty${i >= 0 ? " picked" : next.some((p) => same(p, z.id, r, c)) ? " target" : ""}" data-zone="${z.id}" data-r="${r}" data-c="${c}" aria-pressed="${i >= 0}" aria-label="${t("Place {s} vide", { s })}">${i < 0 ? "" : `<span class="yr">${s}</span>`}</button>`;
      })).join("")}` : ""}`;
    $$(".rack", box).forEach((k, i) => (k.scrollLeft = x[i] || 0));
    $(".place-line", box).onclick = () => { open = !open; draw(); };
    $$("button.slot", box).forEach((s) => (s.onclick = () => {
      const [z, r, c] = [s.dataset.zone, s.dataset.r, s.dataset.c].map(Number);
      const i = picks.findIndex((p) => same(p, z, r, c));
      if (i >= 0) picks.splice(i, 1);
      else { if (picks.length === qty()) picks.pop(); picks.push({ zone_id: z, row: r, col: c }); } // all placed: the last one moves
      refresh();
    }));
    if (back) $(back, box)?.focus({ preventScroll: true });
  };
  // Redraws, then asks where the bottles not placed by hand would go.
  const refresh = () => {
    draw();
    clearTimeout(timer);
    timer = setTimeout(async () => {
      const w = auto() && qty() > picks.length ? wine() : null, n = ++asked;
      const r = w && await (series ? series.suggest() : api("/api/places", "POST", { ...w.ask, quantity: qty(), places: picks })).catch(() => null);
      if (n !== asked) return; // a newer question is on its way
      hint = r && { ...r, wine: w };
      draw();
    }, 250);
  };
  box.classList.toggle("hide", !S.zones.length);
  refresh();
  return refresh;
}

function openAddBottles(w) {
  let n = 1;
  const picks = [];
  openSheet(`<div class="eyebrow">${t("Ajouter des bouteilles")}</div><h2>${esc(wineTitle(w))}</h2>
    <div class="form mt"><div class="toggle">${t("Nombre")}<div class="stepper"><button data-s="-1">−</button><output id="n">1</output><button data-s="1">+</button></div></div>
    <label class="toggle">${t("Ranger automatiquement dans les places libres")}<input type="checkbox" id="ap" checked></label>
    <div id="places"></div>
    <button class="btn primary" id="go">${t("Ajouter")}</button></div>`, (el) => {
    $$("[data-s]", el).forEach((b) => b.onclick = () => { n = Math.max(1, Math.min(48, n + Number(b.dataset.s))); $("#n", el).textContent = n; draw(); });
    const draw = placePicker($("#places", el), picks, () => n, () => ({ ask: { wine_id: w.id }, appellation: w.appellation, region: w.region, color: w.color }), () => $("#ap", el).checked);
    $("#ap", el).onchange = draw;
    $("#go", el).onclick = (e) => send(e.currentTarget, async () => { await api(`/api/wines/${w.id}/bottles`, "POST", { quantity: n, places: picks, auto_place: $("#ap", el).checked }); await reload(); closeSheet(); route(); toast(pl(n, "{n} bouteille ajoutée", "{n} bouteilles ajoutées")); });
  });
}

/* ---------- Wine form ---------- */
const SIZES = [[375, "37,5 cl"], [500, "50 cl"], [750, "75 cl"], [1500, "Magnum 1,5 L"], [3000, "Jéroboam 3 L"]];
// A size outside the list (imported wine) gets its own option: without it, the browser would pick the first one.
function sizeOptions(ml) {
  const size = Number(ml) || 750;
  const all = SIZES.some(([v]) => v === size) ? SIZES : [...SIZES, [size, sizeLabel(size)]].sort((a, b) => a[0] - b[0]);
  return all.map(([v, l]) => `<option value="${v}" ${v === size ? "selected" : ""}>${t(l)}</option>`).join("");
}
// Bottle size read by the AI: any plausible one, else the usual bottle.
const readSize = (ml) => (ml >= 100 && ml <= 30000 ? Math.round(ml) : 750);
const norm = (x) => String(x || "").normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase().replace(/[^a-z0-9]/g, "");
// The AI may read « La Tâche » as the appellation one day, as the wine name too the next: without a name, the appellation is the name.
function sameWine(x, r) {
  const cru = (v) => norm(plain(v).replace(/\b(aoc|aop|docg?|dop|igp|igt)\b/g, "")).replace(/(grand|premier|1er)cru/g, "");
  const [xn, rn, xa, ra] = [cru(x.name), cru(r.name), cru(x.appellation), cru(r.appellation)];
  return !!norm(x.producer) && norm(x.producer) === norm(r.producer) && Number(x.vintage || 0) === Number(r.vintage || 0)
    && (!x.color || !r.color || x.color === r.color) && Number(x.size_ml || 750) === Number(r.size_ml || 750)
    && (((xn || xa) === (rn || ra) && !(xn && rn && xa && ra && xa !== ra)) || (!xn && !rn && (!xa || !ra)));
}
const findSame = (r) => S.wines.find((x) => sameWine(x, r));
// Merging is final: a page without an appellation may match two wines that do not match each other, and then neither is offered.
const twinsOf = (w) => S.wines.filter((x) => x.id !== w.id && sameWine(x, w)).filter((x, _, all) => all.every((y) => y === x || sameWine(x, y)));
const named = (o) => o.producer || o.name || o.appellation;
// `from.series`: a bottle of a series; saving goes back to the list, nothing is sent yet.
// `from.tasting`: the wine is drunk now. The form is then about the note; the wine itself is folded away.
function openWineForm(w, place, scanFile, from) {
  const editing = !!w, tasting = !!from?.tasting, series = from?.series;
  const d = w ? { ...w } : { color: "red", size_ml: 750, garde_source: "auto", ...(from?.prefill || {}) };
  // A window proposed by the sommelier is kept as is (shown as an AI estimate).
  if (!w && from?.prefill?.drink_from) d.garde_source = from.prefill.garde_source || "ai";
  let qty = 1, gardeTouched = d.garde_source !== "auto";
  const field = (name, label, type = "text", attrs = "") => `<label class="f">${t(label)}<input type="${type}" name="${name}" value="${esc((name === "price" ? cents(d.price) : d[name]) ?? "")}" ${attrs}></label>`;
  const aiPart = `<button type="button" class="btn ai hide" id="aiBtn">${t("Lire l'étiquette")}</button>
        <p id="phHint">${t(d.photo ? "Touche la photo pour la changer." : scanFile ? "Lecture en cours…" : isDesktop() ? "Ajoute une photo de l'étiquette (facultatif) : clique, colle ou glisse une image." : "Photographie l'étiquette (facultatif).")}</p>`;
  openSheet(`${editing ? `<div class="eyebrow">${t("Modifier")}</div>` : ""}<h2>${editing ? esc(wineTitle(w)) : t(tasting ? "À déguster" : series ? "Vérifier la fiche" : "Ajouter à la cave")}</h2>
  <form class="form mt" id="wf" autocomplete="off">
    <div class="photo-pick"><button type="button" class="ph" id="ph">${d.photo ? `<img src="/photos/${d.photo}" alt="">` : `<svg viewBox="0 0 24 24"><path d="M4 8h3l2-3h6l2 3h3v11H4z"/><circle cx="12" cy="13" r="3.5"/></svg>`}</button>
      <div>${tasting ? `<b class="id-title" id="idTitle"></b><p id="idSub"></p>` : aiPart}</div></div>
    <div id="aiNote"></div>
    ${tasting ? `<details class="fix" id="fix"${scanFile ? "" : " open"}><summary>${t("Corriger la fiche")}</summary><div class="form"><div>${aiPart}</div>` : ""}

    <div class="seg" id="colors">${Object.entries(COLORS).map(([k, c]) => `<button type="button" data-c="${k}" class="${d.color === k ? "on" : ""}"><i class="dot" style="--wc:${c.css}"></i>${c.label}</button>`).join("")}</div>
    ${field("producer", "Domaine / Château")}
    ${field("name", "Cuvée")}
    <div class="grid2">${field("appellation", "Appellation")}${field("vintage", "Millésime", "number", 'inputmode="numeric" min="1900" max="2100" placeholder="NM"')}</div>
    <div class="grid2">${field("region", "Région")}${field("country", "Pays")}</div>
    ${field("grapes", "Cépages")}
    ${tasting ? `</div></details><div class="hide">` : ""}

    <div class="fieldset-title">${t("Garde")} <button type="button" class="btn small" id="suggest">${t("Suggestion")}</button></div>
    <div class="grid3">${field("drink_from", "Dès", "number", 'inputmode="numeric"')}${field("drink_peak", "Apogée", "number", 'inputmode="numeric"')}${field("drink_until", "Jusqu'à", "number", 'inputmode="numeric"')}</div>
    <div class="garde" id="gardePreview"></div>

    <div class="fieldset-title">${t("Achat")}</div>
    <div class="grid2">${field("price", t("Prix ({c} / btl)", { c: currencySign() }), "number", 'inputmode="decimal" step="0.01"')}
      <label class="f">${t("Format")}<select name="size_ml">${sizeOptions(d.size_ml)}</select></label></div>
    <div class="grid2">${field("purchased_from", "Où")}${field("purchased_at", "Quand", "date")}</div>
    ${tasting ? `</div><div class="form hide" id="known"></div>${tastingFields()}` : `<label class="f">${t("Notes")}<textarea name="notes" placeholder="${t("Conseil du caviste, occasion prévue…")}">${esc(d.notes || "")}</textarea></label>`}

    ${editing || tasting || series ? "" : `<div class="ai-note hide" id="known"></div>
      <div class="toggle">${t("Nombre de bouteilles")}<div class="stepper"><button type="button" data-s="-1">−</button><output id="qty">1</output><button type="button" data-s="1">+</button></div></div>
      <div id="places"></div>`}
    <button class="btn ${tasting ? "wine" : "primary"}" type="submit">${t(editing || series ? "Enregistrer" : tasting ? "Ajouter au carnet" : "Ajouter à la cave")}</button>
  </form>`, (el) => {
    const f = $("#wf", el);
    const val = () => { const o = {}; ["producer", "name", "appellation", "vintage", "region", "country", "grapes", "drink_from", "drink_peak", "drink_until", "price", "size_ml", "purchased_from", "purchased_at", "notes"].forEach((k) => (o[k] = f[k].value)); o.color = d.color; o.photo = d.photo; o.garde_source = d.garde_source; if (tasting) o.notes = ""; return o; }; // there, « notes » is the tasting's
    const preview = () => { const o = val(); $("#gardePreview", el).innerHTML = o.drink_from && o.drink_until ? gardeSVG({ ...o, drink_from: +o.drink_from, drink_peak: +o.drink_peak || null, drink_until: +o.drink_until, vintage: +o.vintage || null }) : ""; };
    const autoGarde = (force) => {
      if (gardeTouched && !force) return;
      const g = guessGarde({ ...val(), color: d.color });
      f.drink_from.value = g.drink_from; f.drink_peak.value = g.drink_peak; f.drink_until.value = g.drink_until;
      d.garde_source = "auto"; preview();
    };
    $$("#colors button", el).forEach((b) => b.onclick = () => { d.color = b.dataset.c; $$("#colors button", el).forEach((x) => x.classList.toggle("on", x === b)); autoGarde(); drawPlaces && drawPlaces(); });
    ["vintage", "appellation", "region", "grapes"].forEach((k) => f[k].addEventListener("change", () => autoGarde()));
    ["drink_from", "drink_peak", "drink_until"].forEach((k) => f[k].addEventListener("input", () => { gardeTouched = true; d.garde_source = "manual"; preview(); }));
    $("#suggest", el).onclick = () => { gardeTouched = false; autoGarde(true); };
    if (!editing) autoGarde(); else preview();
    const before = JSON.stringify(val());
    const note = tasting && bindTasting(f);
    SHEET_DIRTY = () => JSON.stringify(val()) !== before || (tasting && note.dirty());
    if (d.photo && S.ai) $("#aiBtn", el).classList.remove("hide");

    $$("[data-s]", el).forEach((b) => b.onclick = () => { qty = Math.max(1, Math.min(48, qty + Number(b.dataset.s))); $("#qty", el).textContent = qty; drawPlaces(); });
    const picks = place ? [place] : [];
    const adding = !editing && !tasting && !series;
    const picker = adding && placePicker($("#places", el), picks, () => qty, () => { const o = val(); return named(o) ? { ask: known ? { wine_id: known.id } : o, ...o } : null; });
    const drawPlaces = adding && (() => { showKnown(); picker(); });
    if (drawPlaces) ["input", "change"].forEach((e) => f.addEventListener(e, drawPlaces));

    // Photo: resized on the phone before upload
    const usePhoto = async (file) => {
      $("#ph", el).innerHTML = `<img src="${URL.createObjectURL(file)}" alt="">`;
      const data = await shrink(file, 1400);
      const { photo } = await api("/api/photo", "POST", { data });
      d.photo = photo;
      if (!S.ai) return;
      $("#aiBtn", el).classList.remove("hide");
      $("#phHint", el).textContent = t("L'IA peut pré-remplir la fiche (1 appel).");
    };
    $("#ph", el).onclick = () => pickPhoto(async (file) => { try { await usePhoto(file); } catch (e) { toast(e.message, true); } });
    // Image pasted or dropped while the form is open: it becomes the form's photo.
    PASTE_TARGET = async (file) => { try { await usePhoto(file); } catch (e) { toast(e.message, true); } };

    const runAI = async () => {
      const btn = $("#aiBtn", el);
      btn.disabled = true; btn.innerHTML = `<span class="spinner"></span> ${t("Lecture…")}`;
      $("#aiNote", el).innerHTML = `<div class="ai-note">${t(tasting ? "L'IA lit l'étiquette (~20 s). Tu peux déjà noter." : "L'IA lit l'étiquette et estime la garde… (~20 s)")}</div>`;
      try {
        const r = await api("/api/ai/label", "POST", { photo: d.photo, lang: LANG });
        ["producer", "name", "appellation", "vintage", "region", "country", "grapes", "drink_from", "drink_peak", "drink_until"].forEach((k) => { if (r[k] != null && r[k] !== "") f[k].value = r[k]; });
        if (r.size_ml) f.size_ml.innerHTML = sizeOptions(readSize(r.size_ml));
        if (r.color) { d.color = r.color; $$("#colors button", el).forEach((x) => x.classList.toggle("on", x.dataset.c === r.color)); }
        if (r.drink_from) { d.garde_source = "ai"; gardeTouched = true; }
        preview();
        if (tasting) { $("#aiNote", el).innerHTML = ""; showWine(); }
        else $("#aiNote", el).innerHTML = `<div class="ai-note">${t("Fiche pré-remplie, vérifie avant d'enregistrer.")}${r.garde_note ? "<br>" + esc(r.garde_note) : ""}</div>`;
        if (!editing && !tasting && !series) drawPlaces();
      } catch (e) { $("#aiNote", el).innerHTML = ""; toast(e.message, true); }
      btn.disabled = false; btn.textContent = t("Relire l'étiquette");
    };
    let reading = null;
    $("#aiBtn", el).onclick = () => { reading = runAI().finally(() => (reading = null)); };

    // Drunk now: the wine in two lines, and what to do when it is already known.
    let known = null;
    const showWine = () => {
      const o = val(), same = findSame(o);
      $("#idTitle", el).textContent = named(o) ? wineTitle(o) : t(reading ? "Lecture en cours…" : "Quel vin ?");
      $("#idSub", el).textContent = named(o) ? wineSub(o) : "";
      if (same === known) return;
      known = same;
      const bs = same ? S.bottles.filter((b) => b.wine_id === same.id) : [], box = $("#known", el);
      box.classList.toggle("hide", !same);
      box.innerHTML = same ? `<div class="ai-note">${t("Tu connais déjà ce vin : la note ira sur sa fiche.")}</div>
        ${bs.length ? `<label class="toggle">${t("Elle vient de ma cave")}<input type="checkbox" name="mine"></label>` : ""}
        ${bs.length > 1 ? `<div class="hide" id="mineWhich">${whichBottle(bs, bs[0])}</div>` : ""}` : "";
      if (bs.length > 1) f.mine.onchange = () => $("#mineWhich", el).classList.toggle("hide", !f.mine.checked);
    };
    if (tasting) f.addEventListener("input", showWine);
    // Added to the cellar: a wine already there gets the bottles, unless a page of its own is asked for.
    let separate = false;
    const showKnown = () => {
      const same = findSame(val());
      known = separate ? null : same;
      $("#known", el).classList.toggle("hide", !same);
      $("#known", el).innerHTML = same ? `${t(separate ? "Une nouvelle fiche sera créée." : "Tu as déjà ce vin ({n} en cave). L'ajout ira sur sa fiche, sans la modifier.", { n: same.in_cellar })}
        <br><button type="button" class="link" id="knownSwitch">${t(separate ? "Utiliser la fiche existante" : "Créer une fiche séparée")}</button>` : "";
      if (same) $("#knownSwitch", el).onclick = () => { separate = !separate; drawPlaces(); };
      $("[type=submit]", f).textContent = t(known ? "Ajouter à ce vin" : "Ajouter à la cave");
    };
    if (adding) showKnown();

    // Scan mode: photo taken on opening → automatic upload + reading
    if (scanFile) reading = (async () => {
      $("#aiNote", el).innerHTML = `<div class="ai-note"><span class="spinner" style="display:inline-block;vertical-align:-3px;margin-right:6px"></span>${t("Envoi de la photo…")}</div>`;
      try { await usePhoto(scanFile); if (S.ai) await runAI(); else $("#aiNote", el).innerHTML = ""; }
      catch (e) { $("#aiNote", el).innerHTML = ""; toast(e.message, true); }
      reading = null;
      if (tasting && document.contains(f)) { showWine(); if (!named(val())) $("#fix", el).open = true; }
    })();
    if (tasting) showWine();

    f.onsubmit = (e) => {
      e.preventDefault();
      if (tasting) return send($("[type=submit]", f), async () => {
        const btn = $("[type=submit]", f);
        if (reading) { btn.textContent = t("Lecture en cours…"); await reading; btn.textContent = t("Ajouter au carnet"); }
        if (!document.contains(f)) return; // closed while the label was being read
        const body = val();
        if (!named(body)) { $("#fix", el).open = true; throw new Error(t("Donne au moins un domaine, une cuvée ou une appellation")); }
        let id = known?.id;
        if (f.mine?.checked) await api(`/api/bottles/${f.bottle?.value || S.bottles.find((b) => b.wine_id === id).id}/drink`, "POST", note.value());
        else if (known) await api(`/api/wines/${id}/tastings`, "POST", note.value());
        else ({ id } = await api("/api/wines", "POST", { ...body, tasting: note.value() }));
        await reload(); closeSheet(`#/vin/${id}`); route();
        toast(t("Santé ! 🍷 Ajoutée au carnet"));
      });
      const body = val();
      if (!body.producer && !body.name && !body.appellation) return toast(t("Donne au moins un domaine, une cuvée ou une appellation"), true);
      if (series) { Object.assign(series, { data: body, status: "ok" }); return openSeries(); }
      send($("[type=submit]", f), async () => {
        if (editing) { await api(`/api/wines/${w.id}`, "PUT", body); await reload(); closeSheet(); route(); toast(t("Fiche mise à jour")); return; }
        const add = { quantity: qty, places: picks };
        const { id } = known || await api("/api/wines", "POST", { ...body, ...add });
        if (known) await api(`/api/wines/${id}/bottles`, "POST", add);
        if (from?.shopItem) await api(`/api/shopping/items/${from.shopItem}`, "PUT", { status: "bought", wine_id: id });
        await reload(); closeSheet(`#/vin/${id}`); route();
        toast(pl(qty, "{n} bouteille ajoutée", "{n} bouteilles ajoutées") + " 🍷");
      });
    };
  });
}

function shrink(file, max) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => {
      const k = Math.min(1, max / Math.max(img.width, img.height));
      const c = document.createElement("canvas");
      c.width = Math.round(img.width * k); c.height = Math.round(img.height * k);
      const ctx = c.getContext("2d");
      // White background: a pasted image is often a transparent PNG, which would turn black as a JPEG.
      ctx.fillStyle = "#fff"; ctx.fillRect(0, 0, c.width, c.height);
      ctx.drawImage(img, 0, 0, c.width, c.height);
      URL.revokeObjectURL(img.src);
      resolve(c.toDataURL("image/jpeg", 0.85));
    };
    img.onerror = () => reject(new Error("Image illisible"));
    img.src = URL.createObjectURL(file);
  });
}

/* ---------- Several bottles in a row ---------- */
// Photos one after the other; the AI reads them meanwhile, one at a time (the server takes one request at once).
// Nothing enters the cellar before « put away ». Kept on the device: a phone may reload the page while the camera is open.
// Item: { id, photo, status: send | unsent | wait | read | ok | error, data (wine fields), qty, picks (slots chosen), hint (suggested),
//         sent (bottles of that wine before we sent ours, and how many we sent: see putSeriesAway) }
let SERIES = (() => { try { return JSON.parse(localStorage.getItem("apogee.series")) || []; } catch { return []; } })();
let SERIES_READING = false, SERIES_SAVING = false, SERIES_ASKED = 0;
const seriesReady = () => SERIES.filter((it) => it.status === "ok" && named(it.data));
const seriesPlaces = (it) => [...it.picks, ...(it.hint?.places || [])].slice(0, it.qty);
function saveSeries() {
  const kept = SERIES.filter((it) => it.photo).map(({ id, photo, status, data, qty, picks, sent }) => ({ id, photo, status: status === "read" ? "wait" : status, data, qty, picks, sent }));
  try { localStorage.setItem("apogee.series", JSON.stringify(kept)); } catch { /* private browsing: the series lives in memory */ }
}
// Another tab changed the series: take it as it is there, except the photos this tab is still sending or reading.
addEventListener("storage", (e) => {
  if (e.key !== "apogee.series" || SERIES_SAVING) return;
  const mine = (id) => SERIES.find((x) => x.id === id);
  const kept = JSON.parse(e.newValue || "[]").map((k) => { const it = mine(k.id); return !it ? k : it.status === "read" ? it : Object.assign(it, k); });
  SERIES = [...kept, ...SERIES.filter((x) => !x.photo)];
  drawSeries();
});
const slotFree = (p) => S.zones.some((z) => z.id === p.zone_id && p.row < z.rows && p.col < z.cols) && !S.bottles.some((b) => b.zone_id === p.zone_id && b.row === p.row && b.col === p.col);
// Where all the bottles of the series would go, together. `picks` is changed in place: the open plan holds the same array.
async function askSeriesPlaces() {
  const n = ++SERIES_ASKED, items = seriesReady();
  items.forEach((it) => it.picks.splice(0, Infinity, ...it.picks.filter(slotFree).slice(0, it.qty)));
  const wines = items.map((it) => ({ ...(findSame(it.data) ? { wine_id: findSame(it.data).id } : it.data), quantity: it.qty, places: it.picks }));
  const r = wines.length ? await api("/api/places", "POST", { wines }).catch(() => null) : null;
  if (n === SERIES_ASKED) items.forEach((it, i) => (it.hint = r?.wines[i] || null));
}
async function refreshSeries() { saveSeries(); drawSeries(); await askSeriesPlaces(); drawSeries(); }

async function addToSeries(files) {
  const items = files.map((file, i) => ({ id: `${Date.now()}-${i}`, file, url: URL.createObjectURL(file), status: "send", data: {}, qty: 1, picks: [] }));
  SERIES.push(...items);
  drawSeries();
  for (const it of items) await sendSeriesPhoto(it);
}
async function sendSeriesPhoto(it) {
  it.status = "send"; drawSeries();
  const data = await shrink(it.file, 1400).catch((e) => { SERIES = SERIES.filter((x) => x !== it); toast(e.message, true); });
  if (data) try {
    it.photo = (await api("/api/photo", "POST", { data })).photo;
    it.status = "wait";
    URL.revokeObjectURL(it.url);
    delete it.file;
  } catch (e) { it.status = "unsent"; toast(e.message, true); } // kept: a tap sends it again
  saveSeries(); drawSeries();
  readSeries();
}
async function readSeries() {
  if (SERIES_READING) return;
  SERIES_READING = true;
  let it;
  while ((it = SERIES.find((x) => x.status === "wait"))) {
    it.status = "read"; drawSeries();
    try {
      const r = await readLabel(it.photo);
      const data = { color: "red", size_ml: readSize(r.size_ml), photo: it.photo };
      ["producer", "name", "appellation", "vintage", "region", "country", "grapes", "color", "drink_from", "drink_peak", "drink_until"].forEach((k) => { if (r[k] != null && r[k] !== "") data[k] = r[k]; });
      data.garde_source = data.drink_from ? "ai" : "auto";
      if (!data.drink_from) Object.assign(data, guessGarde(data));
      it.data = data; it.status = named(data) ? "ok" : "error";
      // The same label twice: one line, one more bottle. Not while the series is being put away: that line may be gone already.
      const twin = !SERIES_SAVING && SERIES.find((x) => x !== it && x.status === "ok" && sameWine(x.data, data));
      if (twin && SERIES.includes(it)) { twin.qty = Math.min(48, twin.qty + it.qty); SERIES = SERIES.filter((x) => x !== it); toast(t("Même vin : {n} bouteilles", { n: twin.qty })); }
    } catch (e) { it.status = "error"; it.data = { photo: it.photo }; toast(e.message, true); }
    await refreshSeries();
  }
  SERIES_READING = false;
}
// Another reading may be running (a form, another phone): wait for its turn.
async function readLabel(photo) {
  for (let tries = 0; ; tries++) {
    try { return await api("/api/ai/label", "POST", { photo, lang: LANG }); }
    catch (e) { if (e.status !== 429 || tries >= 30) throw e; }
    await new Promise((ok) => setTimeout(ok, 3000));
  }
}

const shootSeries = () => (isDesktop() ? pickPhoto(addToSeries, true) : pickPhoto((file) => addToSeries([file])));
function openSeries() {
  openSheet(`<h2>${t("Plusieurs bouteilles")}</h2><div id="series"></div>`, () => {
    PASTE_TARGET = (file) => addToSeries([file]);
    refreshSeries();
    readSeries();
  });
}
function seriesRow(it) {
  const ok = it.status === "ok", busy = ["send", "wait", "read"].includes(it.status), places = seriesPlaces(it);
  const title = ok ? wineTitle(it.data) : t({ send: "Envoi de la photo…", wait: "En attente", read: "Lecture en cours…", error: "À compléter", unsent: "Photo pas envoyée" }[it.status]);
  const sub = ok ? [wineSub(it.data), findSame(it.data) ? t("déjà dans ta cave") : ""].filter(Boolean).join(" · ") : it.status === "error" ? t("L'étiquette n'a pas pu être lue.") : it.status === "unsent" ? t("Touche pour réessayer.") : "";
  const where = places.length ? places.slice(0, 3).map(placeName).join(", ") + (it.qty > 3 ? ` + ${it.qty - 3}` : "") : t(it.hint ? "À ranger" : "Automatique");
  const key = (act) => `data-act="${act}" data-id="${it.id}"${SERIES_SAVING ? " disabled" : ""}`;
  return `<li><img src="${it.photo ? `/photos/${it.photo}` : it.url}" alt="">
    <div class="ser-main"><button type="button" class="ser-wine" ${busy ? "disabled" : key("edit")}><b>${it.status === "read" ? `<span class="spinner"></span>` : ""}${esc(title)}</b>${sub ? `<small>${esc(sub)}</small>` : ""}</button>
      ${ok ? `<div class="ser-foot"><button type="button" class="link" ${key("place")} aria-label="${esc(`${t("Place")} : ${where}`)}">${esc(where)}</button>
        <div class="stepper"><button type="button" ${key("less")} aria-label="${t("Moins")}">−</button><output>${it.qty}</output><button type="button" ${key("more")} aria-label="${t("Plus")}">+</button></div></div>` : ""}</div>
    <button type="button" class="ser-drop" ${key("drop")} aria-label="${t("Retirer")}"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="m6 6 12 12M18 6 6 18"/></svg></button></li>`;
}
function drawSeries() {
  const box = $("#series");
  if (!box) return; // the reading goes on while the panel is closed
  const ready = seriesReady(), n = ready.reduce((s, it) => s + it.qty, 0), at = document.activeElement?.dataset || {};
  box.innerHTML = `${SERIES.length ? `<ul class="series">${SERIES.map(seriesRow).join("")}</ul>`
    : `<p class="sub">${t("Photographie tes étiquettes à la suite. Tu vérifies et tu ranges tout à la fin.")}</p>`}
    <div class="ser-bar">${isDesktop() ? `<button type="button" class="btn wide" id="serShoot">${t("Ajouter des photos")}</button>`
      : `<button type="button" class="btn" id="serShoot">${t("Photo suivante")}</button><button type="button" class="btn" id="serMany">${t("Galerie")}</button>`}
      ${n ? `<button type="button" class="btn primary wide" id="serGo"${SERIES_SAVING ? " disabled" : ""}>${pl(n, "Ranger {n} bouteille", "Ranger {n} bouteilles")}</button>` : ""}</div>`;
  if (at.act) $(`[data-act="${at.act}"][data-id="${at.id}"]`, box)?.focus({ preventScroll: true });
  $("#serShoot", box).onclick = shootSeries;
  $("#serMany", box)?.addEventListener("click", () => pickPhoto(addToSeries, true));
  $("#serGo", box)?.addEventListener("click", putSeriesAway);
  $$("[data-act]", box).forEach((b) => (b.onclick = async () => {
    const it = SERIES.find((x) => x.id === b.dataset.id), act = b.dataset.act;
    if (it.status === "unsent" && act === "edit") return sendSeriesPhoto(it);
    if (act === "edit") { openWineForm(null, null, null, { prefill: { ...it.data, photo: it.photo }, series: it }); SHEET_BACK = openSeries; return; }
    if (act === "place") return openSeriesPlace(it);
    if (act === "drop") { if (!await ask(t("Retirer cette bouteille de la série ?"), "", t("Retirer"), { danger: true })) return; SERIES = SERIES.filter((x) => x !== it); }
    else it.qty = Math.max(1, Math.min(48, it.qty + (act === "more" ? 1 : -1)));
    refreshSeries();
  }));
}
function openSeriesPlace(it) {
  openSheet(`<div class="eyebrow">${t("Place")}</div><h2>${esc(wineTitle(it.data))}</h2><div class="form mt"><div id="places"></div><button type="button" class="btn primary" id="placeOk">${t("Valider")}</button></div>`, (el) => {
    const taken = SERIES.filter((x) => x !== it).flatMap((x) => x.picks);
    placePicker($("#places", el), it.picks, () => it.qty, () => ({ ...it.data }), () => true, { taken, suggest: async () => { await askSeriesPlaces(); return it.hint; } });
    $("#placeOk", el).onclick = openSeries;
  });
  SHEET_BACK = openSeries;
}
async function putSeriesAway() {
  if (SERIES_SAVING) return;
  SERIES_SAVING = true;
  let n = 0, current;
  try {
    await reload(); // slots taken and bottles added since, here or elsewhere
    await askSeriesPlaces();
    drawSeries();
    for (const it of seriesReady()) {
      const known = findSame(it.data), have = known ? known.in_cellar + known.drunk : 0;
      // An earlier try may have worked with its answer lost on the way: those bottles are not added twice.
      const left = it.qty - (it.sent && have >= it.sent.have + it.sent.qty ? it.sent.qty : 0);
      if (left > 0) {
        const body = { quantity: left, places: seriesPlaces(it).slice(0, left) };
        current = it; it.sent = { have, qty: left }; saveSeries();
        if (known) await api(`/api/wines/${known.id}/bottles`, "POST", body);
        else await api("/api/wines", "POST", { ...it.data, ...body });
      }
      n += it.qty;
      SERIES = SERIES.filter((x) => x !== it); // saved: a failure on the next one keeps only the others
      saveSeries();
      await reload();
    }
  } catch (e) {
    if (e.status && current) delete current.sent; // refused: nothing was added
    toast(e.message, true);
  }
  SERIES_SAVING = false;
  if (!SERIES.length && $("#series")) closeSheet("#/cave"); else refreshSeries();
  route();
  if (n) toast(pl(n, "{n} bouteille ajoutée", "{n} bouteilles ajoutées") + " 🍷");
}

/* ---------- Startup ---------- */
// « + » and « Scan »: first say what the bottle is for, then take the photo.
const isDesktop = () => matchMedia("(min-width: 1024px)").matches;
// `many`: several images from the gallery, instead of the camera.
function pickPhoto(cb, many = false) {
  const inp = $("#fileInput");
  inp.value = "";
  inp.multiple = many;
  if (many) inp.removeAttribute("capture"); else inp.setAttribute("capture", "environment");
  inp.onchange = () => inp.files[0] && cb(many ? [...inp.files] : inp.files[0]);
  inp.click();
}
function startScan(from) { pickPhoto((file) => openWineForm(null, null, file, from)); }
function openAddChooser() {
  const choice = (id, title, sub) => `<button type="button" id="${id}"><span><b>${t(title)}</b><small>${t(sub)}</small></span><svg viewBox="0 0 24 24" aria-hidden="true"><path d="m9 6 6 6-6 6"/></svg></button>`;
  openSheet(`<h2>${t("Ajouter un vin")}</h2>
    <div class="choices">
      ${choice("chCellar", "Une bouteille", "Je la range dans ma cave")}
      ${S.ai ? choice("chSeries", "Plusieurs bouteilles", SERIES.length ? "Reprendre la série en cours" : "J'enchaîne les photos, je range à la fin") : ""}
      ${choice("chTaste", "À déguster", "Je la bois maintenant et je la note")}
      ${S.ai ? choice("chManual", "Saisir à la main", "Sans photo, pour ma cave") : ""}</div>
    ${S.ai ? `<p class="sub mt">${t("L'IA lit l'étiquette sur ta photo. Tu vérifies avant d'enregistrer.")}</p>` : ""}
    ${S.ai && isDesktop() ? `<p class="sub">${t("Astuce : tu peux aussi coller (⌘V / Ctrl+V) ou glisser une image d'étiquette n'importe où dans Kve.")}</p>` : ""}`, (el) => {
    const from = { tasting: true };
    $("#chCellar", el).onclick = () => { if (!S.ai) return openWineForm(null); closeSheet(); startScan(); };
    $("#chTaste", el).onclick = () => { if (!S.ai) return openWineForm(null, null, null, from); closeSheet(); startScan(from); };
    // The photos are asked for in the same tap: a browser allows it only then. No camera forced here: the phone offers the gallery too.
    if (S.ai) $("#chSeries", el).onclick = () => { const first = !SERIES.length; openSeries(); if (first) pickPhoto(addToSeries, true); };
    if (S.ai) $("#chManual", el).onclick = () => openWineForm(null);
  });
}
// Paste (⌘V / Ctrl+V) or drop a label image: it replaces the photo of the open form,
// otherwise it opens a new wine with that photo, read by the AI if enabled (like a scan).
let PASTE_TARGET = null;
const imageIn = (files) => [...(files || [])].find((f) => f.type.startsWith("image/"));
function takeImage(file) {
  if ($("#tabbar").hidden) return; // sign-in screen
  if (PASTE_TARGET) PASTE_TARGET(file); else openWineForm(null, null, file);
}
document.addEventListener("paste", (e) => {
  const file = imageIn(e.clipboardData?.files);
  if (file) { e.preventDefault(); takeImage(file); }
});
// Without this, dropping an image into the window would open it instead of Kve.
document.addEventListener("dragover", (e) => { if (e.dataTransfer?.types.includes("Files")) e.preventDefault(); });
document.addEventListener("drop", (e) => {
  if (!e.dataTransfer?.types.includes("Files")) return;
  e.preventDefault();
  const file = imageIn(e.dataTransfer.files);
  if (file) takeImage(file);
});
$("#tabAdd").onclick = openAddChooser;
// Installed app (home screen, Dock): it can stay in memory for days without reloading the page.
// When it comes back to the foreground, reload if the server serves a different front end.
let WEB_VERSION = null;
const serverVersion = async () => (await (await fetch("/healthz", { cache: "no-store" })).json()).version;
document.addEventListener("visibilitychange", async () => {
  if (document.hidden || !WEB_VERSION) return;
  try { if ((await serverVersion()) !== WEB_VERSION) location.reload(); } catch {}
});

async function boot() {
  serverVersion().then((v) => (WEB_VERSION = v)).catch(() => {});
  AUTH = await api("/api/auth");
  let saved = null;
  try { saved = localStorage.getItem("apogee.lang"); } catch {}
  setLang(saved || AUTH.lang || "fr");
  if (AUTH.setup || !AUTH.user) return showAuth();
  await reload(); route();
}
boot().catch((e) => {
  $("#view").innerHTML = `<div class="empty mt"><b>${t("Kve injoignable")}</b><p>${esc(e.message)}</p>
    <button class="btn" id="retry">${t("Réessayer")}</button></div>`;
  $("#retry").addEventListener("click", () => location.reload());
});

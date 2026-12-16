// Generates tests/fixtures/js_domain.json from the front-end functions (web/app.js).
// Usage: node tests/fixtures/gen_js_fixtures.js > tests/fixtures/js_domain.json
const path = require("path");
const src = require("fs").readFileSync(path.join(__dirname, "../../web/app.js"), "utf8");
const grab = (start, end) => src.slice(src.indexOf(start), src.indexOf(end));
const YEAR = 2026;
var S = { year: YEAR };
eval(grab("function maturity", "const PRIORITY"));
eval(grab("const GARDE_RULES", "/* ---------- Small renderers").replace(/const /g, "var "));

const maturityCases = [];
const opts = [null, 2018, 2020, 2023, 2024, 2025, 2026, 2027, 2028, 2031, 2040];
for (const f of opts) for (const p of opts) for (const u of opts)
  maturityCases.push({ from: f, peak: p, until: u, year: YEAR, out: maturity({ drink_from: f, drink_peak: p, drink_until: u }) });

const hays = [null, "Bordeaux", "Pauillac", "Saint-Émilion grand cru", "saint emilion", "Pessac-Léognan", "Sauternes", "Barsac",
  "Tokaji", "Bourgogne", "Côte de Nuits-Villages", "Gevrey-Chambertin", "Chablis", "Morgon", "Moulin-à-Vent", "Régnié",
  "Côte-Rôtie", "Hermitage", "Crozes-Hermitage", "Saint Joseph", "Châteauneuf-du-Pape", "Vallée du Rhône", "Côtes du Rhône",
  "Gigondas", "Loire", "Sancerre", "Pouilly-Fumé", "Savennières", "Vouvray", "Alsace", "Riesling", "Gewurztraminer",
  "Gewürztraminer", "Pinot Gris", "Champagne", "Languedoc", "Pic Saint-Loup", "Faugères", "Bandol", "Cahors", "Sud-Ouest",
  "Barolo", "Brunello di Montalcino", "Amarone", "Rioja", "Ribera del Duero", "Chianti Classico", "Bolgheri", "Porto",
  "Banyuls", "Xérès", "Madère", "Madeira", "BORDEAUX SUPÉRIEUR", "CÔTE RÔTIE", "Jura", "Mendoza", "Napa Valley", "Graves",
  "Médoc", "Margaux", "Nuits-Saint-Georges", "Beaujolais-Villages", "Opportunité", "Montlouis-sur-Loire"];
const colors = ["red", "white", "rose", "sparkling", "sweet", "fortified", "bogus"];
const vintages = [null, 1995, 2015, 2020, 2025];
const gardeCases = [];
for (const h of hays) for (const c of colors) for (const v of vintages) {
  // vary the field that carries the information (appellation, region, name, grapes)
  const field = ["appellation", "region", "name", "grapes"][gardeCases.length % 4];
  const w = { color: c, vintage: v, appellation: null, region: null, name: null, grapes: null };
  w[field] = h;
  gardeCases.push({ ...w, year: YEAR, out: guessGarde(w) });
}
console.log(JSON.stringify({ maturity: maturityCases, garde: gardeCases }));

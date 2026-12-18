#!/usr/bin/env node
// Regression gate for the Rechrom-vs-Edge correctness runs.
//
// Compares a finished run against the committed baseline
// (tools/correctness_baseline.json) and fails when anything got worse:
//   - site journey (tools/site_journey.mjs): a site's verdict moved to a worse
//     class (pass < pixel-diff < layout-diff < interaction-diff < crash), or a
//     baseline site is missing from the run;
//   - interaction fixtures (tools/interaction_compare.mjs): a scenario has more
//     steps with state diffs, event diffs or step errors than the baseline.
//   - interaction stress (tools/interaction_stress.mjs): per site, finding
//     counts by class, excluding `missing`, cascades and `edgeRace` findings
//     (not bugs). A regression is any crash/hang/panic count above the
//     baseline, or a non-crash total above the baseline by more than the
//     tolerance (0 for `fx-*` fixtures; max(3, 25% of baseline) for live
//     sites, which are noisy). A baseline site absent from the run is
//     reported as "not run" (a warning, so chunked runs work; a failure with
//     --strict). When a site's crash/hang/panic count dropped (for example a
//     load crash fixed), a higher non-crash total is reported, not failed:
//     the page now runs actions it never reached.
// Improvements are reported; `--update` rewrites the baseline from the run so
// the gate tightens as sites improve (a site reaching "pass" joins the pass
// list and must stay there). For stress, `--update` only lowers counts (or
// replaces a site whose crash count dropped) and adds sites new to the
// baseline; it never loosens an existing entry.
//
// usage:
//   node tools/correctness_gate.mjs [--journey <out-dir>] [--fixtures <out-dir>]
//       [--stress <out-dir>[,<out-dir>...]]... [--stress-fixture-tol <n>]
//       [--stress-live-tol <min>,<percent>] [--strict] [--update]
// <out-dir> is the --out directory of the run (per-site result.json, the
// fixture report.json, or per-site stress.json). --stress may repeat or take
// a comma list; a site present in several directories uses the newest
// stress.json (by mtime).

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const baselinePath = path.join(here, "correctness_baseline.json");
const RANK = { pass: 0, "pixel-diff": 1, "layout-diff": 2, "interaction-diff": 3, crash: 4 };

const args = process.argv.slice(2);
const opt = (name) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : undefined;
};
const journeyDir = opt("--journey");
const fixturesDir = opt("--fixtures");
const stressDirs = args
  .flatMap((a, i) => (a === "--stress" && args[i + 1] ? args[i + 1].split(",") : []))
  .map((d) => d.trim())
  .filter(Boolean);
const update = args.includes("--update");
const strict = args.includes("--strict");
const fixtureTol = Number(opt("--stress-fixture-tol") ?? 0);
const [liveTolMin, liveTolPct] = (opt("--stress-live-tol") ?? "3,25").split(",").map(Number);
if (!journeyDir && !fixturesDir && !stressDirs.length) {
  console.error(
    "usage: correctness_gate.mjs [--journey <dir>] [--fixtures <dir>] [--stress <dir>[,<dir>...]]... " +
      "[--stress-fixture-tol <n>] [--stress-live-tol <min>,<percent>] [--strict] [--update]",
  );
  process.exit(2);
}

const baseline = fs.existsSync(baselinePath)
  ? JSON.parse(fs.readFileSync(baselinePath, "utf8"))
  : { journey: {}, fixtures: {} };

function readJourney(dir) {
  const verdicts = {};
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const file = path.join(dir, entry.name, "result.json");
    if (!fs.existsSync(file)) continue;
    verdicts[entry.name] = JSON.parse(fs.readFileSync(file, "utf8")).verdict;
  }
  return verdicts;
}

function readFixtures(dir) {
  const report = JSON.parse(fs.readFileSync(path.join(dir, "report.json"), "utf8"));
  const counts = {};
  for (const [id, scenario] of Object.entries(report.scenarios || {})) {
    const steps = scenario.steps || [];
    const nonEmpty = (v) => v && (Array.isArray(v) ? v.length > 0 : Object.keys(v).length > 0);
    counts[id] = {
      state: steps.filter((s) => nonEmpty(s.stateDiffs)).length,
      events: steps.filter((s) => s.events && s.events.ok === false).length,
      errors: steps.filter((s) => nonEmpty(s.errors)).length,
    };
  }
  return counts;
}

const HARD = ["crash", "hang", "panic"];

// One entry per stress site: { counts (non-crash classes), crash, hang,
// panic, total (non-crash), run: "<dir>@<stress.json mtime>" }, or
// { skipped: verdict } when Edge failed and nothing was compared.
function readStress(dirs) {
  const sites = {};
  const mtimes = {};
  for (const dir of dirs) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      const file = path.join(dir, entry.name, "stress.json");
      if (!fs.existsSync(file)) continue;
      const mtime = fs.statSync(file).mtime;
      if (mtimes[entry.name] && mtimes[entry.name] >= mtime) continue;
      mtimes[entry.name] = mtime;
      const res = JSON.parse(fs.readFileSync(file, "utf8"));
      const run = `${path.basename(path.resolve(dir))}@${mtime.toISOString().slice(0, 19)}`;
      if (res.verdict === "edge-failed" || res.verdict === "edge-only") {
        sites[entry.name] = { skipped: res.verdict, run };
        continue;
      }
      const site = { crash: 0, hang: 0, panic: 0, total: 0, counts: {}, run };
      for (const f of res.findings || []) {
        if (f.cascade || f.edgeRace || f.class === "missing") continue;
        if (HARD.includes(f.class)) site[f.class]++;
        else {
          site.counts[f.class] = (site.counts[f.class] || 0) + 1;
          site.total++;
        }
      }
      sites[entry.name] = site;
    }
  }
  return sites;
}

const isFixtureSite = (site) => site.startsWith("fx-");
const stressTolerance = (site, was) =>
  isFixtureSite(site) ? fixtureTol : Math.max(liveTolMin, Math.ceil((was * liveTolPct) / 100));
const hardSum = (s) => HARD.reduce((n, k) => n + (s[k] || 0), 0);

const regressions = [];
const improvements = [];
const warnings = [];

if (journeyDir) {
  const run = readJourney(journeyDir);
  for (const [site, was] of Object.entries(baseline.journey || {})) {
    const now = run[site];
    if (now === undefined) {
      regressions.push(`journey ${site}: missing from run (baseline ${was})`);
    } else if (RANK[now] > RANK[was]) {
      // A site listed as nondeterministic (random content per load, or a
      // host-environment input Edge reads) is reported, not failed; a site
      // joins the list only after a rerun showed Rechrom itself unchanged.
      const flaky = (baseline.flaky || {})[site];
      if (flaky) improvements.push(`journey ${site}: ${was} -> ${now} (nondeterministic: ${flaky})`);
      else regressions.push(`journey ${site}: ${was} -> ${now}`);
    } else if (RANK[now] < RANK[was]) {
      improvements.push(`journey ${site}: ${was} -> ${now}`);
    }
  }
  if (update) baseline.journey = { ...baseline.journey, ...run };
}

if (fixturesDir) {
  const run = readFixtures(fixturesDir);
  for (const [id, was] of Object.entries(baseline.fixtures || {})) {
    const now = run[id];
    if (!now) {
      regressions.push(`fixture ${id}: missing from run`);
      continue;
    }
    const flaky = (baseline.flaky_fixtures || {})[id];
    for (const key of ["state", "events", "errors"]) {
      if (now[key] > was[key] && flaky && flaky.keys.includes(key))
        improvements.push(`fixture ${id}: ${key} ${was[key]} -> ${now[key]} (nondeterministic: ${flaky.reason})`);
      else if (now[key] > was[key]) regressions.push(`fixture ${id}: ${key} ${was[key]} -> ${now[key]}`);
      else if (now[key] < was[key]) improvements.push(`fixture ${id}: ${key} ${was[key]} -> ${now[key]}`);
    }
  }
  if (update) baseline.fixtures = { ...baseline.fixtures, ...run };
}

if (stressDirs.length) {
  const run = readStress(stressDirs);
  const base = baseline.stress || {};
  const next = { ...base };
  for (const [site, was] of Object.entries(base)) {
    const now = run[site];
    if (!now) {
      (strict ? regressions : warnings).push(`stress ${site}: not run (baseline from ${was.run})`);
      continue;
    }
    if (now.skipped) {
      (strict ? regressions : warnings).push(`stress ${site}: not compared (${now.skipped})`);
      continue;
    }
    // A site listed as nondeterministic is reported, not failed, for the
    // listed keys ("total" or a crash class); a bare reason covers every key.
    const flakyEntry = (baseline.flaky_stress || {})[site];
    const flaky = (key) =>
      flakyEntry && (typeof flakyEntry === "string" || (flakyEntry.keys || []).includes(key))
        ? typeof flakyEntry === "string"
          ? flakyEntry
          : flakyEntry.reason
        : null;
    let regressed = false;
    for (const key of HARD) {
      const a = was[key] || 0;
      const b = now[key];
      if (b > a && flaky(key)) improvements.push(`stress ${site}: ${key} ${a} -> ${b} (nondeterministic: ${flaky(key)})`);
      else if (b > a) {
        regressions.push(`stress ${site}: ${key} ${a} -> ${b}`);
        regressed = true;
      } else if (b < a) improvements.push(`stress ${site}: ${key} ${a} -> ${b}`);
    }
    const crashFixed = hardSum(now) < hardSum(was);
    const tol = stressTolerance(site, was.total);
    const delta = now.total - was.total;
    const detail = `total ${was.total} -> ${now.total} (tolerance ${tol}; ${JSON.stringify(now.counts)})`;
    if (delta > tol && crashFixed) improvements.push(`stress ${site}: ${detail} (crash count dropped; more of the page ran)`);
    else if (delta > tol && flaky("total")) improvements.push(`stress ${site}: ${detail} (nondeterministic: ${flaky("total")})`);
    else if (delta > tol) {
      regressions.push(`stress ${site}: ${detail}`);
      regressed = true;
    } else if (delta < 0) improvements.push(`stress ${site}: total ${was.total} -> ${now.total}`);
    if (crashFixed && !regressed) next[site] = now;
    else {
      // Tighten only: lower each crash class and the total, never raise.
      const tightened = { ...was };
      for (const key of HARD) tightened[key] = Math.min(was[key] || 0, now[key]);
      if (now.total < was.total) Object.assign(tightened, { total: now.total, counts: now.counts, run: now.run });
      else if (hardSum(tightened) < hardSum(was)) tightened.run = now.run;
      next[site] = tightened;
    }
  }
  for (const [site, now] of Object.entries(run)) {
    if (base[site]) continue;
    if (now.skipped) warnings.push(`stress ${site}: new site not compared (${now.skipped})`);
    else {
      warnings.push(`stress ${site}: new site (total ${now.total}, crash/hang/panic ${now.crash}/${now.hang}/${now.panic})`);
      next[site] = now;
    }
  }
  if (update) {
    baseline.stress_notes ??=
      "stress.json carries no build id: each site's `run` names its result directory and stress.json mtime " +
      "(UTC). counts exclude `missing`, cascades and edgeRace findings; `total` is the non-crash sum.";
    baseline.stress =Object.fromEntries(Object.entries(next).sort(([a], [b]) => a.localeCompare(b)));
  }
}

const passing = Object.entries(baseline.journey || {}).filter(([, v]) => v === "pass").map(([k]) => k);
console.log(`pass list (${passing.length}): ${passing.join(", ") || "(none yet)"}`);
for (const line of improvements) console.log(`improved  ${line}`);
for (const line of warnings) console.log(`warning   ${line}`);
for (const line of regressions) console.log(`REGRESSED ${line}`);
if (update) {
  fs.writeFileSync(baselinePath, JSON.stringify(baseline, null, 2) + "\n");
  console.log(`baseline updated: ${baselinePath}`);
}
console.log(regressions.length ? `FAIL: ${regressions.length} regression(s)` : "OK: no regressions");
process.exit(regressions.length && !update ? 1 : 0);

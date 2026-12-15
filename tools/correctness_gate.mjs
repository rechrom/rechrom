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
// Improvements are reported; `--update` rewrites the baseline from the run so
// the gate tightens as sites improve (a site reaching "pass" joins the pass
// list and must stay there).
//
// usage:
//   node tools/correctness_gate.mjs [--journey <out-dir>] [--fixtures <out-dir>] [--update]
// <out-dir> is the --out directory of the run (per-site result.json, or the
// fixture report.json).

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
const update = args.includes("--update");
if (!journeyDir && !fixturesDir) {
  console.error("usage: correctness_gate.mjs [--journey <dir>] [--fixtures <dir>] [--update]");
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

const regressions = [];
const improvements = [];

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

const passing = Object.entries(baseline.journey || {}).filter(([, v]) => v === "pass").map(([k]) => k);
console.log(`pass list (${passing.length}): ${passing.join(", ") || "(none yet)"}`);
for (const line of improvements) console.log(`improved  ${line}`);
for (const line of regressions) console.log(`REGRESSED ${line}`);
if (update) {
  fs.writeFileSync(baselinePath, JSON.stringify(baseline, null, 2) + "\n");
  console.log(`baseline updated: ${baselinePath}`);
}
console.log(regressions.length ? `FAIL: ${regressions.length} regression(s)` : "OK: no regressions");
process.exit(regressions.length && !update ? 1 : 0);

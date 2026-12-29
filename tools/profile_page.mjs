// Native CPU profile of a headless Rechrom page: launches Rechrom, navigates
// to a URL, waits, optionally clicks a CSS selector, then records the
// embedding's sampling profiler (DevTools Profiler.startSampling /
// Profiler.stopSampling, apps/rechrom_desktop/src/sampling_profiler.rs) and writes the
// report JSON plus a collapsed-stack file per thread for flamegraphs.
//
// Usage:
//   node tools/profile_page.mjs --url https://example.com
//     [--exe target/iteration/rechrom.exe] [--wait 5] [--duration 10]
//     [--click "button.load-more"] [--type "text to type after the click"]
//     [--interval-us 1000]
//     [--threads "page-document*,page-compositor*"] [--include-idle]
//     [--width 1280] [--height 800] [--out artifacts/profile] [--top 40]
//
// Sampling starts after the wait (and the click, when given) and lasts
// --duration seconds. Windows x86-64 only; elsewhere the host reports the
// profiler as unsupported.

import fs from "node:fs";
import path from "node:path";
import { RechromDriver, sleep, pressKey } from "./browser_drivers.mjs";

function parseArgs(argv) {
  const args = {
    exe: process.platform === "win32" ? "target/iteration/rechrom.exe" : "target/iteration/rechrom",
    url: null,
    wait: 5,
    duration: 10,
    click: null,
    type: null,
    intervalUs: 1000,
    threads: "page-document*",
    includeIdle: false,
    width: 1280,
    height: 800,
    out: "artifacts/profile",
    top: 40,
  };
  for (let i = 2; i < argv.length; i++) {
    const name = argv[i];
    const value = () => {
      if (i + 1 >= argv.length) throw new Error(`${name} needs a value`);
      return argv[++i];
    };
    switch (name) {
      case "--exe": args.exe = value(); break;
      case "--url": args.url = value(); break;
      case "--wait": args.wait = Number(value()); break;
      case "--duration": args.duration = Number(value()); break;
      case "--click": args.click = value(); break;
      case "--type": args.type = value(); break;
      case "--interval-us": args.intervalUs = Number(value()); break;
      case "--threads": args.threads = value(); break;
      case "--include-idle": args.includeIdle = true; break;
      case "--width": args.width = Number(value()); break;
      case "--height": args.height = Number(value()); break;
      case "--out": args.out = value(); break;
      case "--top": args.top = Number(value()); break;
      case "--help": case "-h":
        console.log(fs.readFileSync(new URL(import.meta.url), "utf8").split("\n").filter(l => l.startsWith("//")).join("\n"));
        process.exit(0);
      default: throw new Error(`unknown argument ${name}`);
    }
  }
  if (!args.url) throw new Error("--url is required");
  return args;
}

function printTop(title, entries, limit) {
  console.log(`  ${title}`);
  for (const entry of (entries || []).slice(0, limit)) {
    console.log(`    ${String(entry.pct.toFixed(2)).padStart(6)}%  ${String(entry.samples).padStart(7)}  ${entry.symbol}`);
  }
}

async function main() {
  const args = parseArgs(process.argv);
  fs.mkdirSync(args.out, { recursive: true });
  const driver = new RechromDriver(path.resolve(args.exe), args.width, args.height, args.out, "rechrom", {
    // Symbolizing the first report loads rechrom.pdb, which can take a while.
    cdpTimeoutMs: 600000,
  });
  await driver.launch();
  try {
    await driver.navigate(args.url);
    await sleep(args.wait * 1000);
    if (args.click) {
      const box = await driver.evaluate(`(() => {
        const element = document.querySelector(${JSON.stringify(args.click)});
        if (!element) return null;
        element.scrollIntoView({ block: "center" });
        const rect = element.getBoundingClientRect();
        return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
      })()`);
      if (!box) throw new Error(`no element matches ${args.click}`);
      await sleep(200);
      await driver.mouse("mouseMoved", box.x, box.y);
      await driver.mouse("mousePressed", box.x, box.y);
      await driver.mouse("mouseReleased", box.x, box.y);
      console.log(`clicked ${args.click} at (${box.x.toFixed(0)}, ${box.y.toFixed(0)})`);
    }
    const threads = args.threads.split(",").map(s => s.trim()).filter(Boolean);
    await driver.send("Profiler.startSampling", {
      interval_us: args.intervalUs,
      threads,
      include_idle: args.includeIdle,
    });
    console.log(`sampling ${threads.join(", ")} every ${args.intervalUs} us for ${args.duration} s`);
    const started = Date.now();
    if (args.type) {
      // --type TEXT: type into the focused element (after --click) while
      // sampling, one key event pair per character.
      for (const ch of args.type) await pressKey(driver, ch === " " ? "Space" : ch);
    }
    await sleep(Math.max(0, args.duration * 1000 - (Date.now() - started)));
    const stopped = Date.now();
    const report = await driver.send("Profiler.stopSampling", {});
    console.log(`report in ${((Date.now() - stopped) / 1000).toFixed(1)} s (symbolize ${report.symbolize_ms?.toFixed(0)} ms)`);
    report.url = args.url;
    report.click = args.click;

    const reportPath = path.join(args.out, "profile.json");
    fs.writeFileSync(reportPath, JSON.stringify(report, null, 1));
    console.log(`wrote ${reportPath}`);
    for (const thread of report.threads || []) {
      if (thread.folded) {
        const foldedPath = path.join(args.out, `${thread.name.replace(/[^\w.-]/g, "_")}-${thread.tid}.folded`);
        fs.writeFileSync(foldedPath, thread.folded);
      }
    }
    console.log(`ticks ${report.ticks}, mean tick ${report.mean_tick_interval_us?.toFixed(0)} us, ` +
      `${report.unique_symbols} symbols${report.truncated ? ", TRUNCATED" : ""}`);
    const documents = (report.threads || []).filter(t => t.name.startsWith("page-document"));
    for (const thread of documents.length ? documents : (report.threads || []).slice(0, 1)) {
      console.log(`\n${thread.name} (tid ${thread.tid}): ${thread.samples} samples, ` +
        `${thread.idle_samples} idle, ${thread.failed_samples} failed`);
      printTop("self", thread.top_self, args.top);
      printTop("total", thread.top_total, args.top);
    }
    const others = (report.threads || []).filter(t => !documents.includes(t));
    if (others.length && documents.length) {
      console.log("\nother threads: " + others.map(t => `${t.name}=${t.samples}`).join(", "));
    }
  } finally {
    await driver.close();
  }
}

main().catch(error => {
  console.error(error?.stack || String(error));
  process.exit(1);
});

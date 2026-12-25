"""Local, no device required. Fixtures are deliberately synthetic."""
import csv
import json
import math
from pathlib import Path
import subprocess
import tempfile
from types import SimpleNamespace
import unittest

import analyze
import project
import replay
import report
from verify_burst import next_gain
from verify_dynamics import decay

HERE = Path(__file__).resolve().parent


class ProbeTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def test_metal_ownership_on_invalidation_and_late_completion(self):
        binary = self.root / "test-flights"
        ios = HERE.parents[1] / "crates/platform/platform_ios/ios"
        subprocess.run(["cc", "-std=c11", "-Wall", "-Werror", "-I", ios,
                        HERE / "test_flights.c", "-o", binary], check=True)
        subprocess.run([binary], check=True)

    def recording(self):
        path = self.root / "scroll.csv"
        columns = "event,t,model,period,sequence,contact,phase,flags,x,y,vx,vy,target,width,height,scale,duration".split(",")
        with path.open("w") as stream:
            writer = csv.DictWriter(stream, fieldnames=columns, restval=0)
            writer.writeheader()

            def log(event, t, **kwargs):
                if event == "submit":
                    kwargs.update(width=540, height=2316, scale=3)
                writer.writerow(dict(event=event, t=t, **kwargs))

            log("bounds", 9, scale=3, target=500, width=180, height=720)
            log("submit", 9.90, sequence=1)
            log("presented", 9.93, sequence=1)
            log("commit", 9.995, model=9.99)
            log("input", 10, phase=0)
            log("input", 10.002, phase=1)
            log("input", 10.003, phase=2)
            # Callback and write order deliberately disagree.
            log("presented", 10.018, sequence=2)
            log("completed", 10.008, sequence=2)
            log("submit", 10.005, sequence=2, y=12)
            log("commit", 10.020, model=10.01, y=12)
            log("commit", 10.023, model=10.02, y=12)
            log("commit", 10.033, model=10.03, y=12)
        return path

    def test_real_timestamp_not_submission_or_callback_delivery(self):
        path = self.recording()
        stats, pairs, frames = analyze.metrics(analyze.read(path))
        self.assertEqual(pairs[0]["seq"], 1)
        self.assertEqual(pairs[0]["submit_seq"], 2)
        self.assertEqual(frames[-1]["y"], 12)
        self.assertEqual(stats["submission_comparison"]["pixel_match_pct"], 100)
        self.assertEqual(stats["pixel_match_pct"], 50)
        self.assertAlmostEqual(stats["onset_delta_ms"], 8)
        self.assertAlmostEqual(stats["submit_to_present_ms"]["p50"], 13)
        self.assertEqual(stats["peak_gpu_inflight"], 1)
        self.assertEqual(stats["release_step_delta_pt"], -12)
        self.assertEqual(stats["final_error_pt"], 0)
        destination = self.root / "report.html"
        report.write([path], destination)
        self.assertNotIn("/*RUNS*/", destination.read_text())
        self.assertIn("matching submission awaiting display", destination.read_text())

    def test_missing_marker_and_duplicate_do_not_fake_success(self):
        events = analyze.read(self.recording())
        event = next(e for e in events if e.event == "submit" and e.sequence == 2)
        event.y = math.nan
        with self.assertRaisesRegex(ValueError, "no decoded drawable"):
            analyze.metrics(events)
        with self.assertRaisesRegex(ValueError, "duplicate submit"):
            analyze.flights(events+[event])

    def test_rejects_browser_only_keyboard_resize(self):
        events = analyze.read(self.recording())
        next(e for e in events if e.event == "submit" and e.sequence == 2).height -= 900
        with self.assertRaisesRegex(ValueError, "Metal viewport"):
            analyze.metrics(events)

    def test_paths_begin_on_reference_and_preserve_ratios(self):
        area = SimpleNamespace(x=0, y=146, width=195, height=664)
        plan = json.loads((HERE/"sample.json").read_text())
        for name in plan["cases"]:
            commands = list(replay.steps(plan, name, area))
            self.assertTrue(commands)
            self.assertTrue(all(s.split()[0] in ("gesture", "draw", "swipe", "sleep", "touch")
                                for s in commands))
        for name, ratio in [("ratio120", 1.2), ("ratio130", 1.3)]:
            step = next(replay.steps(plan, name, area)).split()
            x, y, xx, yy = (float(step[i]) for i in (2, 4, 6, 8))
            self.assertGreater(x, 0)
            self.assertLess(x, area.width)
            self.assertAlmostEqual((xx-x)/(y-yy), ratio)

    def test_generated_target_resolves_headers_from_symlinked_worktree(self):
        workspace = self.root/"temporary workspace"
        workspace.mkdir()
        link = self.root/"linked"
        link.symlink_to(workspace)
        project.generate(link)
        text = (link/"Rechrom.xcodeproj/project.pbxproj").read_text()
        header = text.split('$(SRCROOT)/')[1].split('"')[0]
        native = project.ROOT/"crates/platform/platform_ios/ios"
        self.assertEqual((link/header).resolve(), native)
        self.assertTrue((link/header/"RCBridge.h").exists())
        self.assertIn('path = "' + header + '";', text)
        self.assertIn('library/librechrom_ios.a', text)
        self.assertNotIn('PBXShellScriptBuildPhase', text)
        self.assertEqual((link/"ios/main.m").read_bytes(), (HERE/"Probe.m").read_bytes())
        for name in ("Marker.h", "Reference.h", "Recording.h"):
            self.assertTrue((link/"ios"/name).exists())
        self.assertIn("PBXResourcesBuildPhase", text)
        assets = link/"Fixtures"
        self.assertEqual(len(list(assets.glob("bay*.png"))), 12)
        for mode in ("ruler", "article", "feed", "heavy"):
            manifest = json.loads((assets/f"{mode}.json").read_text())
            for rows in (13, 384):
                page = (assets/f"{mode}-{rows}.html").read_text()
                self.assertNotIn("<script", page)
                self.assertNotIn("https://", page)
                self.assertIn("html{scrollbar-width:none}", page)
                self.assertIn(f"bottom:{rows*80-4}px", page)
                self.assertEqual(page.count("<b style="), rows)
                self.assertEqual(page.count("<em style="), rows)
                images = [b for part in manifest[:(rows+3)//4] for b in part if b["kind"] == "image"]
                self.assertEqual(len(images), page.count("<img "))
                self.assertTrue(all((assets/i["image"]).is_file() and i["sky"] for i in images))

    def test_model_boundaries(self):
        self.assertAlmostEqual(decay(-.05), .95125)
        self.assertAlmostEqual(decay(-.8), math.exp(-.8))
        self.assertEqual(next_gain(2, 1, 240), 1)
        self.assertEqual(next_gain(3, 1, -240), 1.9)
        self.assertEqual(next_gain(11, 15.9, 220), 16)

    def test_actual_decoder_with_padding_rotation_and_bounce(self):
        exe = self.root/"marker"
        source = r"""
#include "Marker.h"
#include <assert.h>
#include <string.h>
int main(void) {
    enum {width=130,height=1600,stride=576};
    static uint8_t pixels[height][stride];
    assert(isnan(decode(*pixels, width, height, stride, 3)));
    // A stamp can move by a physical pixel while the ruler stays still.
    for(int i=0;i<9;i++) {
        uint8_t *p=&pixels[Toolbar*3+1+i][24*4];
        p[0]=107; p[1]=71; p[2]=229; p[3]=255;
    }
    assert(fabs(layoutHeight(*pixels,stride,height,3,1040)-(1040-2./3))<1e-7);
    for (int scale=2;scale<=3;scale++) {
        int offsets[] = {-181, 0, 1, 79*scale, 31*80*scale + 2, 373*80*scale};
        for (size_t i=0;i<sizeof(offsets)/sizeof(int);i++) {
            memset(pixels, 0, sizeof pixels);
            for(int y=Toolbar*scale;y<height;y++) {
                int pos=y-Toolbar*scale+offsets[i], row=pos/(Row*scale);
                if(pos<0 || row>=384) continue;
                uint8_t *p=&pixels[y][(width-24*scale)*4];
                p[0]=193; p[1]=60+12*(row/32); p[2]=32+6*(row%32); p[3]=255;
            }
            assert(fabs(decode(*pixels,width,height,stride,scale)*scale-offsets[i])<1e-6);
        }
    }
    // Actual imagery can lag independently of the rulers.
    static uint8_t page[300][300*4];
    Section part = {.origin=82,.height=90,.sky=0xd2ebef};
    for(int y=Toolbar+85; y<Toolbar+85+90; ++y) {
        uint8_t *p=&page[y][225*4];
        p[0]=239; p[1]=235; p[2]=210; p[3]=255;
    }
    Detail d=inspectImages(*page,300,300,1200,1,0,&part,4);
    assert(d.found==1 && d.expected==1 && d.imageOffset==-3);
    memset(page, 0, sizeof page);
    d=inspectImages(*page,300,300,1200,1,0,&part,4);
    assert(!d.found && d.expected==1 && isnan(d.imageOffset));
}
"""
        subprocess.run(["cc", "-std=c11", "-I", str(HERE), "-x", "c", "-", "-lm",
                        "-o", str(exe)], input=source, text=True, check=True)
        subprocess.run([exe], check=True, cwd=self.root)


if __name__ == "__main__":
    unittest.main()

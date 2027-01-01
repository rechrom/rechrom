"""Check ::first-line in WebWasm across a restyle and reattachment."""

import os
import sys

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><meta charset=utf-8><style>
body { margin:0; font:20px/42px monospace; color:blue; --ink:red }
section { width:200px; float:left }
.small:first-line { color:var(--ink) }
.large::first-line { font-size:36px; color:red }
.green::first-line { font-size:36px; color:lime }
.flex { display:flex; flex-direction:column; white-space:pre-wrap }
</style>
<section id=target class=small>MMMM<br>MMMM</section>
<section class=flex><span class=small>MMMM
MMMM</span></section>
<section><span class=small>MMMM</span><br>MMMM</section>
<script>
const states = ['large', 'green', '', 'small'];
document.addEventListener('click', () => {
  document.getElementById('target').className = states.shift();
});
</script>"""

# A declaration equal to the ordinary color still overrides a different
# inherited first-line color (WPT first-line-change-inline-color).
NESTED = """<!doctype html><meta charset=utf-8><style>
body { margin:0; font:20px/42px monospace; color:blue }
section { width:200px; float:left; --ink:red }
.small::first-line { color:var(--ink) }
.large::first-line { font-size:36px; color:lime }
.own { color:blue }
</style>
<section class=small><span id=child><b>MMMM</b></span><br>MMMM</section>
<section class=small><div><div style="--ink:lime">MMMM</div></div><div>MMMM</div></section>
<section class=small><span style="display:inline-block">MMMM</span><br>MMMM</section>
<script>
const states = ['own', 'large', '', 'small'];
document.addEventListener('click', () => {
  const state = states.shift();
  document.getElementById('child').className = state === 'own' ? 'own' : '';
  if (state !== 'own')
    for (const s of document.querySelectorAll('section')) s.className = state;
});
</script>"""

# Use the second line as the control for the first line's ink width.
# Measure each column independently, without a toolbar height or font file.
READ = """state => {
  const error = document.body.innerText.match(/RuntimeError:.*/);
  if (error) throw new Error(error[0]);
  const ctx = document.querySelector('canvas')?.getContext('2d');
  if (!ctx) return;
  const {data} = ctx.getImageData(0, 85, 600, 90);
  const widths = Array.from({length:6}, () => [0, 0, 0]);
  for (let i = 0; i < data.length; i += 4) {
    const x = i / 4 % 600, y = Math.floor(i / 4 / 600);
    if (y < 4 || y > 82) continue;
    const w = widths[Math.floor(x / 200) * 2 + Number(y > 43)];
    for (let c = 0; c < 3; ++c) {
      if (data[i+c] - Math.max(data[i+(c+1)%3], data[i+(c+2)%3]) > 128)
        w[c] = Math.max(w[c], x % 200 + 1);
    }
  }
  const colors = [state.color, 2, state.middle, 2, 2, 2];
  if (!widths.every((w, i) => w.every((n, c) => c === colors[i] ? n > 20 : n === 0))) return;
  const ratio = widths[0][state.color] / widths[1][2];
  if (state.large ? ratio > 1.5 : Math.abs(ratio - 1) < .1) return widths;
}"""


def check_page(browser, url, html, steps):
    page = browser.new_page(viewport={"width": 800, "height": 460})
    page.route("**/welcome.html", lambda r: r.fulfill(content_type="text/html", body=html))
    try:
        page.goto(url, wait_until="commit")
        for step, (color, middle, large) in enumerate(steps):
            if step:
                page.mouse.click(90, 130)
            widths = page.wait_for_function(
                READ, arg={"color": color, "middle": middle, "large": large},
                timeout=10000 if step else 60000,
            ).json_value()
            print("first-line", step, widths)
    finally:
        page.close()


def check(browser, url):
    check_page(browser, url, PAGE, [
        (0, 0, False), (0, 0, True), (1, 0, True), (2, 0, False), (0, 0, False),
    ])
    check_page(browser, url, NESTED, [
        (0, 1, False), (2, 1, False), (1, 1, True), (2, 2, False), (0, 1, False),
    ])


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        check(browser, sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/")
        browser.close()

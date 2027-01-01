"""Compare initial fragment navigation and late image layout against Chromium."""

import json
import os
import sys
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


PAGE = """<!doctype html><meta charset=utf-8><style>
body { margin: 0; overflow-anchor: none }
img { display: block }
section { height: 2000px }
.target { display: block; height: 900px }
.target:target { scroll-margin-top: 25px }
</style>
<section>Contents</section>
<img src="/late.svg">
TARGET
<script>
const chapter = document.querySelector('.target');
function report() {
  const target = document.querySelector(':target');
  const state = [scrollY, chapter.getBoundingClientRect().top, chapter.parentElement.scrollTop,
                 target && target.id, document.activeElement === chapter];
  fetch('/report?' + encodeURIComponent(JSON.stringify(state)));
}
function sample() {
  requestAnimationFrame(() => requestAnimationFrame(report));
}
document.addEventListener('DOMContentLoaded', () => {
  requestAnimationFrame(() => {
    INTERRUPT
    sample();
  });
});
window.addEventListener('load', sample);
</script>"""
IMAGE = '<svg xmlns="http://www.w3.org/2000/svg" width="100" height="300"/>'
CASES = {
    "encoded": ("#caf%C3%A9", '<div class="target" id="café" tabindex="0">Chapter</div>', ""),
    "policy": ("#chapter", '<div class="target" id="chapter" tabindex="0">Chapter</div>', ""),
    "named": ("#chapter", '<a class="target" name="chapter">Chapter</a>', ""),
    "scroll": ("#chapter", '<div class="target" id="chapter">Chapter</div>', "scrollTo(0, 127);"),
    "nested": ("#chapter", '<div style="overflow:auto;height:300px">'
               '<div style="height:600px"></div><div class="target" id="chapter">Chapter</div>'
               '</div><section></section>', ""),
    "replace": ("#chapter", '<div class="target" id="chapter">Chapter</div>'
                '<div id="second" style="height:900px">Next</div>', "location.hash = 'second';"),
    "wheel": ("#chapter", '<div class="target" id="chapter">Chapter</div>', """
        const initial = scrollY;
        window.addEventListener('scroll', function moved() {
          if (scrollY <= initial) return;
          window.removeEventListener('scroll', moved);
          sample();
        });
    """),
    "missing": ("#missing", '<div class="target">Chapter</div>', ""),
}


def sample(browser, host, case, native):
    fragment, target, interrupt = CASES[case]
    html = PAGE.replace("TARGET", target).replace("INTERRUPT", interrupt)
    page = browser.new_page(viewport={"width": 800, "height": 514 if native else 600})
    url = host + "guide.html" + fragment
    pending = []
    states = []

    def report(route):
        states.append(json.loads(unquote(urlsplit(route.request.url).query)))
        route.fulfill(status=204)

    headers = {"Document-Policy": "force-load-at-top"} if case == "policy" else {}
    page.route("**/guide.html", lambda r: r.fulfill(
        content_type="text/html", body=html, headers=headers,
    ))
    page.route("**/late.svg", lambda r: pending.append(r))
    page.route("**/report?*", report)
    try:
        if native:
            page.goto(url, wait_until="commit")
        else:
            page.route(host, lambda r: r.fulfill(
                headers={"Cross-Origin-Opener-Policy": "same-origin",
                         "Cross-Origin-Embedder-Policy": "require-corp"},
                content_type="text/html",
                body="<style>body{margin:0}canvas{display:block;width:100vw;height:100vh}</style><canvas></canvas>",
            ))
            page.goto(host)
            page.evaluate("""async url => {
                const {createBrowser} = await import('/rechrom/rechrom.js');
                window.app = await createBrowser({
                    canvas: document.querySelector('canvas'), url,
                    transport: {start: ({url}) => fetch(url)}
                });
            }""", url)
        # Hold the response until the initial scroll has been observed.
        # For wheel input, wait for the reflected compositor offset as well.
        release = 2 if case == "wheel" else 1
        for phase in range(1, release + 2):
            for _ in range(600):
                if len(states) >= phase and pending:
                    break
                page.wait_for_timeout(50)
            else:
                raise AssertionError((case, native, states, len(pending)))
            if case == "wheel" and phase == 1:
                page.mouse.move(407, 391)
                page.mouse.wheel(0, 180)
            if phase == release:
                pending[0].fulfill(content_type="image/svg+xml", body=IMAGE)
        return states
    finally:
        page.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        host = sys.argv[1].rstrip("/") + "/"
        for case in CASES:
            expected = sample(browser, host, case, True)
            actual = sample(browser, host, case, False)
            print(case, actual, flush=True)
            assert actual == expected, (case, actual, expected)
        browser.close()

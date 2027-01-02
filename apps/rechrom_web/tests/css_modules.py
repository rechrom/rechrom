"""Check property and rule selection in the full and README reduced builds."""

import argparse
import json
import os
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright


GUEST = """<!doctype html><meta charset=utf-8>
<style id=sheet>
@property --registered { syntax: "<length>"; initial-value: 17px; inherits: false }
@keyframes alpha { from {opacity:0} to {opacity:1} }
@-webkit-keyframes beta { from {opacity:0} to {opacity:1} }
@starting-style { #x { opacity:0 } }
@font-face { font-family: UnitFace; src: local("serif") }
@font-feature-values UnitFace { @styleset { nice: 1; } }
#parent:has(> #child:empty) { --empty: yes; }
#child:empty + #sibling { --next: yes; }
</style>
<style>
@property --angle { syntax: "<angle>"; initial-value: 45deg; inherits: false }
@property --ratio { syntax: "<number>"; initial-value: 1; inherits: false }
#parent { --angle: atan2(10vw, 5vw); --ratio: tan(var(--angle)); }
#child { --angle: atan2(10vw, calc(10vw - 2%)); }
</style>
<div id=photo style="object-position:39% 23%"></div>
<div id=x></div><div id=parent><span id=child></span><span id=sibling></span></div>
<script>
const read = (id, name) => getComputedStyle(document.getElementById(id)).getPropertyValue(name).trim();
const state = () => [read("parent", "--empty"), read("sibling", "--next")];
const states = [state()];
document.getElementById("child").textContent = "x";
states.push(state());
document.getElementById("child").textContent = "";
states.push(state());
const style = document.getElementById("x").style;
style.cssText = "all:initial; margin-left:12px; --mine:yes";
const names = style.cssText.split(";").map(decl => decl.split(":")[0].trim());
const report = {
  names, states,
  positions: [read("photo", "object-position"), read("x", "object-position")],
  ruleCount: document.getElementById("sheet").sheet.cssRules.length,
  registered: read("parent", "--registered"),
  grid: [read("parent", "--angle"), read("parent", "--ratio"), read("child", "--angle")],
  margin: style.getPropertyValue("margin-left"),
  custom: style.getPropertyValue("--mine").trim(),
  transform: CSS.supports("transform", "scale(2)"),
};
fetch("/css-result?" + encodeURIComponent(JSON.stringify(report)));
</script>"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", nargs="?", default="http://127.0.0.1:8080/")
    parser.add_argument("--reduced", action="store_true", help="expect the README build with 16 property modules")
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        page = browser.new_page()
        page.route("**/welcome.html", lambda route: route.fulfill(content_type="text/html", body=GUEST))
        page.route("**/css-result?*", lambda route: route.fulfill(body="ok"))
        with page.expect_request("**/css-result?*", timeout=45000) as result:
            page.goto(args.url, wait_until="commit")
        report = json.loads(unquote(urlsplit(result.value.url).query))
        browser.close()

    # Skipping a disabled rule must consume its nested block and leave the
    # following font and selector rules available to CSSOM and invalidation.
    assert report["ruleCount"] == (4 if args.reduced else 8), report
    assert report["registered"] == ("" if args.reduced else "17px"), report
    if not args.reduced:
        # Mixed length and length-percentage arguments invalidate the angle.
        assert report["grid"] == ["63.4349deg", "2", "45deg"], report
    assert report["states"] == [["yes", "yes"], ["", ""], ["yes", "yes"]], report
    assert report["positions"] == ["39% 23%", "50% 50%"], report
    names = set(report["names"])
    assert report["margin"] == "12px" and report["custom"] == "yes", report
    assert {"color", "display", "margin-left", "--mine"} <= names, names
    assert report["transform"] == (not args.reduced), report
    for name in ("animation", "columns", "grid", "mask", "transform", "transition"):
        assert (name in names) == (not args.reduced), name
    print("CSSOM properties, rules and invalidation matched the registered modules")


if __name__ == "__main__":
    main()

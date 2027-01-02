"""Compare CSS lists and FontFace.family with the host Chromium."""

import os
import sys

from playwright.sync_api import sync_playwright

from scroll_timelines import samples


PAGE = r"""<!doctype html><meta charset="utf-8">
<style id="sheet">
#target { font-family: 宋体, Arial, sans-serif }
@font-face { font-family: 列表 字; src: local("Example"); }
</style>
<body><span id="target"></span><script>
const node = document.querySelector('#target');
const rules = document.querySelector('#sheet').sheet.cssRules;
const results = {
  rule: [rules[0].style.fontFamily, rules[0].cssText, getComputedStyle(node).fontFamily],
  connected: [rules[1].style.getPropertyValue('font-family'), [...document.fonts][0].family],
};
for (const family of ['École', '𠮷野家', '宋体', 'Latin 名字', '"苹方 中文"',
                      '\\5B8B\\4F53', '"serif"', 'Tahoma, 微软雅黑, serif']) {
  node.style.fontFamily = family;
  results[family] = [node.style.fontFamily, node.style.cssText, getComputedStyle(node).fontFamily];
}
node.style.cssText = '--ff: 微软雅黑; font-family: var(--ff); content: "新闻"';
results.variable = getComputedStyle(node).fontFamily;
results.content = [node.style.content, getComputedStyle(node).content];

// Blink sets the quoting flag only in the string-source constructor.
// The original flag still controls serialization after a family change.
for (const family of ['Test', '列表 字', 'serif', '"Example"']) {
  const face = new FontFace(family, 'local("Test")');
  const values = [face.family];
  for (const name of ['Test', 'serif', 'Open Sans']) {
    face.family = name;
    values.push(face.family);
  }
  results['face ' + family] = values;
}
const binary = new FontFace('列表 字', new ArrayBuffer(1));
binary.loaded.catch(() => {});
results.binary = binary.family;
fetch('/samples?' + encodeURIComponent(JSON.stringify(results)));
</script>"""


if __name__ == "__main__":
    host = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/"
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        expected = samples(browser, PAGE)
        assert expected["variable"] == "微软雅黑" and expected["content"] == ['"新闻"'] * 2
        actual = samples(browser, PAGE, host)
        assert actual == expected, {
            key: (actual.get(key), value)
            for key, value in expected.items()
            if actual.get(key) != value
        }
        print(f"All {len(expected)} CSSOM string cases match Chromium {browser.version}")
        browser.close()

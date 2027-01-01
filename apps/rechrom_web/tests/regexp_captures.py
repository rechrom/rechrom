"""Compare RegExp capture boundaries, indices and references with Chromium."""

import os
import sys

from playwright.sync_api import sync_playwright

from scroll_timelines import samples


PAGE = r"""<!doctype html><meta charset=utf-8><script>
const results = {};
const check = (name, run) => {
  try { results[name] = run(); } catch (e) { results[name] = e.name; }
};
for (const n of [1, 254, 255, 256, 346, 32767, 32768]) {
  check('compile' + n, () => new RegExp('()'.repeat(n)).source.length);
}
for (const n of [254, 255, 256, 346]) {
  check('match' + n, () => {
    const m = new RegExp('()'.repeat(n - 1) + '(a)').exec('a');
    return [m.length, m[1], m[n]];
  });
}
const prefix = '()'.repeat(255);
check('number', () => {
  const m = new RegExp(prefix + '(a)\\256', 'du').exec('aa');
  return [m[0], m[256], m.indices[256]];
});
check('name', () => {
  const m = new RegExp(prefix + '(?<word>😀)\\k<word>', 'du').exec('a😀😀');
  return [m[0], m.index, m[256], m.groups.word, m.indices.groups.word];
});
check('forward number', () => new RegExp('\\256' + prefix + '(a)', 'u').exec('a')[256]);
check('forward name', () => new RegExp('\\k<w>' + prefix + '(?<w>a)', 'u').exec('a').groups.w);
check('lookbehind', () => {
  const m = new RegExp(prefix + '(?<=(a))b', 'u').exec('ab');
  return [m[0], m[256]];
});
check('alternatives', () => {
  const m = new RegExp(prefix + '(?:(a)|(b))+').exec('ab');
  return [m[0], m[256], m[257]];
});
check('optional', () => new RegExp(prefix + '(a)?b').exec('b')[256] === undefined);
check('loop', () => new RegExp(prefix + '(a)\\256{2,3}', 'iu').exec('aAAA')[0]);
check('replace', () => 'ab'.replace(new RegExp(prefix + '(?<last>b)', 'g'), '($<last>)'));
check('sticky', () => {
  const re = new RegExp(prefix + '(b)', 'y');
  re.lastIndex = 1;
  return [re.exec('ab')[256], re.lastIndex];
});
check('nested sets', () => new RegExp('[[a]--[b]]' + prefix + '(c)', 'v').exec('ac')[256]);
check('reuse', () => {
  const source = prefix + '(a|b)';
  return ['a', 'b'].map(s => new RegExp(source).exec(s)[256]);
});
fetch('/samples?' + encodeURIComponent(JSON.stringify(results)));
</script>"""


if __name__ == "__main__":
    host = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080/"
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        expected = samples(browser, PAGE)
        assert expected["compile32767"] == 65534 and expected["compile32768"] == "SyntaxError"
        assert expected["number"] == ["aa", "a", [0, 1]]
        assert expected["name"][-1] == [1, 3]
        actual = samples(browser, PAGE, host)
        assert actual == expected, {
            key: (actual.get(key), value)
            for key, value in expected.items()
            if actual.get(key) != value
        }
        print(f"All {len(expected)} RegExp cases match Chromium {browser.version}")
        browser.close()

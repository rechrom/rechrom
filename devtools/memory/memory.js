'use strict';

// One outstanding request, one optional baseline and a bounded series of
// totals. Reading this browser also measures the panel's own Page.
const $ = id => document.getElementById(id);
const buttons = ['name', 'self', 'total', 'delta'];
const captions = ['Allocation', 'Self', 'Total', 'Change'];
const units = ['MB', 'MiB', 'KiB', 'B'];
const opened = new Set();
const samples = [];
let current, baseline, panelId, paused = false, waiting = false, timer, full = false;
let unit = 0, changes = false, sort = 'total', order = -1, lastRows = [];

function bytes(value, index = unit) {
  if (units[index] === 'B') return String(value);
  const n = value / [1e6, 1048576, 1024][index];
  return n > 0 && n < .01 ? '<0.01' : n.toFixed(2);
}
function mb(value) { return bytes(value, 0) + ' MB'; }
function signed(value) { return value === 0 ? '—' : (value > 0 ? '+' : '−') + bytes(Math.abs(value)); }
function text(element, value) {
  if (element.textContent === value) return;
  const node = element.firstChild;
  if (node && node.nodeType === 3 && !node.nextSibling) node.data = value;
  else element.textContent = value;
}
function add(parent, tag, cls) {
  const el = document.createElement(tag);
  el.className = cls;
  parent.appendChild(el);
  return el;
}
function request() {
  clearTimeout(timer);
  if (waiting) return;
  waiting = true;
  const port = $('rechrom-message');
  port.value = 'sample';
  port.dispatchEvent(new Event('rechrom-message'));
}

// Only synthetic ledger nodes use their name. Real allocators have stable
// identities within this browser, including repeated Page and DOM names.
function key(n) { return n.id === undefined ? n.name : String(n.id); }
function size(n) { return n ? n.totalBytes ?? n.bytes : 0; }
function direct(n) {
  if (!n.children) return n.bytes;
  return size(n.children.find(c => c.name === 'Self'));
}
// A host may send just a heap tree. Extra capacity and budget data are
// optional, e.g. for hosts that do not impose a fixed memory limit.
function prepare(sample) {
  const { ledger } = sample;
  const heap = ledger.children?.find(n => n.kind === 'heap') ?? ledger;
  const engine = heap.children?.find(n => n.kind === 'engine') ?? heap;
  const browser = engine.children?.find(n => n.name === 'Browser') ?? engine;
  const other = engine.children?.find(n => n.kind === 'unattributed');
  return { ...sample, heap, engine, browser, other };
}
function merge(a, b) {
  const n = b || a;
  const rows = new Map();
  for (const c of a?.children ?? []) if (c.name !== 'Self') rows.set(key(c), [c]);
  for (const c of b?.children ?? []) {
    if (c.name !== 'Self') rows.set(key(c), [rows.get(key(c))?.[0], c]);
  }
  const children = [], names = new Map();
  for (const pair of rows.values()) {
    if (!size(pair[0]) && !size(pair[1])) continue;
    const child = merge(pair[0], pair[1]);
    names.set(child.name, (names.get(child.name) || 0) + 1);
    children.push(child);
  }
  // Show IDs for duplicates, but keep every Page searchable by its ID.
  for (const c of children) if (names.get(c.name) > 1) c.name = c.pageLabel || c.name + ' #' + c.id;
  let name = n.name, pageLabel;
  if (name === 'Page') {
    const title = n.title || (n.id === panelId ? 'Memory panel' : '');
    pageLabel = 'Page #' + n.id + (title ? ' · ' + title : '');
    name = title ? 'Page · ' + title : pageLabel;
  }
  return { id:key(n), name, pageLabel, total:size(b), self:b ? direct(b) : 0,
    delta:size(b) - size(a), gone:!b, children };
}
function compare(x, y) {
  if (sort === 'name') return order * (x.name === y.name ? 0 : x.name < y.name ? -1 : 1);
  return order * (x[sort] - y[sort]);
}
function drawTree() {
  if (!current) return;
  const root = sample => sample && (full ? sample.ledger : sample.heap);
  const tree = merge(root(baseline), root(current));
  const query = $('filter').value.trim().toLowerCase();
  const retained = new Set([key(current.ledger)]);
  function filtered(node, inherited) {
    retained.add(node.id);
    const match = inherited || node.name.toLowerCase().includes(query) ||
      node.pageLabel?.toLowerCase().includes(query);
    node.children = node.children.filter(c => filtered(c, match)).sort(compare);
    return (match && (!changes || node.delta !== 0)) || node.children.length > 0;
  }
  const rows = [];
  function walk(node, depth, parent) {
    const expanded = !!(query || changes || opened.has(node.id));
    rows.push({ node, depth, expanded, parent });
    if (expanded) for (const c of node.children) walk(c, depth + 1, node.total);
  }
  if (filtered(tree, false)) walk(tree, 0, tree.total);
  for (const id of opened) if (!retained.has(id)) opened.delete(id);
  const container = $('tree');
  const top = container.scrollTop;
  while (lastRows.length > rows.length) lastRows.pop().el.remove();
  $('empty').hidden = !!rows.length;
  for (let i = 0; i < rows.length; ++i) {
    const {node, depth, expanded, parent} = rows[i];
    let row = lastRows[i];
    if (!row) {
      const el = add(container, 'button', 'row');
      el.setAttribute('role', 'treeitem');
      const name = add(el, 'span', 'name');
      const self = add(el, 'span', 'self');
      const total = add(el, 'span', 'total');
      const value = add(total, 'b', '');
      const bar = add(total, 'span', '');
      const delta = add(el, 'span', 'delta');
      row = {el, name, self, value, bar, delta};
      lastRows.push(row);
      el.addEventListener('click', () => {
        if (!row.branch || $('filter').value.trim() || changes) return;
        if (!opened.delete(row.key)) opened.add(row.key);
        drawTree();
      });
    }
    row.key = node.id;
    row.branch = node.children.length > 0;
    row.el.className = 'row' + (!depth ? ' root' : node.gone ? ' gone' : '');
    row.el.setAttribute('aria-level', String(depth + 1));
    if (row.branch) row.el.setAttribute('aria-expanded', String(expanded));
    else row.el.removeAttribute('aria-expanded');
    row.el.title = (node.pageLabel || node.name) + ' · ' + node.total + ' B · Self ' + node.self + ' B' +
      (baseline ? ' · Change ' + node.delta + ' B' : '') + (node.gone ? ' · Released' : '');
    row.name.style.paddingLeft = (4 + depth * (globalThis.innerWidth < 320 ? 5 : 12)) + 'px';
    text(row.name, node.name);
    text(row.self, node.self ? bytes(node.self) : '—');
    text(row.value, bytes(node.total));
    row.bar.style.width = (parent ? 85 * node.total / parent : 0) + '%';
    row.delta.hidden = !baseline;
    if (baseline) {
      text(row.delta, signed(node.delta));
      row.delta.className = 'delta ' + (node.delta > 0 ? 'increase' : node.delta < 0 ? 'decrease' : '');
    }
  }
  container.scrollTop = top;
}

let zoomed = false;
const ticks = [];
for (let i = 0; i <= 4; ++i) {
  const line = add($('axis'), 'div', 'tick');
  line.style.bottom = i * 25 + '%';
  ticks.push(add(line, 'span', ''));
}
const slots = [];
for (let i = 0; i < 60; ++i) {
  const column = add($('chart'), 'div', 'sample');
  const other = add(column, 'span', '');
  slots.push({column, other});
}
function drawBudget(budget) {
  const { usedBytes, limitBytes, availableBytes, growthBytes, estimated, pressure } = budget || {};
  const known = Number.isFinite(availableBytes);
  const split = known && Number.isFinite(growthBytes);
  $('overview').setAttribute('data-pressure', pressure || 'normal');
  text($('available-label'), estimated ? 'Est. available' : 'Available');
  text($('available'), known ? mb(availableBytes) : '—');
  text($('capacity'), limitBytes ? mb(limitBytes) : '—');
  $('budget').hidden = !limitBytes || !known;
  if ($('budget').hidden) return;
  const percent = 100 * usedBytes / limitBytes;
  const growth = split ? growthBytes : 0;
  const pool = availableBytes - growth;
  $('used').style.width = percent + '%';
  $('pool').style.width = (100 * pool / limitBytes) + '%';
  $('growth').style.width = (100 * growth / limitBytes) + '%';
  text($('percent'), percent.toFixed(1) + '% used');
  text($('reusable'), (estimated ? '≈' : '') + mb(pool) + (split ? ' in pool' : ' available'));
  $('expandable').hidden = !split;
  if (split) text($('expandable'), mb(growth) + ' to grow');
  $('estimate').hidden = !estimated;
  $('meter').setAttribute('aria-label', $('percent').textContent + ', ' +
    $('available-label').textContent + ' ' + $('available').textContent);
}
function drawBaseline() {
  const pages = current.browser.children?.filter(c => c.name === 'Page').length || 0;
  text($('baseline'), baseline ? 'Baseline ' + mb(size(baseline.heap)) : pages + ' page owners');
}
function drawSummary() {
  const { heap, engine, other, budget } = current;
  text($('heap'), mb(size(heap)));
  drawBudget(budget);
  $('other').hidden = $('coverage').hidden = !other;
  if (other) {
    text($('other'), 'Unattributed ' + mb(size(other)));
    const attributed = size(engine) - size(other);
    text($('coverage'), size(engine) ? (100 * attributed / size(engine)).toFixed(2) + '% of engine attributed' : 'Empty heap');
  }
  drawBaseline();
  samples.push([size(heap), size(other)]);
  if (samples.length > slots.length) samples.shift();
  drawTrend();
}
function drawTrend() {
  const peak = Math.max(...samples.map(h => h[0]));
  const limit = current.budget?.limitBytes;
  // Keep the denominator fixed. Zoom only changes the visible range.
  const top = limit ? (zoomed ? Math.min(100, Math.max(10, Math.ceil(peak / limit * 10) * 10)) : 100)
    : Math.max(1, Math.ceil(peak / 1e6));
  const scale = limit ? limit * top / 100 : top * 1e6;
  text($('trend-label'), limit ? 'Heap trend' : 'Heap trend (MB)');
  text($('range'), samples.length + ' sample' + (samples.length === 1 ? '' : 's'));
  $('zoom').hidden = !limit || (!zoomed && peak > limit * .9);
  text($('zoom'), zoomed ? 'Full scale' : 'Zoom in');
  for (let i = 0; i <= 4; ++i) {
    text(ticks[i], String(i * top / 4) + (limit ? '%' : ''));
  }
  for (let i = 0; i < slots.length; ++i) {
    const [live, rest] = samples[i] || [0,0];
    const {column, other} = slots[i];
    column.hidden = i >= Math.max(12, samples.length);
    column.style.borderTopWidth = live ? '2px' : '0px';
    column.style.height = (live / scale * 100) + '%';
    other.style.height = (live ? rest / live * 100 : 0) + '%';
    column.title = live ? 'Heap ' + mb(live) + ' · Unattributed ' + mb(rest) : '';
  }
  const latest = size(current.heap);
  $('guide').style.bottom = (latest / scale * 100) + '%';
  text($('now'), 'Now ' + mb(latest));
  text($('scale'), 'Peak ' + mb(peak));
  $('plot').setAttribute('aria-label', 'Heap trend, ' + $('now').textContent + ', ' +
    $('scale').textContent + (limit ? ', ' + $('percent').textContent : ''));
}
function controls() {
  text($('state'), paused ? 'Paused' : 'Live');
  $('state').className = paused ? 'paused' : '';
  text($('pause'), paused ? 'Resume' : 'Pause');
  $('pause').title = paused ? 'Resume automatic updates' : 'Pause automatic updates';
  $('pin').disabled = !current;
  $('reset').hidden = $('changes').hidden = $('by-delta').hidden = !baseline;
  document.body.className = (baseline ? 'comparing ' : '') + (units[unit] === 'B' ? 'exact' : '');
  $('changes').setAttribute('aria-pressed', String(changes));
  $('fold').disabled = !!($('filter').value.trim() || changes);
  text($('units'), units[unit]);
  $('scope').hidden = !current || current.ledger === current.heap;
  text($('scope'), full ? 'Capacity ⇄' : 'Heap ⇄');
  for (let i = 0; i < buttons.length; ++i)
    text($('by-' + buttons[i]), captions[i] + (buttons[i] === sort ? order > 0 ? ' ↑' : ' ↓' : ''));
}
function draw() { controls(); drawTree(); }
$('pause').addEventListener('click', () => {
  paused = !paused;
  clearTimeout(timer);
  if (!paused) request();
  controls();
});
$('refresh').addEventListener('click', request);
$('zoom').addEventListener('click', () => { zoomed = !zoomed; drawTrend(); });
$('pin').addEventListener('click', () => {
  baseline = current;
  drawBaseline();
  draw();
});
$('reset').addEventListener('click', () => {
  baseline = undefined;
  changes = false;
  if (sort === 'delta') sort = 'total';
  drawBaseline();
  draw();
});
$('scope').addEventListener('click', () => { full = !full; draw(); });
$('changes').addEventListener('click', () => { changes = !changes; draw(); });
$('units').addEventListener('click', () => { unit = (unit + 1) % units.length; draw(); });
$('fold').addEventListener('click', () => {
  opened.clear();
  drawTree();
});
$('filter').addEventListener('input', draw);
for (const k of buttons) $('by-' + k).addEventListener('click', () => {
  order = k === sort ? -order : k === 'name' ? 1 : -1;
  sort = k;
  draw();
});

globalThis.RechromHost = {
  ready(owner) { panelId = owner; $('pin').disabled = true; request(); },
  receive(message) {
    waiting = false;
    const sample = JSON.parse(message);
    $('notice').hidden = sample.status === 'balanced';
    if (sample.status === 'balanced') {
      current = prepare(sample);
      if (!samples.length) {
        for (const node of [current.ledger, current.heap, current.engine, current.browser]) opened.add(key(node));
      }
      drawSummary();
      draw();
    } else {
      text($('notice'), sample.status === 'inconsistent'
        ? 'Counters changed during capture. Keeping the last balanced snapshot.'
        : 'Heap accounting unavailable.');
    }
    if (!paused) timer = setTimeout(request, 1500);
  }
};

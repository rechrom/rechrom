import assert from 'node:assert/strict';
import test from 'node:test';
import { memorySnapshot } from '../../../crates/platform/platform_web/memory.js';

function sample() {
  const children = [
    { name: 'Page', title: 'Browser controls', id: 2, liveBytes: 20, directBytes: 20, children: [] },
    { name: 'Page', title: 'Example', id: 3, liveBytes: 30, directBytes: 10, children: [
      { name: 'DOM', id: 4, liveBytes: 20, directBytes: 20, children: [] },
    ] },
  ];
  return {
    heap: { name: 'Rust', liveBytes: 67, children },
    instance: { name: 'Browser', id: 1, liveBytes: 55, directBytes: 5, children },
    wasiHeap: { usableBytes: 80, skiaNetUsableBytes: -1 },
    linearBytes: 100,
  };
}

test('each owner occurs once and only leaves contribute bytes', () => {
  const raw = sample();
  const stats = memorySnapshot(raw, 200, 3);
  assert.equal(stats.heap, raw.heap);
  assert.equal(stats.instance, raw.instance);
  assert.equal(stats.wasiHeap.spawnedWorkers, 3);
  const json = JSON.parse(JSON.stringify(stats));
  assert.equal(json.status, 'balanced');
  assert.equal(json.diagnostics.skiaNetUsableBytes, -1);
  for (const key of ['instance', 'heap', 'wasiHeap', 'linearBytes', 'platform']) {
    assert.ok(!(key in json));
  }

  const leaves = [];
  function sum(node) {
    if (!node.children) {
      leaves.push([node.name, node.bytes]);
      return node.bytes;
    }
    assert.ok(!('bytes' in node));
    const total = node.children.reduce((n, c) => n + sum(c), 0);
    assert.equal(total, node.totalBytes);
    return total;
  }
  assert.equal(sum(json.ledger), 100);
  const browser = json.ledger.children[0].children[0].children[0];
  assert.deepEqual(browser.children.slice(0, 2).map(c => c.id), [2, 3]);
  assert.deepEqual(browser.children.slice(0, 2).map(c => c.title), ['Browser controls', 'Example']);
  assert.ok(!('title' in browser.children[1].children[0]));
  assert.deepEqual(leaves, [
    ['Page', 20], ['DOM', 20], ['Self', 10], ['Self', 5],
    ['UnattributedRust', 12], ['OtherWASI', 13], ['OutsideWASI', 20],
  ]);
});

test('a racing sample cannot manufacture a balanced result', () => {
  for (const change of [
    s => { s.heap.liveBytes = 54; },
    s => { s.wasiHeap.usableBytes = 66; },
    s => { s.linearBytes = 79; },
    s => { s.instance.directBytes++; },
  ]) {
    const raw = sample();
    change(raw);
    const stats = memorySnapshot(raw, 200, 3);
    assert.equal(stats.status, 'inconsistent');
    assert.equal(stats.ledger, null);
  }
});

test('an older module can still report its original heap', () => {
  const raw = sample();
  delete raw.wasiHeap;
  const stats = memorySnapshot(raw, 200, 3);
  assert.equal(stats.status, 'unavailable');
  assert.equal(stats.ledger, null);
  assert.equal(stats.wasiHeap, null);
  assert.equal(stats.heap, raw.heap);
  const absent = memorySnapshot({ heap: null, linearBytes: 100 }, 200, 3);
  assert.equal(absent.instance, null);
  assert.equal(absent.platform, null);
  assert.equal(absent.status, 'unavailable');
});

test('a host capture contributes only its checked remainder, once', () => {
  const raw = sample();
  raw.heap.otherBytes = 12;
  const stats = memorySnapshot(raw, 200, 3);
  const rust = stats.ledger.children[0].children[0];
  assert.equal(rust.totalBytes, 67);
  assert.deepEqual(rust.children[1], { name: 'UnattributedRust', bytes: 12, source: 'host' });
  for (const other of [null, -1, 11, 13]) {
    raw.heap.otherBytes = other;
    const invalid = memorySnapshot(raw, 200, 3);
    assert.equal(invalid.status, 'inconsistent');
    assert.equal(invalid.ledger, null);
  }
});

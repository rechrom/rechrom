'use strict';

const $ = id => document.getElementById(id);
const pending = new Map();
let serial = 0;
function send(method, params = {}) {
  const id = ++serial;
  return new Promise((resolve, reject) => {
    pending.set(id, {resolve, reject});
    const port = $('rechrom-message');
    port.value = JSON.stringify({id, method, params});
    port.dispatchEvent(new Event('rechrom-message'));
  });
}
async function evaluate(expression) {
  const {result, exceptionDetails} = await send('Runtime.evaluate', {expression,generatePreview:true,awaitPromise:true,objectGroup:'console'});
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description || exceptionDetails.text);
  return result;
}
function add(parent, tag, cls, text) {
  const node = document.createElement(tag);
  node.className = cls;
  if (text !== undefined) node.textContent = text;
  parent.appendChild(node);
  return node;
}
function span(parent, cls, text) { return add(parent, 'span', cls, text); }
function report(error) {
  $('error').hidden = !error;
  $('error').textContent = error ? error.message : '';
}
function onClick(id, action) {
  $(id).addEventListener('click', () => {
    report(null);
    Promise.resolve().then(action).catch(report);
  });
}
const panels = ['elements', 'console', 'network', 'performance'];
async function show(name) {
  if (picking && name !== 'elements') await setPicker(false);
  for (const panel of panels) {
    $(panel).hidden = name !== panel;
    $('tab-' + panel).setAttribute('aria-selected', String(name === panel));
  }
  if (name === 'elements') await refreshTree();
  else await send('Overlay.hideHighlight');
  if (name === 'network') drawNetwork();
  if (name === 'performance' && recording && !$('analysis').hidden) paintTrace();
  if (name === 'performance' && !metricsEnabled) {
    metricsEnabled=true;
    const localClock=await resetVitals();
    try {
      const types = ['largest-contentful-paint','layout-shift'];
      // The optional event timeline uses Rechrom's existing Event Timing entries.
      // Upstream only accepts the two standard timeline types.
      if (localClock) types.push('event');
      await send('PerformanceTimeline.enable',{eventTypes:types});
    } catch (error) { metricsEnabled=false; throw error; }
  }
  if (name === 'console') $('expression').focus();
}
for (const name of panels) onClick('tab-' + name, () => show(name));

// Elements. Keep the agent's node ids across refreshes and fetch deeper
// branches on demand. Only the Console sends JavaScript to the inspected page.
const branches = new Map();
let root, selected, computed = false, styleRequest = 0, treeRequest = 0, treeTimer;
const collapsed = new Set();
const highlightConfig = {contentColor:{r:111,g:168,b:220,a:0.38}};
let picking = false, visibleRows = [], targetRow, revealSerial = 0, maxRows = 300;
let matches = [], matchIndex = -1;
function pressed(id,value) {
  $(id).setAttribute('aria-pressed',String(value));
  return value;
}
async function setPicker(enable) {
  if (enable && $('elements').hidden) await show('elements');
  await send('Overlay.setInspectMode',{mode:enable ? 'searchForNode' : 'none',highlightConfig});
  picking = pressed('pick',enable);
}
onClick('pick',() => setPicker(!picking));
async function reveal(nodeId) {
  const serial = ++revealSerial;
  if (!nodeId) return;
  // Walk the parent chain only as far as a loaded branch. A collapsed
  // ancestor or a branch below the initial depth may contain the result.
  const path = [];
  let id = nodeId;
  while (id && id !== root.nodeId && path.length < 128) {
    path.push(id);
    const node = branches.get(id) || (await send('DOM.describeNode',{nodeId:id,depth:0})).node;
    if (serial !== revealSerial) return;
    id = node.parentId;
  }
  let parent = root;
  for (const id of path.reverse()) {
    if (!parent.children?.some(child => child.nodeId === id)) {
      const result = await send('DOM.describeNode',{nodeId:parent.nodeId,depth:1});
      if (serial !== revealSerial) return;
      parent.children = result.node.children;
    }
    collapsed.delete(parent.nodeId);
    parent = parent.children?.find(child => child.nodeId === id);
    if (!parent) return scheduleRefresh();
  }
  selected = {nodeId};
  drawTree();
  if (selected?.nodeId !== nodeId && visibleRows.length === maxRows) {
    maxRows = 4096;
    selected = {nodeId};
    drawTree();
  }
  if (targetRow) targetRow.scrollIntoView?.({block:'nearest'});
  await refreshStyle();
}
async function inspected(id) {
  picking = pressed('pick',false);
  if ($('elements').hidden || !root) await show('elements');
  const {nodeIds} = await send('DOM.pushNodesByBackendIdsToFrontend',{backendNodeIds:[id]});
  await reveal(nodeIds[0]);
}
function find() {
  $('find').hidden = false;
  $('selector').focus();
}
onClick('find-button',find);
onClick('dismiss-find',() => { $('find').hidden = true; });
async function nextMatch(direction) {
  const selector = $('selector').value.trim();
  if (!selector || !root) return;
  if (!matches.length) {
    const result = await send('DOM.querySelectorAll',{nodeId:root.nodeId,selector});
    if (selector !== $('selector').value.trim()) return;
    matches = result.nodeIds;
    matchIndex = direction > 0 ? -1 : 0;
  }
  if (!matches.length) { $('matches').textContent = '0 of 0'; return; }
  matchIndex = (matchIndex + direction + matches.length) % matches.length;
  $('matches').textContent = (matchIndex+1) + ' of ' + matches.length;
  await reveal(matches[matchIndex]);
}
onClick('next',() => nextMatch(1));
$('selector').addEventListener('input',() => {matches=[]; $('matches').textContent='';});
$('selector').addEventListener('keydown',e => {
  if (e.key === 'Enter') nextMatch(e.shiftKey ? -1 : 1).catch(report);
  if (e.key === 'Escape') $('find').hidden = true;
});
$('tree').addEventListener('keydown',e => {
  const index = visibleRows.indexOf(selected);
  if (index < 0) return;
  if (e.key === 'ArrowLeft' && selected.count && !selected.folded ||
      e.key === 'ArrowRight' && selected.count && selected.folded) {
    select(selected,true).catch(report);
  } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown' || e.key === 'ArrowLeft') {
    const id = e.key === 'ArrowLeft' ? selected.node.parentId :
      visibleRows[index+(e.key === 'ArrowUp' ? -1 : 1)]?.nodeId;
    if (id !== root.nodeId) reveal(id).catch(report);
  } else if (e.key === 'Delete' && selected.depth > 1) {
    send('DOM.removeNode',{nodeId:selected.nodeId}).then(refreshTree).catch(report);
  } else return;
  e.preventDefault();
});
async function refreshTree() {
  const request = ++treeRequest;
  let result;
  try { result = await send('DOM.getDocument', {depth:5}); }
  catch (error) {
    if (!error.message.includes('DOM response too large')) throw error;
    result = await send('DOM.getDocument', {depth:2});
  }
  if (request !== treeRequest) return;
  if (root?.nodeId !== result.root.nodeId) {
    collapsed.clear();
    maxRows = 300;
    matches = [];
    const html = result.root.children.find(n => n.nodeType === 1);
    const head = html?.children.find(n => n.localName === 'head');
    if (head) collapsed.add(head.nodeId);
    const body=html?.children?.find(n=>n.localName==='body');
    for (const child of body?.children || []) if (child.childNodeCount) collapsed.add(child.nodeId);
  }
  branches.clear();
  root = result.root;
  drawTree();
  await refreshStyle();
}
function scheduleRefresh() {
  if (treeTimer || $('elements').hidden) return;
  treeTimer = setTimeout(() => {
    treeTimer = null;
    if (!$('elements').hidden) refreshTree().catch(report);
  }, 150);
}
async function select(row, toggle) {
  selected = row;
  if (toggle) {
    if (!row.node.children) {
      await send('DOM.requestChildNodes', {nodeId:row.nodeId, depth:2});
      return;
    } else if (collapsed.has(row.nodeId)) collapsed.delete(row.nodeId);
    else collapsed.add(row.nodeId);
  }
  drawTree();
  await refreshStyle();
}
function drawTree() {
  const tree = $('tree');
  const scroll = tree.scrollTop;
  const left = tree.scrollLeft;
  tree.textContent = '';
  const rows = visibleRows = [];
  targetRow = null;
  function visit(node, trail) {
    if (node.nodeType === 10) add(tree,'div','muted doctype','<!DOCTYPE ' + node.nodeName + '>');
    if (node.nodeType !== 1 || rows.length >= maxRows) return;
    const {nodeId,localName:tag,attributes,children} = node;
    branches.set(nodeId,node);
    const attrs = [];
    let label = tag;
    for (let i = 0; i < attributes.length; i += 2) {
      if (attributes[i] === 'id') label += '#' + attributes[i+1];
      if (attrs.length < 8) attrs.push([attributes[i],attributes[i+1].slice(0,120)]);
    }
    const count = children ? children.filter(n => n.nodeType === 1).length : node.childNodeCount;
    const folded = !children || collapsed.has(nodeId);
    const text = count ? '' : children?.find(n => n.nodeType === 3)?.nodeValue.trim().slice(0,90).replace(/\s+/g,' ');
    const row = {node,nodeId,tag,attrs,depth:trail.length,trail:trail.concat(label),count,folded,text};
    rows.push(row);
    if (!folded) for (const child of children) visit(child,row.trail);
  }
  for (const node of root.children) visit(node,[]);
  selected = rows.find(row => row.nodeId === selected?.nodeId) || rows.find(row => row.tag === 'body') || rows[0];
  const stack = [];
  function close(depth) {
    while (stack.length && stack[stack.length-1].depth >= depth) {
      const end = stack.pop();
      const line = add(tree,'div','node tag','</' + end.tag + '>');
      line.style.paddingLeft = (14 + end.depth * 12) + 'px';
    }
  }
  for (const row of rows) {
    close(row.depth);
    const folded = row.folded;
    const line = add(tree,'div',row === selected ? 'node selected' : 'node');
    if (row === selected) targetRow = line;
    line.style.paddingLeft = (row.depth * 12) + 'px';
    const arrow = span(line,'arrow',row.count && (row.depth || folded) ? (folded ? '▶' : '▼') : '');
    span(line,'tag','<' + row.tag);
    for (const [name,value] of row.attrs) {
      span(line,'attr',' ' + name);
      const field = span(line,'value','="' + value + '"');
      field.addEventListener('dblclick', () => editAttribute(row,name));
    }
    span(line,'tag','>');
    if (row.count && !folded) stack.push(row);
    else if (!/^(area|base|br|col|embed|hr|img|input|link|meta|source|track|wbr)$/.test(row.tag)) {
      if (row.count) span(line,'muted','…');
      else if (row.text) {
        const text = span(line,'',row.text);
        text.addEventListener('dblclick',() => {
          const child = row.node.children.find(n => n.nodeType === 3);
          if (!child) return;
          const field = add(text,'input','declarations code');
          field.value = child.nodeValue;
          field.focus();
          field.addEventListener('click',e => e.stopPropagation());
          field.addEventListener('keydown',e => {
            e.stopPropagation();
            if (e.key === 'Escape') drawTree();
            if (e.key === 'Enter') send('DOM.setNodeValue',{nodeId:child.nodeId,value:field.value}).then(refreshTree).catch(report);
          });
        });
      }
      span(line,'tag','</' + row.tag + '>');
    }
    line.addEventListener('mouseenter',() => send('Overlay.highlightNode',{
      nodeId:row.nodeId, highlightConfig
    }).catch(() => {}));
    line.addEventListener('mouseleave',() => send('Overlay.hideHighlight').catch(report));
    line.addEventListener('click', event => {
      if (event.target.tagName === 'INPUT') return;
      select(row, row.count && (event.target === arrow || (row === selected && event.target === line))).catch(report);
    });
  }
  close(0);
  if (rows.length === maxRows) add(tree,'button','blue','Show more').addEventListener('click',() => {maxRows += 300; drawTree();});
  tree.scrollTop = scroll;
  tree.scrollLeft = left;
}
function editAttribute(row,name,append = false) {
  if (!row) return;
  const attrs = row.node.attributes;
  const i = attrs.findIndex((a,k) => !(k%2) && a === name);
  const box = $('edit');
  box.hidden = false;
  $('attr-name').value = name;
  $('attr-value').value = i < 0 ? '' : attrs[i+1];
  if (append && $('attr-value').value.trim()) $('attr-value').value = $('attr-value').value.trim().replace(/;?$/,'; ');
  $('attr-value').focus();
  const save = async remove => {
    const key = $('attr-name').value.trim();
    if (!key) return;
    await send(remove ? 'DOM.removeAttribute' : 'DOM.setAttributeValue',
      {nodeId:row.nodeId,name:key,value:$('attr-value').value});
    box.hidden = true;
    await refreshTree();
  };
  $('apply').onclick = () => save(false).catch(report);
  $('remove').onclick = () => save(true).catch(report);
  $('attr-value').onkeydown = e => {
    if (e.key === 'Enter') save(false).catch(report);
    if (e.key === 'Escape') box.hidden = true;
  };
}
onClick('edit-style',() => editAttribute(selected,'style'));
onClick('new-rule',() => editAttribute(selected,'style',true));
onClick('edit-attr',() => editAttribute(selected,''));
onClick('cancel-edit',() => { $('edit').hidden = true; });
function changeTree(method,p) {
  if (method !== 'DOM.setChildNodes') matches = [];
  if (method === 'DOM.documentUpdated') ++revealSerial;
  if (method === 'DOM.documentUpdated') {
    $('edit').hidden = true;
    branches.clear();
    return scheduleRefresh();
  }
  const node = branches.get(p.parentId || p.parentNodeId || p.nodeId);
  if (!node || $('elements').hidden) return scheduleRefresh();
  if (method === 'DOM.setChildNodes') {
    node.children = p.nodes;
    collapsed.delete(node.nodeId);
  } else if (method === 'DOM.childNodeRemoved' && node.children) {
    node.children = node.children.filter(child => child.nodeId !== p.nodeId);
  } else if (method === 'DOM.childNodeInserted' && node.children) {
    const at = p.previousNodeId ? node.children.findIndex(child => child.nodeId === p.previousNodeId) : -1;
    if (p.previousNodeId && at < 0) return scheduleRefresh();
    if (!node.children.some(child => child.nodeId === p.node.nodeId)) node.children.splice(at+1,0,p.node);
  } else if (method === 'DOM.attributeModified' || method === 'DOM.attributeRemoved') {
    const attrs = node.attributes;
    const at = attrs.findIndex((a,i) => !(i%2) && a === p.name);
    if (at >= 0) attrs.splice(at,2);
    if (method === 'DOM.attributeModified') attrs.push(p.name,p.value);
  } else return scheduleRefresh();
  drawTree();
  refreshStyle().catch(report);
}
async function refreshStyle() {
  const request = ++styleRequest;
  $('rules').textContent = '';
  $('path').textContent = '';
  $('styles').setAttribute('aria-selected', String(!computed));
  $('computed').setAttribute('aria-selected', String(computed));
  if (!selected) return;
  const response = await send(computed ? 'CSS.getComputedStyleForNode' : 'CSS.getMatchedStylesForNode',
    {nodeId:selected.nodeId});
  if (request !== styleRequest) return;
  const pairs = properties => properties.map(p => [p.name,p.value + (p.important ? ' !important' : '')]);
  const rules = computed ? [['Computed',pairs(response.computedStyle).sort(([a],[b]) => a < b ? -1 : a > b ? 1 : 0)]] : [
    ['element.style',pairs(response.inlineStyle?.cssProperties || [])],
    ...(response.matchedCSSRules||[]).map(({rule}) => [rule.selectorList?.text||'Style rule',pairs(rule.style.cssProperties||[]),rule.style])
  ];
  const ancestors = [];
  for (let node = selected.node; node; node = branches.get(node.parentId)) ancestors.unshift(node.nodeId);
  selected.trail.forEach((label,i) => {
    const crumb = add($('path'),'button','',label);
    crumb.addEventListener('click',() => reveal(ancestors[i]).catch(report));
  });
  $('path').scrollLeft = $('path').scrollWidth;
  if (computed) {
    const {model} = await send('DOM.getBoxModel',{nodeId:selected.nodeId}).catch(() => ({}));
    if (request !== styleRequest) return;
    if (model) drawBox(model);
  }
  for (const [selector, pairs, style] of rules) {
    const box = add($('rules'),'div','rule');
    const heading = add(box,'div','',selector + ' {');
    if (style?.range && style.styleSheetId) {
      const source=add(heading,'button','origin','line '+(style.range.startLine+1));
      source.title='Show CSS source';
      source.addEventListener('click',async ()=>{
        if (source.detail) { source.detail.hidden=!source.detail.hidden; return; }
        try {
          const {text}=await send('CSS.getStyleSheetText',{styleSheetId:style.styleSheetId});
          const lines=text.split('\n'), start=style.range.startLine;
          source.detail=add(box,'div','source',lines.slice(start,Math.min(start+12,style.range.endLine+1)).join('\n').slice(0,2000));
        } catch(error) { report(error); }
      });
      const button = add(heading,'button','blue','Edit');
      button.addEventListener('click',() => {
        const field = add(box,'input','declarations code');
        field.value = style.cssText;
        field.focus();
        button.disabled = true;
        const save = async () => {
          await send('CSS.setStyleTexts',{edits:[{styleSheetId:style.styleSheetId,range:style.range,text:field.value}]});
          await refreshStyle();
        };
        field.addEventListener('keydown',e => {
          if (e.key === 'Enter') save().catch(report);
          if (e.key === 'Escape') refreshStyle().catch(report);
        });
        add(box,'button','blue','Apply').addEventListener('click',() => save().catch(report));
      });
    }
    for (const [name, value] of pairs) {
      const row = add(box,'div','declaration');
      span(row,'prop',name);
      if (/^(#[a-f0-9]{3,8}|rgba?\(.+\))$/i.test(value)) span(row,'swatch').style.backgroundColor = value;
      span(row,'',': ' + value + ';');
    }
    add(box,'div','','}');
  }
  filterStyles();
}
function filterStyles() {
  const term = $('css-filter').value.trim().toLowerCase();
  for (const rule of $('rules').querySelectorAll('.rule')) {
    rule.hidden = !rule.textContent.toLowerCase().includes(term);
    const all = rule.firstChild.textContent.toLowerCase().includes(term);
    for (const line of rule.querySelectorAll('.declaration')) {
      line.hidden = !all && !line.textContent.toLowerCase().includes(term);
    }
  }
}
$('css-filter').addEventListener('input',filterStyles);
function drawBox(model) {
  const outer = add($('rules'),'div','boxmodel');
  let layer = outer;
  const names = ['margin','border','padding','content'];
  const length = (a,i,j) => Math.hypot(a[i]-a[j],a[i+1]-a[j+1]);
  const px = n => String(Math.round(n*10)/10);
  for (let i=0;i<3;i++) {
    const a=model[names[i]], b=model[names[i+1]];
    if (!a || !b) continue;
    layer=add(layer,'div',names[i]);
    span(layer,'boxname',names[i]);
    const gap = (p,q) => {
      const dx=a[q]-a[p], dy=a[q+1]-a[p+1];
      const distance=(dx*(b[p+1]-a[p+1])-dy*(b[p]-a[p]))/(length(a,p,q)||1);
      return distance ? px(distance) : '–';
    };
    span(layer,'',gap(0,2));
    span(layer,'side',gap(6,0)).style.left = '0';
    span(layer,'side',gap(2,4)).style.right = '0';
    span(layer,'',gap(4,6));
  }
  const c=model.content;
  add(layer,'div','content',px(length(c,0,2))+' × '+px(length(c,0,6)));
  for (let i=0;i<3;i++) {
    layer.appendChild(layer.lastChild.previousSibling);
    layer=layer.parentNode;
  }
}
// Width and height are layout-dependent even without a DOM mutation.
let resizeTimer;
window.addEventListener('resize', () => {
  clearTimeout(resizeTimer);
  if (!$('network').hidden) {
    resizeTimer = setTimeout(drawNetwork,150);
  } else if (!$('performance').hidden && !$('analysis').hidden) {
    resizeTimer = setTimeout(() => { sidebar(); paintTrace(); },100);
  } else if (computed && !$('elements').hidden) {
    resizeTimer = setTimeout(() => refreshStyle().catch(report), 150);
  }
});
onClick('refresh',refreshTree);
onClick('styles',() => {computed = false; return refreshStyle();});
onClick('computed',() => {computed = true; return refreshStyle();});

// Console. Keep a bounded history independent of the filtered display.
const history = [];
let cursor = 0, draft = '', level = 0, scrollPending = false;
const levels = ['All levels','Errors','Warnings','Info','Verbose'];
const groups = [];
function clearConsole() {
  groups.length = 0;
  for (const id of ['error-count','warn-count']) {
    $(id).hidden = true;
    $(id).textContent = '';
  }
  $('log').textContent = '';
  $('issues').hidden = true;
}
function filterLine(line) {
  const term = $('console-filter').value.toLowerCase();
  const collapsed = line.groups?.some(group => !group.open);
  line.hidden = !!collapsed || !!(level && line.level !== level) ||
    !line.textContent.toLowerCase().includes(term);
}
function filterLog() {
  for (const line of Array.from($('log').children)) filterLine(line);
}
function sourceLink(line,source,frames) {
  if (!source?.url) return;
  const number=source.lineNumber+1;
  const file=source.url.split('/').pop().split('?')[0] || source.url;
  const where=source.url+':'+number+':'+(source.columnNumber+1);
  const link=add(line,'button','origin blue',(file==='devtools:Runtime.evaluate'?'eval':file)+':'+number);
  link.title=where;
  link.setAttribute('aria-expanded','false');
  let detail;
  function toggle(event) {
    event.stopPropagation();
    if (!detail) {
      detail=add(line,'div','source',where);
      for (const f of frames.slice(1)) add(detail,'div','', (f.functionName || '(anonymous)')+' @ '+f.url+':'+(f.lineNumber+1));
      const request=Array.from(requests.values()).reverse().find(r=>r.url===source.url && !r.redirect);
      if (request) send('Network.getResponseBody',{requestId:request.id}).then(r=>{
        if (r.base64Encoded) return;
        const code=r.body.split('\n')[source.lineNumber];
        if (code) add(detail,'div','',code.slice(0,300));
      }).catch(()=>{});
    } else detail.hidden=!detail.hidden;
    link.setAttribute('aria-expanded',String(!detail.hidden));
    if (arrow) arrow.setAttribute('aria-expanded',String(!detail.hidden));
  }
  link.addEventListener('click',toggle);
  const arrow=line.level<=2 ? add(line,'button','disclose') : null;
  if (arrow) {
    arrow.setAttribute('aria-label','Show source');
    arrow.setAttribute('aria-expanded','false');
    arrow.addEventListener('click',toggle);
  }
}
function consoleMessage(type,args,frames=[]) {
  if (type==='clear') {
    if (!$('keep-log').checked) {
      clearConsole();
      const line=log('','cleared');
      sourceLink(line,frames[0],frames);
      span(line,'','Console was cleared');
      filterLine(line);
    }
    return;
  }
  if (type==='endGroup') { groups.pop(); return; }
  const group=type==='startGroup' || type==='startGroupCollapsed';
  const cls=group ? 'group' : type==='error' || type==='assert' ? 'failure' :
    type==='warning' ? 'warning' : type==='debug' || type==='verbose' ? 'muted' : '';
  const line=log('',cls);
  sourceLink(line,frames[0],frames);
  if (group) {
    const item={open:type==='startGroup'};
    const arrow=add(line,'button','disclose');
    arrow.setAttribute('aria-label','Toggle group');
    arrow.setAttribute('aria-expanded',String(item.open));
    line.addEventListener('click',()=>{
      item.open=!item.open;
      arrow.setAttribute('aria-expanded',String(item.open));
      filterLog();
    });
    if (groups.length<12) groups.push(item);
  }
  if (type==='assert') span(line,'','Assertion failed: ');
  formatMessage(line,args);
  filterLine(line);
}
onClick('levels',() => {
  level = (level + 1) % levels.length;
  $('levels').textContent = levels[level] + ' ▾';
  filterLog();
});
onClick('issues',() => show('console'));
const marks = {
  warning:'<path d="M10 2 1 17h18z"/><path d="M10 7v5m0 1v2" stroke="white" stroke-width="2"/>',
  failure:'<circle cx="10" cy="10" r="8"/><path d="m7 7 6 6m0-6-6 6" stroke="white" stroke-width="1.6"/>'
};
function badge(parent,cls) {
  const icon=span(parent,'badge '+cls+'-mark');
  icon.setAttribute('aria-label',cls==='warning'?'Warning':'Error');
  icon.innerHTML='<svg width="14" height="14" viewBox="0 0 20 20" fill="currentColor">'+marks[cls]+'</svg>';
}
function log(text, cls) {
  const lines=$('log');
  const line=add(lines,'div','line '+cls,text);
  line.level=cls==='failure' ? 1 : cls==='warning' ? 2 : cls==='muted' ? 4 : 3;
  line.groups=groups.slice();
  if (groups.length) {
    line.style.marginLeft=(4+groups.length*14)+'px';
    line.classList.add('nested');
  }
  if (line.level<=2) {
    const count=$(cls==='failure'?'error-count':'warn-count');
    count.hidden=$('issues').hidden=false;
    const n=Number(count.textContent)+1;
    count.textContent='';
    badge(count,cls);
    span(count,'',n);
    badge(line,cls);
  }
  filterLine(line);
  if (lines.childElementCount>150) lines.removeChild(lines.firstChild);
  if (!scrollPending) {
    scrollPending=true;
    queueMicrotask(()=>{
      scrollPending=false;
      $('console-scroll').scrollTop=$('console-scroll').scrollHeight;
    });
  }
  return line;
}
// ConsoleFormat and RemoteObjectPreviewFormatter consume CDP data only.
// Keep page-provided text out of markup, and restrict %c to local text styles.
function consoleStyle(css) {
  const style = {};
  for (const rule of css.split(';')) {
    const split = rule.indexOf(':');
    if (split < 1) continue;
    const key = rule.slice(0,split).trim().toLowerCase();
    const value = rule.slice(split+1).trim();
    if (!/^(?:background(?:-color)?|color|border(?:-radius|-color|-width|-style)?|padding|font(?:-size|-style|-weight|-family)?|line-height|text-decoration)$/.test(key)) continue;
    if (!/^(?:[\w .#%,'"-]|(?:rgba?|hsla?)\([\d .,%/+-]+\))+$/i.test(value)) continue;
    style[key === 'background' ? 'background-color' : key] = value;
  }
  return style;
}
const ansiColors = ['#000','#a00','#0a0','#a50','#00a','#a0a','#0aa','#aaa',
                    '#555','#f55','#5f5','#ff5','#55f','#f5f','#5ff','#fff'];
function ansiStyle(style,sequence) {
  const codes = sequence.split(';').map(Number);
  for (let i=0; i<codes.length; i++) {
    const code = codes[i];
    if (code === 0) style = {};
    else if (code === 1 || code === 2) style['font-weight'] = code === 1 ? 'bold' : 'lighter';
    else if (code === 22) delete style['font-weight'];
    else if (code === 3) style['font-style'] = 'italic';
    else if (code === 23) delete style['font-style'];
    else if (code === 4 || code === 9) style['text-decoration'] = code === 4 ? 'underline' : 'line-through';
    else if (code === 24 || code === 29) delete style['text-decoration'];
    else if (code === 38 || code === 48) {
      const mode = codes[++i];
      const key = code === 38 ? 'color' : 'background-color';
      if (mode === 2) {
        style[key] = 'rgb(' + codes.slice(i+1,i+4).join(',') + ')';
        i += 3;
      } else if (mode === 5) i++;
    } else {
      const index = code % 10 + (code >= 90 ? 8 : 0);
      if (code === 39) delete style.color;
      if (code === 49) delete style['background-color'];
      if (code >= 30 && code <= 37 || code >= 90 && code <= 97) style.color = ansiColors[index];
      if (code >= 40 && code <= 47 || code >= 100 && code <= 107) style['background-color'] = ansiColors[index];
    }
  }
  return style;
}
function consoleText(parent,text,style) {
  if (!text) return;
  if (!style && jsonText(parent,text,true)) return;
  if (style && Object.keys(style).length) {
    parent = span(parent,'styled');
    for (const key of Object.keys(style)) parent.style.setProperty(key,style[key]);
  }
  for (const part of text.split(/(https?:\/\/[^\s<>"']+)/g)) {
    if (!part) continue;
    if (!/^https?:\/\//.test(part)) { span(parent,'',part); continue; }
    const link=add(parent,'button','log-link',part);
    link.title='Filter in Network';
    link.addEventListener('click',event=>{
      event.stopPropagation();
      $('url-filter').value=part;
      showFilters(true);
      show('network').catch(report);
    });
  }
}
function formatMessage(line,args) {
  const formatted = args[0]?.type === 'string';
  let index=0, style, ansi={};
  function write(text) {
    const pattern=/%([%_Oocsdfi])|\x1b\[([\d;]*)m/g;
    let pos=0, match;
    while ((match=pattern.exec(text))) {
      consoleText(line,text.slice(pos,match.index),style);
      pos=pattern.lastIndex;
      const spec=match[1];
      if (!spec) { style=ansi=ansiStyle(ansi,match[2]); continue; }
      if (spec==='%') { consoleText(line,'%',style); continue; }
      if (index>=args.length) { consoleText(line,match[0],style); continue; }
      const arg=args[index++];
      const value=arg.value ?? arg.unserializableValue ?? arg.description ?? arg.subtype ?? arg.type;
      if (spec==='c') style=consoleStyle(String(value));
      else if (spec==='s') write(String(value));
      else if (spec==='o' || spec==='O') showValue(line,arg);
      else if (spec!=='_') consoleText(line,String(arg.type==='number' ? value : NaN),style);
    }
    consoleText(line,text.slice(pos),style);
  }
  if (formatted) write(args[index++].value);
  for (;index<args.length;index++) {
    if (index) span(line,'',' ');
    const arg=args[index];
    if (formatted && arg.type==='string') consoleText(line,arg.value);
    else showValue(line,arg);
  }
}
function quoted(text) {
  const json=JSON.stringify(String(text));
  return json.includes("'") ? json : "'" + json.slice(1,-1).replace(/\\"/g,'"') + "'";
}
function primitive(parent,arg) {
  const kind=arg.subtype || arg.type;
  let text=arg.unserializableValue ?? arg.value ?? arg.description ?? kind;
  if (kind==='string') text=quoted(text);
  if (kind==='accessor') text='(…)';
  if (kind==='object' && text==='Object') text='{…}';
  if (kind==='function' && text==='Function') text='ƒ';
  return span(parent,'token '+kind,text);
}
function propertyName(row,name) {
  span(row,'key',/^[\w$]+$/.test(name) ? name : quoted(name));
  span(row,'',': ');
}
function preview(parent,value) {
  const p=value.preview;
  const title=value.description || p?.description || value.type;
  if (!p || !p.properties.length && !p.overflow && value.subtype!=='array') {
    span(parent,'',title);
    return;
  }
  const array=p.subtype==='array' || value.subtype==='array';
  if (array) span(parent,'muted',title.replace(/^Array/,'') + ' ');
  else if (title!=='Object') span(parent,'',title+' ');
  span(parent,'',array?'[':'{');
  p.properties.forEach((item,i)=>{
    if (i) span(parent,'',', ');
    if (!array || item.name!==String(i)) propertyName(parent,item.name);
    primitive(parent,item);
  });
  if (p.overflow) span(parent,'',', …');
  span(parent,'',array?']':'}');
}
// Live RemoteObjects, console snapshots and parsed bodies share the same
// disclosure. Only RemoteObjects with an objectId may consult the page.
function disclosure(parent,label,fill,open=false) {
  const toggle=add(parent,'button','expand');
  label(toggle);
  const children=add(parent,'div','properties');
  let loaded=false;
  async function setOpen(expanded) {
    children.hidden=!expanded;
    toggle.setAttribute('aria-expanded',String(expanded));
    if (!expanded || loaded) return;
    loaded=true;
    try {
      await fill(children);
      if (!children.childElementCount) add(children,'div','muted','No own properties');
    } catch (error) { add(children,'div','muted',error.message); }
  }
  toggle.addEventListener('click',event=>{
    event.stopPropagation();
    setOpen(children.hidden);
  });
  setOpen(open);
}
function propertyRow(parent,name) {
  const row=add(parent,'div','');
  propertyName(row,name);
  return row;
}
function showValue(parent,value) {
  if (value.type==='string' && jsonText(parent,value.value,true)) return;
  if (!value.objectId && !value.preview) return primitive(parent,value);
  disclosure(parent,button=>preview(button,value),async children=>{
    if (value.objectId) {
      const {result}=await send('Runtime.getProperties',{
        objectId:value.objectId,ownProperties:true,generatePreview:true
      });
      for (const p of result) {
        const row=propertyRow(children,p.name);
        if (p.value) showValue(row,p.value);
        else span(row,'muted','(accessor)');
      }
      return;
    }
    for (const p of value.preview.properties) {
      const row=propertyRow(children,p.name);
      if (p.valuePreview) showValue(row,{...p.valuePreview,preview:p.valuePreview});
      else primitive(row,p);
    }
    if (value.preview.overflow) add(children,'div','muted','Preview limited to the first properties.');
  });
}
function jsonText(parent,text,keepText=false) {
  if (typeof text!=='string' || text.length>32768 || !/^\s*[\[{]/.test(text)) return false;
  let value;
  try { value=JSON.parse(text); } catch (_) { return false; }
  showJSON(parent,value,!keepText,keepText?text:null);
  return true;
}
function jsonToken(value) {
  if (value===null) return {type:'object',subtype:'null'};
  if (Array.isArray(value)) return {type:'object',description:'Array('+value.length+')'};
  return typeof value==='object' ? {type:'object',description:'Object'} : {type:typeof value,value};
}
function showJSON(parent,value,open=false,raw=null) {
  if (value===null || typeof value!=='object') return primitive(parent,jsonToken(value));
  const keys=Object.keys(value), array=Array.isArray(value);
  disclosure(parent,button=>{
    if (raw!==null) { button.textContent=raw; return; }
    const properties=keys.slice(0,5).map(name=>({name,...jsonToken(value[name])}));
    preview(button,{...jsonToken(value),subtype:array?'array':undefined,preview:{properties,overflow:keys.length>5}});
  },children=>{
    let offset=0;
    function more() {
      const end=Math.min(offset+100,keys.length);
      while (offset<end) {
        const name=keys[offset++];
        showJSON(propertyRow(children,name),value[name]);
      }
      if (offset<keys.length) {
        const next=add(children,'button','blue','Show more ('+(keys.length-offset)+' remaining)');
        next.addEventListener('click',()=>{next.remove();more();});
      }
    }
    more();
  },open);
}
async function run() {
  const source = $('expression').value;
  if (!source.trim()) return;
  $('expression').value = '';
  history.push(source);
  if (history.length > 100) history.shift();
  cursor = history.length;
  log(source,'command');
  try {
    const result = await evaluate(source);
    const line = log('','result');
    showValue(line,result);
    filterLine(line);
  } catch (error) { log(error.message, 'failure'); }
  $('expression').focus();
}
onClick('run',run);
async function clearMessages() {
  clearConsole();
  $('expression').focus();
  await Promise.all([send('Runtime.discardConsoleEntries'),send('Log.clear'),
    send('Runtime.releaseObjectGroup',{objectGroup:'console'})]);
}
onClick('clear',clearMessages);
$('expression').addEventListener('keydown', event => {
  if (event.key === 'Enter') { event.preventDefault(); run().catch(report); }
  if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
    event.preventDefault();
    if (cursor === history.length) draft = $('expression').value;
    cursor = Math.max(0,Math.min(history.length,cursor + (event.key === 'ArrowUp' ? -1 : 1)));
    $('expression').value = history[cursor] ?? draft;
  }
});
$('console-filter').addEventListener('input',filterLog);

// Network. Collect while the panel is hidden, redraw once per batch.
const requests = new Map();
let originTime, networkTimer, detail, redirectIndex = 0, detailKind = 'Headers';
let overviewHits=[], netRange, netEnd, domTime, loadTime;
let recordingNetwork = true, sortKey = 'start', direction = 1, resourceType = 'All';
const resourceTypes = {All:null,'Fetch/XHR':['Fetch','XHR'],Doc:['Document'],CSS:['Stylesheet'],JS:['Script'],Font:['Font'],Img:['Image'],Media:['Media'],Other:[]};
const columns = [['Name','url'],['Status','status'],['Type','type'],['Method','method'],['Protocol','protocol'],['Initiator','source'],['Size','bytes'],['Time','duration'],['Waterfall','start']];
for (const name of Object.keys(resourceTypes)) {
  if (name==='Fetch/XHR') span($('types'),'divider');
  const button = add($('types'),'button','',name);
  button.addEventListener('click',() => {resourceType=name; drawNetwork();});
}
function resourceMatches(r) {
  const selected = resourceTypes[resourceType];
  if (!selected) return true;
  if (!selected.length) return !Object.values(resourceTypes).some(types => types?.includes(r.type));
  return selected.includes(r.type);
}
function filterRequest(r,word) {
  if (word.startsWith('-')) return !filterRequest(r,word.replace(/^-+/,''));
  const i = word.indexOf(':');
  if (i > 0) {
    const value=word.slice(i+1);
    switch(word.slice(0,i)) {
      case 'method': return r.method.toLowerCase() === value;
      case 'status-code': return String(r.status) === value;
      case 'mime-type': return (r.response?.mimeType||'').toLowerCase().includes(value);
      case 'domain': return r.url.split('/')[2]?.toLowerCase().includes(value);
      case 'protocol': return r.protocol===value;
      case 'has-response-header': return Object.keys(r.response?.headers||{}).some(k=>k.toLowerCase()===value);
      case 'scheme': return r.url.toLowerCase().startsWith(value+':');
      case 'resource-type': return r.type?.toLowerCase()===value;
      case 'larger-than': {
        const size=/^(\d+)(k|m)?$/.exec(value);
        if (size) return r.bytes > Number(size[1])*(size[2]==='m'?1048576:size[2]==='k'?1024:1);
        break;
      }
      case 'is':
        if (value === 'running') return r.pending;
        if (value === 'error') return failed(r);
        break;
    }
  }
  return r.url.toLowerCase().includes(word);
}
for (const [title,key] of columns) {
  const col = span($('columns'),key === 'url'?'grow':key==='bytes'?'size':['method','protocol','source'].includes(key)?key:'',title);
  col.addEventListener('click',() => {
    direction = sortKey === key ? -direction : 1;
    sortKey = key;
    drawNetwork();
  });
}
function failed(entry) { return !!entry.error || entry.status>=400; }
function showFilters(visible) {
  $('net-filters').hidden=!pressed('show-filters',visible);
}
function findRequest() {
  showFilters(true);
  $('url-filter').focus();
}
onClick('show-filters',()=>showFilters($('net-filters').hidden));
onClick('find-request',findRequest);
for (const id of ['errors','invert']) $(id).addEventListener('change',drawNetwork);
onClick('net-range',()=>{netRange=null;drawNetwork();});
onClick('capture',async () => {
  const enable = !recordingNetwork;
  if (!tracingNetwork) await send(enable ? 'Network.enable' : 'Network.disable');
  recordingNetwork = pressed('capture',enable);
  $('capture').title = (enable?'Stop':'Start')+' recording network log';
  $('net-state').textContent = enable?'':'Paused';
  if (!enable) for (const entry of requests.values()) {
    if (entry.pending) { entry.error='Recording stopped'; entry.pending=false; }
  }
  drawNetwork();
});
function networkEvent(method, p) {
  if (!Number.isFinite(p.timestamp) ||
      !['Network.requestWillBeSent','Network.responseReceived','Network.dataReceived',
        'Network.loadingFinished','Network.loadingFailed'].includes(method)) return;
  if (trace && !$('record').disabled) trackRequest(trace,method,p);
  if (!recordingNetwork) return;
  const time = p.timestamp * 1000;
  if (method === 'Network.requestWillBeSent') {
    if (originTime === undefined) originTime = time;
    let from;
    if (p.redirectResponse && requests.has(p.requestId)) {
      const previous = requests.get(p.requestId);
      from=previous.url;
      requests.delete(p.requestId);
      previous.pending = false;
      previous.redirect = true;
      previous.duration = time - originTime - previous.start;
      previous.response = p.redirectResponse;
      previous.status = previous.response.status;
      if (detail===previous) showRequest(previous,detailKind);
      requests.set('redirect-' + (++redirectIndex),previous);
    }
    const initiator=p.initiator;
    const caller=initiator?.stack?.callFrames?.[0];
    const source=from?'Redirect':caller?.url?caller.url.split('/').pop()+':'+(caller.lineNumber+1):initiator?.type;
    requests.set(p.requestId, {request:p.request,method:p.request.method,initiator,from,source,documentURL:p.documentURL,
      id:p.requestId,loader:p.loaderId,url:p.request.url,type:p.type,start:time-originTime,duration:0,bytes:0,pending:true});
    if (requests.size > 250) requests.delete(requests.keys().next().value);
  }
  const item = requests.get(p.requestId);
  if (!item) return;
  item.duration = Math.max(0,time-originTime-item.start);
  if (method === 'Network.responseReceived') {
    item.status = p.response.status;
    item.response = p.response;
    item.protocol = p.response.protocol;
    item.wait = item.duration;
  }
  if (method === 'Network.dataReceived') item.bytes += p.dataLength;
  if (method === 'Network.loadingFinished' && (p.encodedDataLength || !item.bytes)) item.encoded=p.encodedDataLength;
  if (method === 'Network.loadingFailed') item.error = p.errorText;
  if (method === 'Network.loadingFinished' || method === 'Network.loadingFailed') item.pending = false;
  if (detail === item && method!=='Network.dataReceived') showRequest(item,detailKind);
  if (!$('network').hidden && !networkTimer) {
    networkTimer = setTimeout(() => { networkTimer = null; drawNetwork(); }, 100);
  }
}
// A cross-document commit can replace the frame id. Keep requests from
// the committing loader, including the redirect chain that preceded it.
function networkNavigation(loader) {
  if ($('preserve').checked || !recordingNetwork) return;
  detail=domTime=loadTime=netRange=undefined;
  for (const [key,r] of requests) if (!loader || r.loader!==loader) requests.delete(key);
  if (requests.size) {
    const offset=Math.min(...Array.from(requests.values(),r=>r.start));
    originTime+=offset;
    for (const r of requests.values()) r.start-=offset;
  } else originTime=undefined;
  if (!$('network').hidden) drawNetwork();
}
function clearNetwork() {
  detail = null;
  requests.clear();
  originTime = domTime = loadTime = netRange = undefined;
  drawNetwork();
}
function block(track, start, length, color) {
  const bar = add(track,'div','block');
  bar.style.left = (start * 100) + '%';
  bar.style.width = (length * 100) + '%';
  bar.style.backgroundColor = color;
  return bar;
}
function sizeLabel(n) {
  if (!Number.isFinite(n)) return '—';
  return n<1024 ? n+' B' : n<1048576 ? (n/1024).toFixed(1)+' kB' : (n/1048576).toFixed(1)+' MB';
}
function requestGroup(body,title,pairs) {
  pairs=pairs.filter(([,value])=>value!=null && value!=='');
  if (!pairs.length) return;
  const toggle=add(body,'button','group','▾ '+title);
  const group=add(body,'div','fields');
  toggle.addEventListener('click',()=>{
    group.hidden=!group.hidden;
    toggle.textContent=(group.hidden?'▸ ':'▾ ')+title;
  });
  for (const [name,value] of pairs) {
    const row=add(group,'div','');
    span(row,'muted',name);
    span(row,'',value);
  }
}
function formPairs(raw) {
  function decode(s) {
    try { return decodeURIComponent(s.replace(/\+/g,' ')); } catch (_) { return s; }
  }
  return raw.split('&',200).map(pair=>{
    const i=pair.indexOf('=');
    return [decode(i<0?pair:pair.slice(0,i)),i<0?'(empty)':decode(pair.slice(i+1))||'(empty)'];
  });
}
// networkPanel.css uses the same phase colors in the overview and waterfall.
const netColor={before:'#ababab',waiting:'#37be5f',receiving:'#4c8df6',error:'#dc362e'};
function requestTiming(body,entry) {
  const t=entry.response?.timing || {};
  const duration=entry.duration;
  const offset=t.requestTime*1000-originTime-entry.start;
  const at=n=>n>=0?Math.max(0,n+offset):NaN;
  const send=at(t.sendStart),sent=at(t.sendEnd);
  const headers=at(t.receiveHeadersEnd);
  const phase=(title,start,end,color)=>{
    if (!(end>=start && duration>0)) return;
    const row=add(body,'div','phase');
    span(row,'',title);
    const track=span(row,'track grow');
    if (end>start) block(track,start/duration,(end-start)/duration,color);
    span(row,'',(end-start).toFixed(2)+' ms');
  };
  requestGroup(body,'Resource Scheduling',[['Started at',entry.start.toFixed(2)+' ms']]);
  if (!(t.dnsStart>=0 || t.connectStart>=0)) phase('Before send',0,send,netColor.before);
  phase('DNS Lookup',at(t.dnsStart),at(t.dnsEnd),'#00677f');
  phase('Initial connection',at(t.connectStart),at(t.connectEnd),'#eab308');
  phase('SSL',at(t.sslStart),at(t.sslEnd),'#d190ff');
  phase('Request sent',send,sent,'#009dc1');
  if (sent>=0) phase('Waiting for response',sent,headers,netColor.waiting);
  else phase('Send to headers',send,headers,netColor.waiting);
  if (!entry.pending && !entry.error) phase('Content download',headers,duration,netColor.receiving);
  requestGroup(body,'Total',[[entry.pending?'Pending':'Duration',duration.toFixed(2)+' ms'],
    ['Encoded',sizeLabel(entry.encoded)],['Decoded',sizeLabel(entry.bytes)]]);
}
// Follow the same resource id through redirects. Reused URLs alone are ambiguous.
function traceRequest(entry) {
  return recording?.lanes.get('Network')?.find(e=>e.args.data.requestId===entry.id && e.args.data.url===entry.url);
}
function showRequest(entry,active='Headers') {
  detail=entry;
  const box=$('detail');
  box.hidden=$('net-split').hidden=false;
  box.textContent='';
  const tabs=add(box,'div','tabs');
  add(tabs,'button','icon','×').addEventListener('click',()=>{ detail=null; drawNetwork(); });
  const body=add(box,'div','scroll');
  const query=entry.url.split('#')[0].split(/\?(.+)/)[1];
  const post=entry.request.hasPostData && !entry.redirect;
  let request=0;
  const showTab=async kind=>{
    detailKind=kind;
    const token=++request;
    body.textContent='';
    body.scrollTop=0;
    for (const button of tabs.children) button.setAttribute('aria-selected',String(button.textContent===kind));
    if (kind==='Headers') {
      requestGroup(body,'General',[['Request URL',entry.url],['Request Method',entry.method],
        ['Status Code',entry.error||entry.status||'Pending'],['Protocol',entry.protocol],
        ['Remote Address',entry.response?.remoteIPAddress]]);
      requestGroup(body,'Response Headers',Object.entries(entry.response?.headers||{}));
      requestGroup(body,'Request Headers',Object.entries(entry.request.headers||{}));
    } else if (kind==='Timing') {
      requestTiming(body,entry);
    } else if (kind==='Initiator') {
      const stack=entry.initiator?.stack?.callFrames || [];
      requestGroup(body,'Request initiator',[['Type',entry.source],['Source',entry.initiator?.url],
        ['Document',entry.documentURL!==entry.url?entry.documentURL:null]]);
      requestGroup(body,'Request call stack',stack.map(f=>[f.functionName||'(anonymous)',f.url+':'+(f.lineNumber+1)]));
      const hops=Array.from(requests.values()).filter(r=>r.id===entry.id);
      if (hops.length>1) requestGroup(body,'Redirect chain',hops.map(r=>[r.status||'Pending',r.url]));
    } else {
      const payload=kind==='Payload';
      if (payload && query) requestGroup(body,'Query String Parameters',formPairs(query));
      if (payload && !post) return;
      const text=add(body,'div','rule code','Loading…');
      try {
        const result=payload && entry.request.postData!==undefined ? entry.request :
          await send(payload?'Network.getRequestPostData':'Network.getResponseBody',{requestId:entry.id});
        if (request!==token) return;
        let raw=payload?result.postData:result.body;
        if (payload && Object.entries(entry.request.headers||{}).some(([k,v])=>
            k.toLowerCase()==='content-type' && /application\/x-www-form-urlencoded/i.test(v))) {
          text.remove();
          requestGroup(body,'Form Data',formPairs(raw));
          return;
        }
        if (kind!=='Response' && !result.base64Encoded) {
          text.textContent='';
          if (jsonText(text,raw)) return;
        }
        text.textContent=(result.base64Encoded?'Base64\n':'')+raw.slice(0,32768)+(raw.length>32768?'\n…':'');
      } catch (error) { if (token===request) text.textContent=error.message; }
    }
    if ((kind==='Timing' || kind==='Initiator') && traceRequest(entry)) {
      add(body,'button','blue','Reveal in Performance').addEventListener('click',async ()=>{
        await show('performance');
        const e=traceRequest(entry);
        if (e) {analysis(true);focusEvent(e);}
      });
    }
  };
  const names=['Headers'];
  if (post || query) names.push('Payload');
  if (!entry.pending && !entry.redirect && !entry.error) names.push('Preview','Response');
  names.push('Initiator','Timing');
  for (const name of names) add(tabs,'button','',name).addEventListener('click',()=>showTab(name).catch(report));
  showTab(names.includes(active)?active:'Headers').catch(report);
}
function requestBars(item,paint) {
  const color=item.wait>=0?netColor.waiting:netColor.before;
  paint(0,item.duration,failed(item)?netColor.error:color);
  const t=item.response?.timing;
  if (t?.sendStart>=0) {
    const send=t.requestTime*1000-originTime-item.start+t.sendStart;
    if (send>0) paint(0,Math.min(send,item.duration),netColor.before);
  }
  if (item.wait>=0 && item.duration>item.wait) paint(item.wait,item.duration-item.wait,netColor.receiving);
}
// Both overview strips use 2 canvas pixels per CSS pixel.
function grid(ctx,duration,offset=0,labels=true) {
  if (!(duration>0)) return;
  const {width,height}=ctx.canvas;
  const minimum=duration*145/width;
  const base=10**Math.floor(Math.log10(minimum));
  const step=base*[1,2,5,10].find(n=>n*base>=minimum);
  for (let i=Math.floor(offset/step)+1;i*step<offset+duration;i++) {
    const px=Math.round(width*(i*step-offset)/duration);
    ctx.fillStyle=labels?'#d3e3fd':'#edf2fa';
    ctx.fillRect(px,0,2,height);
    if (labels) {
      ctx.fillStyle='#474747';
      const label=+(i*step).toFixed(3)+' ms';
      const x=px-ctx.measureText(label).width-6;
      if (x>=0) ctx.fillText(label,x,22);
    }
  }
}
function timeGrid(canvas,durationMs,offset=0) {
  canvas.width=Math.max(320,canvas.clientWidth*2);
  const ctx=canvas.getContext('2d');
  ctx.font='20px sans-serif';
  grid(ctx,durationMs,offset);
  return ctx;
}
function place(ends,start,end) {
  let i=ends.findIndex(t=>t<=start);
  if (i<0) i=ends.length;
  ends[i]=end;
  return i;
}
function overview(rows,end) {
  netEnd=end;
  const canvas=$('waterfall'),ctx=timeGrid(canvas,end);
  const scale=canvas.width/end;
  overviewHits=[];
  const ends=[];
  for (const item of rows.slice().sort((a,b)=>a.start-b.start)) {
    const lane=place(ends,item.start,item.start+item.duration);
    const x=scale*item.start, y=34+(lane%9)*14;
    const width=Math.max(3,scale*item.duration);
    requestBars(item,(start,length,color)=>{
      ctx.fillStyle=color;
      ctx.fillRect(x+scale*start,y,Math.max(3,scale*length),6);
    });
    overviewHits.push({item,x,y,width});
  }
  for (const [time,color] of [[domTime,'#1b6ef3'],[loadTime,'#dc362e']]) {
    if (time>=0) {ctx.fillStyle=color;ctx.fillRect(Math.min(canvas.width-2,time*scale),30,2,130);}
  }
  if (netRange) {
    ctx.fillStyle='rgba(95,99,104,.18)';
    ctx.fillRect(0,0,scale*netRange[0],canvas.height);
    ctx.fillRect(scale*netRange[1],0,canvas.width,canvas.height);
  }
}
$('waterfall').addEventListener('mousedown',event=>{
  if (event.button!==0) return;
  event.preventDefault();
  const canvas=$('waterfall'),box=canvas.getBoundingClientRect(),end=netEnd,width=canvas.width;
  const pos=x=>Math.min(width,Math.max(0,(x-box.left)*width/box.width));
  const x=pos(event.clientX), y=(event.clientY-box.top)*canvas.height/box.height;
  const release=e=>{
    document.removeEventListener('mouseup',release);
    const last=pos(e.clientX);
    if (Math.abs(last-x)>6) netRange=[Math.min(x,last)*end/width,Math.max(x,last)*end/width];
    else {
      const hit=overviewHits.find(h=>x>=h.x && x<=h.x+h.width && y>=h.y-2 && y<h.y+9);
      if (hit) showRequest(hit.item);
      else netRange=null;
    }
    drawNetwork();
  };
  document.addEventListener('mouseup',release);
});
function drawNetwork() {
  const root = $('entries');
  root.textContent = '';
  $('detail').hidden = $('net-split').hidden = !detail;
  const filter = $('url-filter').value.trim().toLowerCase();
  const errorsOnly=$('errors').checked, invert=$('invert').checked;
  $('show-filters').classList.toggle('active',!!filter || invert || errorsOnly || resourceType!=='All' || !!netRange);
  for (const button of Array.from($('types').children)) {
    if (button.tagName!=='BUTTON') continue;
    button.setAttribute('aria-pressed',String(button.textContent === resourceType));
  }
  columns.forEach(([title,key],i) => {
    $('columns').children[i].textContent = title + (key === sortKey ? (direction > 0?' ↑':' ↓') : '');
  });
  const words = filter.split(/\s+/);
  const all=Array.from(requests.values());
  const rows=all.filter(r=>resourceMatches(r) && (!errorsOnly || failed(r)) &&
    (!netRange || r.start<=netRange[1] && r.start+r.duration>=netRange[0]) &&
    (!filter || invert!==words.every(word=>filterRequest(r,word))));
  $('net-range').hidden=!netRange;
  if (netRange) $('net-range').textContent=netRange.map(Math.round).join('–')+' ms ×';
  rows.sort((a,b) => {
    const x=sortKey==='bytes'?a.encoded??a.bytes:a[sortKey]??'';
    const y=sortKey==='bytes'?b.encoded??b.bytes:b[sortKey]??'';
    return direction * (x === y ? 0 : x < y ? -1 : 1);
  });
  const end=Math.max(1,domTime||0,loadTime||0,...all.map(r=>r.start+r.duration));
  overview(all,all.length?end:100);
  $('columns').hidden = !requests.size;
  let bytes=0, encoded=0;
  let selectedRow;
  for (const entry of rows) {
    const row = add(root,'div','network-row');
    const file=entry.url.slice(entry.url.split('?')[0].lastIndexOf('/')+1)||entry.url;
    const name=span(row,'grow',file);
    name.title=entry.url;
    const mime=entry.response?.mimeType||'';
    name.setAttribute('data-mime',mime);
    span(row,failed(entry) ? 'failure' : '',
      entry.status || (entry.error ? 'Failed' : '—')).title = entry.error || '';
    const type=(entry.type==='Image' || entry.type==='Other') && mime
      ? mime.replace(/^(application|image)\//,'') : entry.type?.toLowerCase();
    span(row,'',type || '—').title = entry.type || '';
    span(row,'method',entry.method);
    span(row,'protocol',entry.protocol||'—');
    span(row,'source',entry.source||'—').title=entry.initiator?.url||entry.documentURL||'';
    span(row,'size',sizeLabel(entry.encoded??entry.bytes)).title=
      sizeLabel(entry.encoded)+' encoded, '+sizeLabel(entry.bytes)+' decoded';
    span(row,'',entry.pending ? 'Pending' : Math.round(entry.duration) + ' ms');
    const cell = add(row,'span','');
    const track = span(cell,'track');
    requestBars(entry,(start,length,color)=>block(track,(entry.start+start)/end,length/end,color));
    if (detail === entry) { row.classList.add('selected'); selectedRow = row; }
    bytes+=entry.bytes;
    if (!entry.pending && !entry.error && !entry.redirect) encoded+=entry.encoded??NaN;
    row.addEventListener('click', () => {
      if (selectedRow) selectedRow.classList.remove('selected');
      selectedRow = row;
      selectedRow.classList.add('selected');
      showRequest(entry,detailKind);
    });
  }
  if (detail && !selectedRow) {detail = null; $('net-split').hidden=$('detail').hidden=true;}
  if (!rows.length) {
    const empty = add(root,'div','hint');
    if (requests.size) empty.textContent='No matching requests';
    else if (!recordingNetwork) empty.textContent='Network recording paused';
    else {
      add(empty,'strong','','Currently recording network activity');
      add(empty,'div','','Perform a request or reload the page.');
      add(empty,'button','','Reload page').addEventListener('click',() => send('Page.reload').catch(report));
    }
  }
  const totals=$('totals');
  totals.textContent=rows.length+(requests.size!==rows.length?' / '+requests.size:'')+
    (requests.size===1?' request':' requests');
  if (!rows.length) return;
  span(totals,'',sizeLabel(encoded)+' encoded');
  span(totals,'',sizeLabel(bytes)+' resources');
  span(totals,'','Finish: '+Math.round(Math.max(...rows.map(r=>r.start+r.duration)))+' ms');
  if (domTime>=0) span(totals,'blue','DOMContentLoaded: '+Math.round(domTime)+' ms');
  if (loadTime>=0) span(totals,'','Load: '+Math.round(loadTime)+' ms').style.color='#b3261e';
}
onClick('requests',clearNetwork);
onClick('reload',() => send('Page.reload'));
let mainFrame, documentSerial=0;
$('url-filter').addEventListener('input',drawNetwork);

// CDP Tracing. Model nesting per thread, with a separate lane for async intervals.
// PerformanceTimeline reports buffered entries even without Tracing.start.
let metricsEnabled=false, vitals;
function resetVitals() {
  if (!metricsEnabled) return;
  const snapshot = vitals = {score:0,peak:0,count:0,shifts:[],interactions:interactionSet()};
  $('recommend').hidden=true;
  $('inp').textContent='–';
  $('inp-info').textContent='Interact with the page to measure responsiveness.';
  $('lcp-info').textContent=$('cls-info').textContent='';
  metricLog();
  $('lcp').textContent='–';
  $('cls').textContent='–';
  $('lcp-node').hidden=true;
  $('shift-info').textContent='';
  return send('Performance.getMetrics').then(({metrics}) => {
    if (snapshot !== vitals) return;
    snapshot.origin=metrics.find(m=>m.name==='TimeOrigin')?.value;
    updateVitals();
    return Number.isFinite(snapshot.origin);
  }).catch(report);
}
function shiftScore(state,time,value) {
  if (state.last === undefined || time-state.last >= 1 || time-state.start >= 5) {
    state.score=0;
    state.start=time;
  }
  state.last=time;
  state.score+=value;
  state.peak=Math.max(state.peak,state.score);
}
// web-vitals InteractionManager and interactionCountPolyfill. Both Blink
// and Rechrom increment exposed interaction ids by seven. Keep the ten
// longest groups independently of the bounded list shown in the live log.
function interactionSet() {
  return {min:Infinity,max:0,recent:new Map(),longest:[]};
}
function interaction(groups,id,item) {
  if (!(id>0) || !(item.duration>0)) return;
  groups.min=Math.min(groups.min,id);
  groups.max=Math.max(groups.max,id);
  const {recent,longest}=groups;
  if (!recent.has(id) && recent.size>=20) recent.delete(recent.keys().next().value);
  if (!recent.has(id) || item.duration>recent.get(id).duration) recent.set(id,item);
  const index=longest.findIndex(e=>e.id===id);
  if (index>=0 && longest[index].duration>=item.duration) return;
  if (index>=0) longest.splice(index,1);
  longest.push({id,...item});
  longest.sort((a,b)=>b.duration-a.duration);
  if (longest.length>10) longest.pop();
}
function percentile(groups) {
  if (!groups.longest.length) return;
  const count=(groups.max-groups.min)/7+1;
  return groups.longest[Math.min(groups.longest.length-1,Math.floor(count/50))];
}
// Both Live Metrics and the recorded Insights sidebar use application_tokens.css.
function metricColor(value,good,poor) {
  return value<=good?'#1ea446':value>poor?'#dc362e':'#e96725';
}
function grade(key,value,label,good,poor) {
  const status=value<=good?'good':value>poor?'poor':'needs improvement';
  $(key).textContent=label;
  $(key).style.color=metricColor(value,good,poor);
  $(key+'-info').textContent=(key==='inp'?'Estimated INP':'Your local '+key.toUpperCase())+
    ' of '+label+(status==='needs improvement'?' ':' is ')+status+'.';
}
let shiftLog=false;
function metricLog() {
  const root=$('metric-log');
  root.textContent='';
  const entries=shiftLog?vitals.shifts:Array.from(vitals.interactions.recent.values());
  if (!entries.length) add(root,'div','muted','No '+(shiftLog?'layout shifts':'interactions')+' observed yet.');
  for (const e of entries.slice(-20).reverse()) {
    const line=add(root,'div','lane');
    span(line,'grow',e.name);
    span(line,'',e.value);
    if (e.node) add(line,'button','blue','Reveal').addEventListener('click',()=>inspected(e.node).catch(report));
    if (e.delay) line.title=e.delay;
  }
}
for (const key of ['shifts','interactions']) onClick(key,()=>{
  shiftLog=key==='shifts';
  for (const id of ['shifts','interactions']) $(id).setAttribute('aria-selected',String(key===id));
  metricLog();
});
function updateVitals(entry) {
  if (!vitals || (entry && mainFrame && mainFrame !== entry.frameId)) return;
  if (entry?.lcpDetails) vitals.paint=entry;
  const event=entry?.eventTimingDetails;
  if (event) {
    const duration=entry.duration*1000;
    const wait=Math.max(0,(event.processingStart-entry.time)*1000);
    const work=Math.max(0,(event.processingEnd-event.processingStart)*1000);
    const delay='Input delay '+Math.round(wait)+' ms · Processing '+Math.round(work)+' ms';
    interaction(vitals.interactions,event.interactionId,{name:entry.name,duration,value:Math.round(duration)+' ms',delay});
    const inp=percentile(vitals.interactions);
    if (inp) grade('inp',inp.duration,Math.round(inp.duration)+' ms',200,500);
    recommend();
    if (!shiftLog) metricLog();
    return;
  }
  const shift=entry?.layoutShiftDetails;
  if (shift) {
    vitals.shifts.push({name:shift.hadRecentInput?'Excluded · recent input':'Layout shift',
      value:shift.value.toFixed(4),node:shift.sources?.find(s=>s.nodeId)?.nodeId});
    if (vitals.shifts.length>20) vitals.shifts.shift();
    if (shiftLog) metricLog();
  }
  if (shift && !shift.hadRecentInput) {
    shiftScore(vitals,entry.time,shift.value);
    vitals.count++;
  }
  const paint=vitals.paint;
  if (paint) {
    const details=paint.lcpDetails;
    const time=paint.time-vitals.origin;
    if (Number.isFinite(time) && time>=0) grade('lcp',time,time.toFixed(2)+' s',2.5,4);
    else $('lcp-info').textContent='LCP element area: '+details.size+' px²';
    $('lcp-node').hidden=!details.nodeId;
    $('lcp-node').textContent='LCP element   '+(details.elementId?'#'+details.elementId:'Node '+details.nodeId);
  }
  grade('cls',vitals.peak,String(Math.round(vitals.peak*1000)/1000),.1,.25);
  $('shift-info').textContent=vitals.count ? vitals.count+(vitals.count===1?' layout shift':' layout shifts')+' without recent input':'';
  recommend();
}
function recommend() {
  const inp=percentile(vitals.interactions);
  const paint=vitals.paint?.time-vitals.origin;
  const suggestion=inp?.duration>200?'Record the slow interaction and check long main thread tasks.':
    vitals.peak>.1?'Open Layout shifts to locate unstable elements.':
    paint>2.5?'Record and reload to inspect the LCP breakdown and blocking requests.':'';
  $('recommend').hidden=!suggestion;
  $('recommend').textContent=suggestion;
}
onClick('lcp-node',() => inspected(vitals.paint.lcpDetails.nodeId));
const tracks = [
  ['Loading','#7cacf8',/load|navigation|network|resource|parsehtml|markdomcontent/i],
  ['Scripting','#facc15',/script|timer|animationframe|eventdispatch|input|functioncall|microtasks/i],
  ['Rendering','#d190ff',/render|style|layout|animation/i],
  ['Painting','#37be5f',/paint|raster|layerize|compositor|viz|present|commit|drawframe/i],
  ['Other','#c7c7c7',/.*/]
];
let trace, recording, view = 'sum', selectedEvent, left, right, stopTimer;
const foldedTracks = new Set();
const ms = us => (us/1000).toFixed(2) + ' ms';
function phase(name, description) {
  const busy=name!=='idle', active=name==='recording';
  $('capture-status').hidden=!busy;
  $('capture-title').textContent=description;
  $('capture-info').textContent='';
  $('stop-recording').disabled=!active;
  if (busy) $('live').hidden=$('analysis').hidden=$('sidebar').hidden=true;
  $('reload-record').disabled = $('load-trace').disabled = busy;
  $('home').disabled=$('state').disabled=busy || !recording;
  const label=active ? 'Stop' : 'Record';
  pressed('record',active);
  $('record').title=label+' (Ctrl+E)';
  $('record').setAttribute('aria-label',label);
  $('start').textContent=label;
  $('record').disabled=$('start').disabled=busy && !active;
  $('reset').disabled = name !== 'idle';
  $('state').textContent = description;
}
function reset() {
  clearTimeout(stopTimer);
  trace = recording = selectedEvent = null;
  for (const id of ['metrics','diagnostics','bookmarks']) $(id).textContent='';
  $('note').value='';
  for (const id of ['summary','flame']) $(id).textContent = '';
  analysis(false);
  $('guide').textContent = 'Record a page interaction or reload to measure page load.';
  phase('idle','Live metrics');
}
function analysis(open) {
  $('live').hidden=open;
  $('analysis').hidden=$('sidebar').hidden=!open;
  $('home').disabled=!open;
  if (open) sidebar();
}
// TimelinePanel.ts:2333-2354. Preserve an explicit choice across recordings.
// In a narrow dock leave the whole width for the chart on first use.
let sidebarChoice;
function sidebar(visible=sidebarChoice ?? document.documentElement.clientWidth>=900) {
  pressed('sidebar',visible);
  $('sidebar').setAttribute('aria-label',$('sidebar').title=visible?'Hide Insights':'Show Insights');
  $('insights').hidden=$('insight-split').hidden=!visible;
}
onClick('sidebar',()=>{sidebarChoice=$('insights').hidden;sidebar();paintTrace();});
onClick('home',()=>analysis(false));
onClick('state',()=>{if (recording) {analysis(true);paintTrace();}});
for (const id of ['record','start']) onClick(id,()=>trace?stopRecording():record(false));
onClick('load-trace',()=>record(true));
onClick('stop-recording',stopRecording);
onClick('reset',reset);
onClick('reload-record',() => record(true));
// Performance and the Network log share one CDP session. Pausing the
// log must neither stop a trace's transfers nor add requests to the log.
let tracingNetwork=false;
function releaseNetwork() {
  if (tracingNetwork && !recordingNetwork) send('Network.disable').catch(report);
  tracingNetwork=false;
}
async function record(reload) {
  if (trace || $('record').disabled) return;
  phase('starting','Starting…');
  try {
    tracingNetwork=true;
    if (!recordingNetwork) await send('Network.enable');
    await send('Tracing.start', {
      transferMode:'ReportEvents', bufferUsageReportingInterval:1000,
      traceConfig:{recordMode:'recordUntilFull', traceBufferSizeInKb:65536, includedCategories:[
        '-*','blink.console','blink.user_timing','v8.execute','loading','navigation','rail','devtools.timeline',
        'disabled-by-default-devtools.timeline','disabled-by-default-devtools.timeline.frame',
        'disabled-by-default-v8.cpu_profiler'
      ]}
    });
    trace = {reload, start:Infinity, end:0, events:[],names:new Map(),async:new Map()};
    phase('recording','Recording');
    captureProgress();
    if (reload) {
      await send('Page.reload');
    }
  } catch (error) {
    if (trace) await stopRecording();
    else {releaseNetwork();phase('idle','Live metrics');analysis(false);}
    throw error;
  }
}
function captureProgress(count) {
  if (!trace || $('record').disabled) return;
  const subject = trace.reload ? 'page load' : 'page activity';
  $('capture-info').textContent = 'Recording ' + subject + (count === undefined ? '…' : ' · ' + count + ' events');
}
// Page.loadEventFired can precede image batches and late fetches. Give
// reload recordings a quiet period, bounded for pages that keep polling.
function finishReload() {
  if (!trace?.loaded || $('record').disabled) return;
  const now=Date.now();
  const busy=now-trace.lastActivity<1500 || Array.from(trace.transfers?.values()||[])
    .some(hops=>hops[hops.length-1].state==='Pending');
  if (busy && now-trace.loaded<10000) stopTimer=setTimeout(finishReload,500);
  else stopRecording().catch(report);
}
async function stopRecording() {
  if (!trace || $('record').disabled) return;
  clearTimeout(stopTimer);
  phase('stopping','Processing…');
  releaseNetwork();
  $('capture-info').textContent = 'Reading trace events…';
  try { await send('Tracing.end'); } catch (error) { reset(); throw error; }
}
// SamplesHandler.ts:178-231. Profile identifies the sampled thread. Chunks
// can arrive on a different thread and deltas continue across chunks.
function collectProfile(e,thread) {
  const profiles=trace.profiles ??= new Map();
  const key=e.pid+':'+e.id;
  if (!profiles.has(key)) profiles.set(key,{nodes:new Map(),samples:[],elapsed:0});
  const p=profiles.get(key);
  if (e.name==='Profile') {
    p.thread=thread;
    p.start=e.ts;
    return;
  }
  const {cpuProfile,timeDeltas,lines,columns}=e.args?.data || {};
  for (const node of cpuProfile?.nodes || []) {
    const f=node.callFrame;
    node.key=JSON.stringify([String(f.scriptId),f.url,f.lineNumber,f.columnNumber,f.functionName]);
    p.nodes.set(node.id,node);
  }
  const samples=cpuProfile?.samples;
  if (!samples || samples.length!==timeDeltas?.length) return;
  for (let i=0;i<samples.length;i++) {
    p.elapsed+=timeDeltas[i];
    p.samples.push({id:samples[i],start:p.elapsed,line:lines?.[i],column:columns?.[i]});
  }
}
const byTime=(a,b)=>a.start-b.start || b.end-a.end;
// SamplesIntegrator.ts:119-250,348-424. Native intervals lock the existing
// JS stack. New frames inside an invocation cannot outlive that invocation.
function integrateSamples(data) {
  if (!data.profiles) return;
  const threads=new Map();
  for (const p of data.profiles.values()) {
    if (!p.thread) continue;
    if (!threads.has(p.thread)) threads.set(p.thread,[]);
    const events=threads.get(p.thread);
    for (const s of p.samples) {
      s.start+=p.start;
      s.end=s.start;
      s.profile=p;
      events.push(s);
    }
  }
  for (const e of data.events) if (e.end>e.start) threads.get(e.thread)?.push(e);
  for (const [thread,events] of threads) {
    const scopes=[],stack=[];
    function close(depth,at) {
      while (stack.length>depth) stack.pop().end=at;
    }
    let last;
    for (const e of events.sort(byTime)) {
      while (scopes.length && scopes[scopes.length-1].end<=e.start) {
        const scope=scopes.pop();
        close(scope.depth,scope.end);
      }
      if (!e.profile) {
        if (!scopes.length) close(0,last);
        scopes.push({name:e.name,end:e.end,depth:stack.length});
        continue;
      }
      const scope=scopes[scopes.length-1];
      if (scope && !/^(FunctionCall|EvaluateScript|RunMicrotasks|EvaluateModule|v8\.run|V8\.Execute)$/.test(scope.name)) continue;
      last=e.start;
      const path=[];
      for (let n=e.profile.nodes.get(e.id);n && n.parent && path.length<e.profile.nodes.size;n=e.profile.nodes.get(n.parent)) {
        if (n.callFrame.codeType==='other') break;
        path.push(n);
      }
      path.reverse();
      let depth=scope?.depth || 0;
      while (depth<stack.length && stack[depth].profile===path[depth]) depth++;
      close(depth,e.start);
      for (;depth<path.length;depth++) {
        const profile=path[depth],f=profile.callFrame;
        const call={profile,name:f.functionName || '(anonymous)',thread,type:1,
          start:e.start,end:e.start,args:{data:f},samples:0};
        stack.push(call);
        data.events.push(call);
      }
      for (const call of stack) call.samples++;
      if (stack.length && e.line) stack[stack.length-1].position=[e.line,e.column];
    }
    while (scopes.length) {
      const scope=scopes.pop();
      close(scope.depth,scope.end);
    }
    close(0,last);
  }
  delete data.profiles;
}
function scriptLocation(e) {
  const f=e.args?.data;
  if (!f?.url || (!e.profile && e.name!=='FunctionCall')) return '';
  const offset=e.profile?1:0;
  const line=f.lineNumber+offset, column=f.columnNumber+offset;
  return f.url+(line>0?':'+line+(column>0?':'+column:''):'');
}
function eventLabel(e) {
  const name=e.args?.data?.functionName;
  return !e.profile && e.name==='FunctionCall' && name ? 'Function Call · '+name : e.name;
}
function collect(events) {
  if (!trace) return;
  for (const e of events) {
    const thread = e.pid + ':' + e.tid;
    if (e.ph === 'M') {
      if (e.name === 'thread_name') trace.names.set(thread,e.args.name);
      continue;
    }
    if (e.ph === 'P') {
      if (e.name==='Profile' || e.name==='ProfileChunk') collectProfile(e,thread);
      continue;
    }
    if (e.ph === 'e') {
      const start = trace.async.get(e.id);
      if (start) {
        start.end = e.ts;
        trace.end = Math.max(trace.end,e.ts);
        trace.async.delete(e.id);
      }
      continue;
    }
    if (!['X','i','I','R','b'].includes(e.ph)) continue;
    const end = e.ts + (e.dur || 0);
    trace.start = Math.min(trace.start,e.ts);
    trace.end = Math.max(trace.end,end);
    const type = tracks.findIndex(t => t[2].test(e.name));
    const item = {start:e.ts,end,type,name:e.name,args:e.args,thread:e.ph === 'b' ? 'Interactions' : thread};
    if (e.ph === 'b') trace.async.set(e.id,item);
    trace.events.push(item);
  }
}
function finish(loss) {
  if (!trace) return;
  releaseNetwork();
  const data = recording = trace;
  data.document=documentSerial;
  trace = selectedEvent = null;
  integrateSamples(data);
  phase('idle',data.events.length + ' events' + (loss ? ' · data lost' : ''));
  if (!data.events.length) { reset(); $('guide').textContent = 'No events collected.'; return; }
  $('guide').textContent='Record a page interaction or reload to measure page load.';
  $('bookmarks').textContent=$('note').value='';
  analysis(true);
  setView('sum');
  $('flame').scrollTop=0;
  foldedTracks.clear();
  const stacks = new Map();
  data.events.sort(byTime);
  for (const e of data.events) {
    data.start=Math.min(data.start,e.start);
    data.end=Math.max(data.end,e.end);
    if (!stacks.has(e.thread)) stacks.set(e.thread,[]);
    const stack = stacks.get(e.thread);
    while (stack.length && (stack[stack.length-1].end <= e.start || stack[stack.length-1].end < e.end)) stack.pop();
    e.depth = stack.length;
    e.parent = stack[stack.length-1];
    e.selfTime=e.end-e.start;
    if (e.parent) e.parent.selfTime=Math.max(0,e.parent.selfTime-e.selfTime);
    if (e.end > e.start) stack.push(e);
  }
  deriveTracks(data);
  data.duration = Math.max(1,data.end-data.start);
  left = data.start;
  right = left + data.duration;
  paintTrace();
}
// Keep only timing and identity for this recording. Some requests (e.g.
// beacons) reach Network without a ResourceSendRequest in the renderer.
function trackRequest(data,method,p) {
  const id=p.requestId, at=p.timestamp*1e6;
  if (data.loaded) data.lastActivity=Date.now();
  const map=data.transfers??=new Map();
  const hops=map.get(id);
  const last=hops?.[hops.length-1];
  if (method==='Network.requestWillBeSent') {
    if (last && p.redirectResponse) {
      last.end=at;
      last.state='Redirect';
      last.args.data.statusCode=p.redirectResponse.status;
    }
    const {url,method:requestMethod}=p.request;
    const item={name:url,thread:'Network',start:at,state:'Pending',
      args:{data:{requestId:id,url,requestMethod,resourceType:p.type}}};
    if (hops) hops.push(item);
    else map.set(id,[item]);
  } else if (last && method==='Network.responseReceived') {
    const {status,mimeType,protocol,timing}=p.response;
    Object.assign(last.args.data,{statusCode:status,mimeType,protocol});
    // responseReceived.timestamp can be later than the transport's finish.
    if (timing?.requestTime>0) last.start=Math.min(last.start,timing.requestTime*1e6);
    last.timedHeaders=timing?.receiveHeadersEnd>=0 && Number.isFinite(timing.requestTime);
    const headers=last.timedHeaders?timing.requestTime*1e6+timing.receiveHeadersEnd*1000:at;
    last.headers=headers>=last.start?headers:at;
    if (timing?.sendStart>=0) last.sent=timing.requestTime*1e6+timing.sendStart*1000;
  } else if (last && (method==='Network.loadingFinished' || method==='Network.loadingFailed')) {
    last.end=at;
    last.state=method==='Network.loadingFailed'?'Failed':'';
    last.args.data.encodedDataLength=p.encodedDataLength;
    if (p.errorText) last.args.data.errorText=p.errorText;
  }
}
// Trace time starts at recording start in Rechrom. Network uses its own
// monotonic origin. Align them only at a shared transport timestamp.
function mergeTransfers(data,network) {
  const transfers=data.transfers;
  if (!transfers) return;
  const deltas=[];
  for (const e of network) {
    const peer=transfers.get(e.args.data.requestId)?.find(x=>!x.match && x.name===e.name);
    if (!peer) continue;
    peer.match=e;
    if (Number.isFinite(e.sent-peer.sent)) deltas.push(e.sent-peer.sent);
    else if (e.args.data.timing?.receiveHeadersEnd>=0 && peer.timedHeaders) {
      deltas.push(e.headers-peer.headers);
    }
  }
  delete data.transfers;
  if (!deltas.length) return;
  const offset=deltas.sort((a,b)=>a-b)[Math.floor(deltas.length/2)];
  for (const hops of transfers.values()) for (const item of hops) {
    for (const key of ['start','sent','headers','end']) if (item[key]!=null) item[key]+=offset;
    const e=item.match;
    if (e) {
      if (e.state==='Pending' && item.end>=e.start) {
        e.end=item.end;
        e.state=item.state;
      }
      if (e.args.data.statusCode==null) Object.assign(e.args.data,item.args.data);
      if (e.headers==null && item.headers>=e.start && item.headers<=e.end) e.headers=item.headers;
      if (e.sent==null && item.sent>=e.start && item.sent<=e.headers) e.sent=item.sent;
      data.end=Math.max(data.end,e.end);
      continue;
    }
    item.source='Network';
    data.start=Math.min(data.start,item.start);
    data.end=Math.max(data.end,item.end??item.start);
    network.push(item);
  }
}
// Reconstruct loading and frame spans from the same trace. Keep these
// derived tracks out of CPU self time and the raw event log.
function deriveTracks(data) {
  const loads = new Map(), starts = new Map(), blocking=new Set(), willSend=new Map();
  let inputs=interactionSet();
  let response;
  data.markers=[];
  data.lanes = new Map();
  let nav, lcp, fcp, shift, cls;
  const network=[],frames=[],frameEnds=[];
  data.lanes.set('Network',network);
  data.lanes.set('Frames',frames);
  for (const e of data.events) {
    if (e.profile) continue;
    const a=e.args || {}, d=a.data || {};
    const id=d.requestId;
    if (e.name==='ResourceReceiveResponse' && id && id===nav?.args.data.navigationId) response=e;
    if (e.name==='ParserStyleSheetQueued' && a.render_blocking && a.external && a.text) blocking.add(a.text);
    if (e.name==='EventTiming' && (!nav || d.frame===nav.args.frame)) {
      interaction(inputs,d.interactionId,{e,duration:(e.end-e.start)/1000});
    }
    // Send order is stable even when responses complete out of order.
    // Preserve each redirect hop without mutating the original trace.
    if (e.name==='ResourceWillSendRequest' && id) {
      if (!willSend.has(id)) willSend.set(id,[]);
      willSend.get(id).push(e.start);
    }
    const request=loads.get(id);
    if (e.name==='ResourceSendRequest' && id) {
      const start=willSend.get(id)?.shift()??e.start;
      if (request) { request.end=start; request.state='Redirect'; }
      const item={thread:'Network',name:d.url,start,end:data.end,state:'Pending',args:{data:{...d}}};
      network.push(item);
      loads.set(id,item);
    } else if (request && e.name==='ResourceReceiveResponse') {
      Object.assign(request.args.data,d);
      request.headers=e.start;
      const t=d.timing;
      if (t?.receiveHeadersEnd>=0 && Number.isFinite(t.requestTime)) {
        const at=t.requestTime*1e6+t.receiveHeadersEnd*1000;
        if (at>=request.start && at<=e.start) request.headers=at;
      }
      if (t?.sendStart>=0) {
        const sent=t.requestTime*1e6+t.sendStart*1000;
        if (sent>=request.start-0.001 && sent<=request.headers+0.001) request.sent=Math.max(request.start,Math.min(request.headers,sent));
      }
    } else if (request && e.name==='ResourceFinish') {
      Object.assign(request.args.data,d);
      request.end=e.start;
      const finish=d.finishTime*1e6;
      if (finish>=(request.headers??request.start) && finish<=e.start) request.finish=finish;
      request.state=d.didFail?'Failed':'';
      loads.delete(id);
    }
    const frameKey = a.layerTreeId + ':' + a.frameSeqId;
    if (e.name==='BeginFrame' && a.frameSeqId !== undefined) starts.set(frameKey,e);
    if (e.name==='DrawFrame' && starts.has(frameKey)) {
      const first=starts.get(frameKey);
      frames.push({name:'Frame '+a.frameSeqId,thread:'Frames',type:3,start:first.start,end:e.start,
        depth:place(frameEnds,first.start,e.start),args:first.args});
      starts.delete(frameKey);
    }
    if (e.name==='navigationStart' && d.isOutermostMainFrame) {
      nav=e; fcp=lcp=shift=response=undefined; cls={score:0,peak:0};
      inputs=interactionSet();
      blocking.clear();
    }
    if (!nav || (a.frame ?? d.frame) !== nav.args.frame) continue;
    if (e.name==='MarkDOMContent' || e.name==='MarkLoad') data.markers.push(e);
    if (e.name==='firstContentfulPaint') fcp=e;
    if (e.name==='largestContentfulPaint::Candidate') lcp=e;
    if (e.name==='LayoutShift' && !d.had_recent_input) {
      const prior=cls.peak;
      shiftScore(cls,e.start/1000000,d.weighted_score_delta ?? d.score ?? 0);
      if (cls.peak>prior) shift=e;
    }
  }
  if (fcp) data.markers.push(fcp);
  if (lcp) data.markers.push(lcp);
  const inp=percentile(inputs);
  const metrics=$('metrics');
  metrics.textContent='';
  const duration=e=>e?((e.start-nav.start)/1e6).toFixed(2)+' s':'–';
  for (const [label,e,value,good,poor] of [
    ['LCP',lcp,duration(lcp),2.5,4],
    ['INP',inp?.e,inp?Math.round(inp.duration)+' ms':'–',200,500],
    ['CLS',shift,cls?String(+cls.peak.toFixed(3)):'–',.1,.25]
  ]) {
    const button=add(metrics,'button','',label);
    const number=span(button,'',value);
    const v=parseFloat(value);
    if (Number.isFinite(v)) number.style.color=metricColor(v,good,poor);
    button.disabled=!e;
    button.title=label==='INP'?'Estimate from recorded interactions':label;
    if (e) button.addEventListener('click',()=>focusEvent(e));
  }
  const panel=$('diagnostics');
  panel.textContent=$('bookmarks').textContent=$('note').value='';
  insightTab(false);
  // Only show a diagnosis when the corresponding evidence is in this trace.
  function section(name,rows) {
    if (!rows.length) return;
    const box=add(panel,'div','diagnosis');
    const toggle=add(box,'button','',name);
    const list=add(box,'div','');
    list.hidden=true;
    toggle.setAttribute('aria-expanded','false');
    toggle.addEventListener('click',()=>{
      list.hidden=!list.hidden;
      toggle.setAttribute('aria-expanded',String(!list.hidden));
    });
    for (const [label,time,e] of rows.slice(0,12)) {
      const row=add(list,'button','lane');
      span(row,'grow',label).title=label;
      span(row,'',ms(time));
      row.addEventListener('click',()=>focusEvent(e));
    }
    if (rows.length>12) add(list,'div','muted','Showing 12 of '+rows.length);
  }
  mergeTransfers(data,network);
  network.sort((a,b)=>a.start-b.start);
  const ends=[];
  // A request dispatched at the recording boundary still needs a hit area.
  if (network.length) data.end=Math.max(data.end,network[network.length-1].start+1);
  for (const e of network) {
    if (e.state==='Pending') e.end=data.end;
    if (e.end<e.start) { e.end=e.start; e.state='Timing unavailable'; }
    if (e.headers<e.start || e.headers>e.end) e.headers=undefined;
    if (!(e.sent>=e.start && e.sent<=e.headers)) e.sent=undefined;
    e.depth=place(ends,e.start,e.end);
    e.color=resourceColor(e.args.data);
  }
  const recent=network.filter(n=>n.state!=='Pending' && (!nav || n.start>=nav.start));
  const elapsed=e=>e.end-e.start;
  const slowest=(a,b)=>elapsed(b)-elapsed(a);
  const resource=n=>[n.name.split('/').pop()||n.name,elapsed(n),n];
  if (lcp) {
    const rows=[];
    const image=recent.find(n=>n.name===lcp.args.data.imageUrl && n.end<=lcp.start);
    let cursor=nav;
    for (const [label,at,target] of [
      ['Response headers',response,response],
      ['Resource load delay',image,image],
      ['Resource load time',image && {start:image.end},image]
    ]) {
      if (!at || at.start<cursor.start || at.start>lcp.start) continue;
      rows.push([label,at.start-cursor.start,target]);
      cursor=at;
    }
    const complete=response && response.start<=lcp.start && (image || lcp.args.data.type==='text');
    rows.push([complete?'Element render delay':'Time to LCP',lcp.start-(complete?cursor:nav).start,lcp]);
    section('LCP breakdown',rows);
  }
  section('Render-blocking requests',recent.filter(n=>blocking.has(n.name) ||
    n.args.data.renderBlocking==='blocking').sort(slowest).map(resource));
  section('Network requests',recent.sort(slowest).map(resource));
  section('Long main thread tasks',data.events.filter(e=>!e.profile && e.name==='RunTask' &&
    data.names.get(e.thread)==='CrRendererMain' && elapsed(e)>=50000).sort(slowest)
    .map(e=>['At '+ms(e.start-data.start),elapsed(e),e]));
  section('Longest interactions',inputs.longest.map(v=>v.e)
    .map(e=>[e.args.data.type,elapsed(e),e]));
  if (!panel.childElementCount) add(panel,'div','hint','Record a page load or an interaction to see insights.');
}
function focusEvent(e) {
  selectedEvent=e;
  setView('sum');
  const size=Math.max(50000,(e.end-e.start)*1.6,recording.duration/20);
  changeWindow((e.start+e.end)/2,size,.5);
  scheduleTrace(); // Selection can change even at the same scale.
}
function insightTab(notes) {
  $('notes').hidden=!notes;
  $('insight-body').hidden=notes;
  $('insight-tab').setAttribute('aria-selected',String(!notes));
  $('annotations-tab').setAttribute('aria-selected',String(notes));
}
onClick('insight-tab',()=>insightTab(false));
onClick('annotations-tab',()=>insightTab(true));
onClick('pin',()=>{
  if (!recording || !$('note').value.trim()) return;
  const start=left,end=right;
  const row=add($('bookmarks'),'div','lane');
  const jump=add(row,'button','grow',$('note').value.trim());
  jump.title=$('range').textContent;
  jump.addEventListener('click',()=>{left=start;right=end;paintTrace();});
  add(row,'button','blue','×').addEventListener('click',()=>row.remove());
  $('note').value='';
});
$('note').addEventListener('keydown',e=>{if (e.key==='Enter') $('pin').click();});
// TimelineDetailsView.ts:432-469. The Summary tab alternates between the
// selected event and the visible time range. Do not clip event durations.
function setView(name) {
  view=name;
  for (const child of $('views').children) child.setAttribute('aria-selected',String(child.id===view));
  $('summary').scrollTop=0;
}
function choose(e) {
  selectedEvent=e;
  setView('sum');
  paintTrace();
}
function eventSummary(root,e) {
  const detail=add(root,'div','');
  detail.id='selection';
  const d=e.args?.data || e.args || {};
  const network=e.thread==='Network';
  const title=add(detail,'div','heading');
  span(title,'dot').style.backgroundColor=e.color || tracks[e.type][1];
  const name=network ? e.name.split('?')[0].split('/').pop() || 'Network request' : eventLabel(e);
  span(title,'grow',name).title=e.name;
  const clear=add(title,'button','icon','×');
  clear.title='Clear selection (Esc)';
  clear.addEventListener('click',()=>choose(null));
  function field(label,value,cls='') {
    if (value==null || value==='' || typeof value==='object') return;
    const row=add(detail,'div','event-field');
    span(row,'',label);
    span(row,cls,value);
  }
  field('Duration',ms(e.end-e.start));
  if (e.selfTime!=null) field('Self time',ms(e.selfTime));
  field('Start time',ms(e.start-recording.start));
  if (network) {
    field('URL',e.name);
    field('Request',[d.requestMethod,d.statusCode,e.state,d.resourceType,d.protocol].filter(Boolean).join(' · '));
    if (d.encodedDataLength!=null) field('Transferred',sizeLabel(d.encodedDataLength));
    if (e.sent!=null) field('Before send',ms(e.sent-e.start));
    if (e.headers!=null) {
      field('Waiting',ms(e.headers-(e.sent??e.start)));
      if (!e.state) field('Download',ms((e.finish??e.end)-e.headers));
    }
    if (e.finish<e.end) field('Processing',ms(e.end-e.finish));
  } else {
    field('Source',scriptLocation(e) || d.url || d.scriptName,'code');
    field('Samples',e.samples);
    field('Thread',recording.names.get(e.thread)||e.thread);
    for (const [key,label] of [['type','Type'],['timerId','Timer ID'],['frameSeqId','Frame'],
        ['nodeName','Node'],['dirtyObjects','Nodes needing layout'],['totalObjects','Layout tree size'],
        ['elementCount','Elements affected'],['score','Score'],['interactionId','Interaction ID']]) {
      field(label,d[key]);
    }
    if (d.timeout!=null) field('Timeout',d.timeout+' ms');
  }
  const links=add(detail,'div','actions');
  add(links,'button','blue','Zoom to event').addEventListener('click',()=>focusEvent(e));
  if (e.parent) add(links,'button','blue','Parent · '+eventLabel(e.parent)).addEventListener('click',()=>choose(e.parent));
  if (d.nodeId && recording.document===documentSerial) {
    add(links,'button','blue','Reveal in Elements').addEventListener('click',()=>inspected(d.nodeId).catch(report));
  }
  const requestId=d.requestId;
  if (requestId && requests.has(requestId) && (!d.url || requests.get(requestId).url===d.url)) {
    add(links,'button','blue','Reveal in Network').addEventListener('click',async () => {
      resourceType='All';
      netRange=null;
      $('errors').checked=false;
      $('url-filter').value='';
      await show('network');
      const entry=requests.get(requestId);
      if (entry) { showRequest(entry); drawNetwork(); }
    });
  }
}
// ChartViewport.ts:220-267, modern navigation. Keep the time under the
// cursor (or the midpoint of the pinch) fixed while changing the scale.
let paintPending=false;
function changeWindow(start,width,anchor=0) {
  width=Math.min(recording.duration,Math.max(1,width));
  const next=Math.max(recording.start,Math.min(recording.start+recording.duration-width,start-width*anchor));
  if (left===next && right===next+width) return;
  left=next;
  right=left+width;
  scheduleTrace();
}
function scheduleTrace() {
  if (paintPending) return;
  paintPending=true;
  requestAnimationFrame(()=>{paintPending=false;paintTrace();});
}
function zoom(factor,mid) {
  if (!recording) return;
  mid=mid ?? (selectedEvent ? (selectedEvent.start+selectedEvent.end)/2 : (left+right)/2);
  changeWindow(mid,(right-left)*factor,.5);
}
onClick('in',() => zoom(0.5));
onClick('out',() => zoom(2));
onClick('full',() => zoom(Infinity));
const flame=$('flame'), overviewStrip=$('overview');
function fraction(x,box) {
  return Math.max(0,Math.min(1,(x-box.left)/Math.max(1,box.width)));
}
function chartWheel(event) {
  if (!recording) return;
  const scale=event.deltaMode===1 ? 16 : event.deltaMode===2 ? flame.clientHeight : 1;
  const x=event.deltaX*scale, y=event.deltaY*scale;
  const step=(y||x)/53*flame.clientHeight/8;
  const width=right-left;
  const box=event.currentTarget.getBoundingClientRect();
  if (event.shiftKey || Math.abs(x)>Math.abs(y)) {
    changeWindow(left+(event.shiftKey?step:x)*width/box.width,width);
  } else if (event.ctrlKey || event.metaKey) {
    const anchor=fraction(event.clientX,box);
    changeWindow(left+width*anchor,width*Math.pow(1.2,y/53),anchor);
  } else {
    flame.scrollTop+=step;
  }
  event.preventDefault();
}
for (const el of [flame,overviewStrip]) el.addEventListener('wheel',chartWheel,{passive:false});

// Capture on the stable container. Zooming replaces the individual canvases.
const fingers=new Map();
let drag, dragged=false;
function gesture() {
  const [a,b]=fingers.values();
  if (!b) return {x:a.clientX,y:a.clientY};
  return {x:(a.clientX+b.clientX)/2,y:(a.clientY+b.clientY)/2,
    distance:Math.max(1,Math.hypot(a.clientX-b.clientX,a.clientY-b.clientY))};
}
flame.addEventListener('pointerdown',event=>{
  if (event.button!==0 || !recording) return;
  if (!fingers.size) dragged=false;
  fingers.set(event.pointerId,event);
  drag={...gesture(),box:flame.getBoundingClientRect(),left,width:right-left,top:flame.scrollTop};
});
document.addEventListener('pointermove',event=>{
  if (!fingers.has(event.pointerId) || !recording) return;
  fingers.set(event.pointerId,event);
  const pos=gesture();
  if (!dragged && !pos.distance && Math.hypot(pos.x-drag.x,pos.y-drag.y)<4) return;
  dragged=true;
  flame.classList.add('dragging');
  for (const id of fingers.keys()) if (!flame.hasPointerCapture(id)) flame.setPointerCapture(id);
  flame.scrollTop=drag.top+drag.y-pos.y;
  const anchor=drag.left+drag.width*fraction(drag.x,drag.box);
  const scale=pos.distance ? drag.distance/pos.distance : 1;
  changeWindow(anchor,drag.width*scale,fraction(pos.x,drag.box));
});
function endGesture(event) {
  if (!fingers.delete(event.pointerId)) return;
  if (fingers.size) drag={...gesture(),box:drag.box,left,width:right-left,top:flame.scrollTop};
  else {drag=null;flame.classList.remove('dragging');}
}
document.addEventListener('pointerup',endGesture);
document.addEventListener('pointercancel',endGesture);
flame.addEventListener('lostpointercapture',event=>{if (event.target===flame) endGesture(event);});

// Overview and splitters use the same primary-pointer drag for mouse and touch.
function dragHandle(el,begin) {
  el.addEventListener('pointerdown',event=>{
    if (event.button!==0 || !event.isPrimary) return;
    const update=begin(event);
    if (!update) return;
    event.preventDefault();
    el.setPointerCapture(event.pointerId);
    const move=e=>{if (e.pointerId===event.pointerId) update(e,false);};
    const end=e=>{
      if (e.pointerId!==event.pointerId) return;
      el.removeEventListener('pointermove',move);
      el.removeEventListener('pointerup',end);
      el.removeEventListener('pointercancel',end);
      el.removeEventListener('lostpointercapture',end);
      if (e.type==='pointerup') update(e,true);
    };
    el.addEventListener('pointermove',move);
    el.addEventListener('pointerup',end);
    el.addEventListener('pointercancel',end);
    el.addEventListener('lostpointercapture',end);
  });
}
dragHandle(overviewStrip,event=>{
  if (!recording) return;
  const box=overviewStrip.getBoundingClientRect();
  const time=x=>recording.start+fraction(x,box)*recording.duration;
  const start=time(event.clientX);
  return (e,done)=>{
    if (Math.abs(e.clientX-event.clientX)<4) {
      if (done) zoom(.5,start);
      return;
    }
    const end=time(e.clientX);
    changeWindow(Math.min(start,end),Math.abs(start-end));
  };
});
for (const name of ['sum','up','tree-view','events']) onClick(name,() => {
  setView(name);
  breakdown();
});
// TimelineEventOverviewCPUActivity. Bin exclusive renderer time, not
// event frequency. Charge each nested interval to the deepest category.
function drawOverview(data) {
  const canvas=$('overview'),ctx=timeGrid(canvas,data.duration/1000);
  const width=canvas.width;
  const count=Math.ceil(width/8), step=data.duration/count;
  const x=t=>(t-data.start)*width/data.duration;
  const bins=tracks.map(()=>new Float64Array(count));
  for (const e of data.events) {
    if (e.end<=e.start || data.names.get(e.thread)!=='CrRendererMain') continue;
    for (let i=Math.floor((e.start-data.start)/step);i<count;i++) {
      const t=data.start+i*step;
      if (t>=e.end) break;
      const length=Math.min(e.end,t+step)-Math.max(e.start,t);
      bins[e.type][i]+=length;
      if (e.parent) bins[e.parent.type][i]-=length;
    }
  }
  for (let i=0;i<count;i++) {
    let y=98;
    for (let j=0;j<tracks.length;j++) {
      const h=Math.min(y-28,Math.max(0,bins[j][i]/step*70));
      if (h<=0) continue;
      ctx.fillStyle=tracks[j][1];
      ctx.fillRect(i*width/count,y-h,width/count,h);
      y-=h;
    }
  }
  ctx.fillStyle='#d3e3fd';
  ctx.fillRect(0,102,width,2);
  for (const e of data.lanes.get('Network')||[]) {
    ctx.fillStyle=e.color;
    ctx.fillRect(x(e.start),112+(e.depth%4)*10,Math.max(2,x(e.end)-x(e.start)),7);
  }
  ctx.fillStyle='#364359';
  ctx.fillText('CPU',width-48,47);
  ctx.fillText('NET',width-48,127);
  for (const e of data.markers) {
    ctx.fillStyle=e.name.includes('Paint')?'#008b66':'#e77155';
    ctx.fillRect(x(e.start),24,2,135);
  }
  ctx.fillStyle='rgba(70,85,110,0.2)';
  ctx.fillRect(0,0,x(left),160);
  ctx.fillRect(x(right),0,width-x(right),160);
}
// NetworkTrackAppender and TimelineFlameChartNetworkDataProvider use
// resource colors here, unlike the phase colors in the Network panel.
const resourceColors={Document:'#4c8df6',Stylesheet:'#bf67ff',Script:'#facc15',
  Image:'#6dd58c',Media:'#1ea446',Font:'#009dc1'};
function resourceColor({resourceType,mimeType:mime=''}) {
  if (Object.hasOwn(resourceColors,resourceType)) return resourceColors[resourceType];
  if (mime.endsWith('/css')) return resourceColors.Stylesheet;
  if (mime.endsWith('javascript')) return resourceColors.Script;
  if (mime.startsWith('image/')) return resourceColors.Image;
  if (/^(audio|video)\//.test(mime)) return resourceColors.Media;
  if (/^font\/|font-/.test(mime)) return resourceColors.Font;
  if (mime==='application/wasm') return '#8d7fff';
  return mime.startsWith('text/') ? resourceColors.Document : '#c7c7c7';
}
function requestSummary(e) {
  const d=e.args.data;
  const parts=[d.requestMethod,d.statusCode,e.state,d.resourceType,d.protocol,e.source];
  if (d.encodedDataLength!=null) parts.push(sizeLabel(d.encodedDataLength)+' transferred');
  if (e.sent!=null) {
    parts.push('Before send '+ms(e.sent-e.start),'Waiting '+ms(e.headers-e.sent));
  } else if (e.headers!=null) parts.push('Headers after '+ms(e.headers-e.start));
  if (e.headers!=null && !e.state) parts.push('Download '+ms((e.finish??e.end)-e.headers));
  if (e.finish<e.end) parts.push('Processing '+ms(e.end-e.finish));
  return parts.filter(Boolean).join(' · ');
}
function drawRequest(g,e,y,px) {
  const start=Math.min(g.canvas.width-2,px(e.start)), end=Math.max(start+2,px(e.end));
  const send=Math.min(g.canvas.width-2,px(e.sent??e.start)), headers=px(e.headers??e.start);
  const finish=e.finish!=null?px(e.finish):end;
  g.fillStyle=e.color;
  g.fillRect(send,y,Math.max(2,finish-send),32);
  if (headers>send+1) {
    g.fillStyle='rgba(255,255,255,.8)';
    g.fillRect(send+1,y+1,headers-send-1,30);
  }
  g.fillStyle='#ccc';
  g.fillRect(start,y+11,2,12);
  g.fillRect(start,y+16,send-start,2);
  if (e.state!=='Pending') {
    g.fillRect(finish,y+16,end-finish,2);
    g.fillRect(end-2,y+11,2,12);
  }
  const x=Math.max(0,send), w=Math.min(g.canvas.width,finish)-x;
  if (w>=40) {
    const url=e.name, path=url.split('?')[0], name=path.split('/').pop() || url;
    const host=url.split('/')[2];
    const label=host?name+' ('+host+')':name;
    g.fillStyle='#333';
    let n=0, high=Math.min(label.length,Math.floor(w/4));
    while (n<high) {
      const mid=Math.ceil((n+high)/2);
      if (g.measureText(label.slice(0,mid)+(mid<label.length?'…':'')).width<=w-16) n=mid;
      else high=mid-1;
    }
    g.fillText(label.slice(0,n)+(n<label.length?'…':''),x+8,y+24);
  }
  if (e===selectedEvent || e.state==='Failed') {
    g.strokeStyle=e===selectedEvent?'#0b57d0':'#dc362e';
    g.lineWidth=2;
    g.strokeRect(start+1,y+1,Math.max(1,end-start-2),30);
  }
}
function paintTrace() {
  const data = recording;
  if (!data || $('analysis').hidden || $('performance').hidden) return;
  const width = right-left;
  $('range').title=$('range').textContent = ms(left-data.start) + ' – ' + ms(right-data.start);
  const threads = new Map();
  drawOverview(data);
  data.visible = [];
  for (const e of data.events) {
    if (e.end < left || e.start >= right) continue;
    e.total = Math.max(0,Math.min(right,e.end)-Math.max(left,e.start));
    e.self = e.total;
    if (e.parent) e.parent.self = Math.max(0,e.parent.self-e.total);
    data.visible.push(e);
    if (!threads.has(e.thread)) threads.set(e.thread,{id:e.thread,events:[],rows:1});
    const lane = threads.get(e.thread);
    lane.events.push(e);
    lane.rows = Math.max(lane.rows,e.depth+1);
  }
  const scroll=flame.scrollTop;
  flame.textContent = '';
  const ruler=add(flame,'canvas','ruler');
  ruler.height=32;
  timeGrid(ruler,width/1000,(left-data.start)/1000);
  const lanes = Array.from(threads.values());
  lanes.sort((a,b) => Number(data.names.get(b.id)==='CrRendererMain')-Number(data.names.get(a.id)==='CrRendererMain'));
  for (const id of ['Frames','Network']) {
    const events = data.lanes.get(id)?.filter(e => e.end >= left && e.start < right);
    if (!events?.length) continue;
    let rows=1;
    const ends=[];
    for (const e of events) {
      if (id==='Network') e.row=place(ends,e.start,e.end);
      rows=Math.max(rows,(e.row??e.depth)+1);
      e.total=Math.min(right,e.end)-Math.max(left,e.start);
    }
    lanes.unshift({id,events,rows});
  }
  for (const lane of lanes) {
    const name = data.names.get(lane.id);
    const nav=lane.events.find(e=>!e.profile && e.name==='navigationStart');
    const label = name === 'CrRendererMain' ? 'Main · '+(nav?.args?.data?.documentLoaderURL || lane.id) : name || lane.id;
    const folded = foldedTracks.has(lane.id);
    const isNetwork=lane.id==='Network';
    const caption = add(flame,'div','heading caption',(folded?'▶  ':'▼  ')+label);
    if (isNetwork) {
      const open=lane.events.filter(e=>e.state==='Pending').length;
      span(caption,'muted',' · '+lane.events.length+' requests'+(open?' · '+open+' pending':''));
    }
    caption.addEventListener('click',() => {
      if (folded) foldedTracks.delete(lane.id);
      else foldedTracks.add(lane.id);
      paintTrace();
    });
    if (folded) continue;
    // Batch tall waterfalls into bounded canvases. A deep row must have
    // the same base offset for drawing, hovering and selection.
    const rowsPerCanvas=isNetwork?64:100;
    if (lane.rows>rowsPerCanvas) {
      const chunks=[];
      for (const e of lane.events) {
        const index=Math.floor((e.row??e.depth)/rowsPerCanvas);
        (chunks[index]??=[]).push(e);
      }
      chunks.forEach((events,i)=>paintRows(events,i*rowsPerCanvas));
    } else paintRows(lane.events,0);
    function paintRows(events,base) {
      const canvas = add(flame,'canvas',isNetwork?'request-track':'');
      const pixels=canvas.width=Math.max(240,flame.clientWidth*2);
      const pitch=isNetwork?34:32;
      const from=left, px=t=>(t-from)*pixels/width;
      canvas.height = Math.min(rowsPerCanvas,lane.rows-base)*pitch;
      canvas.style.height = (canvas.height/2) + 'px';
      const g = canvas.getContext('2d');
      grid(g,width/1000,(left-data.start)/1000,false);
      g.font = isNetwork?'22px sans-serif':'20px sans-serif';
      // FlameChart.ts:2635-2666. From right to left, draw one start
      // per CSS pixel per level. Keep every event for hit testing and zoom.
      if (isNetwork) {
        for (const e of events) drawRequest(g,e,(e.row-base)*pitch,px);
      } else {
        const lastDrawOffset=[];
        for (let i=events.length-1;i>=0;i--) {
          const e=events[i];
          const x=2*Math.floor(Math.max(0,px(e.start))/2);
          if (x>=lastDrawOffset[e.depth] && e!==selectedEvent) continue;
          lastDrawOffset[e.depth]=x;
          const y=(e.depth-base)*pitch;
          const w = Math.max(2,pixels*e.total/width);
          g.fillStyle = tracks[e.type][1];
          g.fillRect(x,y,w,30);
          if (e===selectedEvent) {
            g.strokeStyle='#0b57d0';
            g.lineWidth=3;
            g.strokeRect(x+1,y+1,Math.max(2,w-2),28);
          }
          if (w > 44) {
            g.fillStyle = '#202124';
            g.fillText(eventLabel(e).slice(0,Math.floor((w-10)/14)),x+4,y+22);
          }
        }
      }
      for (const e of data.markers) {
        if (e.start<left || e.start>=right) continue;
        g.fillStyle=e.name.includes('Paint')?'#008b66':'#e77155';
        g.fillRect(pixels*(e.start-left)/width,0,1.5,canvas.height);
      }
      const hit=event=>{
        const box=canvas.getBoundingClientRect();
        const time=from+(event.clientX-box.left)*width/box.width;
        const depth=base+Math.floor((event.clientY-box.top)*2/pitch);
        let nearest;
        for (const e of events) {
          if ((e.row??e.depth)!==depth) continue;
          if (time>=e.start && time<e.end) return e;
          // A subpixel request at the right edge is drawn one pixel left.
          if (Math.abs(time-e.start)<=width/box.width) nearest=e;
        }
        return nearest;
      };
      canvas.addEventListener('mousemove',event=>{
        const e=hit(event);
        const title=e?[eventLabel(e)+' · '+ms(e.end-e.start),isNetwork?requestSummary(e):scriptLocation(e)].filter(Boolean).join('\n'):'';
        if (canvas.title!==title) canvas.title=title;
      });
      canvas.addEventListener('click',event=>{
        if (!dragged) choose(hit(event));
      });
    }
  }
  flame.scrollTop=scroll;
  breakdown();
}
// Share one resize gesture across the Elements split and timeline panes.
function splitter(id,pane,axis,reverse) {
  dragHandle($(id),event=>{
    const el=$(pane), column=axis==='x' || (axis==='auto' && document.documentElement.clientWidth>680);
    const dim=column?'width':'height', pos=column?'clientX':'clientY';
    const size=el.getBoundingClientRect()[dim], limit=el.parentElement.getBoundingClientRect()[dim];
    return (e,done)=>{
      const next=size+(e[pos]-event[pos])*(reverse?-1:1);
      el.style.flexBasis=Math.max(90,Math.min(limit-(axis==='y'?165:140),next))+'px';
      if (done && id==='insight-split') paintTrace();
    };
  });
}
splitter('elements-split','style-pane','auto',true);
splitter('insight-split','insights','x',false);
splitter('net-split','detail','y',true);
splitter('summary-split','details','y',true);
// TimelineRangeSummaryView.ts:38-73. Category bars use the same exclusive
// renderer intervals as the overview. The total includes idle time.
function rangeSummary(root) {
  const totals=tracks.map(([name,color])=>({name,color,time:0}));
  for (const e of recording.visible) {
    if (recording.names.get(e.thread)==='CrRendererMain') totals[e.type].time+=e.self;
  }
  const box=add(root,'div','range-summary');
  add(box,'div','muted','Range: '+$('range').textContent);
  for (const {name,color,time} of totals.sort((a,b)=>b.time-a.time)) {
    if (!time) continue;
    const row=add(box,'div','event-field');
    span(row,'',name);
    span(row,'time',ms(time));
    const bar=add(row,'div','grow');
    const fill=add(bar,'div','');
    fill.style.width=Math.min(100,time*100/(right-left))+'%';
    fill.style.backgroundColor=color;
  }
  const total=add(box,'div','event-field');
  span(total,'','Total');
  span(total,'time',ms(right-left));
}
// Aggregate self time once per stack. Inclusive times are shown separately.
function breakdown() {
  const root = $('summary');
  root.textContent = '';
  if (view==='sum') return selectedEvent ? eventSummary(root,selectedEvent) : rangeSummary(root);
  const header = add(root,'div','lane muted');
  span(header,'grow','Activity');
  span(header,'time',view === 'events' ? 'Start' : 'Self');
  span(header,'time','Total');
  const rows = new Map();
  const items = recording.visible;
  if (view !== 'events') for (const e of items) {
    if (e.thread==='Interactions') continue;
    const path = [e];
    for (let p = e.parent; p; p=p.parent) path.push(p);
    if (view === 'tree-view') path.reverse();
    let group = rows;
    for (const node of path) {
      const name = eventLabel(node);
      const key = node.profile?.key ?? name;
      if (!group.has(key)) group.set(key,{name,sample:node,self:0,total:0,children:new Map()});
      const row = group.get(key);
      // TraceTree.ts:485-515,673. Count recursive inclusive time once per thread.
      if (view==='up') {
        const ends=row.ends ??= new Map();
        const end=Math.min(right,e.end), from=Math.max(left,e.start,ends.get(e.thread) ?? -Infinity);
        if (end>from) {
          row.total+=end-from;
          ends.set(e.thread,end);
        }
      } else row.total+=e.self;
      if (node === e || view === 'up') row.self += e.self;
      group = row.children;
    }
  }
  let rendered = 0;
  function draw(row,parent,depth) {
    if (++rendered > 300) return;
    const e = row.sample;
    const line = add(parent,'div','lane');
    line.style.paddingLeft = (9+depth*12) + 'px';
    span(line,'dot').style.backgroundColor = tracks[e.type][1];
    const title = span(line,'grow',(row.children?.size ? '▶ ' : '') + row.name);
    if (scriptLocation(e)) {
      title.title=scriptLocation(e);
      span(line,'muted',title.title.split('/').pop());
    }
    const time = span(line,'time',ms(view === 'events' ? e.start-recording.start : row.self));
    if (view!=='events' && row.self>0) {
      const bar=span(time,'share');
      bar.style.width=Math.min(100,100*row.self/(right-left))+'%';
      bar.style.backgroundColor=tracks[e.type][1];
    }
    span(line,'time',ms(row.total));
    const nested = row.children?.size ? add(parent,'div','') : null;
    if (nested) nested.hidden = true;
    line.addEventListener('click',() => {
      if (!nested) return choose(e);
      nested.hidden = !nested.hidden;
      title.textContent = (nested.hidden ? '▶ ' : '▼ ') + row.name;
      if (!nested.childElementCount) visit(row.children,nested,depth+1);
    });
  }
  function visit(group,parent,depth) {
    // TimelineTreeView.ts:1397-1410.
    const sorted = Array.from(group.values()).sort((a,b) =>
      view==='up' ? b.self-a.self || b.total-a.total : b.total-a.total);
    for (const row of sorted) draw(row,parent,depth);
  }
  if (view === 'events') {
    for (const e of items.slice(0,300)) draw({sample:e,name:eventLabel(e),total:e.total},root,0);
    if (items.length > 300) add(root,'div','lane muted','First 300 events in range · zoom in to narrow the list');
  } else visit(rows,root,0);
}

document.addEventListener('keydown',event => {
  const mod=event.ctrlKey || event.metaKey;
  const key=event.key.toLowerCase();
  if (mod && event.shiftKey && key==='c') setPicker(!picking).catch(report);
  else if (mod && key==='f' && !$('elements').hidden) find();
  else if (mod && key==='f' && !$('network').hidden) findRequest();
  else if (mod && key==='l' && !$('console').hidden) clearMessages().catch(report);
  else if (mod && key==='e' && (event.shiftKey || !$('performance').hidden)) show('performance').then(() => trace ? stopRecording() : record(event.shiftKey)).catch(report);
  else if (key==='escape' && picking) setPicker(false).catch(report);
  else if (key==='escape' && selectedEvent && !$('performance').hidden && !$('analysis').hidden) choose(null);
  else if (key==='escape' && detail && !$('network').hidden) {detail=null; drawNetwork();}
  else if (!$('analysis').hidden && !$('performance').hidden && event.target!==$('note') && recording && ['a','d','w','s'].includes(key)) {
    if (key==='w' || key==='s') zoom(key==='w'?0.5:2);
    else zoom(1,(left+right)/2+(right-left)*(key==='a'?-0.2:0.2));
  } else return;
  event.preventDefault();
});
globalThis.RechromHost = {
  ready() {
    for (const domain of ['Runtime','Log','Page','Network','DOM','CSS','Overlay']) send(domain + '.enable').catch(report);
    send('Page.getFrameTree').then(r => {mainFrame=r.frameTree.frame.id;}).catch(report);
    show('elements').catch(report);
  },
  receive(message) {
    const packet = JSON.parse(message);
    if (packet.method) {
      const params = packet.params;
      try {
        if (packet.method.startsWith('Network.')) return networkEvent(packet.method,params);
        if (packet.method === 'CSS.styleSheetChanged' && !$('elements').hidden) return refreshStyle().catch(report);
        if (packet.method === 'Overlay.inspectNodeRequested') return inspected(params.backendNodeId).catch(report);
        if (packet.method === 'Overlay.inspectModeCanceled') { picking=pressed('pick',false); return; }
        if (packet.method.startsWith('DOM.')) return changeTree(packet.method,params);
        if (packet.method === 'Page.frameNavigated' && !params.frame.parentId) {
          mainFrame=params.frame.id;
          networkNavigation(params.frame.loaderId);
          documentSerial++;
          resetVitals();
          if (trace?.reload) trace.navigated=true;
        }
        if (recordingNetwork && originTime!==undefined &&
            (packet.method==='Page.domContentEventFired' || packet.method==='Page.loadEventFired')) {
          const time=params.timestamp*1000-originTime;
          if (packet.method==='Page.domContentEventFired') domTime=time;
          else loadTime=time;
          if (!$('network').hidden) drawNetwork();
        }
        if (packet.method === 'Page.loadEventFired') {
          if (trace?.reload && trace.navigated) {
            clearTimeout(stopTimer);
            trace.loaded=trace.lastActivity=Date.now();
            stopTimer=setTimeout(finishReload,1500);
          }
          return scheduleRefresh();
        }
        switch (packet.method) {
          case 'PerformanceTimeline.timelineEventAdded': updateVitals(params.event); break;
          case 'Tracing.dataCollected': collect(params.value); break;
          case 'Tracing.tracingComplete': finish(params.dataLossOccurred); break;
          case 'Tracing.bufferUsage': captureProgress(params.eventCount); break;
          case 'Runtime.exceptionThrown': {
            const e = params.exceptionDetails;
            const frames = e.stackTrace?.callFrames;
            const text = e.exception?.description || e.text;
            consoleMessage('error',[{type:'string',value:text}],frames?.length ? frames : [e]);
            break;
          }
          case 'Runtime.consoleAPICalled': consoleMessage(params.type,params.args,params.stackTrace?.callFrames); break;
          case 'Log.entryAdded': consoleMessage(params.entry.level,[{type:'string',value:params.entry.text}]); break;
          case 'Runtime.executionContextsCleared': if (!$('keep-log').checked) clearConsole(); break;
        }
      } catch (error) { report(error); }
      return;
    }
    const request = pending.get(packet.id);
    if (!request) return;
    pending.delete(packet.id);
    if (packet.error) request.reject(new Error(packet.error.message));
    else request.resolve(packet.result);
  }
};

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
  if (name === 'performance' && !metricsEnabled) {
    metricsEnabled=true;
    resetVitals();
    try {
      await send('PerformanceTimeline.enable',{eventTypes:['largest-contentful-paint','layout-shift']});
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
    if (node.nodeType === 10) add(tree,'div','muted','  <!DOCTYPE ' + node.nodeName + '>');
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
    const text = count ? '' : children?.find(n => n.nodeType === 3)?.nodeValue.trim().slice(0,90);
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
      line.style.paddingLeft = (20 + end.depth * 15) + 'px';
    }
  }
  for (const row of rows) {
    close(row.depth);
    const folded = row.folded;
    const line = add(tree,'div',row === selected ? 'node selected' : 'node');
    if (row === selected) targetRow = line;
    line.style.paddingLeft = (6 + row.depth * 15) + 'px';
    const arrow = span(line,'arrow',row.count ? (folded ? '▶' : '▼') : '');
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
    ...response.matchedCSSRules.map(({rule}) => [rule.selectorList.text,pairs(rule.style.cssProperties),rule.style])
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
  if (computed && !$('elements').hidden) {
    resizeTimer = setTimeout(() => refreshStyle().catch(report), 150);
  }
});
onClick('refresh',refreshTree);
onClick('styles',() => {computed = false; return refreshStyle();});
onClick('computed',() => {computed = true; return refreshStyle();});

// Console. Keep a bounded history independent of the filtered display.
const history = [];
let cursor = 0, draft = '', keepLog = false, level = 0, errors = 0;
const levels = ['All levels','Errors','Warnings','Info','Verbose'];
const groups = [];
function clearConsole() {
  groups.length = errors = 0;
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
function consoleMessage(type,args) {
  if (type === 'clear') { if (!keepLog) clearConsole(); return; }
  if (type === 'endGroup') { groups.pop(); return; }
  const group = type === 'startGroup' || type === 'startGroupCollapsed';
  const cls = group ? 'group' : type === 'error' || type === 'assert' ? 'failure' :
    type === 'warning' ? 'warning' : type === 'debug' || type === 'verbose' ? 'muted' : '';
  const line = log('',cls);
  if (group) {
    const item = {open:type === 'startGroup'};
    const arrow = span(line,'arrow',item.open ? '▼' : '▶');
    line.addEventListener('click',() => {item.open=!item.open; arrow.textContent=item.open?'▼':'▶'; filterLog();});
    if (groups.length < 12) groups.push(item);
  }
  args.forEach((arg,i) => {
    if (i) span(line,'',' ');
    if (arg.type === 'string') span(line,'',arg.value);
    else showValue(line,arg);
  });
  filterLine(line);
}
onClick('levels',() => {
  level = (level + 1) % levels.length;
  $('levels').textContent = levels[level] + ' ▾';
  filterLog();
});
onClick('issues',() => show('console'));
onClick('keep-log',() => {keepLog=pressed('keep-log',!keepLog);});
function log(text, cls) {
  const lines = $('log');
  const line = add(lines,'div','line ' + cls,text);
  line.level = cls === 'failure' ? 1 : cls === 'warning' ? 2 : cls === 'muted' ? 4 : 3;
  line.groups = groups.slice();
  if (groups.length) line.style.paddingLeft = (10 + groups.length * 14) + 'px';
  if (line.level === 1) {
    $('issues').hidden = false;
    $('issues').textContent = '× ' + (++errors);
  }
  filterLine(line);
  if (lines.childElementCount > 150) lines.removeChild(lines.firstChild);
  $('console-scroll').scrollTop = $('console-scroll').scrollHeight;
  return line;
}
function showValue(parent,value) {
  const label = value.description ?? value.unserializableValue ?? JSON.stringify(value.value) ?? value.type;
  const summary = value.preview?.properties.map(p => p.name + ': ' + (p.value ?? p.type)).join(', ');
  const title = summary ? '{' + summary + (value.preview.overflow ? ', …' : '') + '}' : label;
  if (!value.objectId) return span(parent,value.type === 'number' ? 'value' : '',title);
  const toggle = span(parent,'expand','▶ ' + title);
  const children = add(parent,'div','properties');
  children.hidden = true;
  toggle.addEventListener('click',async () => {
    children.hidden = !children.hidden;
    toggle.textContent = (children.hidden ? '▶ ' : '▼ ') + title;
    if (children.hidden || children.childElementCount) return;
    try {
      const {result} = await send('Runtime.getProperties',{objectId:value.objectId,ownProperties:true,generatePreview:true});
      for (const p of result) {
        const row = add(children,'div','');
        span(row,'attr',p.name + ': ');
        if (p.value) showValue(row,p.value);
        else span(row,'muted','(accessor)');
      }
    } catch (error) { add(children,'div','muted',error.message); }
  });
}
async function run() {
  const source = $('expression').value;
  if (!source.trim()) return;
  $('expression').value = '';
  history.push(source);
  if (history.length > 100) history.shift();
  cursor = history.length;
  log('> ' + source,'');
  try {
    const result = await evaluate(source);
    const line = log('← ',result.type === 'string' ? 'attr' : 'value');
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
let invert=false, overviewHits=[];
let recordingNetwork = true, preserve = false, sortKey = 'start', direction = 1, resourceType = 'All';
const resourceTypes = {All:null,'Fetch/XHR':['Fetch','XHR'],Doc:['Document'],CSS:['Stylesheet'],JS:['Script'],Font:['Font'],Img:['Image'],Media:['Media'],Other:[]};
const columns = [['Name','url'],['Status','status'],['Type','type'],['Method','method'],['Size','bytes'],['Time','duration'],['Waterfall','start']];
for (const name of Object.keys(resourceTypes)) {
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
  if (word.startsWith('-')) return !filterRequest(r,word.slice(1));
  const i = word.indexOf(':');
  if (i > 0) {
    const value=word.slice(i+1);
    switch(word.slice(0,i)) {
      case 'method': return r.method.toLowerCase() === value;
      case 'status-code': return String(r.status) === value;
      case 'mime-type': return (r.response?.mimeType||'').toLowerCase().includes(value);
      case 'is': if (value === 'running') return r.pending; break;
    }
  }
  return r.url.toLowerCase().includes(word);
}
for (const [title,key] of columns) {
  const col = span($('columns'),key === 'url'?'grow':key==='method'||key==='bytes'?'wide':'',title);
  col.addEventListener('click',() => {
    direction = sortKey === key ? -direction : 1;
    sortKey = key;
    drawNetwork();
  });
}
onClick('invert',() => {invert=pressed('invert',!invert);drawNetwork();});
onClick('preserve',() => {preserve=pressed('preserve',!preserve);});
onClick('capture',async () => {
  const enable = !recordingNetwork;
  await send(enable ? 'Network.enable' : 'Network.disable');
  recordingNetwork = pressed('capture',enable);
  $('capture').title = (enable?'Stop':'Start')+' recording network log';
  $('net-state').textContent = enable?'':'Paused';
  if (!enable) for (const entry of requests.values()) {
    if (entry.pending) { entry.error='Recording stopped'; entry.pending=false; }
  }
  drawNetwork();
});
function networkEvent(method, p) {
  if (!recordingNetwork || !Number.isFinite(p.timestamp) ||
      !['Network.requestWillBeSent','Network.responseReceived','Network.dataReceived',
        'Network.loadingFinished','Network.loadingFailed'].includes(method)) return;
  const time = p.timestamp * 1000;
  if (method === 'Network.requestWillBeSent') {
    if (p.type === 'Document' && !p.redirectResponse && !preserve && p.frameId === mainFrame) clearNetwork();
    if (originTime === undefined) originTime = time;
    if (p.redirectResponse && requests.has(p.requestId)) {
      const previous = requests.get(p.requestId);
      requests.delete(p.requestId);
      previous.pending = false;
      previous.redirect = true;
      previous.duration = time - originTime - previous.start;
      previous.response = p.redirectResponse;
      previous.status = previous.response.status;
      requests.set('redirect-' + (++redirectIndex),previous);
    }
    requests.set(p.requestId, {request:p.request,method:p.request.method,initiator:p.initiator,id:p.requestId,url:p.request.url, type:p.type, start:time-originTime, duration:0, bytes:0, pending:true});
    if (requests.size > 250) requests.delete(requests.keys().next().value);
  }
  const item = requests.get(p.requestId);
  if (!item) return;
  item.duration = Math.max(0,time-originTime-item.start);
  if (method === 'Network.responseReceived') {
    item.status = p.response.status;
    item.response = p.response;
    item.wait = item.duration;
  }
  if (method === 'Network.dataReceived') item.bytes += p.dataLength;
  if (method === 'Network.loadingFailed') item.error = p.errorText;
  if (method === 'Network.loadingFinished' || method === 'Network.loadingFailed') item.pending = false;
  if (detail === item && !$('network').hidden) showRequest(item,detailKind);
  if (!$('network').hidden && !networkTimer) {
    networkTimer = setTimeout(() => { networkTimer = null; drawNetwork(); }, 100);
  }
}
function clearNetwork() {
  detail = null;
  requests.clear();
  originTime = undefined;
  drawNetwork();
}
function block(track, start, length, color) {
  const bar = add(track,'div','block');
  bar.style.left = (start * 100) + '%';
  bar.style.width = (length * 100) + '%';
  bar.style.backgroundColor = color;
  return bar;
}
function showRequest(entry,active='Headers') {
  detail = entry;
  const box = $('detail');
  box.hidden = false;
  box.textContent = '';
  const tabs = add(box,'div','tabs');
  const body = add(box,'div','rule code');
  let request = 0;
  const show = async kind => {
    detailKind = kind;
    const token = ++request;
    body.textContent = '';
    for (const button of tabs.children) button.setAttribute('aria-selected',String(button.textContent === kind));
    if (kind === 'Headers') {
      const headers = h => Object.entries(h || {}).map(([k,v]) => k + ': ' + v).join('\n');
      body.textContent = 'General\nRequest URL   ' + entry.url + '\nRequest Method   ' + entry.method +
        '\nStatus Code   ' + (entry.error || entry.status || 'Pending') +
        '\n\nResponse Headers\n' + headers(entry.response?.headers) +
        '\n\nRequest Headers\n' + headers(entry.request.headers);
    } else if (kind === 'Timing') {
      const timing = entry.response?.timing || {};
      const phases = [['Start',entry.start],['Send',timing.sendStart],['Headers received',timing.receiveHeadersEnd],
        ['Duration',entry.duration]];
      body.textContent = phases.filter(row => row[1] >= 0).map(([k,v]) => k + '   ' + v.toFixed(2) + ' ms').join('\n') +
        '\nDecoded   ' + entry.bytes + ' B';
    } else if (kind === 'Initiator') {
      const stack = entry.initiator?.stack?.callFrames || [];
      body.textContent = [entry.initiator?.url || entry.initiator?.type || 'Other',
        ...stack.map(f => f.functionName+' '+f.url+':'+(f.lineNumber+1))].join('\n');
    } else {
      body.textContent = 'Loading…';
      const payload = kind === 'Payload';
      try {
        const result = await send(payload ? 'Network.getRequestPostData' : 'Network.getResponseBody',{requestId:entry.id});
        if (request !== token) return;
        const raw = payload ? result.postData : result.body;
        let text = raw;
        if (kind === 'Preview' && !result.base64Encoded && raw.length <= 32768) {
          try { text = JSON.stringify(JSON.parse(raw),null,2); } catch (_) {}
        }
        body.textContent = (result.base64Encoded ? 'Base64\n' : '') + text.slice(0,32768) +
          (text.length > 32768 ? '\n…' : '');
      } catch (error) { if (token === request) body.textContent = error.message; }
    }
  };
  const names = ['Headers'];
  if (entry.request.hasPostData && !entry.redirect) names.push('Payload');
  if (!entry.pending && !entry.redirect && !entry.error) names.push('Preview','Response');
  names.push('Initiator','Timing');
  for (const name of names) add(tabs,'button','',name).addEventListener('click',() => {
    show(name).catch(e => {body.textContent = e.message;});
  });
  add(tabs,'button','icon','×').addEventListener('click',() => { detail = null; drawNetwork(); });
  show(names.includes(active)?active:'Headers').catch(report);
}
function overview(rows,end) {
  const ctx=$('waterfall').getContext('2d');
  ctx.clearRect(0,0,900,116);
  ctx.font='17px sans-serif';
  for (let i=1;i<=5;i++) {
    ctx.fillStyle='#d8e2f4';
    ctx.fillRect(i*180-1,0,1,116);
    ctx.fillStyle='#444746';
    ctx.fillText(Math.round(end*i/5)+' ms',i*180-92,18);
  }
  overviewHits=[];
  const ends=[];
  const palette={Document:'#709ae7',Stylesheet:'#af7bbe',Script:'#e8b240',Image:'#68b283',Font:'#ea8c6c'};
  for (const item of rows.slice().sort((a,b)=>a.start-b.start)) {
    let lane=ends.findIndex(v=>v<=item.start);
    if (lane<0) lane=ends.length;
    ends[lane]=item.start+item.duration;
    const x=900*item.start/end, y=27+(lane%9)*10;
    const width=Math.max(3,900*item.duration/end);
    ctx.fillStyle=palette[item.type] || '#60b6bf';
    ctx.fillRect(x,y,width,7);
    overviewHits.push({item,x,y,width});
  }
}
$('waterfall').addEventListener('click',event => {
  const box=$('waterfall').getBoundingClientRect();
  const x=(event.clientX-box.left)*900/box.width;
  const y=(event.clientY-box.top)*116/box.height;
  const hit=overviewHits.find(h=>x>=h.x && x<=h.x+h.width && y>=h.y-2 && y<h.y+9);
  if (hit) {showRequest(hit.item); drawNetwork();}
});
function drawNetwork() {
  const root = $('entries');
  root.textContent = '';
  $('detail').hidden = !detail;
  const filter = $('url-filter').value.toLowerCase();
  for (const button of Array.from($('types').children)) {
    button.setAttribute('aria-pressed',String(button.textContent === resourceType));
  }
  columns.forEach(([title,key],i) => {
    $('columns').children[i].textContent = title + (key === sortKey ? (direction > 0?' ↑':' ↓') : '');
  });
  const words = filter.trim().split(/\s+/);
  const rows = Array.from(requests.values()).filter(r => resourceMatches(r) && (!filter || invert !== words.every(word => filterRequest(r,word))));
  rows.sort((a,b) => {
    const x = a[sortKey] ?? '', y = b[sortKey] ?? '';
    return direction * (x === y ? 0 : x < y ? -1 : 1);
  });
  const end = Math.max(1,...rows.map(r => r.start + r.duration));
  overview(rows,rows.length?end:100);
  $('columns').hidden = !requests.size;
  $('waterfall').hidden = !!detail;
  let bytes = 0;
  let selectedRow;
  for (const entry of rows) {
    const row = add(root,'div','network-row');
    const file = entry.url.split('?')[0].split('/').pop() || entry.url;
    span(row,'grow',file).title = entry.url;
    span(row,entry.error || entry.status >= 400 ? 'failure' : '',
      entry.error ? 'Failed' : entry.status || '—').title = entry.error || '';
    span(row,'',entry.type || '—').title = entry.type || '';
    span(row,'wide',entry.method);
    span(row,'wide',entry.bytes > 1024 ? (entry.bytes/1024).toFixed(1)+' kB' : entry.bytes+' B');
    span(row,'',entry.pending ? 'Pending' : Math.round(entry.duration) + ' ms');
    const cell = add(row,'span','');
    const track = span(cell,'track');
    block(track, entry.start / end, entry.duration / end, '#7ac78d');
    if (entry.wait && entry.duration > entry.wait) block(track, (entry.start + entry.wait) / end, (entry.duration - entry.wait) / end, '#5585df');
    if (detail === entry) { row.classList.add('selected'); selectedRow = row; }
    bytes += entry.bytes || 0;
    row.addEventListener('click', () => {
      if (selectedRow) selectedRow.classList.remove('selected');
      selectedRow = row;
      selectedRow.classList.add('selected');
      showRequest(entry);
    });
  }
  if (detail && !selectedRow) {detail = null; $('detail').hidden=true;}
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
  $('totals').textContent = rows.length + (requests.size !== rows.length ? ' / '+requests.size : '') +
    (requests.size === 1 ? ' request' : ' requests') + '   |   ' + (bytes/1024).toFixed(1) + ' kB resources' +
    (rows.length ? '   |   Finish: '+Math.round(end)+' ms' : '');
}
onClick('requests',clearNetwork);
onClick('reload',() => send('Page.reload'));
let mainFrame;
$('url-filter').addEventListener('input',drawNetwork);

// CDP Tracing. Model nesting per thread, with a separate lane for async intervals.
// PerformanceTimeline reports buffered entries even without Tracing.start.
let metricsEnabled=false, vitals;
function resetVitals() {
  if (!metricsEnabled) return;
  const snapshot = vitals = {score:0,peak:0,count:0};
  $('lcp').textContent='–';
  $('cls').textContent='–';
  $('lcp-node').hidden=true;
  $('shift-info').textContent='';
  send('Performance.getMetrics').then(({metrics}) => {
    if (snapshot !== vitals) return;
    snapshot.origin=metrics.find(m=>m.name==='TimeOrigin')?.value;
    updateVitals();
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
function updateVitals(entry) {
  if (!vitals || (entry && mainFrame && mainFrame !== entry.frameId)) return;
  if (entry?.lcpDetails) vitals.paint=entry;
  const shift=entry?.layoutShiftDetails;
  if (shift && !shift.hadRecentInput) {
    shiftScore(vitals,entry.time,shift.value);
    vitals.count++;
  }
  const paint=vitals.paint;
  if (paint) {
    const details=paint.lcpDetails;
    const time=paint.time-vitals.origin;
    $('lcp').textContent=Number.isFinite(time) && time>=0 ? time.toFixed(2)+' s' : details.size+' px²';
    $('lcp').style.color=time<=2.5?'#10833c':time>4?'#b3261e':'#895b00';
    $('lcp-node').hidden=!details.nodeId;
    $('lcp-node').textContent='LCP element   '+(details.elementId?'#'+details.elementId:'Node '+details.nodeId);
  }
  $('cls').textContent=String(Math.round(vitals.peak*1000)/1000);
  $('cls').style.color=vitals.peak<=.1?'#10833c':vitals.peak>.25?'#b3261e':'#895b00';
  $('shift-info').textContent=vitals.count + (vitals.count===1?' layout shift':' layout shifts')+' without recent input';
}
onClick('lcp-node',() => inspected(vitals.paint.lcpDetails.nodeId));
const tracks = [
  ['Loading','#5689df',/load|navigation|network|resource|parsehtml|markdomcontent/i],
  ['Scripting','#f3bc43',/script|timer|animationframe|eventdispatch|input|functioncall|microtasks/i],
  ['Rendering','#ad78d4',/render|style|layout|animation/i],
  ['Painting','#61b785',/paint|raster|layerize|compositor|viz|present|commit|drawframe/i],
  ['Other','#9aa0a6',/.*/]
];
let trace, recording, view = 'sum', selectedEvent, left, right, stopTimer;
const foldedTracks = new Set();
const ms = us => (us/1000).toFixed(2) + ' ms';
function phase(name, description) {
  $('record').disabled = $('reload-record').disabled = name !== 'idle';
  $('stop').disabled = name !== 'recording';
  $('reset').disabled = name !== 'idle';
  $('state').textContent = description;
}
function reset() {
  clearTimeout(stopTimer);
  trace = recording = selectedEvent = null;
  $('metrics').textContent = '';
  for (const id of ['summary','selection','flame']) $(id).textContent = '';
  $('tracks').hidden = true;
  $('live').hidden = false;
  $('guide').textContent = 'Record a page interaction or reload to measure page load.';
  phase('idle','Ready');
}
onClick('reset',reset);
onClick('record',() => record(false));
onClick('reload-record',() => record(true));
async function record(reload) {
  if ($('record').disabled) return;
  phase('starting','Starting…');
  try {
    await send('Tracing.start', {
      transferMode:'ReportEvents', bufferUsageReportingInterval:1000,
      traceConfig:{recordMode:'recordUntilFull', traceBufferSizeInKb:16384, includedCategories:[
        '-*','blink.console','blink.user_timing','v8.execute','loading','navigation','rail','devtools.timeline',
        'disabled-by-default-devtools.timeline','disabled-by-default-devtools.timeline.frame'
      ]}
    });
    trace = {reload, start:Infinity, end:0, events:[],names:new Map(),async:new Map()};
    $('tracks').hidden = true;
    $('live').hidden = false;
    $('guide').textContent = 'Recording page activity…';
    phase('recording','Recording');
    if (reload) {
      $('guide').textContent = 'Recording page load…';
      await send('Page.reload');
    }
  } catch (error) {
    if (trace) await stopRecording();
    else phase('idle','Ready');
    throw error;
  }
}
onClick('stop',stopRecording);
async function stopRecording() {
  if (!trace || $('stop').disabled) return;
  clearTimeout(stopTimer);
  phase('stopping','Processing…');
  $('guide').textContent = 'Reading trace events…';
  try { await send('Tracing.end'); } catch (error) { reset(); throw error; }
}
function collect(events) {
  if (!trace) return;
  for (const e of events) {
    const thread = e.pid + ':' + e.tid;
    if (e.ph === 'M') {
      if (e.name === 'thread_name') trace.names.set(thread,e.args.name);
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
  const data = recording = trace;
  trace = selectedEvent = null;
  phase('idle',data.events.length + ' events' + (loss ? ' · data lost' : ''));
  if (!data.events.length) { $('guide').textContent = 'No events collected.'; return; }
  $('live').hidden = true;
  $('tracks').hidden = false;
  $('selection').hidden = true;
  foldedTracks.clear();
  const stacks = new Map();
  data.events.sort((a,b) => a.start-b.start || b.end-a.end);
  for (const e of data.events) {
    if (!stacks.has(e.thread)) stacks.set(e.thread,[]);
    const stack = stacks.get(e.thread);
    while (stack.length && (stack[stack.length-1].end <= e.start || stack[stack.length-1].end < e.end)) stack.pop();
    e.depth = stack.length;
    e.parent = stack[stack.length-1];
    if (e.end > e.start) stack.push(e);
  }
  data.duration = Math.max(1,data.end-data.start);
  deriveTracks(data);
  left = data.start;
  right = left + data.duration;
  paintTrace();
}
// Reconstruct loading and frame spans from the same trace. Keep these
// derived tracks out of CPU self time and the raw event log.
function deriveTracks(data) {
  const loads = new Map(), starts = new Map();
  data.lanes = new Map();
  let nav, lcp, fcp, shift, cls;
  const append = (name,first,last,label,type) => {
    if (!data.lanes.has(name)) data.lanes.set(name,[]);
    const list = data.lanes.get(name);
    const ends = list.ends || (list.ends=[]);
    let depth = ends.findIndex(t => t <= first.start);
    if (depth < 0) depth = ends.length;
    ends[depth] = last.start;
    list.push({name:label,thread:name,type,depth,start:first.start,end:last.start,args:first.args});
  };
  for (const e of data.events) {
    const a=e.args || {}, d=a.data || {};
    const id=d.requestId;
    if (e.name==='ResourceSendRequest' && id) {
      const prior=loads.get(id);
      if (prior) append('Network',prior,e,prior.args.data.url,0);
      loads.set(id,e);
    }
    if (e.name==='ResourceFinish' && loads.has(id)) {
      const start=loads.get(id);
      append('Network',start,e,start.args.data.url,0);
      loads.delete(id);
    }
    const frameKey = a.layerTreeId + ':' + a.frameSeqId;
    if (e.name==='BeginFrame' && a.frameSeqId !== undefined) starts.set(frameKey,e);
    if (e.name==='DrawFrame' && starts.has(frameKey)) {
      append('Frames',starts.get(frameKey),e,'Frame '+a.frameSeqId,3);
      starts.delete(frameKey);
    }
    if (e.name==='navigationStart' && d.isOutermostMainFrame) {
      nav=e; fcp=lcp=shift=undefined; cls={score:0,peak:0};
    }
    if (!nav || a.frame !== nav.args.frame) continue;
    if (e.name==='firstContentfulPaint') fcp=e;
    if (e.name==='largestContentfulPaint::Candidate') lcp=e;
    if (e.name==='LayoutShift' && !d.had_recent_input) {
      const prior=cls.peak;
      shiftScore(cls,e.start/1000000,d.weighted_score_delta ?? d.score ?? 0);
      if (cls.peak>prior) shift=e;
    }
  }
  const metrics=$('metrics');
  metrics.textContent='';
  for (const [label,e] of [['FCP',fcp],['LCP',lcp],['CLS',shift]]) {
    if (!e) continue;
    const value=label==='CLS'?cls.peak.toFixed(3):ms(e.start-nav.start);
    add(metrics,'button','',label+' '+value).addEventListener('click',() => {choose(e);zoom(0.5,e.start);});
  }
}
function choose(e) {
  selectedEvent = e;
  const detail = $('selection');
  detail.hidden = false;
  detail.textContent = e.name + '  ·  ' + (recording.names.get(e.thread)||e.thread) +
    '  ·  ' + ms(e.start-recording.start) + ' – ' + ms(e.end-recording.start) +
    '  ·  ' + ms(e.end-e.start) + '\n' + JSON.stringify(e.args?.data || e.args || {}).slice(0,1500);
  const requestId=e.args?.data?.requestId;
  if (requestId && requests.has(requestId)) {
    add(detail,'button','blue','Reveal in Network').addEventListener('click',async () => {
      resourceType='All';
      $('url-filter').value='';
      await show('network');
      const entry=requests.get(requestId);
      if (entry) { showRequest(entry); drawNetwork(); }
    });
  }
}
function zoom(factor,mid) {
  if (!recording) return;
  const width = Math.min(recording.duration,Math.max(1,(right-left)*factor));
  mid = mid ?? (selectedEvent ? (selectedEvent.start+selectedEvent.end)/2 : (left+right)/2);
  left = Math.max(recording.start,Math.min(recording.start+recording.duration-width,mid-width/2));
  right = left + width;
  paintTrace();
}
onClick('in',() => zoom(0.5));
onClick('out',() => zoom(2));
onClick('full',() => zoom(Infinity));
let anchor;
function timeAt(x) {
  const box = $('overview').getBoundingClientRect();
  return recording.start + Math.min(1,Math.max(0,(x-box.left)/box.width))*recording.duration;
}
$('overview').addEventListener('mousedown',event => {
  if (event.button === 0 && recording) {
    event.preventDefault();
    anchor=event.clientX;
  }
});
document.addEventListener('mouseup',event => {
  if (anchor === undefined || !recording) return;
  const start=anchor;
  anchor=undefined;
  if (Math.abs(event.clientX-start)<4) return zoom(0.5,timeAt(start));
  left=timeAt(Math.min(start,event.clientX));
  right=timeAt(Math.max(start,event.clientX));
  if (right<=left) return zoom(Infinity);
  paintTrace();
});
for (const name of ['sum','up','tree-view','events']) onClick(name,() => {
  view = name;
  for (const child of $('views').children) child.setAttribute('aria-selected',String(child.id === view));
  breakdown();
});
function paintTrace() {
  const data = recording;
  const width = right-left;
  $('range').textContent = ms(left-data.start) + ' – ' + ms(right-data.start);
  const threads = new Map();
  const bins = tracks.map(() => new Uint32Array(100));
  data.visible = [];
  for (const e of data.events) {
    const bin = Math.min(99,Math.floor(100*(e.start-data.start)/data.duration));
    bins[e.type][bin]++;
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
  let peak = 1;
  for (let x = 0; x < 100; x++) peak = Math.max(peak,bins.reduce((s,b) => s+b[x],0));
  const ctx = $('overview').getContext('2d');
  ctx.clearRect(0,0,800,178);
  ctx.font = '19px sans-serif';
  for (let x = 0; x < 100; x++) {
    let y = 178;
    for (let i = 0; i < tracks.length; i++) {
      if (!bins[i][x]) continue;
      const h = Math.max(3,142*bins[i][x]/peak);
      ctx.fillStyle = tracks[i][1];
      ctx.fillRect(x*8,y-h,8,h);
      y -= h;
    }
  }
  ctx.fillStyle = '#5f6368';
  for (let i = 0; i < 5; i++) ctx.fillText(ms(data.duration*i/5),i*160+5,23);
  ctx.fillStyle = 'rgba(70,85,110,0.18)';
  ctx.fillRect(0,0,800*(left-data.start)/data.duration,178);
  const edge = 800*(right-data.start)/data.duration;
  ctx.fillRect(edge,0,800-edge,178);
  const flame = $('flame');
  flame.textContent = '';
  const lanes = Array.from(threads.values());
  lanes.sort((a,b) => Number(data.names.get(b.id)==='CrRendererMain')-Number(data.names.get(a.id)==='CrRendererMain'));
  for (const id of ['Frames','Network']) {
    const events = data.lanes.get(id)?.filter(e => e.end >= left && e.start < right);
    if (!events?.length) continue;
    let rows=1;
    for (const e of events) {
      rows=Math.max(rows,e.depth+1);
      e.total=Math.min(right,e.end)-Math.max(left,e.start);
    }
    lanes.unshift({id,events,rows});
  }
  for (const lane of lanes) {
    const name = data.names.get(lane.id);
    const label = name === 'CrRendererMain' ? 'Main' : name || lane.id;
    const folded = foldedTracks.has(lane.id);
    const caption = add(flame,'div','heading caption',(folded?'▶  ':'▼  ')+label);
    caption.addEventListener('click',() => {
      if (folded) foldedTracks.delete(lane.id);
      else foldedTracks.add(lane.id);
      paintTrace();
    });
    if (folded) continue;
    const canvas = add(flame,'canvas','');
    canvas.width = 800;
    canvas.height = Math.min(100,lane.rows)*32;
    canvas.style.height = (canvas.height/2) + 'px';
    const g = canvas.getContext('2d');
    g.font = '20px sans-serif';
    for (const e of lane.events) {
      const x = 800*(Math.max(left,e.start)-left)/width;
      const y = e.depth*32;
      const w = Math.max(2,800*e.total/width);
      g.fillStyle = tracks[e.type][1];
      g.fillRect(x,y,w,30);
      if (w > 44) {
        g.fillStyle = '#202124';
        g.fillText(e.name.slice(0,Math.floor((w-10)/14)),x+4,y+22);
      }
    }
    canvas.addEventListener('click',event => {
      const box = canvas.getBoundingClientRect();
      const time = left + (event.clientX-box.left)*width/box.width;
      const depth = Math.floor((event.clientY-box.top)/16);
      const e = lane.events.find(e => e.depth === depth && time >= e.start && time <= Math.max(e.start+width/400,e.end));
      if (e) choose(e);
    });
  }
  breakdown();
}
// Aggregate self time once per stack. Inclusive times are shown separately.
function breakdown() {
  const root = $('summary');
  root.textContent = '';
  const header = add(root,'div','lane muted');
  span(header,'grow',view === 'sum' ? 'Activity across threads' : 'Activity');
  span(header,'time',view === 'events' ? 'Start' : 'Self');
  span(header,'time',view === 'sum' ? 'Events' : 'Total');
  const rows = new Map();
  const items = recording.visible;
  if (view !== 'events') for (const e of items) {
    const path = [e];
    if (view === 'up' || view === 'tree-view') {
      for (let p = e.parent; p; p=p.parent) path.push(p);
      if (view === 'tree-view') path.reverse();
    }
    let group = rows;
    for (const node of path) {
      const name = view === 'sum' ? tracks[node.type][0] : node.name;
      if (!group.has(name)) group.set(name,{name,sample:node,self:0,total:0,count:0,children:new Map()});
      const row = group.get(name);
      row.total += view === 'up' ? e.total : e.self;
      if (node === e || view === 'up') { row.self += e.self; row.count++; }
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
    span(line,'time',ms(view === 'events' ? e.start-recording.start : row.self));
    span(line,'time',view === 'sum' ? row.count : ms(row.total));
    const nested = row.children?.size ? add(parent,'div','') : null;
    if (nested) nested.hidden = true;
    line.addEventListener('click',() => {
      choose(e);
      if (!nested) return;
      nested.hidden = !nested.hidden;
      title.textContent = (nested.hidden ? '▶ ' : '▼ ') + row.name;
      if (!nested.childElementCount) visit(row.children,nested,depth+1);
    });
  }
  function visit(group,parent,depth) {
    const sorted = Array.from(group.values()).sort((a,b) => b.total-a.total);
    for (const row of sorted) draw(row,parent,depth);
  }
  if (view === 'events') {
    for (const e of items.slice(0,300)) draw({sample:e,name:e.name,total:e.total},root,0);
    if (items.length > 300) add(root,'div','lane muted','First 300 events in range · zoom in to narrow the list');
  } else visit(rows,root,0);
}

document.addEventListener('keydown',event => {
  const mod=event.ctrlKey || event.metaKey;
  const key=event.key.toLowerCase();
  if (mod && event.shiftKey && key==='c') setPicker(!picking).catch(report);
  else if (mod && key==='f' && !$('elements').hidden) find();
  else if (mod && key==='l' && !$('console').hidden) clearMessages().catch(report);
  else if (mod && event.shiftKey && key==='e') show('performance').then(() => record(true)).catch(report);
  else if (key==='escape' && picking) setPicker(false).catch(report);
  else if (key==='escape' && detail && !$('network').hidden) {detail=null; drawNetwork();}
  else if (!$('performance').hidden && recording && ['a','d','w','s'].includes(key)) {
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
          resetVitals();
          if (trace?.reload) trace.navigated=true;
        }
        if (packet.method === 'Page.loadEventFired') {
          if (trace?.reload && trace.navigated) {
            clearTimeout(stopTimer);
            stopTimer=setTimeout(() => stopRecording().catch(report),1500);
          }
          return scheduleRefresh();
        }
        switch (packet.method) {
          case 'PerformanceTimeline.timelineEventAdded': updateVitals(params.event); break;
          case 'Tracing.dataCollected': collect(params.value); break;
          case 'Tracing.tracingComplete': finish(params.dataLossOccurred); break;
          case 'Tracing.bufferUsage': $('state').textContent = 'Recording · ' + params.eventCount + ' events'; break;
          case 'Runtime.exceptionThrown': {
            const e = params.exceptionDetails;
            const where = e.url ? '  ' + e.url + ':' + (e.lineNumber+1) + ':' + (e.columnNumber+1) : '';
            const frames = (e.stackTrace?.callFrames || []).map(f => '\n    at ' + f.functionName + ' (' + f.url + ':' + (f.lineNumber+1) + ')');
            log((e.exception?.description || e.text) + where + frames.join(''),'failure');
            break;
          }
          case 'Runtime.consoleAPICalled': consoleMessage(params.type,params.args); break;
          case 'Log.entryAdded': consoleMessage(params.entry.level,[{type:'string',value:params.entry.text}]); break;
          case 'Runtime.executionContextsCleared': if (!keepLog) clearConsole(); break;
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

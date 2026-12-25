// exercises the settings event handlers without a browser or the user's settings file.
const fs = require('node:fs'),
  vm = require('node:vm'),
  assert = require('node:assert/strict'),
  path = require('node:path');
class Element {
  constructor(data = {}) {
    this.dataset = data;
    this.listeners = {};
    this.attributes = {};
    this.style = {};
    this.value = '';
    this.offsetTop = 0;
    this.offsetLeft = 0;
    this.offsetWidth = 70;
    this.hidden = false;
    this.innerHTML = '';
    this.parentElement = { querySelector: () => null };
    const set = new Set();
    this.classList = {
      toggle: (c, on) => (on ? set.add(c) : set.delete(c)),
      add: c => set.add(c),
      remove: c => set.delete(c),
      contains: c => set.has(c),
    };
  }
  addEventListener(name, fn) {
    this.listeners[name] = fn;
  }
  setAttribute(k, v) {
    this.attributes[k] = String(v);
  }
  getAttribute(k) {
    return this.attributes[k] ?? null;
  }
  querySelector(sel) {
    if (sel === 'button.on') return themes.find(t => t.classList.contains('on'));
    if (sel === '.seg-ind') return indicator;
    return null;
  }
  querySelectorAll(sel) {
    if (sel === 'button') return themes;
    if (sel === '.nav-item') return nav;
    return [];
  }
  insertAdjacentHTML() {}
  focus() {
    document.activeElement = this;
  }
}
const elements = new Map();
const el = id => {
  if (!elements.has(id)) elements.set(id, new Element());
  return elements.get(id);
};
const nav = ['general', 'shortcuts', 'volume', 'about'].map(page => new Element({ page }));
nav[0].classList.add('active');
const pages = nav.map(b => new Element(b.dataset));
const themes = ['system', 'light', 'dark'].map(v => new Element({ v }));
const indicator = new Element();
const document = {
  activeElement: null,
  documentElement: new Element(),
  addEventListener() {},
  querySelector(sel) {
    if (sel === '.nav-item.active') return nav.find(b => b.classList.contains('active'));
    return el(sel);
  },
  querySelectorAll(sel) {
    if (sel === '.nav-item') return nav;
    if (sel === '.page') return pages;
    return [];
  },
};
el('#nav').querySelectorAll = () => nav;
el('#nav').querySelector = () => nav.find(b => b.classList.contains('active'));
el('#theme-seg').querySelectorAll = () => themes;
const segButtons = (id, vs) => {
  const bs = vs.map(v => new Element({ v }));
  el(id).querySelectorAll = () => bs;
  el(id).querySelector = sel => (sel === 'button.on' ? bs.find(b => b.classList.contains('on')) : indicator);
  return bs;
};
const shapes = segButtons('#shape-seg', ['notch', 'island']),
  sizes = segButtons('#size-seg', ['small', 'normal', 'large']),
  fulls = segButtons('#fullscreen-seg', ['hide', 'alerts', 'show']),
  autos = segButtons('#autohide-seg', ['off', 'maximized', 'always']),
  usages = segButtons('#ai-usage-seg', ['off', 'steps', 'low']),
  steps = segButtons('#ai-step-seg', ['5', '10', '20', '25']),
  sens = segButtons('#sensitivity-seg', ['0.6', '1', '1.6']),
  glowEvents = segButtons('#glow-events', ['claude_done', 'claude_asks']),
  glowStyles = segButtons('#glow-style-seg', ['line', 'curtain', 'centered']),
  glowScreens = segButtons('#glow-screens-seg', ['island', 'all']),
  channels = segButtons('#update-channel-seg', ['stable', 'nightly']);
const reads = ['claude', 'codex', 'antigravity', 'grok'].map(tool => new Element({ tool }));
el('#usage-show').querySelectorAll = () => reads;
const on = bs => bs.find(b => b.classList.contains('on')).dataset.v;
let saved = [],
  fits = true,
  inFlight = 0,
  maxInFlight = 0,
  nextHotkey = null,
  buildChannel = 'stable',
  readyResult = null,
  checkResult = { status: 'up_to_date' },
  applyResult = null,
  checkCalls = [],
  applyCalls = 0,
  openCalls = 0,
  screens = [];
const events = {};
const initial = {
  island: { hotkey: 'Win+Shift+D', monitor: 0, follow_mouse: false, lock: 'right', lock_hotkey: '' },
  volume: { hud: true },
  brightness: { hud: true },
  appearance: { theme: 'dark' },
  shortcuts: { apps: [] },
};
const catalog = tag => {
  const dir = path.join(__dirname, '../../../locales', tag);
  return Object.assign(
    {},
    ...fs
      .readdirSync(dir)
      .filter(f => f.endsWith('.json'))
      .map(f => JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8'))),
  );
};
const backend = {
  call: async (name, args) => {
    if (name === 'locale') {
      const tag = args.language === 'tr' ? 'tr' : 'en';
      return {
        tag,
        messages: { ...catalog('en'), ...(tag === 'en' ? {} : catalog(tag)) },
        languages: [
          ['en', 'English'],
          ['tr', 'Türkçe'],
        ],
      };
    }
    if (name === 'load') return structuredClone(initial);
    if (name === 'displays') return screens;
    if (name === 'apps' || name === 'icons') return [];
    if (name === 'record_hotkey') return nextHotkey;
    if (name === 'build_channel') return buildChannel;
    if (name === 'ready_update') return readyResult;
    if (name === 'check_updates') {
      checkCalls.push(args.channel);
      return typeof checkResult === 'function' ? checkResult(args) : checkResult;
    }
    if (name === 'apply_update') {
      applyCalls++;
      return typeof applyResult === 'function' ? applyResult(args) : applyResult;
    }
    if (name === 'open_update') {
      openCalls++;
      return null;
    }
    if (name === 'pill_plan') {
      const named = ['left', 'center', 'right'].some(z => (args.pill[z] ?? []).length);
      const parts = named ? [{ id: 'cover', left: 8, width: 16 }] : null;
      return { width: 100 + args.pill.space, content: 100, cap: 360, fits, parts };
    }
    if (name === 'save') {
      inFlight++;
      maxInFlight = Math.max(maxInFlight, inFlight);
      await new Promise(r => setTimeout(r, 4));
      saved.push(args.settings);
      inFlight--;
    }
    return false;
  },
  on: (name, fn) => (events[name] = fn),
  version: async () => 'test',
  window: async () => {},
};
const context = {
  document,
  window: { addEventListener() {} },
  backend,
  matchMedia: () => ({ matches: true, addEventListener() {} }),
  TextEncoder,
  structuredClone,
  console,
  Date,
  Map,
  Promise,
  setTimeout: (fn, ms) => (ms === 0 ? setTimeout(fn, 0) : 0),
  clearTimeout() {},
};
// the page's own scripts in the order index.html loads them; the backend above stands in for bridge.js.
const ui = path.join(__dirname, '../ui');
vm.createContext(context);
for (const [, src] of fs
  .readFileSync(path.join(ui, 'index.html'), 'utf8')
  .matchAll(/<script src="([^"]+)"><\/script>/g))
  if (src !== 'bridge.js') vm.runInContext(fs.readFileSync(path.join(ui, src), 'utf8'), context, { filename: src });
(async () => {
  await new Promise(r => setTimeout(r, 15));
  assert.equal(nav.find(b => b.classList.contains('active')).dataset.page, 'general');
  assert.equal(document.documentElement.dataset.theme, 'dark');
  assert.ok(!el('#foot').textContent);
  const html = fs.readFileSync(path.join(ui, 'index.html'), 'utf8'),
    tour = fs.readFileSync(path.join(ui, 'pages/tour.js'), 'utf8');
  const stops = [...tour.matchAll(/page: '(\w+)'/g)].map(m => m[1]);
  assert.equal(
    stops.length + [...tour.matchAll(/^ {4}\w+: \[$/gm)].length,
    [...tour.matchAll(/\[t\('tour\.\w+'\), t\('tour\.[\w.]+'\)\]/g)].length,
  );
  for (const page of stops) assert.ok(html.includes('data-page="' + page + '"'), page);
  for (const [, sel] of tour.matchAll(/(?:from|to): '([^']+)'/g))
    for (const [token] of sel.matchAll(/[#.][\w-]+/g))
      assert.ok(html.includes(token[0] === '#' ? 'id="' + token.slice(1) + '"' : token.slice(1)), token);
  const expected = saved.length + 2;
  el('#hud-switch').listeners.click();
  el('#hud-switch').listeners.click();
  const until = Date.now() + 2000;
  while (saved.length < expected && Date.now() < until) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.length, expected);
  assert.equal(saved.at(-2).volume.hud, false);
  assert.equal(saved.at(-1).volume.hud, true);
  assert.equal(maxInFlight, 1);
  const bright = saved.length + 1;
  el('#brightness-switch').listeners.click();
  while (saved.length < bright && Date.now() < until + 2000) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).brightness.hud, false);
  assert.equal(saved.at(-1).volume.hud, true);
  assert.equal(el('#brightness-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#windows-osd-switch').getAttribute('aria-checked'), 'true');
  const osd = saved.length + 1;
  el('#windows-osd-switch').listeners.click();
  while (saved.length < osd && Date.now() < until + 3000) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).volume.hide_windows, false);
  assert.equal(saved.at(-1).volume.hud, true);
  assert.equal(el('#windows-osd-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#bars-switch').getAttribute('aria-checked'), 'true');
  assert.equal(el('#brightness-slider-switch').getAttribute('aria-checked'), 'true');
  const settle = () => new Promise(r => setTimeout(r, 2));
  const saving = async n => {
    while (saved.length < n && Date.now() < until + 5000) await settle();
  };
  assert.match(el('#pill-left').innerHTML, /^<button class="chip"[^>]*data-id="cover"/);
  assert.match(el('#pill-center').innerHTML, /data-id="mic"/);
  assert.match(el('#pill-right').innerHTML, /data-id="timer".*data-id="bars"/s);
  assert.match(el('#pill-pool').innerHTML, /data-id="claude".*data-id="codex".*data-id="antigravity".*data-id="grok"/s);
  assert.match(el('#pill-pool').innerHTML, />Claude</);
  const bars = saved.length + 1;
  el('#bars-switch').listeners.click();
  await saving(bars);
  assert.deepEqual(saved.at(-1).media, { bars: false });
  assert.equal(el('#bars-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#sensitivity-group').classList.contains('off'), false, 'the pill still uses the sensitivity');
  const editor = el('#pill-editor');
  const move = (id, zone, before) => {
    const chip = { dataset: { id }, classList: { add() {} } };
    editor.listeners.dragstart({ target: { closest: s => (s === '.chip' ? chip : null) }, dataTransfer: {} });
    const over = { '.pill-zone': { dataset: { zone } }, '.chip': before ? { dataset: { id: before } } : null };
    editor.listeners.drop({ preventDefault() {}, target: { closest: s => over[s] ?? null } });
  };
  const pooled = saved.length + 1;
  move('bars', 'pool');
  await saving(pooled);
  assert.deepEqual(saved.at(-1).pill.right, ['timer']);
  assert.match(el('#pill-pool').innerHTML, /data-id="bars"/);
  assert.equal(el('#sensitivity-group').classList.contains('off'), true, 'no bars left, sensitivity is locked');
  const placed = saved.length + 1;
  move('codex', 'right', 'timer');
  await saving(placed);
  assert.deepEqual(saved.at(-1).pill.right, ['codex', 'timer'], 'dropped on a chip, it goes before it');
  const clicked = saved.length + 1;
  editor.listeners.click({ target: { closest: s => (s === '.chip' ? { dataset: { id: 'bars' } } : null) } });
  await saving(clicked);
  assert.deepEqual(saved.at(-1).pill.right, ['codex', 'timer', 'bars'], 'a click brings a part to the right end');
  assert.equal(el('#sensitivity-group').classList.contains('off'), false);
  fits = false;
  const crowded = saved.length;
  move('claude', 'left');
  await new Promise(r => setTimeout(r, 20));
  assert.equal(saved.length, crowded, 'a part that does not fit is not saved');
  assert.equal(el('#pill-error').textContent, "Doesn't fit");
  assert.match(el('#pill-pool').innerHTML, /data-id="claude"/);
  fits = true;
  const percent = saved.length + 1;
  el('#percent-switch').listeners.click();
  await saving(percent);
  assert.equal(saved.at(-1).pill.percent, true);
  assert.equal(el('#pill-error').textContent, '');
  assert.equal(el('#percent-switch').getAttribute('aria-checked'), 'true');
  const weekly = saved.length + 1;
  el('#weekly-switch').listeners.click();
  await saving(weekly);
  assert.equal(saved.at(-1).pill.ai_window, 'weekly');
  assert.equal(el('#weekly-switch').getAttribute('aria-checked'), 'true');
  assert.deepEqual(
    reads.map(s => s.value),
    ['left', 'left', 'left', 'left'],
    'usage reads as left by default',
  );
  const read = saved.length + 1;
  reads[1].value = 'used';
  reads[1].listeners.change();
  await saving(read);
  assert.deepEqual(saved.at(-1).usage, { codex: 'used' }, 'each tool is set on its own');
  reads[0].value = 'used';
  reads[0].listeners.change();
  await saving(read + 1);
  assert.deepEqual(saved.at(-1).usage, { codex: 'used', claude: 'used' });
  assert.equal(document.documentElement.dataset.shape, 'notch', 'the drawings follow the shape');
  const stage = el('#pill-stage');
  stage.getBoundingClientRect = () => ({ left: 0, width: 600 });
  await new Promise(r => setTimeout(r, 10));
  stage.listeners.pointermove({ clientX: 300 + 120 });
  assert.equal(stage.classList.contains('near'), false, 'only the edge resizes');
  stage.listeners.pointermove({ clientX: 300 + 86 });
  assert.equal(stage.classList.contains('near'), true, '173 wide, the edge is 86.5 from the middle');
  stage.listeners.pointerdown({ pointerId: 1 });
  stage.listeners.pointermove({ clientX: 300 + 100 });
  await new Promise(r => setTimeout(r, 10));
  stage.listeners.pointermove({ clientX: 300 + 400 });
  await new Promise(r => setTimeout(r, 10));
  const pulled = saved.length + 1;
  stage.listeners.pointerup({});
  await saving(pulled);
  assert.equal(saved.at(-1).pill.space, 260, 'pulled past the widest pill, it stops there');
  assert.equal(el('#pill-tip').textContent, '');
  const slider = saved.length + 1;
  el('#brightness-slider-switch').listeners.click();
  while (saved.length < slider && Date.now() < until + 3850) await new Promise(r => setTimeout(r, 2));
  assert.deepEqual(saved.at(-1).brightness, { hud: false, slider: false });
  assert.equal(el('#brightness-slider-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#mixer-switch').getAttribute('aria-checked'), 'true');
  const mixer = saved.length + 1;
  el('#mixer-switch').listeners.click();
  while (saved.length < mixer && Date.now() < until + 3900) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).volume.mixer, false);
  assert.equal(saved.at(-1).volume.hud, true);
  assert.equal(el('#mixer-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#bluetooth-switch').getAttribute('aria-checked'), 'true');
  const bt = saved.length + 1;
  el('#bluetooth-switch').listeners.click();
  while (saved.length < bt && Date.now() < until + 3900) await new Promise(r => setTimeout(r, 2));
  assert.deepEqual(saved.at(-1).notices, {
    charging: true,
    low_battery: true,
    bluetooth: false,
    lock_keys: true,
    mic_camera: true,
  });
  assert.equal(el('#bluetooth-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#charging-switch').getAttribute('aria-checked'), 'true');
  const list = el('#page-list'),
    target = (sel, data) => ({ closest: s => (s === sel ? data : null) });
  assert.match(list.innerHTML, /aria-checked="false" aria-label="System"/);
  assert.match(list.innerHTML, /aria-checked="false" aria-label="Usage"/, 'a page new to the file stays hidden');
  assert.match(list.innerHTML, /aria-label="Media" data-id="media" disabled/);
  const sys = saved.length + 1;
  list.listeners.click({ target: target('.switch', { dataset: { id: 'system' }, disabled: false }) });
  while (saved.length < sys && Date.now() < until + 3950) await new Promise(r => setTimeout(r, 2));
  assert.deepEqual(saved.at(-1).pages.hidden, ['usage']);
  assert.match(list.innerHTML, /aria-checked="true" aria-label="System"/);
  const use = saved.length + 1;
  list.listeners.click({ target: target('.switch', { dataset: { id: 'usage' }, disabled: false }) });
  while (saved.length < use && Date.now() < until + 3960) await new Promise(r => setTimeout(r, 2));
  assert.deepEqual(saved.at(-1).pages.hidden, [], 'a page new to the file switches on where it is');
  assert.equal(saved.at(-1).pages.order.at(-1), 'usage');
  assert.match(list.innerHTML, /aria-checked="true" aria-label="Usage"/);
  const media = saved.length;
  list.listeners.click({ target: target('.switch', { dataset: { id: 'media' }, disabled: true }) });
  const drag = saved.length + 1;
  list.listeners.dragstart({
    target: target('.page-row', { dataset: { i: '0' }, classList: { add() {} } }),
    dataTransfer: {},
  });
  list.listeners.drop({ preventDefault() {}, target: target('.page-row', { dataset: { i: '3' } }) });
  while (saved.length < drag && Date.now() < until + 3980) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.length, media + 1, 'media cannot be hidden');
  assert.deepEqual(saved.at(-1).pages.order, ['clipboard', 'media', 'timer', 'shelf', 'system', 'usage']);
  assert.equal(on(shapes), 'notch');
  assert.equal(on(sizes), 'normal');
  const shape = saved.length + 1;
  shapes[1].listeners.click();
  while (saved.length < shape && Date.now() < until + 3990) await new Promise(r => setTimeout(r, 2));
  assert.deepEqual(saved.at(-1).appearance, { theme: 'dark', shape: 'island' });
  assert.equal(on(shapes), 'island');
  const same = saved.length;
  shapes[1].listeners.click();
  await new Promise(r => setTimeout(r, 10));
  assert.equal(saved.length, same, 'same shape is not saved');
  assert.equal(on(fulls), 'alerts');
  assert.equal(on(autos), 'off');
  assert.equal(on(usages), 'off', "reading the tools' usage is opt-in");
  assert.equal(on(sens), '1');
  assert.equal(el('#progress-switch').getAttribute('aria-checked'), 'true');
  assert.equal(el('#mic-camera-switch').getAttribute('aria-checked'), 'true');
  const full = saved.length + 1;
  fulls[2].listeners.click();
  while (saved.length < full && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).island.fullscreen, 'show');
  assert.equal(on(fulls), 'show');
  const auto = saved.length + 1;
  autos[1].listeners.click();
  while (saved.length < auto && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).island.autohide, 'maximized');
  assert.equal(saved.at(-1).island.fullscreen, 'show');
  const usage = saved.length + 1;
  usages[1].listeners.click();
  while (saved.length < usage && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).notices.ai_usage, 'steps');
  assert.equal(on(usages), 'steps');
  assert.equal(el('#ai-step-group').classList.contains('off'), false, 'the step opens with steps');
  assert.equal(on(steps), '10');
  assert.equal(steps[3].textContent, '25%');
  const step = saved.length + 1;
  steps[3].listeners.click();
  while (saved.length < step && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).notices.ai_usage_step, 25);
  const lowCards = saved.length + 1;
  usages[2].listeners.click();
  while (saved.length < lowCards && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
  assert.equal(el('#ai-step-group').classList.contains('off'), true, 'no step when cards come only when low');
  assert.equal(steps[0].disabled, true);
  usages[1].listeners.click();
  while (saved.length < lowCards + 1 && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
  const sense = saved.length + 1;
  sens[2].listeners.click();
  while (saved.length < sense && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).media.sensitivity, 1.6, 'sensitivity is saved as a number');
  assert.equal(on(sens), '1.6');
  const prog = saved.length + 1;
  el('#progress-switch').listeners.click();
  while (saved.length < prog && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).media.progress, false);
  assert.equal(el('#progress-switch').getAttribute('aria-checked'), 'false');
  const cap = saved.length + 1;
  el('#mic-camera-switch').listeners.click();
  while (saved.length < cap && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).notices.mic_camera, false);
  assert.equal(saved.at(-1).notices.bluetooth, false);
  assert.equal(el('#claude-code-switch').getAttribute('aria-checked'), 'false', "Claude Code's hooks are opt-in");
  assert.equal(el('#glow-group').classList.contains('off'), true, 'no top edge light without Claude Code cards');
  const hooks = saved.length + 1;
  el('#claude-code-switch').listeners.click();
  while (saved.length < hooks && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).notices.claude_code, true);
  assert.equal(el('#claude-code-switch').getAttribute('aria-checked'), 'true');
  assert.equal(el('#glow-group').classList.contains('off'), false, 'the light comes with Claude Code cards');
  assert.deepEqual(
    glowEvents.map(b => b.classList.contains('on')),
    [true, true],
    'both cards light the edge by default',
  );
  const light = async (button, count) => {
    const want = saved.length + 1;
    button.listeners.click();
    while (saved.length < want && Date.now() < until + 3995) await new Promise(r => setTimeout(r, 2));
    assert.equal(saved.length, want, count);
  };
  await light(glowEvents[0], 'turning a card off saves');
  assert.deepEqual(saved.at(-1).notices.glow, ['claude_asks']);
  await light(glowEvents[1], 'turning the last card off saves');
  assert.deepEqual(saved.at(-1).notices.glow, []);
  assert.equal(el('#glow-more').classList.contains('off'), true, 'no look or screens with nothing lit');
  await light(glowEvents[0], 'turning a card on saves');
  assert.deepEqual(saved.at(-1).notices.glow, ['claude_done']);
  assert.equal(el('#glow-more').classList.contains('off'), false);
  assert.equal(on(glowStyles), 'line');
  await light(glowStyles[2], 'picking a look saves');
  assert.equal(saved.at(-1).notices.glow_style, 'centered');
  await light(glowScreens[1], 'picking screens saves');
  assert.equal(saved.at(-1).notices.glow_screens, 'all');
  assert.equal(on(glowScreens), 'all');
  assert.equal(el('#updates-store').hidden, true);
  assert.equal(el('#updates-github').hidden, false);
  assert.equal(on(channels), 'stable', 'updates come from Stable unless picked');
  assert.ok(!channels[1].disabled);
  checkResult = async () => {
    events['update-progress']({ stage: 'downloading', version: '2026-12-10', percent: 45 });
    assert.equal(el('#update-status').textContent, 'Downloading 2026-12-10… 45%');
    assert.equal(el('#check-updates').disabled, true);
    events['update-progress']({ stage: 'verifying', version: '2026-12-10', percent: null });
    assert.equal(el('#update-status').textContent, 'Verifying 2026-12-10…');
    return { status: 'ready', version: '2026-12-10', switching: true };
  };
  await light(channels[1], 'picking Nightly saves');
  assert.equal(saved.at(-1).notices.update_channel, 'nightly');
  while (checkCalls.length === 0 || el('#apply-update').hidden) await new Promise(r => setTimeout(r, 2));
  assert.equal(checkCalls.at(-1), 'nightly', 'switching to the other channel checks and stages automatically');
  assert.equal(el('#update-status').textContent, '2026-12-10 is ready to install.');
  assert.equal(el('#update-status').hidden, false);
  assert.equal(el('#apply-update').hidden, false);
  assert.equal(el('#apply-update').textContent, 'Restart to switch');
  assert.equal(el('#check-updates').hidden, true);
  assert.equal(el('#open-update').hidden, true);
  applyResult = null;
  await el('#apply-update').listeners.click();
  assert.equal(applyCalls, 1);
  assert.equal(el('#apply-update').hidden, false);
  assert.equal(el('#apply-update').disabled, true, 'stays in installing state while the app exits');
  assert.equal(el('#check-updates').hidden, true);
  await light(el('#updates-switch'), 'turning updates off saves');
  assert.equal(saved.at(-1).notices.updates, false);
  assert.ok(!channels[0].disabled, 'manual checks still use the channel when daily cards are off');
  assert.ok(!channels[1].disabled);
  const callsBeforeBack = checkCalls.length;
  await light(channels[0], 'picking Stable resets update check status');
  assert.equal(checkCalls.length, callsBeforeBack, 'returning to the running channel stays idle');
  assert.equal(el('#open-update').hidden, true);
  assert.equal(el('#apply-update').hidden, true);
  assert.equal(el('#check-updates').hidden, false);
  assert.equal(el('#update-status').textContent, '');
  assert.equal(el('#update-status').hidden, true);
  checkResult = { status: 'up_to_date' };
  await el('#check-updates').listeners.click();
  assert.equal(checkCalls.at(-1), 'stable');
  assert.equal(el('#update-status').textContent, 'Notchee is up to date.');
  assert.equal(el('#update-status').hidden, false);
  assert.equal(el('#open-update').hidden, true);
  assert.equal(el('#check-updates').hidden, false);
  assert.equal(el('#check-updates').disabled, false);
  assert.equal(el('#update-status').classList.contains('error'), false);
  checkResult = { status: 'available', version: '0.2.0' };
  await el('#check-updates').listeners.click();
  assert.equal(el('#update-status').textContent, '0.2.0 is available.');
  assert.equal(el('#open-update').hidden, false);
  assert.equal(el('#apply-update').hidden, true);
  assert.equal(el('#check-updates').hidden, false);
  await el('#open-update').listeners.click();
  assert.equal(openCalls, 1);
  checkResult = { status: 'ready', version: '0.2.0', switching: false };
  await el('#check-updates').listeners.click();
  assert.equal(el('#update-status').textContent, '0.2.0 is ready to install.');
  assert.equal(el('#apply-update').textContent, 'Restart to update');
  assert.equal(el('#check-updates').hidden, true);
  applyResult = () => Promise.reject(new Error('blocked'));
  await el('#apply-update').listeners.click();
  assert.equal(applyCalls, 2);
  assert.equal(el('#update-status').textContent, 'Failed to download 0.2.0.');
  assert.equal(el('#update-status').classList.contains('error'), true);
  assert.equal(el('#open-update').hidden, false);
  assert.equal(el('#apply-update').hidden, true);
  assert.equal(el('#check-updates').hidden, false);
  checkResult = { status: 'download_failed', version: '0.2.0' };
  await el('#check-updates').listeners.click();
  assert.equal(el('#update-status').textContent, 'Failed to download 0.2.0.');
  assert.equal(el('#update-status').classList.contains('error'), true);
  assert.equal(el('#open-update').hidden, false);
  assert.equal(el('#check-updates').hidden, false);
  checkResult = { status: 'local_build' };
  await el('#check-updates').listeners.click();
  assert.equal(el('#update-status').textContent, 'Unavailable for local builds.');
  assert.equal(el('#open-update').hidden, true);
  checkResult = () => Promise.reject(new Error('offline'));
  await el('#check-updates').listeners.click();
  assert.equal(el('#update-status').textContent, 'Update check failed.');
  assert.equal(el('#update-status').classList.contains('error'), true);
  assert.equal(el('#open-update').hidden, true);
  const follow = saved.length + 1;
  el('#follow-switch').listeners.click();
  while (saved.length < follow && Date.now() < until + 4000) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).island.follow_mouse, true);
  assert.equal(el('#monitors').classList.contains('follow'), true);
  const pickScreen = async dataset => {
    const next = saved.length + 1;
    el('#monitors').listeners.click({ target: { closest: () => ({ dataset }) } });
    while (saved.length < next && Date.now() < until + 5000) await new Promise(r => setTimeout(r, 2));
    const { monitor, monitor_id } = saved.at(-1).island;
    return [monitor, monitor_id];
  };
  const laptop = { number: 1, id: 'AUO0291#1', primary: true, chosen: true, width: 1920, height: 1080 };
  const dell = { number: 3, id: 'DELD116#1', primary: false, chosen: false, width: 1920, height: 1080 };
  screens = [laptop, dell];
  assert.deepEqual(await pickScreen({ n: '2', id: 'DELD116#1' }), [3, 'DELD116#1'], 'renumbered since it was drawn');
  screens = [laptop, { ...dell, number: 2, id: 'VSCD039#1' }];
  const unsaved = saved.length;
  await el('#monitors').listeners.click({ target: { closest: () => ({ dataset: { n: '2', id: 'GONE#1' } }) } });
  await new Promise(r => setTimeout(r, 30));
  assert.equal(saved.length, unsaved, 'a screen that is gone is not saved');
  assert.match(el('#monitors').innerHTML, /data-id="VSCD039#1"/, 'the list is drawn again');
  assert.deepEqual(await pickScreen({ n: '1', id: 'AUO0291#1' }), [0, ''], 'the main screen has no id');
  const lockHk = saved.length + 1;
  nextHotkey = 'Win+Shift+L';
  el('#lock-hotkey').listeners.click({ stopPropagation() {} });
  while (saved.length < lockHk && Date.now() < until + 5000) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).island.lock_hotkey, 'Win+Shift+L');
  assert.equal(saved.at(-1).island.hotkey, 'Win+Shift+D');
  const before = saved.length;
  nextHotkey = 'Win+Shift+D';
  el('#lock-hotkey').listeners.click({ stopPropagation() {} });
  await new Promise(r => setTimeout(r, 30));
  assert.equal(saved.length, before);
  assert.equal(el('#lock-hk-sub').classList.contains('error'), true);
  assert.match(el('#lock-hk-sub').textContent, /island's other shortcut/);
  const changed = structuredClone(initial);
  changed.appearance.theme = 'light';
  changed.appearance.size = 'large';
  changed.volume.hud = false;
  changed.volume.hide_windows = true;
  changed.brightness.hud = true;
  changed.media = { bars: true, progress: false, sensitivity: 1.2 };
  changed.pill = { left: ['codex'], center: [], right: ['bars', 'future'], space: 40, percent: false };
  changed.island.fullscreen = 'hide';
  changed.notices = { charging: false, low_battery: true, bluetooth: true, lock_keys: false };
  changed.pages = { order: ['timer', 'media', 'future'], hidden: ['clipboard'] };
  events['settings-changed'](changed);
  assert.match(el('#page-list').innerHTML, /^<div[^>]*data-i="0">.*Timer.*data-i="1">.*Media.*data-i="2">.*Shelf/s);
  assert.match(el('#page-list').innerHTML, /aria-checked="false" aria-label="Clipboard"/);
  assert.match(el('#page-list').innerHTML, /aria-checked="false" aria-label="Usage"/, 'a file without it keeps it off');
  const shown = saved.length + 1;
  el('#page-list').listeners.click({
    target: { closest: s => (s === '.switch' ? { dataset: { id: 'usage' }, disabled: false } : null) },
  });
  while (saved.length < shown && Date.now() < until + 5000) await new Promise(r => setTimeout(r, 2));
  assert.match(el('#page-list').innerHTML, /aria-checked="true" aria-label="Usage"/, 'it switches on from the end');
  assert.deepEqual(saved.at(-1).pages, {
    order: ['timer', 'media', 'future', 'system', 'usage'],
    hidden: ['clipboard', 'system'],
  });
  assert.equal(el('#charging-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#lock-keys-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#bluetooth-switch').getAttribute('aria-checked'), 'true');
  assert.equal(el('#bars-switch').getAttribute('aria-checked'), 'true');
  assert.match(el('#pill-left').innerHTML, /data-id="codex"/);
  assert.equal(el('#pill-center').innerHTML, '');
  assert.doesNotMatch(el('#pill-right').innerHTML, /future/, 'an unknown part keeps its place but shows no chip');
  assert.match(el('#pill-pool').innerHTML, /cover.*mic.*timer.*claude/s);
  assert.equal(el('#percent-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#brightness-slider-switch').getAttribute('aria-checked'), 'true');
  assert.equal(on(sizes), 'large');
  assert.equal(on(shapes), 'notch');
  assert.equal(on(fulls), 'hide');
  assert.equal(on(autos), 'off');
  assert.equal(on(sens), '1', 'an unlisted value shows the nearest');
  assert.equal(el('#progress-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#mic-camera-switch').getAttribute('aria-checked'), 'true');
  assert.equal(el('#claude-code-switch').getAttribute('aria-checked'), 'false', 'a file without it keeps it off');
  assert.equal(document.documentElement.dataset.theme, 'light');
  assert.equal(el('#hud-switch').getAttribute('aria-checked'), 'false');
  assert.equal(el('#brightness-switch').getAttribute('aria-checked'), 'true');
  assert.equal(el('#windows-osd-switch').getAttribute('aria-checked'), 'true');
  assert.equal(document.documentElement.lang, 'en');
  assert.equal(el('#language').value, 'system');
  const turkish = structuredClone(changed);
  turkish.appearance.language = 'tr';
  await events['settings-changed'](turkish);
  assert.equal(document.documentElement.lang, 'tr');
  assert.equal(el('#language').value, 'tr');
  assert.match(el('#page-list').innerHTML, /Zamanlayıcı.*Medya.*Raf/s);
  const picked = saved.length + 1;
  el('#language').value = 'en';
  await el('#language').listeners.change();
  while (saved.length < picked && Date.now() < until + 6000) await new Promise(r => setTimeout(r, 2));
  assert.equal(saved.at(-1).appearance.language, 'en');
  assert.equal(document.documentElement.lang, 'en');
  assert.match(el('#page-list').innerHTML, /Timer.*Media.*Shelf/s);
  const pkgEls = new Map();
  const pkgEl = id => (pkgEls.has(id) ? pkgEls.get(id) : pkgEls.set(id, new Element()).get(id));
  const pkgPages = [];
  vm.runInNewContext(fs.readFileSync(path.join(ui, 'pages/about.js'), 'utf8'), {
    window: { pages: pkgPages },
    backend: { version: async () => '0.1.1', on() {} },
  });
  const pkgAbout = pkgPages[0]({
    $: pkgEl,
    call: async cmd => (cmd === 'packaged' ? true : null),
    t: (k, a = {}) => (k === 'about.version' ? `Version ${a.version}` : k),
    save() {},
    status() {},
    segs: () => () => {},
    settings: {},
  });
  await pkgAbout.load();
  pkgAbout.render();
  assert.equal(pkgEl('#updates-store').hidden, false);
  assert.equal(pkgEl('#updates-github').hidden, true);
  const stagedEls = new Map();
  const stagedEl = id => (stagedEls.has(id) ? stagedEls.get(id) : stagedEls.set(id, new Element()).get(id));
  const stagedPages = [];
  vm.runInNewContext(fs.readFileSync(path.join(ui, 'pages/about.js'), 'utf8'), {
    window: { pages: stagedPages },
    backend: { version: async () => '0.1.1', on() {} },
  });
  const stagedAbout = stagedPages[0]({
    $: stagedEl,
    call: async cmd =>
      cmd === 'packaged'
        ? false
        : cmd === 'build_channel'
          ? 'stable'
          : cmd === 'ready_update'
            ? { channel: 'stable', version: '0.2.0', switching: false }
            : null,
    t: (k, a = {}) =>
      k === 'about.updates.restart'
        ? 'Restart to update'
        : k === 'about.updates.ready'
          ? `${a.version} is ready to install.`
          : k,
    save() {},
    status() {},
    segs: () => () => {},
    settings: { notices: { update_channel: 'stable' } },
  });
  await stagedAbout.load();
  stagedAbout.render();
  assert.equal(stagedEl('#apply-update').hidden, false);
  assert.equal(stagedEl('#apply-update').textContent, 'Restart to update');
  assert.equal(stagedEl('#check-updates').hidden, true);
  assert.equal(stagedEl('#update-status').textContent, '0.2.0 is ready to install.');
  const nightlyEls = new Map();
  const nightlyEl = id => (nightlyEls.has(id) ? nightlyEls.get(id) : nightlyEls.set(id, new Element()).get(id));
  const nightlyPages = [];
  vm.runInNewContext(fs.readFileSync(path.join(ui, 'pages/about.js'), 'utf8'), {
    window: { pages: nightlyPages },
    backend: { version: async () => '0.1.2', on() {} },
  });
  const nightlyAbout = nightlyPages[0]({
    $: nightlyEl,
    call: async cmd =>
      cmd === 'packaged'
        ? false
        : cmd === 'build_channel'
          ? 'nightly'
          : cmd === 'ready_update'
            ? { channel: 'stable', version: '0.1.1', switching: true }
            : null,
    t: (k, a = {}) =>
      k === 'about.version_nightly'
        ? `Version ${a.version} (Nightly)`
        : k === 'about.updates.switch'
          ? 'Restart to switch'
          : k === 'about.updates.ready'
            ? `${a.version} is ready to install.`
            : k,
    save() {},
    status() {},
    segs: () => () => {},
    settings: { notices: { update_channel: 'stable' } },
  });
  await nightlyAbout.load();
  nightlyAbout.render();
  assert.equal(nightlyEl('#about-sub').textContent, 'Version 0.1.2 (Nightly)');
  assert.equal(nightlyEl('#apply-update').hidden, false);
  assert.equal(nightlyEl('#apply-update').textContent, 'Restart to switch');
  assert.equal(nightlyEl('#check-updates').hidden, true);
  assert.equal(nightlyEl('#update-status').textContent, '0.1.1 is ready to install.');
  console.log('UI handlers: live settings updates, language switch and serialized save snapshots passed.');
})().catch(e => {
  console.error(e);
  process.exitCode = 1;
});

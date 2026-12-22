// Personalize: the island's shape and size, its pages and what the Media page and closed island show.
(window.pages ??= []).push(app => {
  const { $, $$, call, esc, t, save } = app;

  const renderSegs = app.segs(
    {
      'shape-seg': ['appearance', 'shape', 'notch'],
      'size-seg': ['appearance', 'size', 'normal'],
      'sensitivity-seg': ['media', 'sensitivity', 1],
    },
    () => {
      app.drawPics();
      renderPill();
    },
  );

  const PAGES = [
    ['shelf', () => t('page.shelf'), () => t('page.shelf.detail')],
    ['clipboard', () => t('page.clipboard'), () => t('page.clipboard.detail')],
    ['media', () => t('page.media'), () => t('page.media.detail')],
    ['timer', () => t('page.timer'), () => t('page.timer.detail')],
    ['system', () => t('page.system'), () => t('page.system.detail')],
    ['usage', () => t('page.usage'), () => t('page.usage.detail')],
  ];
  // hidden until shown, also when the file predates them, as the island reads it (`Pages::new`).
  const HIDDEN = ['system', 'usage'];
  const grip =
    '<svg class="grip" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><circle cx="6" cy="4" r="1.2"/><circle cx="10" cy="4" r="1.2"/><circle cx="6" cy="8" r="1.2"/><circle cx="10" cy="8" r="1.2"/><circle cx="6" cy="12" r="1.2"/><circle cx="10" cy="12" r="1.2"/></svg>';
  function pages() {
    const p = (app.settings.pages ??= { order: PAGES.map(p => p[0]), hidden: [...HIDDEN] });
    // listing it pins it hidden, so switching it on later sticks.
    for (const id of HIDDEN)
      if (!p.order.includes(id)) {
        p.order = [...p.order, id];
        if (!p.hidden.includes(id)) p.hidden = [...p.hidden, id];
      }
    return p;
  }
  function pageOrder() {
    const known = PAGES.map(p => p[0]);
    return [...new Set([...pages().order.filter(id => known.includes(id)), ...known])];
  }
  function renderPages() {
    const hidden = pages().hidden;
    $('#page-list').innerHTML = pageOrder()
      .map((id, i) => {
        const [, nameOf, subOf] = PAGES.find(p => p[0] === id);
        const name = esc(nameOf()),
          sub = esc(subOf());
        const on = id === 'media' || !hidden.includes(id);
        return (
          `<div class="row page-row" draggable="true" data-i="${i}">${grip}<span class="page-ico">${app.pageIcon(id)}</span>` +
          `<div class="row-text"><div class="row-title">${name}</div><div class="row-sub">${sub}</div></div>` +
          `<button class="switch" role="switch" aria-checked="${on}" aria-label="${name}" data-id="${id}"${id === 'media' ? ' disabled' : ''}></button></div>`
        );
      })
      .join('');
  }
  $('#page-list').addEventListener('click', e => {
    const sw = e.target.closest('.switch');
    if (!sw || sw.disabled) return;
    const id = sw.dataset.id,
      hidden = pages().hidden;
    pages().hidden = hidden.includes(id) ? hidden.filter(x => x !== id) : [...hidden, id];
    renderPages();
    save();
  });
  let pageFrom = null;
  $('#page-list').addEventListener('dragstart', e => {
    const r = e.target.closest('.page-row');
    if (!r) return;
    pageFrom = +r.dataset.i;
    r.classList.add('dragging');
    e.dataTransfer.effectAllowed = 'move';
  });
  $('#page-list').addEventListener('dragover', e => {
    if (pageFrom !== null) e.preventDefault();
  });
  $('#page-list').addEventListener('drop', e => {
    e.preventDefault();
    const r = e.target.closest('.page-row');
    if (!r || pageFrom === null) return;
    const to = +r.dataset.i;
    if (to !== pageFrom) {
      const next = pageOrder();
      const [m] = next.splice(pageFrom, 1);
      next.splice(to, 0, m);
      pages().order = next;
      renderPages();
      save();
    }
  });
  $('#page-list').addEventListener('dragend', () => {
    pageFrom = null;
    $$('.page-row').forEach(r => r.classList.remove('dragging'));
  });

  const ITEMS = {
    'bars-switch': ['media', 'bars', true],
    'progress-switch': ['media', 'progress', true],
    'brightness-slider-switch': ['brightness', 'slider', true],
    'mixer-switch': ['volume', 'mixer', true],
  };
  const item = ([section, key, on]) => (app.settings[section] ??= {})[key] ?? on;
  function renderItems() {
    for (const [id, spec] of Object.entries(ITEMS)) $('#' + id).setAttribute('aria-checked', item(spec));
    // sensitivity shapes both the Media page's bars and the closed pill's bars.
    const bars = item(ITEMS['bars-switch']) || ZONES.some(z => zone(z).includes('bars'));
    $('#sensitivity-group').classList.toggle('off', !bars);
    $$('button', $('#sensitivity-group')).forEach(b => {
      b.disabled = !bars;
    });
  }
  for (const [id, spec] of Object.entries(ITEMS)) {
    $('#' + id).addEventListener('click', () => {
      const [section, key] = spec;
      app.settings[section][key] = !item(spec);
      renderItems();
      save();
    });
  }

  // the closed pill: parts dragged between its zones, drawn as the core lays it out (the page copies no geometry).
  const NAMES = {
    cover: () => t('personalize.part.cover'),
    bars: () => t('personalize.part.bars'),
    mic: () => t('personalize.part.mic'),
    timer: () => t('personalize.part.timer'),
    claude: () => t('personalize.part.claude'),
    codex: () => t('personalize.part.codex'),
    antigravity: () => t('personalize.part.antigravity'),
    grok: () => t('personalize.part.grok'),
  };
  const PARTS = Object.keys(NAMES);
  const ZONES = ['left', 'center', 'right'];
  // the tools' colours, the same as `Tool::color` in core/usage.rs; the rings show sample values.
  const RINGS = {
    timer: [null, 70],
    claude: ['#d97757', 62],
    codex: ['#0d7dcc', 85],
    antigravity: ['#8e6cef', 80],
    grok: ['#9aa3ad', 74],
  };
  function pill() {
    app.settings.pill ??= { left: ['cover'], center: ['mic'], right: ['timer', 'bars'], space: 73, percent: false };
    return app.settings.pill;
  }
  const zone = z => (pill()[z] ??= []);
  const zoneOf = id => ZONES.find(z => zone(z).includes(id)) ?? 'pool';
  const shapeOf = () => app.settings.appearance?.shape ?? 'notch';
  let shown = null,
    asked = 0;
  async function planFor(p) {
    return (await call('pill_plan', { pill: p })) ?? { fits: true, parts: null, width: 180, content: 0, cap: 360 };
  }
  function renderChips() {
    const chip = id =>
      `<button class="chip" draggable="true" data-id="${id}"><i class="chip-dot"></i>${esc(NAMES[id]())}</button>`;
    for (const z of [...ZONES, 'pool']) {
      const ids = z === 'pool' ? PARTS.filter(id => zoneOf(id) === 'pool') : zone(z).filter(id => PARTS.includes(id));
      $('#pill-' + z).innerHTML = ids.map(chip).join('');
    }
    $('#percent-switch').setAttribute('aria-checked', !!pill().percent);
    $('#weekly-switch').setAttribute('aria-checked', pill().ai_window === 'weekly');
  }
  // each tool's rings and numbers show what's left or, set to "used", what's spent (`[usage]`).
  const spent = id => app.settings.usage?.[id] === 'used';
  const usageSels = $$('select', $('#usage-show'));
  function renderUsage() {
    for (const sel of usageSels) sel.value = spent(sel.dataset.tool) ? 'used' : 'left';
  }
  for (const sel of usageSels) {
    sel.addEventListener('change', () => {
      (app.settings.usage ??= {})[sel.dataset.tool] = sel.value;
      app.drawPics();
      renderPill();
      save();
    });
  }
  const ring = (color, share) =>
    `<svg viewBox="0 0 16 16" class="pp-ring"${color ? ` style="--ring:${color}"` : ''}><circle cx="8" cy="8" r="6.75"/>` +
    `<circle class="arc" cx="8" cy="8" r="6.75" pathLength="100" stroke-dasharray="${share} 100" transform="rotate(-90 8 8)"/></svg>`;
  function partHtml(p) {
    const box = (inner, cls = '') =>
      `<i class="pp-part ${p.id}${cls}" style="left:${p.left}px;width:${p.width}px">${inner}</i>`;
    if (p.id === 'cover' || p.id === 'mic') return box('');
    if (p.id === 'bars') return box('<u></u><u></u><u></u><u></u><u></u>');
    const [color, left] = RINGS[p.id];
    const share = spent(p.id) ? 100 - left : left;
    if (!pill().percent || p.id === 'timer') return box(ring(color, share));
    const text = `<b>${share}</b>`;
    return zoneOf(p.id) === 'right' ? box(text + ring(color, share), ' text-first') : box(ring(color, share) + text);
  }
  function draw(plan) {
    shown = plan;
    const line = !plan.parts,
      w = line ? 180 : plan.width;
    const preview = $('#pill-preview');
    preview.className = `pp ${shapeOf()}${line ? ' line' : ''}`;
    preview.style.width = w + 'px';
    const dot = line && zoneOf('mic') !== 'pool' ? '<i class="pp-part mic alone"></i>' : '';
    preview.innerHTML =
      '<i class="pp-ear l"></i><i class="pp-ear r"></i><i class="pp-edge l"></i><i class="pp-edge r"></i>' +
      (line ? dot : plan.parts.map(partHtml).join(''));
    $('#pill-stage').setAttribute('aria-valuenow', Math.round(w));
  }
  async function renderPill() {
    renderChips();
    const n = ++asked,
      plan = await planFor(pill());
    if (n === asked) draw(plan);
  }
  const error = text => {
    $('#pill-error').textContent = text;
  };
  // the room left never takes the pill past its widest.
  const fit = plan => {
    if (plan.parts) pill().space = Math.max(0, Math.min(pill().space ?? 0, plan.cap - plan.content));
  };
  // a part that would take the pill past its widest isn't placed.
  async function move(id, to, before) {
    const was = structuredClone(pill());
    for (const z of ZONES) pill()[z] = zone(z).filter(x => x !== id);
    if (to !== 'pool') {
      const a = zone(to),
        i = before ? a.indexOf(before) : -1;
      a.splice(i < 0 ? a.length : i, 0, id);
    }
    const plan = await planFor(pill());
    if (!plan.fits) {
      app.settings.pill = was;
      error(t('personalize.pill.full'));
      renderItems();
      return renderPill();
    }
    error('');
    fit(plan);
    renderItems();
    renderPill();
    save();
  }
  const editor = $('#pill-editor');
  let chipFrom = null;
  editor.addEventListener('click', e => {
    const c = e.target.closest('.chip');
    if (!c) return;
    const id = c.dataset.id;
    move(id, zoneOf(id) === 'pool' ? 'right' : 'pool', null);
  });
  editor.addEventListener('dragstart', e => {
    const c = e.target.closest('.chip');
    if (!c) return;
    chipFrom = c.dataset.id;
    c.classList.add('dragging');
    e.dataTransfer.effectAllowed = 'move';
  });
  editor.addEventListener('dragover', e => {
    const z = e.target.closest('.pill-zone');
    if (chipFrom === null || !z) return;
    e.preventDefault();
    $$('.pill-zone', editor).forEach(x => x.classList.toggle('over', x === z));
  });
  editor.addEventListener('drop', e => {
    e.preventDefault();
    const z = e.target.closest('.pill-zone'),
      over = e.target.closest('.chip');
    if (!z || chipFrom === null) return;
    move(chipFrom, z.dataset.zone, over && over.dataset.id !== chipFrom ? over.dataset.id : null);
  });
  editor.addEventListener('dragend', () => {
    chipFrom = null;
    $$('.pill-zone', editor).forEach(x => x.classList.remove('over'));
    $$('.chip', editor).forEach(c => c.classList.remove('dragging'));
  });
  $('#percent-switch').addEventListener('click', async () => {
    const was = pill().percent;
    pill().percent = !was;
    const plan = await planFor(pill());
    if (!plan.fits) {
      pill().percent = was;
      error(t('personalize.pill.full'));
      return renderPill();
    }
    error('');
    fit(plan);
    renderPill();
    save();
  });

  $('#weekly-switch').addEventListener('click', () => {
    pill().ai_window = pill().ai_window === 'weekly' ? 'five_hour' : 'weekly';
    renderChips();
    save();
  });

  // the pill is sized by pulling an edge of the preview: the room beside the parts, up to the widest pill.
  const stage = $('#pill-stage'),
    tip = $('#pill-tip');
  let pull = null;
  const fromMid = e => {
    const r = stage.getBoundingClientRect();
    return Math.abs(e.clientX - r.left - r.width / 2);
  };
  const resizable = () => !!shown?.parts;
  function resize(width) {
    const room = Math.round(Math.max(0, Math.min(width - shown.content, shown.cap - shown.content)));
    if (room === pill().space) return;
    pill().space = room;
    renderPill();
  }
  const say = () => {
    tip.textContent = pull ? `${Math.round(shown.width)} DIP` : '';
  };
  stage.addEventListener('pointermove', e => {
    if (pull) {
      resize(2 * fromMid(e));
      return say();
    }
    stage.classList.toggle('near', resizable() && Math.abs(fromMid(e) - shown.width / 2) <= 6);
  });
  stage.addEventListener('pointerdown', e => {
    if (!stage.classList.contains('near')) return;
    pull = { from: pill().space };
    stage.setPointerCapture?.(e.pointerId);
    stage.classList.add('pulling');
    say();
  });
  const release = () => {
    if (!pull) return;
    const changed = pull.from !== pill().space;
    pull = null;
    stage.classList.remove('pulling');
    say();
    if (changed) save();
  };
  stage.addEventListener('pointerup', release);
  stage.addEventListener('pointercancel', release);
  stage.addEventListener('pointerleave', () => {
    if (!pull) stage.classList.remove('near');
  });
  stage.addEventListener('keydown', e => {
    const step = { ArrowLeft: -2, ArrowDown: -2, ArrowRight: 2, ArrowUp: 2 }[e.key];
    if (!step || !resizable()) return;
    e.preventDefault();
    const before = pill().space;
    resize(shown.width + step);
    if (pill().space !== before) save();
  });

  return {
    render() {
      renderSegs();
      renderPages();
      renderItems();
      renderPill();
      renderUsage();
    },
  };
});

// shared helpers, the settings being edited, language, theme and navigation; each page's controls live in
// `pages/<page>.js`, which load before this file and register a setup function in `window.pages`.
(() => {
  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const { call } = backend;
  const esc = s => s.replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
  const mark = label => call('mark', { label, t: Date.now() }).catch(() => {});
  // requestAnimationFrame may not run while the window is hidden, so a timer is used before showing.
  const tick = () => new Promise(r => setTimeout(r, 0));

  // the backend merges the catalog over English, so a missing key only happens in a bare browser.
  let locale = { tag: 'en', messages: {}, languages: [] };
  let plural = new Intl.PluralRules('en');
  function t(key, args = {}) {
    let m = locale.messages[key] ?? key;
    if (typeof m === 'object') m = m[plural.select(args.count ?? 0)] ?? m.other;
    return m.replace(/\{(\w+)\}/g, (s, name) => (name in args ? args[name] : s));
  }
  const language = () => settings.appearance.language ?? 'system';
  async function loadLocale() {
    locale = await call('locale', { language: language() });
    plural = new Intl.PluralRules(locale.tag);
    document.documentElement.lang = locale.tag;
    document.title = t('settings.title');
    backend.title?.(t('settings.title'));
    for (const e of $$('[data-i18n]')) e.textContent = t(e.dataset.i18n);
    for (const e of $$('[data-i18n-label]')) e.setAttribute('aria-label', t(e.dataset.i18nLabel));
    for (const e of $$('[data-i18n-placeholder]')) e.placeholder = t(e.dataset.i18nPlaceholder);
    status(t('settings.applied'), '');
  }

  let settings;

  const foot = $('#foot');
  let footT;
  function status(text, cls) {
    foot.textContent = text;
    foot.className = 'side-foot ' + cls;
    clearTimeout(footT);
    if (cls === 'flash') footT = setTimeout(() => status(t('settings.applied'), ''), 1500);
  }
  let saveQueue = Promise.resolve();
  function save() {
    const snapshot = structuredClone(settings);
    saveQueue = saveQueue.then(() => persist(snapshot));
    return saveQueue;
  }
  async function persist(snapshot) {
    try {
      await call('save', { settings: snapshot });
      status(t('settings.saved'), 'flash');
    } catch (e) {
      status(t('settings.save_failed', { error: e.message || e }), 'error');
    }
  }

  $('#min').addEventListener('click', () => backend.window('minimize'));
  $('#close').addEventListener('click', () => backend.window('close'));
  // dragged from script: to Windows an `app-region: drag` area is a title bar, and right-clicking it opens the system menu.
  document.addEventListener('mousedown', e => {
    if (e.button === 0 && e.target.closest('.brand, .titlebar, .tour-intro') && !e.target.closest('button'))
      backend.window('drag');
  });
  // suppress WebView2's browser menu except in text fields and selectable paths.
  document.addEventListener('contextmenu', e => {
    if (!e.target.closest('input, .mono')) e.preventDefault();
  });

  const nav = $('#nav'),
    ind = $('#ind');
  function moveInd() {
    const a = $('.nav-item.active', nav);
    ind.style.transform = `translateY(${a.offsetTop}px)`;
  }
  function go(btn) {
    $$('.nav-item', nav).forEach(b => b.classList.toggle('active', b === btn));
    $$('.page').forEach(p => p.classList.toggle('active', p.dataset.page === btn.dataset.page));
    moveInd();
  }
  $$('.nav-item', nav).forEach(b => b.addEventListener('click', () => go(b)));
  nav.addEventListener('keydown', e => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const items = $$('.nav-item', nav),
      i = items.indexOf(document.activeElement);
    if (i < 0) return;
    const n = items[(i + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length];
    n.focus();
    go(n);
    e.preventDefault();
  });

  document.addEventListener('click', e => {
    const card = e.target.closest('.tcard');
    if (card && !e.target.closest('.switch')) $('.switch', card).click();
  });

  // picture pickers bound to `settings[section][key]`; a number setting picks the nearest button.
  function segs(specs, changed) {
    const value = ([section, key, def]) => settings[section]?.[key] ?? def;
    function pick(el, spec) {
      const bs = $$('button', el),
        v = value(spec);
      if (typeof spec[2] !== 'number') return bs.find(b => b.dataset.v === v);
      return bs.reduce((best, b) => (Math.abs(b.dataset.v - v) < Math.abs(best.dataset.v - v) ? b : best));
    }
    function render() {
      for (const [id, spec] of Object.entries(specs)) {
        const el = $('#' + id),
          on = pick(el, spec);
        $$('button', el).forEach(b => b.classList.toggle('on', b === on));
      }
    }
    for (const [id, spec] of Object.entries(specs)) {
      const [section, key, def] = spec;
      $$('button', $('#' + id)).forEach(b =>
        b.addEventListener('click', () => {
          if (pick($('#' + id), spec) === b) return;
          (settings[section] ??= {})[key] = typeof def === 'number' ? Number(b.dataset.v) : b.dataset.v;
          render();
          changed?.();
          save();
        }),
      );
    }
    return render;
  }
  const mq = matchMedia('(prefers-color-scheme: dark)');
  const themeSeg = $('#theme-seg');
  function applyTheme(animate) {
    const pref = settings.appearance.theme;
    const t =
      pref === 'system'
        ? mq.matches
          ? 'dark'
          : 'light'
        : ['light', 'sand', 'frosted-light'].includes(pref)
          ? 'light'
          : 'dark';
    const root = document.documentElement;
    if (root.dataset.theme !== t) {
      if (animate) {
        root.classList.add('theming');
        setTimeout(() => root.classList.remove('theming'), 350);
      }
      root.dataset.theme = t;
    }
    $$('button', themeSeg).forEach(b => b.classList.toggle('on', b.dataset.v === pref));
  }
  mq.addEventListener('change', () => applyTheme(true));

  // the same icons as the island's header tabs.
  const PAGE_ICONS = {
    shelf: '<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>',
    clipboard: '<rect x="5.5" y="5" width="13" height="15.5" rx="2"/><rect x="9" y="3.5" width="6" height="3" rx="1"/>',
    media: '<path d="M10.5 17V4.5l6 2.5"/><circle cx="8" cy="17" r="2.5"/>',
    timer: '<circle cx="12" cy="13.5" r="6.5"/><path d="M12 13.5V10M10 3.5h4M17 7.5l1.3-1.3"/>',
    system:
      '<rect x="7" y="7" width="10" height="10" rx="1.5"/><path d="M10 4v3M14 4v3M10 17v3M14 17v3M4 10h3M4 14h3M17 10h3M17 14h3"/>',
    usage: '<path d="M4.8 17a8 8 0 1 1 14.4 0"/><path d="M12 14l3.5-3.5"/>',
  };
  const pageIcon = id =>
    `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${PAGE_ICONS[id] ?? ''}</svg>`;

  const drawPics = () => window.drawPics(settings);

  const app = {
    $,
    $$,
    call,
    esc,
    t,
    mark,
    save,
    status,
    segs,
    applyTheme,
    loadLocale,
    language,
    renderAll,
    drawPics,
    go: page => go($(`.nav-item[data-page="${page}"]`)),
    pageIcon,
    get settings() {
      return settings;
    },
    get locale() {
      return locale;
    },
  };
  const pages = (window.pages ?? []).map(setup => setup(app));

  function renderAll() {
    drawPics();
    for (const p of pages) p.render?.();
  }

  backend.on('settings-changed', async s => {
    const was = language();
    settings = s;
    if (language() !== was) await loadLocale();
    applyTheme(true);
    renderAll();
  });

  async function start() {
    [settings] = await Promise.all([call('load'), ...pages.map(p => p.load?.())]);
    await loadLocale();
    applyTheme(false);
    renderAll();
    moveInd();
    await tick();
    await backend.window('show');
    mark('shown');
    for (const p of pages) await p.start?.();
  }
  start().catch(e => {
    status(t('settings.start_failed', { error: e.message || e }), 'error');
    backend.window('show');
  });
})();

// the first-run tour: scenes of the island, then the settings people change first. The island starts it with `--tour`
// when it writes the settings file; About shows it again.
(window.pages ??= []).push(app => {
  const { $, $$, call, t } = app;

  // each scene loops through [phase, ms]; style.css places the cursor and the rest from `data-scene`/`data-phase`.
  const SCENES = {
    hover: [
      ['away', 1000],
      ['near', 650],
      ['open', 2600],
      ['away', 700],
    ],
    pages: [
      ['media', 1500],
      ['timer', 1500],
      ['shelf', 1500],
      ['clipboard', 1500],
    ],
    shelf: [
      ['grab', 1000],
      ['carry', 800],
      ['over', 500],
      ['drop', 2400],
      ['away', 700],
    ],
    lock: [
      ['open', 1300],
      ['press', 450],
      ['locked', 1000],
      ['shake', 1200],
      ['unlock', 450],
    ],
    pin: [
      ['open', 1100],
      ['aim', 800],
      ['pinned', 1200],
      ['left', 1900],
    ],
    hide: [
      ['shown', 1100],
      ['keys', 800],
      ['gone', 1700],
      ['keys', 800],
    ],
  };
  const OPEN = new Set(['open', 'press', 'drop', 'aim', 'pinned', 'left']);
  const STOPS = [
    { page: 'general', from: '#startup-switch', box: '.group' },
    { page: 'general', from: '#fullscreen-seg', box: '.group' },
    { page: 'personalize', from: '#pill-editor' },
    { page: 'theme', from: '#theme-seg .cards.four' },
    { page: 'keys', from: '#hotkey', box: '.row' },
    { page: 'keys', from: '#lock-btn', to: '#lock-hotkey', box: '.row' },
    { page: 'shortcuts', from: '.page[data-page="shortcuts"] .stage' },
    {
      page: 'notices',
      from: '.page[data-page="notices"] .tcards',
      to: '.page[data-page="notices"] .tcard:nth-child(4)',
    },
  ];
  const TABS = ['shelf', 'clipboard', 'media', 'timer'];
  const scenes = Object.keys(SCENES);
  const last = scenes.length + STOPS.length - 1;
  const text = () => [
    [t('tour.hover'), t('tour.hover.detail')],
    [t('tour.pages'), t('tour.pages.detail')],
    [t('tour.shelf'), t('tour.shelf.detail')],
    [t('tour.lock'), t('tour.lock.detail')],
    [t('tour.pin'), t('tour.pin.detail')],
    [t('tour.hide'), t('tour.hide.detail')],
    [t('tour.startup'), t('tour.startup.detail')],
    [t('tour.fullscreen'), t('tour.fullscreen.detail')],
    [t('tour.pill'), t('tour.pill.detail')],
    [t('tour.theme'), t('tour.theme.detail')],
    [t('tour.keys'), t('tour.keys.detail')],
    [t('tour.lock_keys'), t('tour.lock_keys.detail')],
    [t('tour.apps'), t('tour.apps.detail')],
    [t('tour.notices'), t('tour.notices.detail')],
  ];

  const root = document.documentElement;
  const intro = $('#tour-intro'),
    demo = $('#tour-demo'),
    card = $('#tour-card'),
    veil = $('#tour-veil'),
    ring = $('#tour-ring');
  let step = -1,
    pending = false,
    built = false,
    timer,
    leaving;

  // the demo island is the Apps page's preview, so it follows the real layout without a second copy.
  function build() {
    if (built) return;
    built = true;
    const big = $('.island-big').cloneNode(true);
    $$('[id]', big).forEach(e => e.removeAttribute('id'));
    $('.ib-tabs', big).innerHTML = TABS.map(id => `<span data-tab="${id}">${app.pageIcon(id)}</span>`).join('');
    $('#td-body').prepend(big);
  }

  function phase(scene, name) {
    demo.dataset.phase = name;
    demo.toggleAttribute('data-open', scene === 'pages' || OPEN.has(name));
    demo.dataset.tab = scene === 'pages' ? name : scene === 'shelf' ? 'shelf' : 'media';
    $$('.ib-tabs span', demo).forEach(s => s.classList.toggle('on', s.dataset.tab === demo.dataset.tab));
  }
  function play(scene) {
    clearTimeout(timer);
    demo.dataset.scene = scene;
    $('#td-keys').innerHTML = (app.settings.island?.hotkey ?? '')
      .split('+')
      .map(k => `<kbd>${app.esc(k)}</kbd>`)
      .join('');
    let i = 0;
    const next = () => {
      const [name, ms] = SCENES[scene][i++ % SCENES[scene].length];
      phase(scene, name);
      timer = setTimeout(next, ms);
    };
    next();
  }

  function place(stop, jump) {
    const within = e => (stop.box ? e.closest(stop.box) : e),
      target = $(stop.from),
      box = within(target),
      end = stop.to ? within($(stop.to)) : box,
      page = target.closest('.page'),
      view = page.getBoundingClientRect(),
      content = $('.content').getBoundingClientRect(),
      r = box.getBoundingClientRect(),
      b = end.getBoundingClientRect();
    let delta = 0;
    if (b.bottom > view.bottom - 16 || r.top < view.top + 8) {
      const room = page.scrollHeight - page.clientHeight;
      delta = Math.max(-page.scrollTop, Math.min(r.top - view.top - 16, room - page.scrollTop));
      page.scrollTo({ top: page.scrollTop + delta, behavior: jump ? 'auto' : 'smooth' });
    }
    const pad = 4,
      top = Math.max(r.top - delta - pad, view.top),
      bottom = Math.min(b.bottom - delta + pad, view.bottom - 4);
    ring.style.transform = `translate(${r.left - pad - content.left}px, ${top - content.top}px)`;
    ring.style.width = `${r.width + pad * 2}px`;
    ring.style.height = `${bottom - top}px`;
  }

  function paint(fresh) {
    const box = step < scenes.length ? intro : card,
      [title, detail] = text()[step],
      copy = $('.tour-copy', box);
    $('h2', copy).textContent = title;
    $('p', copy).textContent = detail;
    $('.tour-next', box).textContent = step === last ? t('tour.done') : t('tour.next');
    $('.tour-bar i', box).style.width = `${((step + 1) / (last + 1)) * 100}%`;
    if (!fresh) return;
    copy.animate(
      [
        { opacity: 0, transform: 'translateY(6px)' },
        { opacity: 1, transform: 'none' },
      ],
      { duration: 320, easing: 'ease-out' },
    );
  }

  function show(i) {
    const entering = step < scenes.length && i >= scenes.length;
    step = i;
    clearTimeout(leaving);
    if (i < scenes.length) {
      intro.hidden = false;
      intro.classList.remove('out');
      card.hidden = veil.hidden = true;
      play(scenes[i]);
    } else {
      card.hidden = veil.hidden = false;
      intro.classList.add('out');
      leaving = setTimeout(() => {
        intro.hidden = true;
        clearTimeout(timer);
      }, 320);
      const stop = STOPS[i - scenes.length];
      app.go(stop.page);
      ring.classList.toggle('still', entering);
      place(stop, entering);
      void ring.offsetWidth;
      ring.classList.remove('still');
    }
    paint(true);
  }

  function advance() {
    if (step === last) end();
    else show(step + 1);
  }
  function onKey(e) {
    if (e.target.closest?.('input, .hotkey')) return;
    if (e.key === 'Escape') end();
    else if (e.key === 'ArrowRight' || (e.key === 'Enter' && e.target === document.body)) advance();
    else if (e.key === 'ArrowLeft' && step > 0) show(step - 1);
  }
  function onResize() {
    if (step >= scenes.length) place(STOPS[step - scenes.length], true);
  }

  function begin() {
    if (step >= 0) return;
    build();
    root.classList.add('touring');
    document.addEventListener('keydown', onKey);
    window.addEventListener('resize', onResize);
    show(0);
  }
  function end() {
    step = -1;
    clearTimeout(timer);
    clearTimeout(leaving);
    root.classList.remove('touring');
    intro.hidden = card.hidden = veil.hidden = true;
    document.removeEventListener('keydown', onKey);
    window.removeEventListener('resize', onResize);
    $$('.page').forEach(p => (p.scrollTop = 0));
    app.go('general');
  }

  $$('.tour-next').forEach(b => b.addEventListener('click', advance));
  $$('.tour-skip').forEach(b => b.addEventListener('click', end));
  $('#show-tour').addEventListener('click', begin);

  return {
    async load() {
      pending = await call('tour_requested');
    },
    render() {
      if (pending) {
        pending = false;
        begin();
      } else if (step >= 0) {
        paint(false);
        onResize();
      }
    },
  };
});

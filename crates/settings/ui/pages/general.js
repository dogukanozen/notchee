// General: start with Windows, language, which screen and when the island steps aside.
(window.pages ??= []).push(app => {
  const { $, $$, call, esc, t, save, status } = app;

  const startSw = $('#startup-switch');
  startSw.addEventListener('click', async () => {
    const want = startSw.getAttribute('aria-checked') !== 'true';
    const got = await call('set_startup', { on: want });
    startSw.setAttribute('aria-checked', got);
    got === want ? status(t('settings.saved'), 'flash') : status(t('general.startup.failed'), 'error');
  });

  let asked = 0;
  const followSw = $('#follow-switch');
  async function renderMonitors() {
    const box = $('#monitors');
    followSw.setAttribute('aria-checked', app.settings.island.follow_mouse);
    box.classList.toggle('follow', app.settings.island.follow_mouse);
    const turn = ++asked;
    const displays = await call('displays', { island: app.settings.island });
    if (turn !== asked) return;
    const found = displays.some(d => d.chosen);
    const active = d => (found ? d.chosen : d.primary);
    const widest = Math.max(...displays.map(d => d.width), 1);
    box.innerHTML = displays
      .map(d => {
        const w = Math.round((120 * d.width) / widest);
        const h = Math.round((w * d.height) / d.width);
        return (
          `<button class="monitor${active(d) ? ' active' : ''}" data-n="${d.number}" data-id="${esc(d.id)}" data-primary="${d.primary}" aria-pressed="${active(d)}">` +
          `<span class="screen" style="width:${w}px;height:${h}px"><span class="mini-island"></span></span>` +
          `<span class="m-name">${esc(d.primary ? t('general.monitor.primary') : t('general.monitor.number', { number: d.number }))}</span><span class="m-sub">${d.width} × ${d.height}</span></button>`
        );
      })
      .join('');
    box.parentElement.querySelector('.monitors-note')?.remove();
    if (displays.length && !found)
      box.insertAdjacentHTML('afterend', `<div class="monitors-note">${esc(t('general.monitor.missing'))}</div>`);
  }
  followSw.addEventListener('click', () => {
    app.settings.island.follow_mouse = !app.settings.island.follow_mouse;
    renderMonitors();
    save();
  });
  $('#monitors').addEventListener('click', async e => {
    const m = e.target.closest('.monitor');
    if (!m) return;
    const { n: shown, id: shownId } = m.dataset;
    // screens may have changed since they were drawn, so the click counts only if that one is still there.
    const now = await call('displays', { island: app.settings.island });
    const picked = now.find(d => (shownId ? d.id === shownId : d.number === +shown));
    if (!picked) return renderMonitors();
    const { island } = app.settings;
    const [n, id] = picked.primary ? [0, ''] : [picked.number, picked.id];
    if (n === island.monitor && id === island.monitor_id) return;
    island.monitor = n;
    island.monitor_id = id;
    renderMonitors();
    save();
  });

  const languageSel = $('#language');
  function renderLanguage() {
    const { tag, languages } = app.locale;
    const names = [...languages].sort((a, b) => a[1].localeCompare(b[1], tag));
    languageSel.innerHTML = [['system', t('general.language.system')], ...names]
      .map(
        ([code, name]) =>
          `<option value="${esc(code)}" lang="${code === 'system' ? tag : esc(code)}">${esc(name)}</option>`,
      )
      .join('');
    languageSel.value = languages.some(l => l[0] === app.language()) ? app.language() : 'system';
  }
  languageSel.addEventListener('change', async () => {
    app.settings.appearance.language = languageSel.value;
    save();
    await app.loadLocale();
    app.renderAll();
  });

  const renderVisibility = app.segs({
    'fullscreen-seg': ['island', 'fullscreen', 'alerts'],
    'autohide-seg': ['island', 'autohide', 'off'],
  });

  return {
    async load() {
      startSw.setAttribute('aria-checked', await call('startup_enabled'));
    },
    render() {
      renderLanguage();
      renderVisibility();
      renderMonitors();
    },
  };
});

// Shortcuts: the apps shown on the Media page, picked from the installed apps.
(window.pages ??= []).push(app => {
  const { $, $$, call, esc, t, mark, save } = app;

  let apps = [];
  const icons = new Map();
  const MAX = 3;
  const byId = () => new Map(apps.map(a => [a.id, a]));
  function ico(id, name) {
    const src = icons.get(id);
    if (src) return `<img class="ico" src="${src}" alt="">`;
    const letters = name
      .replace(/[^\p{L}\p{N} ]/gu, '')
      .split(' ')
      .filter(Boolean)
      .slice(0, 2)
      .map(w => w[0])
      .join('');
    return `<span class="ico">${esc(letters.toLocaleUpperCase(app.locale.tag))}</span>`;
  }
  const check =
    '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 8.5l3 3 6-7"/></svg>';
  let justAdded = null;

  function renderShortcuts() {
    const map = byId();
    const sel = app.settings.shortcuts.apps;
    // readable name from the id until names load, e.g. "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App" -> "WindowsTerminal".
    const nameOf = id =>
      map.get(id)?.name ??
      id
        .split(/[\\/]/)
        .pop()
        .replace(/\.exe$/i, '')
        .split('!')[0]
        .split('_')[0]
        .split('.')
        .pop();
    $('#sel-count').textContent = `${sel.length} / ${MAX}`;
    $('#chips').innerHTML = sel.length
      ? sel
          .map(
            (id, i) =>
              `<span class="chip" draggable="true" data-i="${i}"><span class="ord">${i + 1}</span>${ico(id, nameOf(id))}<span>${esc(nameOf(id))}</span>` +
              `<button class="x" data-id="${esc(id)}" aria-label="${esc(t('apps.remove', { name: nameOf(id) }))}"><svg viewBox="0 0 12 12" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M3 3l6 6M9 3l-6 6"/></svg></button></span>`,
          )
          .join('')
      : `<span class="empty">${esc(t('apps.empty'))}</span>`;
    renderTabs();
    $('#ib-apps').innerHTML = sel
      .map(id => ico(id, nameOf(id)).replace('class="ico"', `class="ico${id === justAdded ? ' pop' : ''}"`))
      .join('');
    justAdded = null;
    renderList();
  }

  // the preview's header follows the page order and hidden pages chosen in Personalize.
  function renderTabs() {
    const known = ['shelf', 'clipboard', 'media', 'timer', 'system'];
    const { order = known, hidden = ['system'] } = app.settings.pages ?? {};
    const shown = [...new Set([...order.filter(id => known.includes(id)), ...known])].filter(
      id => id === 'media' || !hidden.includes(id),
    );
    $('#ib-tabs').innerHTML = shown
      .map(id => `<span${id === 'media' ? ' class="on"' : ''}>${app.pageIcon(id)}</span>`)
      .join('');
  }
  $('.nav-item[data-page="shortcuts"]').addEventListener('click', renderTabs);

  function renderList() {
    if (!apps.length) return;
    const tag = app.locale.tag;
    const q = $('#q').value.trim().toLocaleLowerCase(tag);
    const shown = q ? apps.filter(a => a.name.toLocaleLowerCase(tag).includes(q)) : apps;
    const sel = app.settings.shortcuts.apps;
    const full = sel.length >= MAX;
    $('#app-count').textContent = t('apps.count', { count: shown.length });
    $('#list').innerHTML = shown.length
      ? shown
          .map(a => {
            const on = sel.includes(a.id);
            return (
              `<button class="app-row${on ? ' on' : ''}" data-id="${esc(a.id)}" aria-pressed="${on}" ${!on && full ? `disabled title="${esc(t('apps.full'))}"` : ''}>` +
              `${ico(a.id, a.name)}<span class="app-name">${esc(a.name)}</span><span class="app-act">${on ? check + esc(t('apps.added')) : esc(full ? t('apps.no_room') : t('apps.add'))}</span></button>`
            );
          })
          .join('')
      : `<div class="none">${esc(t('apps.no_match'))}</div>`;
  }

  $('#q').addEventListener('input', renderList);
  $('#list').addEventListener('click', e => {
    const r = e.target.closest('.app-row');
    if (!r || r.disabled) return;
    const id = r.dataset.id,
      sel = app.settings.shortcuts.apps;
    if (sel.includes(id)) app.settings.shortcuts.apps = sel.filter(x => x !== id);
    else {
      app.settings.shortcuts.apps = [...sel, id];
      justAdded = id;
    }
    renderShortcuts();
    save();
  });
  $('#chips').addEventListener('click', e => {
    const x = e.target.closest('.x');
    if (!x) return;
    app.settings.shortcuts.apps = app.settings.shortcuts.apps.filter(id => id !== x.dataset.id);
    renderShortcuts();
    save();
  });
  let dragFrom = null;
  $('#chips').addEventListener('dragstart', e => {
    const c = e.target.closest('.chip');
    if (!c) return;
    dragFrom = +c.dataset.i;
    c.classList.add('dragging');
    e.dataTransfer.effectAllowed = 'move';
  });
  $('#chips').addEventListener('dragover', e => {
    if (dragFrom !== null) e.preventDefault();
  });
  $('#chips').addEventListener('drop', e => {
    e.preventDefault();
    const c = e.target.closest('.chip');
    if (!c || dragFrom === null) return;
    const to = +c.dataset.i;
    if (to !== dragFrom) {
      const next = [...app.settings.shortcuts.apps];
      const [m] = next.splice(dragFrom, 1);
      next.splice(to, 0, m);
      app.settings.shortcuts.apps = next;
      renderShortcuts();
      save();
    }
  });
  $('#chips').addEventListener('dragend', () => {
    dragFrom = null;
    $$('.chip').forEach(c => c.classList.remove('dragging'));
  });

  async function loadIcons(ids) {
    for (const { id, png } of await call('icons', { ids, px: 48 })) if (png) icons.set(id, png);
  }

  return {
    render: renderShortcuts,
    // names and icons are slow to collect, so they load after the window shows.
    async start() {
      apps = await call('apps');
      renderShortcuts();
      mark('names');

      const sel = app.settings.shortcuts.apps;
      await loadIcons(sel);
      renderShortcuts();
      const rest = apps.map(a => a.id).filter(id => !sel.includes(id));
      for (let i = 0; i < rest.length; i += 60) {
        await loadIcons(rest.slice(i, i + 60));
        renderList();
      }
      mark('icons');
    },
  };
});

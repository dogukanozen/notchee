// outside Tauri it runs on mock data so the layout can be viewed in a plain browser; serve the repo
// root so the mock can read `locales/`.
(() => {
  const tauri = window.__TAURI__;
  if (tauri) {
    const win = () => tauri.window.getCurrentWindow();
    window.backend = {
      call: (cmd, args) => tauri.core.invoke(cmd, args),
      on: (event, fn) => tauri.event.listen(event, e => fn(e.payload)),
      version: () => tauri.app.getVersion(),
      title: text => win().setTitle(text),
      window: async action => {
        if (action === 'show') {
          await win().show();
          await win().setFocus();
        } else if (action === 'drag') await win().startDragging();
        else if (action === 'minimize') await win().minimize();
        else if (action === 'close') await win().close();
      },
    };
    return;
  }

  let settings = {
    island: {
      hotkey: 'Win+Shift+D',
      monitor: 0,
      monitor_id: '',
      follow_mouse: false,
      lock: 'right',
      lock_hotkey: '',
      fullscreen: 'alerts',
      autohide: 'off',
    },
    volume: { hud: true, hide_windows: true },
    brightness: { hud: true, slider: true },
    media: { bars: true, progress: true, sensitivity: 1.0 },
    pill: { left: ['cover'], center: ['mic'], right: ['timer', 'bars'], space: 73, percent: false },
    notices: { charging: true, low_battery: true, bluetooth: true, lock_keys: true, mic_camera: true },
    pages: { order: ['shelf', 'clipboard', 'media', 'timer', 'system', 'usage'], hidden: ['system', 'usage'] },
    shortcuts: { apps: ['Microsoft.WindowsTerminal_8wekyb3d8bbwe!App', 'Chrome'] },
    appearance: { language: 'system', theme: 'system' },
  };
  let startup = true;
  const names = [
    'Terminal',
    'Google Chrome',
    'Firefox',
    'Visual Studio Code',
    'Spotify',
    'Discord',
    'Slack',
    'Outlook',
    'File Explorer',
    'Notepad',
    'Calculator',
    'Obsidian',
    'Figma',
    'Steam',
    'Paint',
    'Claude',
  ];
  const apps = names
    .map((name, i) => ({
      id: i === 0 ? 'Microsoft.WindowsTerminal_8wekyb3d8bbwe!App' : i === 1 ? 'Chrome' : name,
      name,
    }))
    .sort((a, b) => a.name.localeCompare(b.name));
  const wait = ms => new Promise(r => setTimeout(r, ms));
  // a language is a folder of area files; the server's directory listing names them.
  const catalog = async tag => {
    const dir = `../../../locales/${tag}/`;
    const listing = await fetch(dir)
      .then(r => (r.ok ? r.text() : ''))
      .catch(() => '');
    const files = [...new Set([...listing.matchAll(/href="([^"]+\.json)"/g)].map(m => m[1]))];
    if (!files.length) return null;
    const parts = await Promise.all(
      files.map(f =>
        fetch(dir + f)
          .then(r => (r.ok ? r.json() : {}))
          .catch(() => ({})),
      ),
    );
    return Object.assign({}, ...parts);
  };
  const fake = {
    locale: async a => {
      const tag = a.language === 'system' ? navigator.language.split('-')[0] : a.language;
      const own = tag === 'en' ? null : await catalog(tag);
      return {
        tag: own ? tag : 'en',
        messages: { ...(await catalog('en')), ...own },
        languages: [
          ['en', 'English'],
          ['tr', 'Türkçe'],
        ],
      };
    },
    load: () => structuredClone(settings),
    save: a => {
      settings = structuredClone(a.settings);
    },
    apps: async () => {
      await wait(300);
      return apps;
    },
    icons: a => a.ids.map(id => ({ id, png: null })),
    record_hotkey: async () => {
      await wait(1500);
      return 'Ctrl+Alt+K';
    },
    hotkey_taken: a => a.hotkey === 'Win+E',
    startup_enabled: () => startup,
    packaged: () => location.search.includes('packaged'),
    build_channel: () => (location.search.includes('nightly') ? 'nightly' : 'stable'),
    ready_update: () => null,
    check_updates: async () => {
      await wait(400);
      return { status: 'up_to_date' };
    },
    apply_update: async () => null,
    open_update: () => {},
    tour_requested: () => location.search.includes('tour'),
    set_startup: a => (startup = a.on),
    // a rough stand-in for the core's layout, only so the page can be looked at in a plain browser.
    pill_plan: ({ pill }) => {
      const size = id =>
        id === 'bars' ? 23 : id === 'mic' ? 6 : pill.percent && /claude|codex|antigravity|grok/.test(id) ? 38 : 16;
      const zones = ['left', 'center', 'right'].map(z => pill[z] ?? []).filter(z => z.length);
      const span = z => z.reduce((t, id) => t + size(id), 0) + (z.length - 1) * 6;
      const content = 16 + zones.reduce((t, z) => t + span(z), 0) + Math.max(0, zones.length - 1) * 10;
      const width = Math.min(360, content + pill.space);
      const parts = [];
      for (const [i, z] of zones.entries()) {
        let x = i === 0 ? 8 : i === zones.length - 1 ? width - 8 - span(z) : (width - span(z)) / 2;
        for (const id of z) (parts.push({ id, left: x, width: size(id) }), (x += size(id) + 6));
      }
      return { width, content, cap: 360, fits: content <= 360, parts: parts.length ? parts : null };
    },
    displays: ({ island }) => [
      { number: 1, id: 'AUO0291#1', primary: true, chosen: !island.monitor_id, width: 2560, height: 1440 },
      {
        number: 2,
        id: 'DELD116#1',
        primary: false,
        chosen: island.monitor_id === 'DELD116#1',
        width: 1920,
        height: 1080,
      },
    ],
  };
  window.backend = {
    call: async (cmd, args) => (fake[cmd] ? fake[cmd](args) : null),
    on: () => {},
    version: async () => '0.1.0',
    window: () => {},
  };
})();

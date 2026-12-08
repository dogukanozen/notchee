// small drawings of what each option does on screen, redrawn as the settings change; `.hl` parts follow the switch
// next to them and the island's shape and size come from the root's `data-shape`/`data-size` (style.css).
(() => {
  const icon = d => `<svg viewBox="0 0 24 24" aria-hidden="true">${d}</svg>`;
  const SPEAKER = icon(
    '<path d="M5 9.5h3l4-3.5v12l-4-3.5H5z"/><path d="M15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11"/>',
  );
  const SUN = icon(
    '<circle cx="12" cy="12" r="4"/><path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4"/>',
  );
  const BOLT = icon('<path d="M13 3L5 13.5h6L10 21l8-10.5h-6z"/>');
  const HEADPHONES = icon(
    '<path d="M4 15v-3a8 8 0 0 1 16 0v3"/><rect x="3.5" y="14" width="4" height="6" rx="1.5"/><rect x="16.5" y="14" width="4" height="6" rx="1.5"/>',
  );
  // the tick of a Claude Code card, the same strokes as `mark_in` in island/scene/paint/hud.rs.
  const TICK = icon('<path d="M4.8 13l5.3 5L19.7 7.2"/>');
  const MARK = icon('<path d="M12 4.5v9.5M12 19v.5"/>');
  const DOWNLOAD = icon('<path d="M12 4v11M7 10.5l5 5 5-5M5 19.5h14"/>');
  const BARS = '<i class="bars"><u></u><u></u><u></u><u></u></i>';
  const hud = (glyph, cls = '') => `<i class="hud-pic ${cls}">${glyph}<b></b></i>`;
  const open = part =>
    `<i class="open${part ? ' focus' : ''}"><i class="art"></i><i class="title"></i><i class="artist"></i>` +
    `<i class="bars${part === 'bars' ? ' hl' : ''}"><u></u><u></u><u></u><u></u></i>` +
    `<i class="progress${part === 'progress' ? ' hl' : ''}"></i><i class="play"></i><i class="volume"></i>` +
    `<i class="brightness${part === 'brightness' ? ' hl' : ''}"></i><i class="mixer${part === 'mixer' ? ' hl' : ''}"></i><i class="app"></i></i>`;
  const card = (left, right) =>
    `<i class="notch"></i><i class="card-pic hl"><span>${left}</span><span>${right}</span></i>`;
  // the tools' colours, the same as `Tool::color` in core/usage.rs.
  const usageRing = (color, left) =>
    `<svg viewBox="0 0 24 24" fill="none" stroke-width="3.5"><circle cx="12" cy="12" r="8.5" stroke="rgba(255,255,255,.18)"/>` +
    `<circle cx="12" cy="12" r="8.5" stroke="${color}" pathLength="100" stroke-dasharray="${left} 100" transform="rotate(-90 12 12)"/></svg>`;
  // a tool's card with `left` percent left, read as left or spent like the island (`[usage]`).
  const usageCard = (color, name, left, s) => {
    const shown = s.usage?.[name.toLowerCase()] === 'used' ? 100 - left : left;
    return card(`${usageRing(color, shown)}${name}`, `%${shown}`);
  };
  // a Claude Code card under the top edge light, in the colour `Call::of` gives it (core/glow.rs).
  const claudeCard = mark =>
    `<i class="card-pic glow-card"><span><em style="color:#d97757">${mark}</em>Notchee</span></i>`;
  // two screens side by side, the island and its light on the left one.
  const screens = all =>
    `<i class="screen left"><i class="glow line still"></i><i class="notch mini"></i></i>` +
    `<i class="screen right">${all ? '<i class="glow line still"></i>' : ''}</i>`;
  const battery = (pct, color) => `<i class="battery"><b style="width:${pct}%;background:${color}"></b></i>`;
  // body, text, accent; the same values as `Palette::resolve` in core/theme.rs.
  const tinted = (body, ink, accent = ink) =>
    `<i class="themed" style="--ib:${body};--ii:${ink};--ia:${accent}">${open()}</i>`;
  // a tint over a blurred, busy backdrop; the same values as the glass themes in core/theme.rs.
  const glass = (tint, ink, edge, accent = ink) =>
    `<i class="themed glassy" style="--ib:${tint};--ii:${ink};--ia:${accent};--ie:${edge}">${open()}</i>`;

  const pics = s => ({
    'full-hide': '<i class="video"></i>',
    'full-alerts': `<i class="video"></i>${hud(SPEAKER)}`,
    'full-show': '<i class="video"></i><i class="notch"></i>',
    'autohide-off': '<i class="window"></i><i class="notch"></i>',
    'autohide-maximized': '<i class="window max"></i><i class="notch ghost dark"></i>',
    'autohide-always': '<i class="notch ghost"></i><i class="cursor"></i>',
    'theme-system': '<i class="window"></i><i class="half"><i class="window dark"></i></i><i class="notch"></i>',
    'theme-light': '<i class="window"></i><i class="notch"></i>',
    'theme-dark': '<i class="window dark"></i><i class="notch"></i>',
    'theme-graphite': tinted('#1c1c1f', '#f4f4f5'),
    'theme-night': tinted('#101b30', '#e7eefb'),
    'theme-forest': tinted('#0f1e18', '#e5f2ea'),
    'theme-sand': tinted('#ece6db', '#2a251f'),
    'theme-teal': tinted('#000', '#fff', '#2dd4bf'),
    'theme-orange': tinted('#000', '#fff', '#ff9f0a'),
    'theme-purple': tinted('#000', '#fff', '#a78bfa'),
    'theme-frosted-dark': glass('rgba(28,28,30,.55)', '#fff', 'rgba(255,255,255,.22)'),
    'theme-frosted-light': glass('rgba(246,246,248,.62)', '#111113', 'rgba(255,255,255,.8)'),
    'theme-clear-glass': glass('rgba(20,20,24,.22)', '#fff', 'rgba(255,255,255,.45)'),
    'theme-smoked-glass': glass('rgba(10,10,12,.74)', '#fff', 'rgba(255,255,255,.22)'),
    'theme-obsidian-glass': glass('rgba(16,13,8,.62)', '#f6efe0', 'rgba(226,196,128,.6)', '#d2b17c'),
    'theme-sapphire-glass': glass('rgba(10,22,58,.55)', '#eef3ff', 'rgba(120,160,255,.55)', '#98b7ff'),
    adapt: '<i class="notch rim"></i>',
    'shape-notch': '<i class="notch"></i>',
    'shape-island': '<i class="notch float"></i>',
    'size-small': '<i class="notch small"></i>',
    'size-normal': '<i class="notch"></i>',
    'size-large': '<i class="notch large"></i>',
    'media-bars': open('bars'),
    'media-progress': open('progress'),
    'media-brightness': open('brightness'),
    'media-mixer': open('mixer'),
    sensitivity: `<i class="pill-pic"><i class="art"></i>${BARS}</i>`,
    locked: '<i class="notch locked"></i>',
    'hud-volume': `<i class="notch"></i>${hud(SPEAKER, 'hl')}`,
    'hud-brightness': `<i class="notch"></i>${hud(SUN, 'hl sun')}`,
    'windows-osd': `${hud(SPEAKER)}<i class="osd inv"></i>`,
    'card-charging': card(`<em class="green">${BOLT}</em>%80`, battery(80, '#30d158')),
    'card-low-battery': card('<em class="red">%9</em>', battery(12, '#ff453a')),
    'card-bluetooth': card(HEADPHONES, `%70 ${battery(70, '#fff')}`),
    'card-lock-keys': card('Caps Lock', '<em class="lamp"></em>'),
    'usage-off': '<i class="notch"></i>',
    'usage-steps': usageCard('#d97757', 'Claude', 60, s),
    'usage-low': usageCard('#0d7dcc', 'Codex', 10, s),
    'card-claude-code': card(`<em style="color:#d97757">${TICK}</em>Notchee'de Claude…`, ''),
    'card-update': card(`${DOWNLOAD}Notchee`, '0.2.0'),
    'card-mic-camera': '<i class="notch"></i><i class="dot mic hl"></i><i class="dot camera hl"></i>',
    'glow-done': `<i class="window max dark"></i><i class="glow line"></i>${claudeCard(TICK)}`,
    'glow-asks': `<i class="window max dark"></i><i class="glow line twice"></i>${claudeCard(MARK)}`,
    'glow-line': `<i class="window max dark"></i><i class="glow line"></i>${claudeCard(TICK)}`,
    'glow-curtain': `<i class="window max dark"></i><i class="glow curtain"></i>${claudeCard(TICK)}`,
    'glow-centered': `<i class="window max dark"></i><i class="glow centered"></i>${claudeCard(TICK)}`,
    'glow-island': screens(false),
    'glow-all': screens(true),
  });
  window.drawPics = s => {
    const root = document.documentElement;
    root.dataset.shape = s.appearance?.shape ?? 'notch';
    root.dataset.size = s.appearance?.size ?? 'normal';
    const all = pics(s);
    for (const p of document.querySelectorAll('.pic[data-pic]')) p.innerHTML = all[p.dataset.pic] ?? '';
  };
})();

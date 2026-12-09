// Notices: which cards briefly appear on the island.
(window.pages ??= []).push(app => {
  const { $, $$, t, save } = app;

  const renderSegs = app.segs(
    {
      'ai-usage-seg': ['notices', 'ai_usage', 'off'],
      'ai-step-seg': ['notices', 'ai_usage_step', 10],
      'glow-style-seg': ['notices', 'glow_style', 'line'],
      'glow-screens-seg': ['notices', 'glow_screens', 'island'],
    },
    () => renderStep(),
  );
  // the step only means something while cards come in steps.
  function renderStep() {
    const steps = app.settings.notices?.ai_usage === 'steps';
    $('#ai-step-group').classList.toggle('off', !steps);
    $$('button', $('#ai-step-seg')).forEach(b => {
      b.disabled = !steps;
      b.textContent = t('unit.percent', { value: b.dataset.v });
    });
  }

  const cardSwitches = {
    charging: $('#charging-switch'),
    low_battery: $('#low-battery-switch'),
    bluetooth: $('#bluetooth-switch'),
    lock_keys: $('#lock-keys-switch'),
    mic_camera: $('#mic-camera-switch'),
    claude_code: $('#claude-code-switch'),
  };
  // it changes Claude Code's own settings, so it waits to be switched on.
  const offByDefault = new Set(['claude_code']);
  const isOn = key => notices()[key] ?? !offByDefault.has(key);
  function notices() {
    app.settings.notices ??= {
      charging: true,
      low_battery: true,
      bluetooth: true,
      lock_keys: true,
      mic_camera: true,
    };
    return app.settings.notices;
  }
  // the top edge lights for the Claude Code cards picked here, so it waits on those cards.
  const glowEvents = $$('button', $('#glow-events'));
  const glow = () => notices().glow ?? ['claude_done', 'claude_asks'];
  function renderGlow() {
    const lit = glow();
    for (const b of glowEvents) {
      b.classList.toggle('on', lit.includes(b.dataset.v));
      b.setAttribute('aria-pressed', lit.includes(b.dataset.v));
    }
    $('#glow-group').classList.toggle('off', !isOn('claude_code'));
    $('#glow-more').classList.toggle('off', lit.length === 0);
  }
  for (const b of glowEvents) {
    b.addEventListener('click', () => {
      const lit = glow();
      notices().glow = lit.includes(b.dataset.v) ? lit.filter(id => id !== b.dataset.v) : [...lit, b.dataset.v];
      renderGlow();
      save();
    });
  }

  function renderNotices() {
    for (const [key, sw] of Object.entries(cardSwitches)) sw.setAttribute('aria-checked', isOn(key));
    renderSegs();
    renderStep();
    renderGlow();
  }
  for (const [key, sw] of Object.entries(cardSwitches)) {
    sw.addEventListener('click', () => {
      notices()[key] = !isOn(key);
      renderNotices();
      save();
    });
  }

  return {
    render: renderNotices,
  };
});

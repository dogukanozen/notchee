// Indicators: the island's volume and brightness HUDs and the Windows flyout they replace.
(window.pages ??= []).push(app => {
  const { $, save } = app;

  const hudSw = $('#hud-switch');
  const brightnessSw = $('#brightness-switch');
  const windowsOsdSw = $('#windows-osd-switch');
  function renderHud() {
    hudSw.setAttribute('aria-checked', app.settings.volume.hud);
    brightnessSw.setAttribute('aria-checked', app.settings.brightness.hud);
    windowsOsdSw.setAttribute('aria-checked', app.settings.volume.hide_windows !== false);
  }
  hudSw.addEventListener('click', () => {
    app.settings.volume.hud = !app.settings.volume.hud;
    renderHud();
    save();
  });
  brightnessSw.addEventListener('click', () => {
    app.settings.brightness.hud = !app.settings.brightness.hud;
    renderHud();
    save();
  });
  windowsOsdSw.addEventListener('click', () => {
    app.settings.volume.hide_windows = app.settings.volume.hide_windows === false;
    renderHud();
    save();
  });

  return { render: renderHud };
});

// Theme: the island's and the settings window's colors, and backdrop adaptation.
(window.pages ??= []).push(app => {
  const { $, $$, save } = app;

  $$('button', $('#theme-seg')).forEach(b =>
    b.addEventListener('click', () => {
      if (app.settings.appearance.theme === b.dataset.v) return;
      app.settings.appearance.theme = b.dataset.v;
      app.applyTheme(true);
      renderAdapt();
      save();
    }),
  );

  // glass shows the backdrop itself, so adapting the body to it does nothing there.
  const adaptSw = $('#adapt-switch');
  const renderAdapt = () => {
    const glass =
      app.settings.appearance.theme.endsWith('-glass') || app.settings.appearance.theme.startsWith('frosted-');
    adaptSw.setAttribute('aria-checked', app.settings.appearance.adapt);
    $('#adapt-group').classList.toggle('off', glass);
    adaptSw.disabled = glass;
  };
  adaptSw.addEventListener('click', () => {
    app.settings.appearance.adapt = !app.settings.appearance.adapt;
    renderAdapt();
    save();
  });

  return { render: renderAdapt };
});

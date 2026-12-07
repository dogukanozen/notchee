// About: version, and shortcuts to the settings file and its folder.
(window.pages ??= []).push(app => {
  const { $, call, t, status } = app;

  const tryCall = cmd => call(cmd).catch(e => status(String(e.message || e), 'error'));
  $('#edit-file').addEventListener('click', () => tryCall('edit_file'));
  $('#show-file').addEventListener('click', () => tryCall('show_file'));

  let version = '';
  return {
    async load() {
      version = await backend.version();
    },
    render() {
      $('#about-sub').textContent = t('about.version', { version });
    },
  };
});

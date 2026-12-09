// About: version, and shortcuts to the settings file, its folder and the error log.
(window.pages ??= []).push(app => {
  const { $, call, t, status } = app;

  const tryCall = cmd => call(cmd).catch(e => status(String(e.message || e), 'error'));
  $('#edit-file').addEventListener('click', () => tryCall('edit_file'));
  $('#show-file').addEventListener('click', () => tryCall('show_file'));
  $('#show-log').addEventListener('click', () => tryCall('show_log'));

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

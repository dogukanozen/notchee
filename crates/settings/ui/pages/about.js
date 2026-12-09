// About: version, update controls (Store notice or GitHub check/channel), and shortcuts to files and logs.
(window.pages ??= []).push(app => {
  const { $, call, t, save, status } = app;

  const tryCall = cmd => call(cmd).catch(e => status(String(e.message || e), 'error'));
  $('#edit-file').addEventListener('click', () => tryCall('edit_file'));
  $('#show-file').addEventListener('click', () => tryCall('show_file'));
  $('#show-log').addEventListener('click', () => tryCall('show_log'));

  const updatesSw = $('#updates-switch');
  const checkBtn = $('#check-updates');
  const openBtn = $('#open-update');
  const updateStatus = $('#update-status');

  let version = '';
  let packaged = false;
  let checkSeq = 0;
  let checkState = { kind: 'idle' };
  let lastChannel;

  const channel = () => app.settings.notices?.update_channel ?? 'stable';
  const updatesOn = () => app.settings.notices?.updates ?? true;

  function resetCheck() {
    lastChannel = channel();
    checkSeq++;
    checkState = { kind: 'idle' };
    renderUpdateStatus();
  }

  const renderChannel = app.segs({ 'update-channel-seg': ['notices', 'update_channel', 'stable'] }, () => resetCheck());

  function renderUpdateStatus() {
    let text;
    if (checkState.kind === 'checking') text = t('about.updates.checking');
    else if (checkState.kind === 'up_to_date') text = t('about.updates.up_to_date');
    else if (checkState.kind === 'local_build') text = t('about.updates.local');
    else if (checkState.kind === 'available') text = t('about.updates.available', { version: checkState.version });
    else if (checkState.kind === 'error') text = t('about.updates.failed');
    else text = t('about.updates.check_detail');
    updateStatus.textContent = text;
    updateStatus.classList.toggle('error', checkState.kind === 'error');
    checkBtn.disabled = checkState.kind === 'checking';
    openBtn.hidden = checkState.kind !== 'available';
  }

  updatesSw.addEventListener('click', () => {
    (app.settings.notices ??= {}).updates = !updatesOn();
    updatesSw.setAttribute('aria-checked', updatesOn());
    save();
  });

  checkBtn.addEventListener('click', async () => {
    const seq = ++checkSeq;
    checkState = { kind: 'checking' };
    renderUpdateStatus();
    try {
      const reply = await call('check_updates', { channel: channel() });
      if (seq !== checkSeq) return;
      if (reply?.status === 'available') checkState = { kind: 'available', version: reply.version };
      else if (reply?.status === 'local_build') checkState = { kind: 'local_build' };
      else checkState = { kind: 'up_to_date' };
    } catch {
      if (seq !== checkSeq) return;
      checkState = { kind: 'error' };
    }
    renderUpdateStatus();
  });

  openBtn.addEventListener('click', () => tryCall('open_update'));

  return {
    async load() {
      [version, packaged] = await Promise.all([backend.version(), call('packaged')]);
    },
    render() {
      $('#about-sub').textContent = t('about.version', { version });
      $('#updates-store').hidden = !packaged;
      $('#updates-github').hidden = packaged;
      updatesSw.setAttribute('aria-checked', updatesOn());
      const cur = channel();
      if (lastChannel !== undefined && cur !== lastChannel) {
        checkSeq++;
        checkState = { kind: 'idle' };
      }
      lastChannel = cur;
      renderChannel();
      renderUpdateStatus();
    },
  };
});

// About: version, update controls (Store notice or GitHub check/download/channel), and shortcuts to files and logs.
(window.pages ??= []).push(app => {
  const { $, call, t, save, status } = app;

  const tryCall = cmd => call(cmd).catch(e => status(String(e.message || e), 'error'));
  $('#edit-file').addEventListener('click', () => tryCall('edit_file'));
  $('#show-file').addEventListener('click', () => tryCall('show_file'));
  $('#show-log').addEventListener('click', () => tryCall('show_log'));

  const updatesSw = $('#updates-switch');
  const checkBtn = $('#check-updates');
  const applyBtn = $('#apply-update');
  const openBtn = $('#open-update');
  const updateStatus = $('#update-status');

  let version = '';
  let packaged = false;
  let buildChannel = 'stable';
  let staged = null;
  let checkSeq = 0;
  let checkState = { kind: 'idle' };
  let lastChannel;

  const channel = () => app.settings.notices?.update_channel ?? buildChannel;
  const updatesOn = () => app.settings.notices?.updates ?? true;

  function syncStaged() {
    if (staged && staged.channel === channel()) {
      checkState = { kind: 'ready', version: staged.version, switching: staged.switching };
    } else {
      checkState = { kind: 'idle' };
    }
  }

  function onChannelChanged() {
    lastChannel = channel();
    checkSeq++;
    syncStaged();
    renderUpdateStatus();
    if (!packaged && checkState.kind === 'idle' && lastChannel !== buildChannel) runCheck();
  }

  const renderChannel = app.segs({ 'update-channel-seg': ['notices', 'update_channel', 'stable'] }, () =>
    onChannelChanged(),
  );

  function renderUpdateStatus() {
    let text = '';
    if (checkState.kind === 'checking') text = t('about.updates.checking');
    else if (checkState.kind === 'downloading')
      text =
        checkState.percent != null
          ? t('about.updates.downloading', { version: checkState.version, percent: checkState.percent })
          : t('about.updates.downloading_plain', { version: checkState.version });
    else if (checkState.kind === 'verifying') text = t('about.updates.verifying', { version: checkState.version });
    else if (checkState.kind === 'up_to_date') text = t('about.updates.up_to_date');
    else if (checkState.kind === 'local_build') text = t('about.updates.local');
    else if (checkState.kind === 'ready') text = t('about.updates.ready', { version: checkState.version });
    else if (checkState.kind === 'installing') text = t('about.updates.installing', { version: checkState.version });
    else if (checkState.kind === 'available') text = t('about.updates.available', { version: checkState.version });
    else if (checkState.kind === 'download_failed')
      text = t('about.updates.download_failed', { version: checkState.version });
    else if (checkState.kind === 'error') text = t('about.updates.failed');
    updateStatus.textContent = text;
    updateStatus.hidden = !text;
    updateStatus.classList.toggle('error', checkState.kind === 'error' || checkState.kind === 'download_failed');

    const busy = ['checking', 'downloading', 'verifying', 'installing'].includes(checkState.kind);
    const ready = checkState.kind === 'ready' || checkState.kind === 'installing';
    checkBtn.hidden = ready;
    checkBtn.disabled = busy;
    applyBtn.hidden = !ready;
    applyBtn.disabled = checkState.kind === 'installing';
    if (ready) {
      applyBtn.textContent = checkState.switching ? t('about.updates.switch') : t('about.updates.restart');
    }
    openBtn.hidden = checkState.kind !== 'available' && checkState.kind !== 'download_failed';
  }

  backend.on('update-progress', progress => {
    if (!['checking', 'downloading', 'verifying'].includes(checkState.kind)) return;
    if (progress?.stage === 'downloading') {
      checkState = { kind: 'downloading', version: progress.version, percent: progress.percent };
    } else if (progress?.stage === 'verifying') {
      checkState = { kind: 'verifying', version: progress.version };
    }
    renderUpdateStatus();
  });

  updatesSw.addEventListener('click', () => {
    (app.settings.notices ??= {}).updates = !updatesOn();
    updatesSw.setAttribute('aria-checked', updatesOn());
    save();
  });

  async function runCheck() {
    const cur = channel();
    const seq = ++checkSeq;
    checkState = { kind: 'checking' };
    renderUpdateStatus();
    try {
      const reply = await call('check_updates', { channel: cur });
      if (seq !== checkSeq) return;
      if (reply?.status === 'ready') {
        staged = { channel: cur, version: reply.version, switching: reply.switching };
        checkState = { kind: 'ready', version: reply.version, switching: reply.switching };
      } else if (reply?.status === 'available') {
        if (staged?.channel === cur) staged = null;
        checkState = { kind: 'available', version: reply.version };
      } else if (reply?.status === 'download_failed') {
        if (staged?.channel === cur) staged = null;
        checkState = { kind: 'download_failed', version: reply.version };
      } else if (reply?.status === 'local_build') {
        checkState = { kind: 'local_build' };
      } else {
        if (staged?.channel === cur) staged = null;
        checkState = { kind: 'up_to_date' };
      }
    } catch {
      if (seq !== checkSeq) return;
      checkState = { kind: 'error' };
    }
    renderUpdateStatus();
  }

  checkBtn.addEventListener('click', runCheck);

  applyBtn.addEventListener('click', async () => {
    if (checkState.kind !== 'ready') return;
    const version = checkState.version;
    checkState = { kind: 'installing', version, switching: checkState.switching };
    renderUpdateStatus();
    try {
      await call('apply_update');
    } catch {
      staged = null;
      checkState = { kind: 'download_failed', version };
      renderUpdateStatus();
    }
  });

  openBtn.addEventListener('click', () => tryCall('open_update'));

  return {
    async load() {
      [version, packaged, buildChannel, staged] = await Promise.all([
        backend.version(),
        call('packaged'),
        call('build_channel'),
        call('ready_update'),
      ]);
      buildChannel ||= 'stable';
    },
    render() {
      $('#about-sub').textContent =
        buildChannel === 'nightly' ? t('about.version_nightly', { version }) : t('about.version', { version });
      $('#updates-store').hidden = !packaged;
      $('#updates-github').hidden = packaged;
      updatesSw.setAttribute('aria-checked', updatesOn());
      const cur = channel();
      if (lastChannel === undefined || cur !== lastChannel) {
        checkSeq++;
        syncStaged();
      }
      lastChannel = cur;
      renderChannel();
      renderUpdateStatus();
    },
  };
});

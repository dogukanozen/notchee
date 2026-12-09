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
  let staged = null;
  let checkSeq = 0;
  let checkState = { kind: 'idle' };
  let lastChannel;

  const channel = () => app.settings.notices?.update_channel ?? 'stable';
  const updatesOn = () => app.settings.notices?.updates ?? true;

  function syncStaged() {
    if (staged && staged.channel === channel()) {
      checkState = { kind: 'ready', version: staged.version, in_place: staged.in_place };
    } else {
      checkState = { kind: 'idle' };
    }
  }

  function resetCheck() {
    lastChannel = channel();
    checkSeq++;
    syncStaged();
    renderUpdateStatus();
  }

  const renderChannel = app.segs({ 'update-channel-seg': ['notices', 'update_channel', 'stable'] }, () => resetCheck());

  function renderUpdateStatus() {
    let text;
    if (checkState.kind === 'checking') text = t('about.updates.checking');
    else if (checkState.kind === 'downloading')
      text =
        checkState.percent != null
          ? t('about.updates.downloading', { version: checkState.version, percent: checkState.percent })
          : t('about.updates.downloading_plain', { version: checkState.version });
    else if (checkState.kind === 'verifying') text = t('about.updates.verifying', { version: checkState.version });
    else if (checkState.kind === 'up_to_date') text = t('about.updates.up_to_date');
    else if (checkState.kind === 'local_build') text = t('about.updates.local');
    else if (checkState.kind === 'ready')
      text = checkState.in_place
        ? t('about.updates.ready', { version: checkState.version })
        : t('about.updates.ready_side_by_side', { version: checkState.version });
    else if (checkState.kind === 'installing') text = t('about.updates.installing', { version: checkState.version });
    else if (checkState.kind === 'available') text = t('about.updates.available', { version: checkState.version });
    else if (checkState.kind === 'download_failed')
      text = t('about.updates.download_failed', { version: checkState.version });
    else if (checkState.kind === 'error') text = t('about.updates.failed');
    else text = t('about.updates.check_detail');
    updateStatus.textContent = text;
    updateStatus.classList.toggle('error', checkState.kind === 'error' || checkState.kind === 'download_failed');

    const busy = ['checking', 'downloading', 'verifying', 'installing'].includes(checkState.kind);
    checkBtn.disabled = busy;
    const ready = checkState.kind === 'ready' || checkState.kind === 'installing';
    applyBtn.hidden = !ready;
    applyBtn.disabled = checkState.kind === 'installing';
    if (ready) {
      applyBtn.textContent = checkState.in_place
        ? t('about.updates.restart')
        : t('about.updates.install', { version: checkState.version });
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

  checkBtn.addEventListener('click', async () => {
    const cur = channel();
    const seq = ++checkSeq;
    checkState = { kind: 'checking' };
    renderUpdateStatus();
    try {
      const reply = await call('check_updates', { channel: cur });
      if (seq !== checkSeq) return;
      if (reply?.status === 'ready') {
        staged = { channel: cur, version: reply.version, in_place: reply.in_place };
        checkState = { kind: 'ready', version: reply.version, in_place: reply.in_place };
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
  });

  applyBtn.addEventListener('click', async () => {
    if (checkState.kind !== 'ready') return;
    const version = checkState.version;
    checkState = { kind: 'installing', version };
    renderUpdateStatus();
    try {
      const outcome = await call('apply_update');
      if (!outcome?.in_place) {
        staged = null;
        checkState = { kind: 'idle' };
        renderUpdateStatus();
      }
    } catch {
      staged = null;
      checkState = { kind: 'download_failed', version };
      renderUpdateStatus();
    }
  });

  openBtn.addEventListener('click', () => tryCall('open_update'));

  return {
    async load() {
      [version, packaged, staged] = await Promise.all([backend.version(), call('packaged'), call('ready_update')]);
    },
    render() {
      $('#about-sub').textContent = t('about.version', { version });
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

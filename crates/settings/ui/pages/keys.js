// Keys: the show/hide and lock shortcuts and the mouse button that locks the island.
(window.pages ??= []).push(app => {
  const { $, call, esc, t, save } = app;

  const kbd = t => `<kbd>${t}</kbd>`;
  // one recording at a time since the hook runs in a single child process.
  let recording = null;
  function hotkeyField(btn, sub, key, other, idle) {
    function render(note) {
      const rec = recording === key;
      btn.classList.toggle('rec', rec);
      sub.classList.toggle('error', !!note);
      if (rec) {
        btn.innerHTML = `<span class="rec-dot"></span><span class="hint">${esc(t('keys.press_keys'))}</span>`;
        sub.textContent = t('keys.recording');
        return;
      }
      const hk = app.settings.island[key];
      btn.innerHTML = hk ? hk.split('+').map(kbd).join('') : `<span class="off">${esc(t('state.off'))}</span>`;
      sub.textContent = note || t(idle);
    }
    async function record() {
      recording = key;
      render();
      try {
        const hk = await call('record_hotkey');
        recording = null;
        if (hk && hk === app.settings.island[other]) {
          render(t('keys.conflict_island', { hotkey: hk }));
          return;
        }
        // the island's current hotkey doesn't conflict with itself; only new combos are checked.
        if (hk && hk !== app.settings.island[key] && (await call('hotkey_taken', { hotkey: hk }))) {
          render(t('keys.conflict_app', { hotkey: hk }));
          return;
        }
        app.settings.island[key] = hk ?? '';
        render();
        save();
      } catch (e) {
        recording = null;
        render(String(e.message || e).includes('cancel') ? '' : t('keys.record_failed', { error: e.message || e }));
      }
    }
    btn.addEventListener('click', e => {
      e.stopPropagation();
      recording ? stopRecording() : record();
    });
    return render;
  }
  const renderHk = hotkeyField($('#hotkey'), $('#hk-sub'), 'hotkey', 'lock_hotkey', 'keys.visibility.detail');
  const renderLockHk = hotkeyField(
    $('#lock-hotkey'),
    $('#lock-hk-sub'),
    'lock_hotkey',
    'hotkey',
    'keys.lock_keyboard.detail',
  );
  function stopRecording() {
    if (recording) call('cancel_hotkey');
  }
  document.addEventListener('click', stopRecording);
  // the hook swallows every key system-wide, so recording stops when the window loses focus.
  window.addEventListener('blur', stopRecording);

  const LOCK_NAMES = {
    middle: () => t('mouse.middle'),
    right: () => t('mouse.right'),
    back: () => t('mouse.back'),
    forward: () => t('mouse.forward'),
  };
  const LOCK_BUTTONS = { 1: 'middle', 2: 'right', 3: 'back', 4: 'forward' };
  const lockBtn = $('#lock-btn'),
    lockSub = $('#lock-sub');
  let lockRec = false,
    swallowT,
    swallow = false;
  function renderLock() {
    lockBtn.classList.toggle('rec', lockRec);
    if (lockRec) {
      lockBtn.innerHTML = `<span class="rec-dot"></span><span class="hint">${esc(t('keys.press_mouse'))}</span>`;
      lockSub.textContent = t('keys.recording');
      return;
    }
    const name = LOCK_NAMES[app.settings.island.lock];
    lockBtn.innerHTML = name ? kbd(esc(name())) : `<span class="off">${esc(t('state.off'))}</span>`;
    lockSub.textContent = t('keys.lock.detail');
  }
  function setLock(value) {
    lockRec = false;
    if (value && value !== app.settings.island.lock) {
      app.settings.island.lock = value;
      save();
    }
    renderLock();
  }
  lockBtn.addEventListener('click', e => {
    e.stopPropagation();
    lockRec = !lockRec;
    renderLock();
  });
  document.addEventListener('mousedown', e => {
    if (!lockRec) return;
    if (e.button === 0) {
      if (!lockBtn.contains(e.target)) setLock(null);
      return;
    }
    // keep middle, right and side buttons from scrolling, opening menus or navigating.
    e.preventDefault();
    swallow = true;
    clearTimeout(swallowT);
    swallowT = setTimeout(() => (swallow = false), 400);
    setLock(LOCK_BUTTONS[e.button]);
  });
  for (const name of ['mouseup', 'auxclick', 'contextmenu'])
    document.addEventListener(name, e => {
      if (swallow) e.preventDefault();
    });
  document.addEventListener('keydown', e => {
    if (!lockRec) return;
    if (e.key === 'Escape') setLock(null);
    else if (e.key === 'Backspace') setLock('off');
    else return;
    e.preventDefault();
  });
  window.addEventListener('blur', () => lockRec && setLock(null));

  return {
    render() {
      renderHk();
      renderLockHk();
      renderLock();
    },
  };
});

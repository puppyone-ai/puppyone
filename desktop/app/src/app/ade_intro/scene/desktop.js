// The surrounding window, title bar and final workspace belong to Desktop.

LANG = CONFIG.chinese ? 'zh' : 'en';
THEME = document.body.className;
document.documentElement.lang = CONFIG.chinese ? 'zh-CN' : 'en';
if (!CONFIG.mac) {
  T().mac = CONFIG.chinese ? '这台电脑' : 'This PC';
  T().ask = CONFIG.chinese ? '向这台电脑提问' : 'Ask This PC';
}

function fit() {
  const height = innerHeight + CONFIG.inset;
  const z = Math.min(innerWidth / 1180, height / 760);
  const x = (innerWidth - 1180 * z) / 2;
  const y = (height - 760 * z) / 2 - CONFIG.inset;
  document.getElementById('fit').style.transform = `translate(${x}px,${y}px) scale(${z})`;
}
fit();
addEventListener('resize', fit);

class DesktopFilm extends Film {
  notice(message, rescan = false) {
    if (!this.col) return;
    this.col.el.querySelector('.notice')?.remove();
    if (!message) return;
    const note = document.createElement('div');
    note.className = 'notice';
    note.setAttribute('role', 'status');
    note.textContent = message;
    if (rescan) {
      const button = document.createElement('button');
      button.dataset.a = 'refresh';
      button.textContent = T().rescan;
      note.appendChild(button);
    }
    this.col.el.querySelector('.acts').before(note);
  }

  // Browser authentication only replaces the controls on the current scene.
  // Keep the camera, animation and progress indicator in place.
  go(step, first) {
    this.awaitingAuth = false;
    super.go(step, first);
  }

  col_computers() {
    return this.awaitingAuth ? this.authControls() : super.col_computers();
  }

  col_cloud() {
    return this.awaitingAuth ? this.authControls() : super.col_cloud();
  }

  afterAuth() {
    this.go(this.st.step === 'cloud' ? 'setup' : 'cloud');
  }

  authControls() {
    const t = T(), auth = this.auth;
    const error = this.refusal || auth?.authError;
    const waiting = !error && !auth?.reopen;
    const body = error || (waiting ? t.opening : t.wB);
    return this.head(t.wT, esc(body)) +
      `<div class="acts"><button class="btn line" data-a="reopen" ${waiting?'disabled':''}>${error?t.retry:t.reopen}${ic('external-link')}</button><button class="btn ghost" data-a="back">${t.back}</button></div>`;
  }

  act(action, value) {
    const s = this.st, t = T();
    if (this.dead || this.submitting) return;
    this.notice('');
    if (action === 'back' && this.awaitingAuth) {
      this.awaitingAuth = false;
      return this.rewrite();
    }
    if (action === 'sign' || action === 'reopen') {
      if (s.signed) return this.afterAuth();
      this.previousError = this.auth?.authError;
      this.refusal = null;
      this.auth = null;
      this.awaitingAuth = true;
      this.rewrite();
      this.started = Date.now();
      post('signIn');
    } else if (action === 'get' || action === 'agent') {
      const item = this.catalog.find(a => a.id === value);
      if (!item) return;
      if (item.state === 'rescan') return this.act('refresh');
      if (item.state === 'manual') this.notice(t.manualHint);
      const install = ['missing','failed','manualInstall'].includes(item.state);
      if (install && this.installPending) return;
      if (install) {
        this.installPending = true;
        this.notice(item.guided ? t.guide : t.installing);
      }
      return post(install ? 'install' : 'agent', {id: item.native});
    } else if (action === 'refresh') {
      this.notice(t.checking);
      this.rescanning = true;
      return post('refresh');
    } else if (action === 'create') {
      const f = s.form;
      if (!s.signed) return this.go('cloud');
      if (!f.name.trim()) return this.notice(t.invalidDraft);
      if (this.col.el.querySelector('[data-k=mail]').value.trim()) return this.notice(t.pendingMail);
      this.submitting = true;
      this.col.el.querySelector('[data-a=create]').disabled = true;
      return post('create', {draft:{shape:f.k, color:f.c, name:f.name.trim(),
        emails:f.ppl, workspace:s.workspace?.id || null}});
    } else if (action === 'add' || action === 'remove') {
      const input = this.col.el.querySelector('[data-k=mail]');
      const email = input.value.trim().toLowerCase();
      if (action === 'remove') s.form.ppl.splice(Number(value),1);
      else {
        if (!/^[^@,;\s]+@[^@,;\s.]+(?:\.[^@,;\s.]+)+$/.test(email) ||
            s.form.ppl.includes(email) || s.form.ppl.length >= 3) {
          this.notice(t.badMail);
          return input.focus();
        }
        s.form.ppl.push(email);
      }
      this.people();
      this.rewrite();
      const next = this.col.el.querySelector('[data-k=mail]');
      if (action === 'remove') next.value = input.value;
      next.focus();
    } else {
      const draft = this.col?.el.querySelector('[data-k=mail]')?.value;
      super.act(action, value);
      if (draft && s.step === 'setup') this.col.el.querySelector('[data-k=mail]').value = draft;
    }
    this.settle();
  }

  // Run the same timeline to its resting frame without presenting motion.
  settle() {
    if (!CONFIG.reduced || this.dead) return;
    // Anchor looping demos to the step. A status poll must not advance the
    // still into the next loop, where the windows have not opened yet.
    const still = { computers: 11.6, cloud: 13 }[this.st.step];
    const end = still ? this.t0 + still : this.T + 7;
    while (this.T + 0.1 < end && !this.dead) this.frame(this.T + 0.1, true);
    if (!this.dead) this.frame(end);
  }

  updateStatus(state, data) {
    const s = this.st;
    const wasSigned = s.signed;
    const changed = JSON.stringify(this.catalog) !== JSON.stringify(state.catalog);
    this.catalog = state.catalog;
    const workspaceChanged = s.workspace?.id !== state.workspace?.id;
    Object.assign(s, state);
    if (changed) {
      this.buildAgents();
      if (s.step === 'agents') {
        this.rewrite();
        const failed = state.catalog.find(a => a.error);
        if (failed) this.notice(failed.error);
        else if (state.agents.some(([,st]) => st === 'unavailable')) this.notice(T().failedCheck);
      }
    }
    if (this.rescanning && !data.scanning) {
      this.rescanning = false;
      if (s.step === 'agents') this.notice(data.scanFailed ? T().failedCheck : T().scanned, true);
    }
    if (this.awaitingAuth) {
      if (s.signed) this.afterAuth();
      else {
        // Do not redisplay the previous attempt's error while the broker starts.
        if (data.signing) this.started = 0;
        if (!data.signing && !this.refusal && this.started &&
            (!data.authError || data.authError === this.previousError) &&
            Date.now() - this.started < 1500) return;
        if (!data.signing && !data.authError && !this.refusal) this.refusal = T().refused;
        if (data.signing) this.refusal = null;
        const auth = {authError:data.authError, reopen:data.reopen};
        if (JSON.stringify(auth) !== JSON.stringify(this.auth)) {
          this.auth = auth;
          this.rewrite();
        }
      }
    } else if ((s.step === 'computers' || s.step === 'cloud') && wasSigned !== s.signed) this.rewrite();
    else if (s.step === 'setup' && !s.signed) this.go('cloud');
    else if (s.step === 'setup' && workspaceChanged) {
      const input = this.col.el.querySelector('[data-k=mail]');
      const pending = input.value;
      this.rewrite();
      const next = this.col.el.querySelector('[data-k=mail]');
      next.value = pending;
      if (pending) next.focus();
      this.notice(T().workspaceChanged);
    }
    this.settle();
  }
}

let film, state, lastStatus, refreshTimer;
window.applyStatus = data => {
  const key = JSON.stringify(data);
  if (lastStatus === key && !film?.awaitingAuth && !film?.rescanning) return;
  lastStatus = key;
  const catalog = data.agents.map(a => ({...a, native:a.id, id:a.id==='github-copilot'?'copilot':a.id}));
  const agents = catalog.filter(a=>a.state!=='missing').map(a=>[a.id,a.state]);
  state = {
    catalog, agents, more:catalog.filter(a=>a.state==='missing').map(a=>a.id),
    first:!agents.length, guided:catalog.filter(a=>a.guided).map(a=>a.id),
    signed:data.signed, peer:data.peer, other:!!data.peer, workspace:data.workspace
  };
  if (film) {
    film.updateStatus(state,data);
    confirmReady();
  }
};

window.introReply = ({event, message}) => {
  if (!film || film.dead) return;
  const step = film.st.step;
  film.installPending = false;
  if (event === 'requested') return post('status');
  if (event === 'refused') {
    if (!film.awaitingAuth) return;
    film.refusal = message || T().refused;
    film.rewrite();
  } else if (step === 'agents') {
    film.notice(message || T()[event] || T().serviceError, event === 'guide' || event === 'missing');
  } else if (step === 'setup') {
    film.submitting = false;
    film.col.el.querySelector('[data-a=create]').disabled = false;
    film.notice(message || T()[event] || T().serviceError);
  }
  post('status');
};

window.navigateIntro = back => {
  if (!film || film.dead || document.activeElement.tagName === 'INPUT') return;
  const step = film.st.step;
  if (step === 'open') {
    if (!back) film.act('next');
  } else if (film.col?.el.classList.contains('on')) {
    if (back) film.act('back');
    else if (!film.awaitingAuth && step !== 'setup') film.col.el.querySelector('.acts .btn')?.click();
  }
};

addEventListener('keydown', e => {
  if (e.repeat || e.defaultPrevented || e.metaKey || e.ctrlKey) return;
  if (e.altKey && e.shiftKey && e.code === 'KeyL') return post('restart');
  if (e.altKey || e.shiftKey || e.target.tagName === 'INPUT') return;
  if (e.key === 'Escape' && CONFIG.replay) return post('finish');
  if (e.key === 'Enter' || e.key === ' ') {
    if (e.target.tagName === 'BUTTON') return;
  } else if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
  e.preventDefault();
  window.navigateIntro(e.key === 'ArrowLeft');
});

async function start() {
  post('status');
  refreshTimer = setInterval(() => { if (!document.hidden) post('status'); }, 1000);
  await loadPics();
  film = new DesktopFilm(document.getElementById('main'), {
    state: state || {},
    res: Math.min(2.5, Math.max(1.5, devicePixelRatio * 1.1)),
    still: CONFIG.reduced,
  });
  film.catalog = state?.catalog || [];
  film.onstep = () => {
    if (film.st.step === 'setup') post('prepareCloud');
    if (film.st.step !== 'home') return;
    film.dead = true;
    clearInterval(refreshTimer);
    post('finish');
  };
  film.settle();
  confirmReady();
}
let ready = false;
function confirmReady() {
  if (!ready && state && film) {
    ready = true;
    post('ready');
  }
}
start();

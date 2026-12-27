// The surrounding window, title bar and final workspace belong to Desktop.
const PREVIEW = CONFIG.preview;
LANG = CONFIG.chinese ? 'zh' : 'en';
THEME = document.body.className;
document.documentElement.lang = CONFIG.chinese ? 'zh-CN' : 'en';
if (!CONFIG.mac && !PREVIEW) {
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
  act(action, value) {
    if (action === 'signup' || action === 'sign') {
      this.login = action === 'signup' ? 'signUp' : 'signIn';
      if (!PREVIEW) post(this.login);
      action = 'sign';
    } else if (action === 'reopen') {
      if (!PREVIEW) post(this.login);
      return;
    } else if (!PREVIEW) {
      if (action === 'agent' || action === 'get') return post('settings');
      if (action === 'copy') post('copy');
    }
    super.act(action, value);
    this.settle();
  }

  // Run the same timeline to its resting frame without presenting motion.
  settle() {
    if (!CONFIG.reduced || this.dead) return;
    const durations = { wait: 14, computers: 11 };
    const end = this.T + (durations[this.st.step] || 7);
    while (this.T < end && !this.dead) this.frame(this.T + 0.1, true);
    if (!this.dead) this.frame(end);
  }

  updateStatus(state) {
    const s = this.st;
    const previous = s.peer;
    const agentsChanged = JSON.stringify(s.agents) !== JSON.stringify(state.agents);
    Object.assign(s, state);
    if (agentsChanged) {
      this.buildAgents();
      if (s.step === 'agents') this.rewrite();
    }
    if (s.step === 'wait' && s.signed) this.go(s.from);
    else if (s.step === 'link' && !s.signed) this.go('computers');
    else if (s.step === 'link' && previous !== s.peer) this.go('link');
    else if (s.step === 'cloud') this.rewrite();
    this.settle();
  }
}

const products = ['claude','codex','antigravity','cursor','opencode','copilot','pi','hermes'];
let film, state, lastStatus;
window.applyStatus = data => {
  const key = JSON.stringify(data);
  if (lastStatus === key) return;
  lastStatus = key;
  const found = new Map(data.agents);
  const agents = products.filter(id => found.has(id)).map(id => [id, found.get(id)]);
  state = {
    agents, more: products.filter(id => !found.has(id)), first: !agents.length,
    signed: data.signed, peer: data.peer, other: !!data.peer
  };
  if (film) film.updateStatus(state);
};

window.navigateIntro = back => {
  if (!film || film.dead || document.activeElement.tagName === 'INPUT') return;
  const step = film.st.step;
  if (step === 'open') {
    if (!back) film.act('next');
  } else if (film.col?.el.classList.contains('on')) {
    if (back) film.act('back');
    else if (step !== 'wait') film.col.el.querySelector('.acts .btn')?.click();
  }
};

addEventListener('keydown', e => {
  if (e.repeat || e.defaultPrevented || e.metaKey || e.ctrlKey) return;
  if (e.altKey && e.shiftKey && e.code === 'KeyL') return post('restart');
  if (e.altKey || e.shiftKey || e.target.tagName === 'INPUT') return;
  if (e.key === 'Escape' && PREVIEW) return post('finish');
  if (e.key === 'Enter' || e.key === ' ') {
    if (e.target.tagName === 'BUTTON') return;
  } else if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
  e.preventDefault();
  window.navigateIntro(e.key === 'ArrowLeft');
});

async function start() {
  // Only the debug replay uses the reference's example agents and timers.
  if (!PREVIEW) {
    const refresh = () => { if (!document.hidden) post('status'); };
    refresh();
    setInterval(refresh, 1000);
  }
  await loadPics();
  film = new DesktopFilm(document.getElementById('main'), {
    state: PREVIEW ? {} : state || {agents: [], more: products, first: true},
    res: Math.min(2.5, Math.max(1.5, devicePixelRatio * 1.1)),
    still: CONFIG.reduced,
  });
  film.onstep = () => {
    if (film.st.step !== 'home') return;
    film.dead = true;
    const cloud = film.st.cloud;
    const draft = !PREVIEW && cloud ? {
      shape: cloud.k, color: cloud.c, name: cloud.name, emails: cloud.ppl
    } : null;
    post('finish', {draft});
  };
  film.settle();
  post('ready');
}
start();

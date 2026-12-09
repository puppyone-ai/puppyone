/* ================= devices ================= */
// w × h = what layout sees (pt / dp / CSS px). est = derived from pixels ÷ the brand's scale, not published.
const DEVICES = [
  { id: 'se', name: 'iPhone SE（第 3 代）', group: 'iPhone', note: '2025 年停产，最矮的 iPhone，拿来压高度',
    screens: { main: { label: '屏幕', w: 375, h: 667, inch: '4.7', px: '750 × 1334', ratio: '16:9', scale: '@2x', cam: 'se' } } },
  { id: 'e16', name: 'iPhone 16e / 17e', group: 'iPhone',
    screens: { main: { label: '屏幕', w: 390, h: 844, inch: '6.1', px: '1170 × 2532', ratio: '19.5:9', scale: '@3x', cam: 'notch' } } },
  { id: 'p18', name: 'iPhone 17 / 18 Pro', group: 'iPhone', note: '本稿的基准机',
    screens: { main: { label: '屏幕', w: 402, h: 874, inch: '6.3', px: '1206 × 2622', ratio: '19.5:9', scale: '@3x', cam: 'island' } } },
  { id: 'air', name: 'iPhone Air', group: 'iPhone',
    screens: { main: { label: '屏幕', w: 420, h: 912, inch: '6.5', px: '1260 × 2736', ratio: '19.5:9', scale: '@3x', cam: 'island' } } },
  { id: 'pm18', name: 'iPhone 18 Pro Max', group: 'iPhone',
    screens: { main: { label: '屏幕', w: 440, h: 956, inch: '6.9', px: '1320 × 2868', ratio: '19.5:9', scale: '@3x', cam: 'island' } } },
  { id: 's26', name: 'Galaxy S26', group: '安卓直板', note: '最窄的主流安卓',
    screens: { main: { label: '屏幕', w: 360, h: 780, inch: '6.3', px: '1080 × 2340', ratio: '19.5:9', scale: '×3', cam: 'hole' } } },
  { id: 'px11', name: 'Pixel 11', group: '安卓直板',
    screens: { main: { label: '屏幕', w: 412, h: 923, inch: '6.3', px: '1080 × 2424', ratio: '20:9', scale: '×2.625', cam: 'hole' } } },
  { id: 'duo', name: 'iPhone Duo', group: '书本式折叠', note: '苹果第一台折叠屏（2026 年 9 月）',
    screens: {
      cover: { label: '外屏', w: 466, h: 678, inch: '5.4', px: '1398 × 2034', ratio: '约 1:1.46', scale: '@3x', est: true, cam: 'island' },
      inner: { label: '内屏', w: 890, h: 626, inch: '7.6', px: '2670 × 1878', ratio: '约 10:7（横着用）', scale: '@3x', est: true, cam: 'none', panels: 2 } } },
  { id: 'fold8', name: 'Galaxy Z Fold8（宽）', group: '书本式折叠', note: '2026 年三星的「宽」折叠',
    screens: {
      cover: { label: '外屏', w: 469, h: 741, inch: '5.5', px: '1248 × 1972', ratio: '10:16', scale: '×2.66', est: true, cam: 'hole' },
      inner: { label: '内屏', w: 1118, h: 844, inch: '7.6', px: '2448 × 1848', ratio: '4:3（横着用）', scale: '×2.19', est: true, cam: 'none', panels: 2 } } },
  { id: 'fold7', name: 'Galaxy Z Fold7', group: '书本式折叠',
    screens: {
      cover: { label: '外屏', w: 411, h: 960, inch: '6.5', px: '1080 × 2520', ratio: '21:9', scale: '×2.625', est: true, cam: 'hole' },
      inner: { label: '内屏', w: 984, h: 1092, inch: '8.0', px: '1968 × 2184', ratio: '约 9:10', scale: '×2', cam: 'none', panels: 2 } } },
  { id: 'pxf', name: 'Pixel 10 Pro Fold', group: '书本式折叠',
    screens: {
      cover: { label: '外屏', w: 411, h: 901, inch: '6.4', px: '1080 × 2364', ratio: '20:9', scale: '×2.625', est: true, cam: 'hole' },
      inner: { label: '内屏', w: 791, h: 820, inch: '8.0', px: '2076 × 2152', ratio: '约 1:1', scale: '×2.625', est: true, cam: 'none', panels: 2 } } },
  { id: 'x7', name: '华为 Mate X7', group: '书本式折叠',
    screens: {
      cover: { label: '外屏', w: 360, h: 815, inch: '6.49', px: '1080 × 2444', ratio: '约 20.4:9', scale: '×3', est: true, cam: 'hole' },
      inner: { label: '内屏', w: 737, h: 805, inch: '8.0', px: '2210 × 2416', ratio: '约 11:12', scale: '×3', est: true, cam: 'none', panels: 2 } } },
  { id: 'xts', name: '华为 Mate XTs（三折）', group: '三折',
    screens: {
      s1: { label: '单屏', w: 336, h: 744, inch: '6.4', px: '1008 × 2232', ratio: '约 20:9', scale: '×3', est: true, cam: 'hole' },
      s2: { label: '双屏', w: 683, h: 744, inch: '7.9', px: '2048 × 2232', ratio: '约 11:12', scale: '×3', est: true, cam: 'none', panels: 2, cuts: [1008 / 2048] },
      s3: { label: '三屏', w: 1061, h: 744, inch: '10.2', px: '3184 × 2232', ratio: '16:11', scale: '×3', est: true, cam: 'none', panels: 3, cuts: [1008 / 3184, 2048 / 3184] } } },
  { id: 'flip8', name: 'Galaxy Z Flip8', group: '翻盖',
    screens: {
      main: { label: '内屏', w: 411, h: 960, inch: '6.9', px: '1080 × 2520', ratio: '21:9', scale: '×2.625', est: true, cam: 'hole' },
      cover: { label: '外屏', w: 361, h: 399, inch: '4.1', px: '948 × 1048', ratio: '约 9:10', scale: '×2.625', est: true, kind: 'flipcover', cams: true } } },
  { id: 'purax', name: '华为 Pura X（阔折叠）', group: '翻盖',
    screens: {
      main: { label: '内屏', w: 440, h: 707, inch: '6.3', px: '1320 × 2120', ratio: '16:10（阔）', scale: '×3', est: true, cam: 'hole' },
      cover: { label: '外屏', w: 327, h: 327, inch: '3.5', px: '980 × 980', ratio: '1:1', scale: '×3', est: true, kind: 'flipcover' } } },
];
const DEV = Object.fromEntries(DEVICES.map(d => [d.id, d]));
const SOURCES = {
  se: ['1440px.com', 'https://1440px.com/screen-sizes/iphone-se-3rd-gen/'],
  e16: ['iOS Ref', 'https://iosref.com/res'],
  p18: ['Apple 规格', 'https://www.apple.com/iphone-18-pro/specs/'],
  air: ['1440px.com', 'https://1440px.com/screen-sizes/iphone-air/'],
  pm18: ['Apple 规格', 'https://support.apple.com/en-us/148591'],
  s26: ['Samsung 规格', 'https://www.samsung.com/latin_en/smartphones/galaxy-s26/specs/'],
  px11: ['screensize.net', 'https://screensize.net/devices/pixel-11'],
  duo: ['whatismyscreensize', 'https://www.whatismyscreensize.com/device/iphone-duo'],
  fold8: ['Samsung 新闻', 'https://news.samsung.com/za/the-galaxy-z-fold8-match-the-ratio-max-the-joy'],
  fold7: ['yesviz', 'https://yesviz.com/devices/samsung-z-fold7/'],
  pxf: ['Google 规格', 'https://support.google.com/pixelphone/answer/7158570?hl=en'],
  x7: ['华为官网', 'https://consumer.huawei.com/cn/phones/mate-x7/specs/'],
  xts: ['Android Headlines', 'https://www.androidheadlines.com/2025/09/huawei-mate-xts-official-specs-features-price.html'],
  flip8: ['Engadget', 'https://www.engadget.com/2220510/samsung-slimmer-galaxy-z-flip-8-brings-apps-and-ai-to-the-cover-screen/'],
  purax: ['今日头条（官方参数）', 'https://www.toutiao.com/article/7610975773365502464/'],
};

/* ================= computer marks: the unified flat drawing ================= */
const W = '#FFFFFF';
const LAPTOP = C => `<rect x="3" y="3.5" width="18" height="12.5" rx="2" fill="${C}"/><rect x="4.6" y="5" width="14.8" height="9.4" rx="1" fill="${W}" opacity=".92"/><rect x="1" y="17" width="22" height="2.6" rx="1.3" fill="${C}"/>`;
const SHAPES = {
  macbook:  { nick: 'MacBook', screen: [4.6, 5, 14.8, 9.4], draw: LAPTOP },
  apple2:   { nick: 'Green screen', screen: [7.6, 3.4, 8.8, 7.4], draw: C => `<rect x="6" y="1.8" width="12" height="10.6" rx="1.6" fill="${C}"/><rect x="7.6" y="3.4" width="8.8" height="7.4" rx=".9" fill="${W}" opacity=".92"/><rect x="8.4" y="12.4" width="7.2" height="2.2" fill="${C}" opacity=".7"/><path d="M2.6 14.6h18.8a1 1 0 0 1 .96 1.27l-1.5 5.2a1 1 0 0 1-.96.73H4.1a1 1 0 0 1-.96-.73l-1.5-5.2A1 1 0 0 1 2.6 14.6z" fill="${C}"/><rect x="5.2" y="16.8" width="13.6" height="1.1" rx=".55" fill="${W}" opacity=".7"/><rect x="5.8" y="19" width="12.4" height="1.1" rx=".55" fill="${W}" opacity=".7"/>` },
  lisa:     { nick: 'Lisa', screen: [3.2, 5.7, 10.6, 8.4], draw: C => `<rect x="1.5" y="4" width="21" height="13" rx="1.8" fill="${C}"/><rect x="3.2" y="5.7" width="10.6" height="8.4" rx=".8" fill="${W}" opacity=".92"/><rect x="15.6" y="6.6" width="5" height="1.3" rx=".4" fill="${W}" opacity=".8"/><rect x="15.6" y="10.8" width="5" height="1.3" rx=".4" fill="${W}" opacity=".8"/><rect x="4" y="18.6" width="16" height="3" rx="1" fill="${C}"/>` },
  mac1984:  { nick: '1984', screen: [6.4, 3.6, 11.2, 9], draw: C => `<rect x="4" y="1.5" width="16" height="18.5" rx="2.6" fill="${C}"/><rect x="6.4" y="3.6" width="11.2" height="9" rx="1.4" fill="${W}" opacity=".92"/><rect x="12.6" y="15.3" width="4.8" height="1.2" rx=".6" fill="${W}" opacity=".8"/><rect x="5.5" y="19.4" width="13" height="3" rx="1" fill="${C}" opacity=".7"/>` },
  nextcube: { nick: 'Cube', led: [7, 15.6], draw: C => `<path d="M12 2 21 6.6 12 11.2 3 6.6z" fill="${C}" opacity=".55"/><path d="M3 6.6 12 11.2V22L3 17.4z" fill="${C}"/><path d="M12 11.2 21 6.6v10.8L12 22z" fill="${C}" opacity=".8"/>` },
  imacg3:   { nick: 'Bondi', screen: [5, 4, 14, 9.6], draw: C => `<path d="M6 2h12a4 4 0 0 1 4 4v8.4c0 3-2.6 5.2-6 5.2H8c-3.4 0-6-2.2-6-5.2V6a4 4 0 0 1 4-4z" fill="${C}"/><rect x="5" y="4" width="14" height="9.6" rx="1.4" fill="${W}" opacity=".92"/><path d="M8.6 19.4 7.6 22h8.8l-1-2.6z" fill="${C}" opacity=".7"/>` },
  imacg4:   { nick: 'Lamp', screen: [4.9, 3.4, 14.2, 8], draw: C => `<path d="M5 22.2a7 4.4 0 0 1 14 0z" fill="${C}" opacity=".7"/><path d="M12 18v-5.4" stroke="${C}" stroke-width="1.6" stroke-linecap="round"/><rect x="3.5" y="2" width="17" height="10.8" rx="1.6" fill="${C}"/><rect x="4.9" y="3.4" width="14.2" height="8" rx=".8" fill="${W}" opacity=".92"/>` },
  macpro13: { nick: 'Trash can', led: [12, 17.6], draw: C => `<rect x="6.5" y="3.6" width="11" height="16.8" fill="${C}"/><ellipse cx="12" cy="20.4" rx="5.5" ry="1.7" fill="${C}"/><ellipse cx="12" cy="3.6" rx="5.5" ry="1.7" fill="${C}" opacity=".6"/><ellipse cx="12" cy="3.6" rx="2.6" ry=".8" fill="${W}" opacity=".5"/>` },
  thinkpad: { nick: 'Red dot', screen: [4.6, 5, 14.8, 9.4], draw: C => `<rect x="3" y="3.5" width="18" height="12.5" rx="1" fill="${C}"/><rect x="4.6" y="5" width="14.8" height="9.4" rx=".5" fill="${W}" opacity=".92"/><rect x="1" y="17" width="22" height="2.6" rx=".9" fill="${C}"/><circle cx="12" cy="18.3" r="1.05" fill="${W}" opacity=".9"/>` },
  spectrum: { nick: 'Rainbow', led: [4.2, 15.6], draw: C => `<rect x="1.5" y="7.5" width="21" height="10" rx="1.6" fill="${C}"/><rect x="3.5" y="9.4" width="11" height="1.1" rx=".5" fill="${W}" opacity=".7"/><rect x="3.5" y="11.6" width="11" height="1.1" rx=".5" fill="${W}" opacity=".7"/><rect x="5.6" y="13.8" width="8.9" height="1.1" rx=".5" fill="${W}" opacity=".7"/>${[0, 1, 2, 3].map(i => `<path d="M${15.6 + i * 1.6} 17.5l3-5.6h1.2l-3 5.6z" fill="${W}" opacity=".75"/>`).join('')}` },
  cray1:    { nick: 'Love seat', led: [12, 9], draw: C => `<rect x="6" y="2.6" width="12" height="13.6" fill="${C}"/><ellipse cx="12" cy="2.6" rx="6" ry="1.4" fill="${C}" opacity=".7"/><path d="M9 3.8v12.4M12 4v12.2M15 3.8v12.4" stroke="${W}" stroke-width=".7" opacity=".5"/><path d="M3 16.2h18a1 1 0 0 1 1 1v2.6a2.6 2.6 0 0 1-2.6 2.6H4.6A2.6 2.6 0 0 1 2 19.8v-2.6a1 1 0 0 1 1-1z" fill="${C}" opacity=".6"/>` },
  alto:     { nick: 'Portrait', screen: [7.4, 2.8, 9.2, 12.4], draw: C => `<rect x="6" y="1.4" width="12" height="15.4" rx="1.4" fill="${C}"/><rect x="7.4" y="2.8" width="9.2" height="12.4" rx=".6" fill="${W}" opacity=".92"/><rect x="3" y="18.6" width="18" height="3.2" rx="1" fill="${C}"/>` },
};
const SHAPE_ORDER = ['macbook', 'apple2', 'lisa', 'mac1984', 'nextcube', 'imacg3', 'imacg4', 'macpro13', 'thinkpad', 'spectrum', 'cray1', 'alto'];
const QUIET = ['#5F6670', '#5D7D9C', '#8C71A8', '#618F78', '#9C7C57', '#9C616E', '#7A8C5C', '#5C8A8A', '#6E7682', '#8A6F9C', '#5F8C7A', '#A07656'];

/* ================= agents ================= */
const AGENTS = {
  puppy: { name: 'Puppyone Agent', g: 'smile', c: '#E08A4A' },
  claude: { name: 'Claude Code', g: 'spark', c: '#D97757' },
  codex: { name: 'Codex', g: 'knot', c: 'var(--ink2)' },
};
const MODELS = { claude: ['Opus 5.5', 'Sonnet 5.5', 'Haiku 4.5'], codex: ['Default'], puppy: ['Default'] };

/* ================= computers ================= */
const COMPS0 = {
  mac:    { name: 'This Mac', shape: 'macbook', color: '#5F6670', kind: 'local', status: 'online', hw: 'MacBook Pro', folders: ['puppyone-qubits', 'Downloads'] },
  todo:   { name: 'To-Do-List', shape: 'apple2', color: '#9C616E', kind: 'cloud', status: 'running', size: 'Medium · 4 vCPU · 8 GB', region: 'Singapore', folders: ['workspace', 'notes'] },
  bondi:  { name: 'Bondi', shape: 'imacg3', color: '#5D7D9C', kind: 'cloud', status: 'asleep', size: 'Small · 2 vCPU · 4 GB', region: 'US West', folders: ['dashboard'] },
  p44:    { name: 'My project 44F1', shape: 'nextcube', color: '#618F78', kind: 'cloud', status: 'running', size: 'Small · 2 vCPU · 4 GB', region: 'Singapore', folders: ['site'] },
  issues: { name: 'puppy-issues', shape: 'mac1984', color: '#9C7C57', kind: 'cloud', status: 'running', size: 'Small · 2 vCPU · 4 GB', region: 'Frankfurt', folders: ['puppy-issues'] },
  studio: { name: 'Studio', shape: 'imacg4', color: '#8C71A8', kind: 'local', status: 'offline', seen: '2 h ago', hw: 'iMac', folders: ['renders'] },
};
const ORDER0 = ['mac', 'todo', 'bondi', 'p44', 'issues', 'studio'];

/* ================= files ================= */
const D = (n, kids, d = 'Today') => ({ n, kids, d });
const F = (n, sz, d = 'Today') => ({ n, sz, d });
const FS = {
  todo: {
    workspace: D('workspace', [D('Archived', [F('H.md', '2 KB', 'Dec 1')], 'Dec 1'), D('健身', [F('我的健身.html', '4.1 KB', '9:38'), F('page.js', '2.3 KB', '9:38'), F('csv.js', '18 KB', '9:38')], '9:38'), F('Herb.md', '3 KB', 'Dec 1'), F('README.md', '1 KB', '9:02'), F('Untitled.contextmap', '12 KB', 'Nov 29'), F('all hands.md', '6 KB', 'Nov 28')]),
    notes: D('notes', [F('ideas.md', '2 KB', 'Yesterday'), F('reading.md', '5 KB', 'Nov 30')], 'Yesterday') },
  mac: {
    'puppyone-qubits': D('puppyone-qubits', [D('puppy-one-rust', [F('Cargo.toml', '3 KB'), F('README.md', '6 KB')]), D('docs', [F('architecture.md', '18 KB', 'Nov 30')], 'Nov 30'), D('src', [D('platform', [F('windows.rs', '9 KB', '9:30'), F('mod.rs', '2 KB', 'Nov 20')], '9:30')], '9:30'), F('README.md', '6 KB', 'Nov 30'), F('package.json', '4 KB', 'Nov 27')]),
    Downloads: D('Downloads', [F('report.pdf', '1.2 MB', 'Yesterday'), F('IMG_2031.jpg', '3.4 MB', 'Mon')], 'Yesterday') },
  bondi: { dashboard: D('dashboard', [F('sync.py', '4 KB', 'Yesterday'), F('data.csv', '880 KB', 'Yesterday'), F('index.html', '7 KB', 'Nov 30')], 'Yesterday') },
  p44: { site: D('site', [D('images', [F('hero.png', '420 KB', 'Tue')], 'Tue'), F('index.html', '9 KB', 'Tue'), F('styles.css', '5 KB', 'Tue')], 'Tue') },
  issues: { 'puppy-issues': D('puppy-issues', [D('agent-view', [F('README.md', '4 KB', 'Dec 2')], 'Dec 2'), D('plugins', [F('README.md', '6 KB', 'Nov 26')], 'Nov 26'), F('README.md', '3 KB', 'Nov 25')], 'Dec 2') },
  studio: { renders: D('renders', [F('demo-v3.mov', '1.8 GB', 'Sun')], 'Sun') },
};
const GITFILES = ['.DS_Store', 'Archived/H.md', 'Herb.md', 'README.md', 'Untitled.contextmap', 'all hands.md', '健身/csv.js', '健身/page.js', '健身/我的健身.html'];

/* ================= chats ================= */
// a turn: u = what you asked; steps; a = answer html; worked (s) or live (clock); tl = timeline [kind, start, end, label, flag]
const T = (k, s, e, l = '', f) => [k, s, e, l, f];
const g = (u, a, worked) => ({ u, a, worked, steps: [], tl: [T('think', 0, worked, 'Writing the answer')] });
const CHATS0 = {
  c1: { c: 'todo', f: 'workspace', a: 'puppy', t: 'Git 文件清单验收', tm: '9:40', st: 'done', turns: [{
    u: '请检查当前项目，统计 Git 里一共有多少个文件，并逐行列出', worked: 12.4,
    steps: [
      { k: 'explore', v: 'Explored', o: '2 folders, 3 files, 1 search', list: ['Listed /workspace', 'Listed /workspace/健身', 'Read README.md', 'Read 健身/page.js', 'Read 健身/csv.js', 'Searched “.gitignore” in /workspace'] },
      { k: 'run', v: 'Ran', o: 'git ls-files', m: '0.4 s', out: GITFILES.join('\n') },
      { k: 'run', v: 'Ran', o: 'git ls-files | wc -l', m: '0.1 s', out: '9' }],
    a: `<p>当前 Git 版本（HEAD = 5a0ccbb）中共有 <b>9 个文件</b>，含点文件，已排除 .git 内部文件：</p><pre>${GITFILES.join('\n')}</pre>`,
    tl: [T('think', 0, 1.6, 'Thinking'), T('explore', 1.6, 1.9, 'Listed /workspace'), T('explore', 1.9, 2.1, 'Listed /workspace/健身'), T('explore', 2.1, 2.4, 'Read README.md'), T('explore', 2.4, 2.8, 'Read 健身/page.js'), T('explore', 2.8, 3.3, 'Read 健身/csv.js'), T('explore', 3.3, 3.8, 'Searched “.gitignore”'), T('think', 3.8, 5.0, 'Thinking'), T('run', 5.0, 5.4, 'Ran git ls-files'), T('think', 5.4, 6.6, 'Thinking'), T('run', 6.6, 6.7, 'Ran git ls-files | wc -l'), T('think', 6.7, 12.4, 'Writing the answer')] }] },
  c2: { c: 'todo', f: 'workspace/健身', a: 'claude', t: '把健身记录做成网页', tm: 'Now', st: 'working', turns: [{
    u: '把 csv.js 里的健身记录做成一个网页，按周画出训练量', live: '1:20', total: 80,
    steps: [
      { k: 'explore', v: 'Read', o: 'csv.js', m: '0.3 s' },
      { k: 'explore', v: 'Read', o: '我的健身.html', m: '0.2 s' },
      { k: 'edit', v: 'Edited', o: 'page.js', m: '+48 −6', diff: ['todo', 'k1', '健身/page.js'] },
      { k: 'run', v: 'Running', o: 'npm run build', live: true }],
    tl: [T('think', 0, 6, 'Thinking'), T('explore', 6, 6.3, 'Read csv.js'), T('explore', 6.3, 6.5, 'Read 我的健身.html'), T('think', 6.5, 20, 'Thinking'), T('edit', 20, 20.3, 'Edited page.js'), T('think', 20.3, 24, 'Thinking'), T('run', 24, 80, 'Running npm run build', 'live')] }] },
  c3: { c: 'mac', f: 'puppyone-qubits', a: 'codex', t: 'Fix the Windows build', tm: '9:31', st: 'approval', turns: [{
    u: 'Windows 上 cargo build 报错了，修一下然后推上去', worked: 112,
    steps: [
      { k: 'explore', v: 'Explored', o: '6 files, 1 search', list: ['Read src/platform/windows.rs', 'Read src/platform/mod.rs', 'Read Cargo.toml', 'Searched “join(” in src/platform', 'Read src/paths.rs', 'Read build.rs', 'Read .github/workflows/windows.yml'] },
      { k: 'run', v: 'Ran', o: 'cargo check --target x86_64-pc-windows-msvc', m: 'exit 101', failed: true, out: 'error[E0308]: mismatched types\n  --> src/platform/windows.rs:88:24\n   |\n88 |     let p = base.join(name);\n   |                       ^^^^ expected `&Path`, found `String`' },
      { k: 'edit', v: 'Edited', o: 'src/platform/windows.rs', m: '+4 −2', diff: ['mac', null, 'src/platform/windows.rs'] },
      { k: 'run', v: 'Ran', o: 'cargo check --target x86_64-pc-windows-msvc', m: '38 s', out: 'Finished `dev` profile [unoptimized + debuginfo] target(s) in 38.1s' },
      { k: 'run', v: 'Ran', o: 'git commit -m "Fix Windows path join"', m: '0.2 s', out: '[fix/windows-build 3e1c0a2] Fix Windows path join\n 1 file changed, 4 insertions(+), 2 deletions(-)' }],
    a: '<p>修好了：<code>windows.rs</code> 第 88 行把 <code>String</code> 直接传给了 <code>join</code>。改成先借用再拼，Windows 目标能编过了，已提交到 <code>fix/windows-build</code>。</p>',
    ask: { cmd: 'git push origin fix/windows-build', d: '推上去之后，别人就能看到这个分支。' },
    tl: [T('think', 0, 4, 'Thinking'), T('explore', 4, 9, 'Explored 6 files'), T('run', 9, 50, 'cargo check', 'fail'), T('think', 50, 60, 'Thinking'), T('edit', 60, 61, 'Edited windows.rs'), T('run', 61, 99, 'cargo check'), T('think', 99, 104, 'Thinking'), T('run', 104, 104.2, 'git commit'), T('think', 104.2, 112, 'Writing the answer')] }] },
  c4: { c: 'mac', f: null, a: 'claude', t: '自己原创写一篇 800 字', tm: '9:12', st: 'done', turns: [g('自己原创写一篇 800 字的散文，题目自拟',
    '<h4>雨后的楼梯间</h4><p>雨停的时候，楼梯间的窗还开着一条缝。潮气从缝里挤进来，把台阶上的灰压得服服帖帖……</p><p>我常在这里站一会儿，听楼上的人把伞抖干，听楼下的门一开一合……</p><p class="muted small">全文 812 字</p>', 18.3)] },
  c5: { c: 'mac', f: null, a: 'claude', t: '给我说一下这个《岳阳楼记》', tm: 'Mon', st: 'done', turns: [g('给我说一下这个《岳阳楼记》',
    '<p>《岳阳楼记》是范仲淹在 1046 年应好友滕子京之请写的。前半写洞庭湖阴天和晴天两种景象，后半落到一句话：<b>“先天下之忧而忧，后天下之乐而乐。”</b></p><p>读的时候抓住这个转折：景是为了引出人的心情，心情又是为了引出这句志向。</p>', 9.6)] },
  c6: { c: 'bondi', f: 'dashboard', a: 'codex', t: 'Nightly data sync', tm: 'Yesterday', st: 'done', turns: [{
    u: '每天晚上 2 点把 dashboard 的数据同步一下，同步完告诉我新增了多少行', worked: 41,
    steps: [
      { k: 'run', v: 'Ran', o: 'python sync.py', m: '32 s', out: 'fetched 214 rows\nwrote data.csv (880 KB)' },
      { k: 'edit', v: 'Edited', o: 'data.csv', m: '+214', diff: ['bondi', 'b1', 'data.csv'] }],
    a: '<p>同步完成，新增 <b>214 行</b>。明晚 2:00 再跑一次。</p>',
    tl: [T('think', 0, 5, 'Thinking'), T('run', 5, 37, 'python sync.py'), T('edit', 37, 37.5, 'Edited data.csv'), T('think', 37.5, 41, 'Writing the answer')] }] },
  c7: { c: 'todo', f: 'workspace', a: 'puppy', t: '这里面有多少文件？', tm: '9:02', st: 'done', turns: [{
    u: '这里面有多少文件？', worked: 3.2, steps: [{ k: 'explore', v: 'Listed', o: '/workspace', m: '0.1 s' }],
    a: '<p>workspace 里有 6 个文件、2 个文件夹（不算隐藏文件）。</p>', tl: [T('think', 0, 1.1), T('explore', 1.1, 1.2, 'Listed /workspace'), T('think', 1.2, 3.2, 'Writing the answer')] }] },
  c8: { c: 'p44', f: 'site', a: 'claude', t: 'Landing page copy', tm: 'Tue', st: 'done', turns: [g('首页文案改短一点，三句话说清楚', '<p>改好了，三句话：……</p>', 22)] },
  c9: { c: 'p44', f: 'site', a: 'puppy', t: '压缩 images 文件夹', tm: 'Tue', st: 'done', turns: [g('把 images 里的图压到 200 KB 以内', '<p>压完了，12 张图从 6.1 MB 变成 1.9 MB。</p>', 31)] },
  c10: { c: 'p44', f: 'site', a: 'codex', t: 'Check broken links', tm: 'Mon', st: 'done', turns: [g('查一下网站里的坏链接', '<p>找到 2 个坏链接，已经修好。</p>', 27)] },
  c11: { c: 'p44', f: 'site', a: 'claude', t: 'Translate README', tm: 'Nov 30', st: 'done', turns: [g('把 README 翻成英文', '<p>翻好了，放在 README.en.md。</p>', 15)] },
  c12: { c: 'issues', f: 'puppy-issues', a: 'puppy', t: 'Triage new issues', tm: 'Nov 30', st: 'done', turns: [g('把新 issue 分一下类', '<p>7 个新 issue：3 个 bug，4 个需求，已打标签。</p>', 44)] },
  c13: { c: 'issues', f: 'puppy-issues', a: 'claude', t: 'Weekly issue report', tm: 'Nov 28', st: 'done', turns: [g('写本周 issue 周报', '<p>本周关了 11 个，新开 7 个。</p>', 36)] },
  c14: { c: 'studio', f: 'renders', a: 'codex', t: 'Render the demo video', tm: 'Sun', st: 'done', turns: [g('把 demo 视频导出成 1080p', '<p>导出好了：renders/demo-v3.mov。</p>', 412)] },
};

/* ================= history (cloud) and changes (local) ================= */
const COMMITS = {
  todo: [
    { id: 'k1', day: 'Today', tm: '9:38', a: 'claude', msg: 'Add weekly volume chart', chat: 'c2', files: [['M', '健身/page.js', 48, 6], ['M', '健身/我的健身.html', 12, 2], ['M', '健身/csv.js', 3, 0]] },
    { id: 'k2', day: 'Today', tm: '9:02', a: 'you', msg: 'Tidy README', files: [['M', 'README.md', 5, 9]] },
    { id: 'k3', day: 'Yesterday', tm: '21:14', a: 'claude', msg: 'Import workout CSV', files: [['A', '健身/csv.js', 214, 0]] },
    { id: 'k4', day: 'Yesterday', tm: '20:50', a: 'you', msg: 'Add 我的健身.html', files: [['A', '健身/我的健身.html', 40, 0]] },
    { id: 'k5', day: 'Dec 1', tm: '18:03', a: 'puppy', msg: 'Archive old notes', files: [['A', 'Archived/H.md', 31, 0], ['D', 'H.md', 0, 31]] },
    { id: 'k6', day: 'Dec 1', tm: '10:12', a: 'cloud', msg: 'Publish to cloud', files: [['A', 'Herb.md', 64, 0], ['A', 'README.md', 18, 0], ['A', 'Untitled.contextmap', 120, 0], ['A', 'all hands.md', 88, 0]] }],
  bondi: [
    { id: 'b1', day: 'Yesterday', tm: '2:00', a: 'codex', msg: 'Nightly sync 12-03', chat: 'c6', files: [['M', 'data.csv', 214, 0]] },
    { id: 'b2', day: 'Dec 2', tm: '2:00', a: 'codex', msg: 'Nightly sync 12-02', chat: 'c6', files: [['M', 'data.csv', 198, 0]] },
    { id: 'b3', day: 'Nov 30', tm: '16:40', a: 'you', msg: 'Add dashboard', files: [['A', 'index.html', 140, 0], ['A', 'sync.py', 96, 0]] }],
  p44: [
    { id: 'p1', day: 'Tue', tm: '15:20', a: 'puppy', msg: 'Compress images', chat: 'c9', files: [['M', 'images/hero.png', 0, 0]] },
    { id: 'p2', day: 'Tue', tm: '11:05', a: 'claude', msg: 'Shorter landing copy', chat: 'c8', files: [['M', 'index.html', 6, 14]] }],
  issues: [
    { id: 'i1', day: 'Dec 2', tm: '10:30', a: 'puppy', msg: 'Label new issues', chat: 'c12', files: [['M', 'agent-view/README.md', 9, 2]] }],
};
const CHANGES = { mac: [['M', 'src/app/sidebar.rs', 38, 12], ['M', 'Cargo.lock', 1, 1], ['A', 'notes/mobile.md', 12, 0]] };

/* ================= diffs and file bodies ================= */
const DIFFS = {
  '健身/page.js': [['@', '@@ -1,6 +1,48 @@', 1, 1], [' ', "import { rows } from './csv.js';"], ['-', "const list = document.querySelector('#list');"], ['-', 'rows.forEach(r => list.append(item(r)));'], ['+', 'const weeks = groupByWeek(rows);'], ['+', "const chart = document.querySelector('#chart');"], ['+', 'const max = Math.max(...weeks.map(w => w.volume));'], ['+', ''], ['+', 'for (const w of weeks) {'], ['+', "  const bar = document.createElement('i');"], ['+', '  bar.style.height = `${w.volume / max * 100}%`;'], ['+', '  bar.title = `${w.label} · ${w.volume} kg`;'], ['+', '  chart.append(bar);'], ['+', '}'], ['+', ''], ['+', 'function groupByWeek(rows) {'], ['+', '  const out = new Map();'], ['+', '  for (const r of rows) {'], ['+', '    const key = weekOf(r.date);'], ['+', '    const w = out.get(key) ?? { label: key, volume: 0 };'], ['+', '    w.volume += r.sets * r.reps * r.kg;'], ['+', '    out.set(key, w);'], ['+', '  }'], ['+', '  return [...out.values()];'], ['+', '}']],
  'src/platform/windows.rs': [['@', '@@ -84,8 +84,10 @@ fn data_dir(base: &Path, name: String) -> PathBuf {', 84, 84], [' ', '    if name.is_empty() {'], [' ', '        return base.to_path_buf();'], [' ', '    }'], ['-', '    let p = base.join(name);'], ['-', '    p'], ['+', '    let mut p = base.to_path_buf();'], ['+', '    p.push(&name);'], ['+', '    debug_assert!(p.starts_with(base));'], ['+', '    p'], [' ', '}']],
  'data.csv': [['@', '@@ -4812,0 +4813,214 @@', 4812, 4813], ['+', '2026-12-03,02:00,orders,1842'], ['+', '2026-12-03,02:00,visits,20417'], ['+', '2026-12-03,02:00,refunds,12'], ['+', '…（还有 211 行）']],
};
const genericDiff = (path, add, del) => [['@', `@@ -1,${Math.max(del, 1)} +1,${Math.max(add, 1)} @@`, 1, 1], ...Array.from({ length: Math.min(del, 3) }, (_, i) => ['-', `old line ${i + 1} of ${path}`]), ...Array.from({ length: Math.min(add, 5) }, (_, i) => ['+', `new line ${i + 1} of ${path}`]), ...(add > 5 ? [['+', `…（还有 ${add - 5} 行）`]] : [])];
const BODIES = {
  'todo:workspace/健身/我的健身.html': { kind: 'html' },
  'todo:workspace/README.md': { kind: 'md', html: '<h3>To-Do-List</h3><p>这台云电脑上放我自己的小工具：健身记录、读书笔记、待办。</p><ul><li><b>健身/</b>：每周训练量网页，数据在 csv.js</li><li><b>Archived/</b>：旧笔记</li><li><b>Herb.md</b>：草药清单</li></ul><p>Agent 改完会自动存一版，去 History 能看到每一次改了什么。</p>' },
  'todo:workspace/健身/page.js': { kind: 'code', lines: ["import { rows } from './csv.js';", '', 'const weeks = groupByWeek(rows);', "const chart = document.querySelector('#chart');", 'const max = Math.max(...weeks.map(w => w.volume));', '', 'for (const w of weeks) {', "  const bar = document.createElement('i');", '  bar.style.height = `${w.volume / max * 100}%`;', '  chart.append(bar);', '}'] },
  'todo:workspace/健身/csv.js': { kind: 'code', lines: ['export const rows = [', "  { date: '2026-12-03', lift: '卧推', sets: 5, reps: 5, kg: 60 },", "  { date: '2026-12-01', lift: '深蹲', sets: 5, reps: 5, kg: 80 },", "  { date: '2026-11-29', lift: '硬拉', sets: 3, reps: 5, kg: 100 },", '  // … 211 more', '];'] },
  'bondi:dashboard/sync.py': { kind: 'code', lines: ['import csv, requests', '', 'rows = requests.get(API, timeout=30).json()', "with open('data.csv', 'a') as f:", '    csv.writer(f).writerows(rows)', "print(f'fetched {len(rows)} rows')"] },
};

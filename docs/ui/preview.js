// Throwaway clickable mockup of the termi-play screen. Example data, no sound, no network.
// Run: node docs/ui/preview.js   (add visualizer, or visualizer fire, to open one straight away)
'use strict';
const sec = t => t.split(':').reduce((a, b) => a * 60 + +b, 0);
const two = n => String(Math.floor(n)).padStart(2, '0');
const fmt = s => s >= 3600 ? `${Math.floor(s / 3600)}:${two(s / 60 % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
// Text is measured in terminal cells. HARD marks text that needs more than one cell per character, or less.
const HARD = /[\u0300-\u036f\u0483-\u1fff\u200b-\u200f\u2e80-\ud7ff\uf900-\ufffd]|\p{Emoji_Presentation}|[\u{10000}-\u{10ffff}]/u;
const LOOSE = /[♪►◄▸▪╻•▌]/;
const WIDE = /[\u1100-\u115f\u2e80-\u303e\u3041-\ua4cf\ua960-\ua97f\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe6f\uff00-\uff60\uffe0-\uffe6\u{20000}-\u{3fffd}]/u;
const segmenter = new Intl.Segmenter();
const graphemes = t => HARD.test(t) ? [...segmenter.segment(t)].map(s => s.segment) : [...t];
const cell = g => /\ufe0f|\p{Emoji_Presentation}/u.test(g) ? 2 : Math.min(2, [...g].reduce((n, c) => n + (/[\p{Mn}\p{Me}\p{Cf}]/u.test(c) ? 0 : WIDE.test(c) ? 2 : 1), 0));
const width = t => HARD.test(t) ? graphemes(t).reduce((n, g) => n + cell(g), 0) : t.length;
const cut = (t, n) => { if (width(t) <= n) return t; if (n <= 0) return ''; let o = '', w = 0; for (const g of graphemes(t)) { w += cell(g); if (w > n - 1) break; o += g; } return o + '…'; };
const pad = (t, n) => t + ' '.repeat(Math.max(0, n - width(t)));
const parse = (src, s) => s.split('|').map(x => { const [t, a, d] = x.split(';'); return { src, t, a, d: sec(d) }; });
const SPT = parse('SP', "Nightcall;Kavinsky;4:18|Midnight City;M83;4:03|Resonance;HOME;3:32|The Less I Know the Better;Tame Impala;3:36|Instant Crush;Daft Punk;5:37|Genesis;Grimes;4:15|Redbone;Childish Gambino;5:26|Let It Happen;Tame Impala;7:47|Borderline;Tame Impala;3:57|Oblivion;Grimes;4:11|Digital Love;Daft Punk;4:58|Wait;M83;5:43|Starboy;The Weeknd;3:50|Electric Feel;MGMT;3:49|Kids;MGMT;5:02|Intro;The xx;2:07|Teardrop;Massive Attack;5:30|Roads;Portishead;5:02|Strobe;deadmau5;10:37|Shelter;Porter Robinson;3:38|Porcelain;Moby;4:01|Sunset Lover;Petit Biscuit;3:57|Open Eye Signal;Jon Hopkins;7:48|Innerbloom;RUFUS DU SOL;9:38|Cola;CamelPhat;3:43|Opus;Eric Prydz;9:03|Kiara;Bonobo;3:50|Cirrus;Bonobo;5:52|Awake;Tycho;4:43|A Walk;Tycho;5:16|Xtal;Aphex Twin;4:54|Archangel;Burial;3:58|Odessa;Caribou;5:15|Sun;Caribou;5:43|Two Weeks;Grizzly Bear;4:03|Space Song;Beach House;5:20|Myth;Beach House;4:18|Lost in Yesterday;Tame Impala;4:09|Breathe;Telepopmusik;4:39|Tadow;Masego, FKJ;5:01|Hyperballad;Bjork;5:21|Windowlicker;Aphex Twin;6:07");
const YTT = parse('YT', 'Come As You Are (Live);Nirvana;4:13|Come As You Are (Official Video);Nirvana;3:45|Come As You Are, acoustic cover;Example Channel;3:51|Kesariya;Arijit Singh;4:28|Lofi mix for studying;Example Channel;60:04|Live at the studio;Example Channel;24:30|केसरिया;अरिजीत सिंह;4:28|夜に駆ける;YOASOBI;4:21|Party mix 🎉;Example Channel;1:02:10');
const EXTRA = parse('SP', 'Come As You Are;Nirvana;3:38|Come As You Are (Remastered);Nirvana;3:39|Come As You Are;Crowder;4:39');
const GONE = { src: 'YT', t: 'Removed upload', a: 'Example Channel', d: 362, failed: true };
const LISTS = [['Liked songs', SPT.slice(8, 34)], ['Late drive', SPT], ['Focus', SPT.slice(16, 32)], ['Monsoon', SPT.slice(2, 14)],
  ['Saved tracks', YTT], ['Live sessions', [YTT[0], YTT[5]]], ['Lofi', [YTT[4]]]];
// Themes name roles, never places. bg/pane: surfaces. line: rules. track: unplayed bar. x: 256-colour overrides.
// Terminal has no colours of its own: it uses your terminal's text and background, with bold and reverse video.
const THEMES = [
  { name: 'Festival', note: 'Bright and colourful', bg: '#10121c', pane: '#151827', fg: '#eef0fa', dim: '#9a9fbb', line: '#484e69', track: '#6e759c', accent: '#ffc247', sp: '#4fe08a', yt: '#ff7d88', warn: '#ff9d57', sel: '#4e5287', selfg: '#ffffff', hues: '#ff7a6b #ffc247 #b5e04b #45e0c0 #6db8ff #d99bff' },
  { name: 'Amber', note: 'Warm charcoal', bg: '#16130f', pane: '#1c1814', fg: '#ece3d4', dim: '#a3968a', line: '#554c44', track: '#837669', accent: '#ffc35c', sp: '#b5f0a6', yt: '#f5806f', warn: '#f5a35a', sel: '#645645', selfg: '#fff6e6', hues: '#ff8f73 #ffc35c #c3cf6a #7fcfae #8fb8e0 #d6a0d6' },
  { name: 'Midnight', note: 'Deep blue, dark room', bg: '#0b1220', pane: '#0f1829', fg: '#dbe5f5', dim: '#8b9bb8', line: '#414f69', track: '#6a80aa', accent: '#7cc7ff', sp: '#a5f5c0', yt: '#ff7f96', warn: '#ffc078', sel: '#405677', selfg: '#ffffff', hues: '#ff8fa3 #ffcf70 #b6e388 #66e0d0 #7cc7ff #c3a6ff' },
  { name: 'Monsoon', note: 'Green-grey, soft', bg: '#121a18', pane: '#16211e', fg: '#d6e2dc', dim: '#8fa39b', line: '#44564e', track: '#668075', accent: '#e3d26f', sp: '#aef0c0', yt: '#ee8676', warn: '#f0aa6c', sel: '#446056', selfg: '#f7fffb', hues: '#f29a86 #e3d26f #a8d77a #6fd6b8 #86bfe6 #c9a9e0' },
  { name: 'Paper', note: 'Light, bright room', bg: '#f6f4ee', pane: '#eeebe2', fg: '#26241f', dim: '#656056', line: '#a9a497', track: '#7a7465', accent: '#7a3f00', sp: '#0a3d1b', yt: '#b0241c', warn: '#8a3d00', sel: '#ac9970', selfg: '#14120e', hues: '#a0200f #7a4d00 #3a5f00 #005f55 #0b4f94 #762b9c' },
  { name: 'High contrast', note: 'Strongest text', bg: '#000000', pane: '#000000', fg: '#ffffff', dim: '#d0d0d0', line: '#8c8c8c', track: '#8c8c8c', accent: '#ffe500', sp: '#6dff9c', yt: '#ff9a9a', warn: '#ffb84d', sel: '#ffffff', selfg: '#000000', hues: '#ff9c8f #ffe500 #b8ff4d #4dffe1 #8fcaff #e9b3ff' },
  { name: 'Terminal', note: 'Your own colours' },
];
for (const th of THEMES) (th.hues || '').split(' ').filter(Boolean).forEach((c, i) => { th[`h${i + 1}`] = c; });
const PLAIN = THEMES.length - 1;
const ROLE = { '': 'fg', s: 'sp', y: 'yt', a: 'accent', d: 'dim', b: 'fg', r: 'selfg', e: 'warn', l: 'line', k: 'track', h1: 'h1', h2: 'h2', h3: 'h3', h4: 'h4', h5: 'h5', h6: 'h6' };
const rgb = c => [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16));
const XTERM = [...Array(240)].map((_, i) => i < 216 ? [i / 36 | 0, (i / 6 | 0) % 6, i % 6].map(v => v && 55 + v * 40) : Array(3).fill(8 + 10 * (i - 216)));
const nearest = new Map();
const near = c => { if (!nearest.has(c)) nearest.set(c, near256(c)); return nearest.get(c); };
const near256 = c => { const a = rgb(c); let best = 0, d = Infinity; XTERM.forEach((b, i) => { const e = a.reduce((s, v, k) => s + (v - b[k]) ** 2, 0); if (e < d) { d = e; best = i; } }); return best + 16; };
const hex = a => '#' + a.map(v => Math.round(v).toString(16).padStart(2, '0')).join('');
const blend = (a, b, k) => { const x = rgb(a), y = rgb(b); return hex(x.map((v, i) => v + (y[i] - v) * k)); };
const STEPS = 24;
// Styles: one of ROLE; h1-h6, or H1-H6 in bold; C:role a filled label; m:a:b:k a mix, M in bold;
// g:k a fading row highlight; c:#hex an exact colour. depth is bits of colour: 24, 8, or less, where only Terminal is used.
const sgr = (theme, style, surface = 'bg', depth = 24, reveal = STEPS) => { const th = typeof theme === 'number' ? THEMES[theme] : theme, kind = style[0] || '', p = style.split(':');
  const bold = 'abrCMH'.includes(kind || ' ');
  if (kind === 'L') return p.length > 2 ? sgr(theme, `C:${p[1] === 'am' ? 'h1' : p[1]}`, surface, depth) : `1;${sgr(theme, `m:${p[1] === 'am' ? 'h1' : p[1]}:fg:0`, surface, depth)}`;
  if (!th.bg || depth < 8) return style === 'r' || kind === 'C' ? '1;7' : bold ? '1' : '0';
  let role = p.length > 1 ? null : ROLE[style.toLowerCase()], fg = role ? th[role] : th.fg, bg = style === 'r' ? th.sel : th[surface] || th.bg;
  if (kind === 'C') { fg = th.bg; bg = th[p[1]]; } else if (p.length === 4) fg = blend(th[p[1]], th[p[2]], p[3] / STEPS); else if (kind === 'g') bg = blend(bg, th.sel, p[1] / STEPS); else if (kind === 'c') fg = p[1];
  if (reveal < STEPS && style !== 'r' && kind !== 'C') { fg = blend(bg, fg, reveal / STEPS); role = null; }
  const code = (c, name) => depth >= 24 ? '2;' + rgb(c).join(';') : '5;' + (th.x?.[name] ?? near(c));
  return `${bold ? '1;' : ''}38;${code(fg, role)};48;${code(bg)}`; };
const codes = new WeakMap();
const code = (theme, style, surface = 'bg', depth = 24, reveal = STEPS) => { const th = typeof theme === 'number' ? THEMES[theme] : theme; let m = codes.get(th); if (!m) codes.set(th, m = new Map()); const k = `${style}|${surface}|${depth}|${reveal}`; let c = m.get(k); if (c === undefined) m.set(k, c = sgr(th, style, surface, depth, reveal)); return c; };
// A colour along the theme's six hues, for f from 0 to 1.
const rainbow = (f, b) => { const p = Math.max(0, Math.min(1, f)) * 5, i = Math.min(4, Math.floor(p)); return `${b ? 'M' : 'm'}:h${i + 1}:h${i + 2}:${Math.round((p - i) * STEPS)}`; };
// The same artist is always the same colour.
const artistHue = a => 'h' + ([...a].reduce((n, c) => (n * 31 + c.codePointAt(0)) >>> 0, 7) % 6 + 1);

const EIGHTH = '▁▂▃▄▅▆▇█', SPIN = '⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏';
// Made-up levels with a steady beat. The real player measures the sound it is already playing.
const level = (i, n, t, e) => { const f = i / n, beat = Math.exp(-(t % 500) / 125), off = Math.exp(-((t + 250) % 500) / 80), w = (a, b) => .5 + .5 * Math.sin(a + b);
  return Math.min(1, Math.max(0, (.06 + .7 * beat * (1 - f) ** 2 + .4 * off * f * w(i * 12.9, Math.floor(t / 500) * 3.1) + .4 * w(t / 310, i * .9) * w(t / 170, -i * 1.7) + .2 * w(i * 2.1, t / 900)) * e)); };
// A canvas of braille dots, 2 by 4 in each cell. text() writes normal characters over it.
const canvas = (w, h) => { const dots = new Uint8Array(w * h), ink = Array(w * h).fill(''), chars = Array(w * h).fill(null), BIT = [[1, 2, 4, 64], [8, 16, 32, 128]];
  const dot = (x, y, s) => { x = Math.round(x); y = Math.round(y); if (x < 0 || y < 0 || x >= w * 2 || y >= h * 4) return; const c = (y >> 2) * w + (x >> 1); dots[c] |= BIT[x & 1][y & 3]; ink[c] = s; };
  const line = (x0, y0, x1, y1, s) => { const n = Math.ceil(Math.max(Math.abs(x1 - x0), Math.abs(y1 - y0), 1)); for (let i = 0; i <= n; i++) dot(x0 + (x1 - x0) * i / n, y0 + (y1 - y0) * i / n, s); };
  const ring = (x, y, r, s, from = 0, to = Math.PI * 2) => { const n = Math.ceil(r * 7); for (let i = 0; i <= n; i++) { const a = from + (to - from) * i / n; dot(x + Math.cos(a) * r, y + Math.sin(a) * r, s); } };
  const text = (x, y, str, s) => { for (const g of graphemes(str)) { const n = HARD.test(g) ? cell(g) : 1; if (n && y >= 0 && y < h && x >= 0 && x + n <= w) { const p = y * w + x; chars[p] = g; ink[p] = s; if (n > 1) { chars[p + 1] = ''; ink[p + 1] = s; } } x += n; } };
  const lines = () => [...Array(h)].map((_, y) => { const o = []; for (let x = 0; x < w; x++) { const c = y * w + x, ch = chars[c] ?? (dots[c] ? String.fromCharCode(0x2800 + dots[c]) : ' '), s = ch === ' ' ? null : ink[c]; if (o.length && (s === null || o[o.length - 1][0] === s)) o[o.length - 1][1] += ch; else o.push([s || '', ch]); } return o; });
  return { dot, line, ring, text, lines }; };
const centre = (c, w, y, s, style) => { const x = cut(s, w - 2); c.text(Math.floor((w - width(x)) / 2), y, x, style); };
const VIS = [
  ['Bars', (w, h, { lv, peak: pk }) => { const c = canvas(w, h), n = Math.floor((w - 2) / 3), top = h - 1, half = Math.ceil(n / 2);
    for (let i = 0; i < n; i++) { const j = Math.abs(i - (n - 1) / 2), v = lv(j, half) * top, peak = pk(j, half) * top, x = 1 + i * 3;
      for (let y = 0; y < top; y++) { const fill = v - y; if (fill > .06) c.text(x, h - 1 - y, EIGHTH[Math.min(7, Math.floor(fill * 8))].repeat(2), rainbow(i / Math.max(1, n - 1))); }
      if (peak > v + .7) c.text(x, h - 1 - Math.floor(peak), '▁▁', 'd'); }
    return c.lines(); }],
  ['Scope', (w, h, { t, lv }) => { const c = canvas(w, h), mid = h * 2, amp = h * 1.9, loud = Math.min(1, lv(0, 6) * 1.1 + lv(3, 6) * .4);
    const wave = (x, t) => { const p = x / (w * 2), b = loud; return Math.sin(Math.PI * p) * b * (.55 * Math.sin(p * 19 + t / 90) + .3 * Math.sin(p * 43 - t / 60) + .15 * Math.sin(p * 97 + t / 35)) * amp; };
    for (let x = 0; x < w * 2; x += 4) c.dot(x, mid, 'l');
    for (const [lag, s] of [[90, 'l'], [45, 'k'], [0, 'a']]) { let y = mid + wave(0, t - lag); for (let x = 1; x < w * 2; x++) { const q = mid + wave(x, t - lag); c.line(x - 1, y, x, q, s === 'a' ? rainbow(Math.round(x / (w * 2) * 24) / 24, true) : s); y = q; } }
    return c.lines(); }],
  ['Meters', (w, h, { vu }) => { const c = canvas(w, h), half = Math.floor(w / 2), R = Math.min(half * 1.08, h * 2.9), base = Math.min(h * 4 - 10, h * 2 + R * .5), A = -Math.PI * .8, B = -Math.PI * .2;
    [0, 1].forEach(k => { const cx = half * (1 + 2 * k), v = Math.min(1, vu[k]), a = A + (B - A) * v, red = A + (B - A) * .78;
      for (const q of [R, R - 1]) { c.ring(cx, base, q, k ? 'h5' : 'h4', A, red); c.ring(cx, base, q, 'e', red, B); }
      for (let i = 0; i <= 10; i++) { const g = A + (B - A) * i / 10, hot = i > 7, l = i % 5 ? .88 : .78; c.line(cx + Math.cos(g) * R * l, base + Math.sin(g) * R * l, cx + Math.cos(g) * R, base + Math.sin(g) * R, hot ? 'e' : k ? 'h5' : 'h4'); }
      for (const o of [0, 1]) c.line(cx + o, base, cx + o + Math.cos(a) * R * .92, base + Math.sin(a) * R * .92, 'a'); for (const q of [1, 2, 3]) c.ring(cx, base, q, 'a');
      const at = (g, s, k) => c.text(Math.round((cx + Math.cos(g) * R * .62) / 2 - s.length / 2), Math.round((base + Math.sin(g) * R * .62) / 4), s, k); at(A, '-20', 'd'); at(B, '+3', 'e');
      c.text(Math.round(cx / 2) - 2, Math.min(h - 1, Math.floor(base / 4) + 2), ['left', 'right'][k], k ? 'H5' : 'H4'); });
    return c.lines(); }],
  ['Cassette', (w, h, { t, now, done }) => { const c = canvas(w, h), cw = Math.min(w * 2 - 4, h * 4 * 1.75), ch = Math.min(h * 4 - 2, cw / 1.6), x0 = w - cw / 2, y0 = h * 2 - ch / 2, x1 = x0 + cw - 1, y1 = y0 + ch - 1, ry = y0 + ch * .56, hub = ch * .085, most = ch * .27, spin = t / 420;
    for (const [a, b, d, g] of [[x0, y0, x1, y0], [x1, y0, x1, y1], [x1, y1, x0, y1], [x0, y1, x0, y0]]) c.line(a, b, d, g, 'h6');
    c.line(x0 + cw * .22, y1, x0 + cw * .27, y1 - ch * .11, 'd'); c.line(x0 + cw * .27, y1 - ch * .11, x1 - cw * .27, y1 - ch * .11, 'd'); c.line(x1 - cw * .27, y1 - ch * .11, x1 - cw * .22, y1, 'd');
    [[.3, 1 - done, 'h1'], [.7, done, 'h5']].forEach(([p, left, hue]) => { const cx = x0 + cw * p, r = Math.sqrt(hub * hub * 2.2 + (most * most - hub * hub * 2.2) * left); for (let q = hub + 2; q < r; q += 2) c.ring(cx, ry, q, `m:line:${hue}:12`); c.ring(cx, ry, r, hue); c.ring(cx, ry, hub, 'b');
      for (let i = 0; i < 3; i++) { const g = spin + i * Math.PI / 3; c.line(cx - Math.cos(g) * hub, ry - Math.sin(g) * hub, cx + Math.cos(g) * hub, ry + Math.sin(g) * hub, 'b'); } });
    const room = Math.floor(cw / 2) - 4, y = Math.floor((y0 + ch * .13) / 4), name = cut(now.t, room); centre(c, w, y, name, 'H2'); if (h >= 14) centre(c, w, y + 1, cut(now.a, room), 'd');
    return c.lines(); }],
  ['Rain', (w, h, { t, lv }) => { const c = canvas(w, h), H = h * 4, n = Math.floor(w * 1.8), rnd = i => { const v = Math.sin(i * 127.1) * 43758.5453; return v - Math.floor(v); };
    for (let i = 0; i < n; i++) { const speed = .035 + rnd(i) * .05, span = H + 20, y = (t * speed + rnd(i + .5) * span) % span, x = rnd(i + .25) * w * 2, long = 3 + rnd(i + .75) * 6; if (rnd(i + .9) > .55) continue;
      c.line(x, y - long, x, Math.min(y, H - 7), speed > .05 ? rainbow(Math.round(x / (w * 2) * 12) / 12) : 'd'); }
    for (let i = 0; i < Math.floor(w / 9); i++) { const v = lv(i, Math.floor(w / 9)), cx = 9 + i * 18, r = 1 + v * 8; for (let g = 0; g < 24; g++) c.dot(cx + Math.cos(g / 24 * Math.PI * 2) * r, H - 4 + Math.sin(g / 24 * Math.PI * 2) * r * .45, v > .45 ? rainbow(cx / (w * 2), true) : `m:line:h${1 + i % 6}:12`); }
    return c.lines(); }],
  ['Mirror', (w, h, { lv }) => { const c = canvas(w, h), mid = h * 2, n = Math.floor(w / 2), half = Math.ceil(n / 2);
    for (let i = 0; i < n; i++) { const v = lv(Math.abs(i - (n - 1) / 2), half) * (mid - 2), s = rainbow(Math.abs(i / (n - 1) * 2 - 1), true); for (let x = 0; x < 3; x++) { c.line(i * 4 + x, mid - 1 - v, i * 4 + x, mid - 1, s); c.line(i * 4 + x, mid, i * 4 + x, mid + v * .7, s); } }
    return c.lines(); }],
  ['Sunburst', (w, h, { t, lv }) => { const c = canvas(w, h), R = Math.min(w, h * 2) - 1, hub = R * (.3 + lv(1, 12) * .08), n = Math.max(40, Math.min(120, Math.round(R * 1.6))), turn = t / 9000;
    for (let i = 0; i < n; i++) { const f = i / n, v = lv(Math.abs(f * 2 - 1) * 23, 24), a = (f + turn) * Math.PI * 2 - Math.PI / 2, far = hub + 2 + Math.min(1, v * 1.5) * (R - hub - 2), s = rainbow(Math.round(Math.abs(f * 2 - 1) * 20) / 20, true); c.line(w + Math.cos(a) * (hub + 2), h * 2 + Math.sin(a) * (hub + 2), w + Math.cos(a) * far, h * 2 + Math.sin(a) * far, s); }
    c.ring(w, h * 2, hub, 'a'); return c.lines(); }],
  ['Ripples', (w, h, { past, drift }) => { const c = canvas(w, h), far = Math.hypot(w, h * 2), step = Math.max(4, far / 30);
    for (let r = drift * step + 1, k = 0; r < far; r += step, k++) { const bass = n => { const b = past(n); return b ? b[2] * .6 + b[8] * .4 : 0; }, v = bass(k); if (v < .2 || v < bass(k - 1) || v <= bass(k + 1)) continue; // one ring for each beat
      const s = rainbow(Math.round(r / far * 12) / 12, v > .5); for (let q = 0; q < 2 + Math.round(v * 5); q++) c.ring(w, h * 2, r + q * .8, s); }
    return c.lines(); }],
  ['Waterfall', (w, h, { past }) => { const c = canvas(w, h), n = Math.floor(w / 2);
    for (let y = 0; y < h; y++) { const b = past(h - 1 - y); if (!b) continue; for (let i = 0; i < n; i++) { const v = b[Math.floor(i / n * 64)], k = Math.min(4, Math.floor(v * 7)); if (k > 0) c.text(i * 2, y, ' ░▒▓█'[k].repeat(2), rainbow(Math.round((1 - Math.min(1, v * 1.25)) * 10) / 10)); } }
    return c.lines(); }],
  ['Stars', (w, h, { t, lv }) => { const c = canvas(w, h), n = Math.min(260, Math.floor(w * h / 14)), push = lv(0, 6), rnd = i => { const v = Math.sin(i * 91.7) * 43758.5453; return v - Math.floor(v); };
    for (let i = 0; i < n; i++) { const z = 1 - (t / 4200 + rnd(i)) % 1, a = rnd(i + .3) * Math.PI * 2, d = (.08 + rnd(i + .6) * .5) * w, p = q => [w + Math.cos(a) * d / q, h * 2 + Math.sin(a) * d * .6 / q], [x, y] = p(z + .05), [u, v] = p(z + .07 + push * .06); if (x < 0 || y < 0 || x >= w * 2 || y >= h * 4) continue;
      c.line(u, v, x, y, z > .7 ? 'k' : z > .45 ? 'd' : rainbow(Math.round(rnd(i + .8) * 10) / 10, z < .25)); }
    return c.lines(); }],
  ['Fire', (w, h, { t, lv }) => { const c = canvas(w, h), T = Math.floor(t / 50), n = Math.max(2, Math.floor(w / 6)), wave = (x, y) => .5 + .5 * Math.sin(x * .55 + Math.sin(y * .5 + T * .31) * 1.6) * Math.cos(x * .23 - T * .17 + y * .35);
    for (let x = 0; x < w; x++) { const f = x / w * (n - 1), i = Math.floor(f), v = lv(i, n) * (1 - f + i) + lv(i + 1, n) * (f - i), tall = h * (.15 + v * .95);
      for (let y = 0; y < h; y++) { const heat = (1 - y / tall) * (.55 + .75 * wave(x, y + T * .6)); if (heat < .12 || v < .02) continue; c.text(x, h - 1 - y, '░▒▓█'[Math.min(3, Math.floor(heat * 4.4))], heat > .7 ? 'h2' : heat > .4 ? 'm:h1:h2:12' : 'h1'); } }
    return c.lines(); }],
  ['Vinyl', (w, h, { t, lv, now, done }) => { const c = canvas(w, h), R = Math.min(h * 2 - 2, w * .62), cx = w - R * .18, cy = h * 2, spin = t / 900, lab = R * .34;
    for (let r = R - 3, k = 0; r > lab + 2; r -= 4, k++) c.ring(cx, cy, r, lv(k, Math.max(2, Math.floor(R / 6))) > .5 ? rainbow(Math.round((r - lab) / (R - lab) * 8) / 8) : 'l'); for (const q of [R, R - 1]) c.ring(cx, cy, q, 'h6');
    for (const o of [0, Math.PI]) for (let q = -3; q <= 3; q++) { const a = spin + o + q * .035; c.line(cx + Math.cos(a) * (lab + 3), cy + Math.sin(a) * (lab + 3), cx + Math.cos(a) * (R - 3), cy + Math.sin(a) * (R - 3), 'd'); }
    for (let r = lab; r > 2; r -= 2) c.ring(cx, cy, r, 'h1', spin, spin + Math.PI); for (let r = lab; r > 2; r -= 2) c.ring(cx, cy, r, 'h2', spin + Math.PI, spin + Math.PI * 2); c.ring(cx, cy, 1, 'b');
    const px = cx + R * 1.22, py = cy - R * .8, reach = R - 4 - (R - lab - 8) * done, a = .15 + done * .2, nx = cx + Math.cos(a) * reach, ny = cy + Math.sin(a) * reach; for (const o of [0, 1]) { c.line(px + o, py, px + o, cy - R * .1, 'b'); c.line(px + o, cy - R * .1, nx + o, ny, 'b'); } for (const q of [2, 3, 4]) c.ring(px, py, q, 'a');
    return c.lines(); }],
  ['Skyline', (w, h, { t, lv, peak }) => { const c = canvas(w, h), rnd = i => { const v = Math.sin(i * 53.3) * 43758.5453; return v - Math.floor(v); }, wide = 7, n = Math.floor(w / wide), side = Math.floor((w - n * wide) / 2);
    for (let i = 0; i < Math.floor(w / 5); i++) c.dot(rnd(i + .1) * w * 2, rnd(i + .2) * h * 1.6, (Math.floor(t / 400) + i) % 7 ? 'k' : 'b');
    for (let i = 0; i < n; i++) { const v = lv(i, n), tall = Math.max(2, Math.round(h * (.2 + rnd(i) * .2 + v * .55))), x = side + i * wide, s = rainbow(i / Math.max(1, n - 1)), lit = Math.round(v * 1.3 * tall);
      c.text(x, h - tall, '▄'.repeat(wide - 1), s); if (peak(i, n) > .6) c.text(x + 2, h - tall - 1, '╻', 'e');
      for (let y = 1; y < tall; y++) { c.text(x, h - y, '▌', s); c.text(x + wide - 2, h - y, '▐', s); for (const o of [1, 3]) c.text(x + o, h - y, '▪', y <= lit && rnd(i * 31 + y * 7 + o) > .25 ? 'H2' : 'l'); } }
    return c.lines(); }],
];
// ---- service logos, drawn as shapes in a 1 by 1 square (x across, y down) and sent as sixel images ----
const near2 = (px, py, x, y) => Math.hypot(px - x, py - y);
const roundBox = (x, y, x0, y0, x1, y1, r) => { const dx = Math.max(x0 + r - x, 0, x - (x1 - r)), dy = Math.max(y0 + r - y, 0, y - (y1 - r)); return Math.hypot(dx, dy) <= r && x >= x0 && x <= x1 && y >= y0 && y <= y1; };
const arc = (x, y, half, top, sag, thick) => { const r = (half * half + sag * sag) / (2 * sag), d = near2(x, y, .5 - .01, top + r); return Math.abs(d - r) < thick && Math.abs(x - .49) <= half && y < top + sag + thick; };
const LOGO = {
  sp: (x, y) => near2(x, y, .5, .5) > .49 ? null : arc(x, y, .29, .29, .085, .042) || arc(x, y, .245, .455, .072, .036) || arc(x, y, .2, .61, .058, .03) ? [18, 18, 18] : [30, 215, 96],
  yt: (x, y) => !roundBox(x, y, .01, .15, .99, .85, .17) ? null : x > .39 && x < .67 && Math.abs(y - .5) < (.67 - x) * .6 ? [255, 255, 255] : [255, 0, 0],
  am: (x, y) => { if (!roundBox(x, y, .02, .02, .98, .98, .22)) return null; const k = y, top = y > .2 + (.72 - x) * .17 && y < .33 + (.72 - x) * .17 && x > .36 && x < .74, stems = (Math.abs(x - .39) < .035 && y > .27 && y < .7) || (Math.abs(x - .71) < .035 && y > .22 && y < .63), heads = Math.hypot((x - .325) / .105, (y - .71) / .085) < 1 || Math.hypot((x - .645) / .105, (y - .64) / .085) < 1; return top || stems || heads ? [255, 255, 255] : [251, 92 - 56 * k | 0, 116 - 50 * k | 0]; } };
const drawn = new Map();
// A picture w by full dots on a bg colour, cut to the h dots that start at y0, so each screen row holds its own slice.
const sixel = (name, w, full, bg, y0 = 0, h = full) => { const key0 = `${name}|${w}|${full}|${bg}|${y0}`; if (drawn.has(key0)) return drawn.get(key0);
  const at = LOGO[name], N = 4, pix = [], pal = new Map();
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const c = [0, 0, 0]; let hit = 0; for (let j = 0; j < N; j++) for (let i = 0; i < N; i++) { const side = Math.min(w, full) - (full > 24 ? 2 : 1), p = at((x + (i + .5) / N - (w - side) / 2) / side, (y + y0 + (j + .5) / N - (full - side) / 2) / side); if (p) hit++; (p || bg).forEach((v, k) => { c[k] += v; }); }
    if (!hit) { pix.push(-1); continue; } const key = c.map(v => Math.round(v / N / N / 255 * 20) * 5).join(';'); if (!pal.has(key)) pal.set(key, pal.size); pix.push(pal.get(key)); }
  let o = `\x1bP0;1;0q"1;1;${w};${h}`; for (const [k, i] of pal) o += `#${i};2;${k}`;
  for (let y = 0; y < h; y += 6) { const row = [...pal.values()].map(i => { let s = '', any = false; for (let x = 0; x < w; x++) { let b = 0; for (let k = 0; k < 6 && y + k < h; k++) if (pix[(y + k) * w + x] === i) b |= 1 << k; if (b) any = true; s += String.fromCharCode(63 + b); } return any && `#${i}${s}`; }).filter(Boolean); o += row.join('$') + '-'; }
  if (drawn.size > 600) drawn.clear();
  o = o.replace(/-$/, '') + '\x1b\\'; drawn.set(key0, o); return o; };
// ---- song covers ----
// The mockup looks covers up by title and artist. The real player gets them from Spotify and YouTube with each song.
const COVER = new Map(), coverKey = tr => `${tr.t}|${tr.a}`, plainName = s => s.toLowerCase().replace(/\(.*?\)|,.*$/g, '').replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
// A small PNG reader: 8-bit, not interlaced, which is what the cover service sends. Anything else gives null.
const readPng = b => { if (b.length < 33 || b.readUInt32BE(0) !== 0x89504e47) return null; const w = b.readUInt32BE(16), h = b.readUInt32BE(20), kind = b[25], n = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 }[kind]; if (!w || !h || w > 512 || h > 512 || b[24] !== 8 || b[28] || !n) return null;
  const parts = []; let pal = null; for (let p = 8; p + 12 <= b.length;) { const len = b.readUInt32BE(p), type = b.toString('latin1', p + 4, p + 8); if (type === 'IDAT') parts.push(b.subarray(p + 8, p + 8 + len)); if (type === 'PLTE') pal = b.subarray(p + 8, p + 8 + len); p += 12 + len; }
  const row = w * n, raw = require('zlib').inflateSync(Buffer.concat(parts), { maxOutputLength: (row + 1) * h }), o = Buffer.alloc(row * h), rgb3 = new Uint8Array(w * h * 3);
  for (let y = 0; y < h; y++) { const f = raw[y * (row + 1)]; for (let x = 0; x < row; x++) { const i = y * row + x, a = x >= n ? o[i - n] : 0, u = y ? o[i - row] : 0, c = x >= n && y ? o[i - row - n] : 0, e = a + u - c, pa = Math.abs(e - a), pb = Math.abs(e - u), pc = Math.abs(e - c);
    o[i] = raw[y * (row + 1) + 1 + x] + [0, a, u, (a + u) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? u : c][f]; } }
  for (let i = 0; i < w * h; i++) for (let k = 0; k < 3; k++) rgb3[i * 3 + k] = kind === 3 ? pal[o[i] * 3 + k] : n < 3 ? o[i * n] : o[i * n + k];
  return { w, h, rgb: rgb3, sized: new Map() }; };
const COVERS = []; // pictures by number; number 0 means none
const keepCover = (tr, pic) => { COVERS.push(pic); COVER.set(coverKey(tr), COVERS.length); if (COVERS.length > 40) COVERS[COVERS.length - 41] = null; };
const fetchCover = async tr => { const key = coverKey(tr); if (COVER.has(key) || tr.failed) return false; COVER.set(key, 0);
  try { const get = u => fetch(u, { signal: AbortSignal.timeout(8000) }), r = await get(`https://itunes.apple.com/search?media=music&entity=song&limit=10&term=${encodeURIComponent(`${plainName(tr.t)} ${tr.a}`)}`); if (!r.ok) throw Error(r.status);
    const t = plainName(tr.t), a = plainName(tr.a), hit = ((await r.json()).results || []).filter(s => plainName(s.trackName || '') === t && plainName((s.artistName || '').replace(/,/g, ' ')).includes(a)).sort((p, q) => p.trackName.length - q.trackName.length)[0]; if (!hit) return false;
    const u = new URL(String(hit.artworkUrl100).replace(/\/[^/]*$/, '/120x120bb.png')); if (u.protocol !== 'https:' || !u.hostname.endsWith('.mzstatic.com')) return false;
    const img = await get(u), pic = img.ok && readPng(Buffer.from(await img.arrayBuffer())); if (!pic) return false; keepCover(tr, pic); return true;
  } catch { setTimeout(() => { if (!COVER.get(key)) COVER.delete(key); }, 30000).unref(); return false; } };
const coverAt = (id, n) => { const c = COVERS[id - 1]; if (!c) return null; if (c.sized.has(n)) return c.sized.get(n); const o = new Float32Array(n * n * 3);
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) { const x0 = Math.floor(x * c.w / n), x1 = Math.max(x0 + 1, Math.floor((x + 1) * c.w / n)), y0 = Math.floor(y * c.h / n), y1 = Math.max(y0 + 1, Math.floor((y + 1) * c.h / n)); for (let k = 0; k < 3; k++) { let s = 0; for (let j = y0; j < y1; j++) for (let i = x0; i < x1; i++) s += c.rgb[(j * c.w + i) * 3 + k]; o[(y * n + x) * 3 + k] = s / (x1 - x0) / (y1 - y0); } }
  c.sized.set(n, o); return o; };
// One screen row of a cover, mixed k (0 to 1) of the way from the cover before it, or from the background.
const coverSixel = (id, old, k, w, full, bg, y0, h) => { const key = `c|${id}|${old}|${k}|${w}|${full}|${bg}|${y0}`; if (drawn.has(key)) return drawn.get(key); const n = Math.min(w, full), A = coverAt(id, n), B = k < 1 && old ? coverAt(old, n) : null, left = (w - n) >> 1, top = (full - n) >> 1, pts = []; if (!A) return '';
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const q = y + y0 - top, p = x - left; if (p < 0 || q < 0 || p >= n || q >= n) continue; const i = (q * n + p) * 3, c = [0, 1, 2].map(m => A[i + m] * k + (B ? B[i + m] : bg[m]) * (1 - k)); c.at = y * w + x; pts.push(c); }
  // Split the colours into 64 groups, always cutting the widest one in half.
  const span = g => { let best = 0, axis = 0; for (let m = 0; m < 3; m++) { let lo = 255, hi = 0; for (const c of g) { if (c[m] < lo) lo = c[m]; if (c[m] > hi) hi = c[m]; } if (hi - lo > best) { best = hi - lo; axis = m; } } return { g, best, axis }; }, sets = [span(pts)];
  while (sets.length < 64) { let i = 0; sets.forEach((s, j) => { if (s.best > sets[i].best) i = j; }); const s = sets[i]; if (s.best < 4) break; s.g.sort((a, b) => a[s.axis] - b[s.axis]); const mid = s.g.length >> 1; sets.splice(i, 1, span(s.g.slice(0, mid)), span(s.g.slice(mid))); }
  const pix = new Int16Array(w * h).fill(-1); let o = `\x1bP0;1;0q"1;1;${w};${h}`; sets.forEach(({ g }, i) => { const c = [0, 1, 2].map(m => Math.round(g.reduce((s, p) => s + p[m], 0) / Math.max(1, g.length) / 2.55)); o += `#${i};2;${c.join(';')}`; for (const p of g) pix[p.at] = i; });
  for (let y = 0; y < h; y += 6) { const use = new Map(); for (let j = 0; j < 6 && y + j < h; j++) for (let x = 0; x < w; x++) { const i = pix[(y + j) * w + x]; if (i < 0) continue; if (!use.has(i)) use.set(i, new Uint8Array(w)); use.get(i)[x] |= 1 << j; }
    o += [...use].map(([i, b]) => { let s = '', x = 0; while (x < w) { let e = x + 1; while (e < w && b[e] === b[x]) e++; const ch = String.fromCharCode(63 + b[x]); s += e - x > 3 ? `!${e - x}${ch}` : ch.repeat(e - x); x = e; } return `#${i}${s}`; }).join('$') + '-'; }
  if (drawn.size > 600) drawn.clear(); o = o.replace(/-$/, '') + '\x1b\\'; drawn.set(key, o); return o; };
const ABOUT = ['Low to high notes, from the floor', 'The shape of the sound', 'Two needle dials, left and right', 'Tape that winds as the song plays', 'Rainfall with a splash on each beat', 'Bars from the middle, up and down', 'Rays around a turning circle', 'A ring for every beat', 'The last few seconds as a colour map', 'Flying through stars', 'Flames that rise with the music', 'A record that spins as the song plays', 'A city that lights up'];
// ---- equalizer: ten bands, each from -12 to +12 dB ----
const HZ = ['31 Hz', '62 Hz', '125 Hz', '250 Hz', '500 Hz', '1 kHz', '2 kHz', '4 kHz', '8 kHz', '16 kHz'], MAXVOL = 200;
const PRESETS = { Flat: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 'Bass boost': [7, 6, 5, 3, 1, 0, 0, 0, 0, 0], 'Treble boost': [0, 0, 0, 0, 0, 1, 3, 5, 6, 7], Vocal: [-3, -2, -1, 1, 4, 5, 4, 2, 0, -1], Electronic: [6, 5, 2, 0, -2, 1, 0, 2, 5, 6], Rock: [5, 4, 2, -1, -2, -1, 2, 4, 5, 5], Acoustic: [3, 3, 2, 1, 2, 1, 2, 3, 3, 2], 'Late night': [-6, -4, -2, 0, 2, 3, 3, 2, 0, -2] };
function create({ depth = 24 } = {}) {
  const S = { focus: 1, mode: 'tracks', list: 1, sel: [1, 1, 0], off: [0, 0, 0], added: [GONE, YTT[0], YTT[3]], fwd: [], all: false, ctx: { list: 1, order: LISTS[1][1].map((_, i) => i), pos: 0 },
    now: SPT[0], cur: { tr: SPT[0], list: 1, idx: 0 }, at: 112, hist: [], paused: false, ended: false, vol: 70, muted: false, shuffle: false, repeat: 0, pending: null, prep: { tr: YTT[0], s: 9 },
    text: '', typing: '', fresh: false, asked: -9999, online: true, place: null, acct: { sp: true, yt: false }, msg: '', bad: false, msgAt: 0, ask: '', undo: [], clicked: { t: 0, tr: null }, quit: false, hits: [], click: null, W: 120, H: 28,
    theme: depth < 8 ? PLAIN : 0, saved: depth < 8 ? PLAIN : 0, stack: [], t: 0, vt: 0, acc: 0, energy: 1, fx: 0, vis: 0, visSaved: 0, wide: false, fade: null, flash: null, changed: -9999, band: new Float64Array(64), peak: new Float64Array(64), hold: new Float64Array(64), vu: [0, 0], swing: [0, 0], past: [], pastAt: 0, shown: 112, view: -9999, trails: [], glide: [0, 0, 0], place0: '', vol0: 70, eq: { on: false, name: 'Flat', gain: [...PRESETS.Flat], mine: null }, eq0: [...PRESETS.Flat], lineAt: -9999, line: 1, visAt: -9999, visWas: 0, art: { id: 0, old: 0, at: -9999 } };
  const small = () => S.W < 56 || S.H < 18;
  // Messages have their own line. Notes go after a few seconds; errors stay until you do something.
  const say = (m, bad = false) => { S.msg = m; S.bad = bad; S.msgAt = S.t; };
  const ask = (k, m) => { say(m); S.ask = k; };
  const hush = () => { S.msg = ''; S.ask = ''; };
  const count = (n, one) => `${n} ${one}${n === 1 ? '' : 's'}`;
  const remember = f => { S.undo.push(f); if (S.undo.length > 50) S.undo.shift(); };

  // ---- layout: which panes are on screen, and how wide ----
  // Wide windows show library, list and up next. Medium ones show the list beside one of the others. Narrow ones show one at a time.
  const slots = () => { const W = S.W;
    if (W >= 120) { const L = W >= 200 ? 24 : W >= 160 ? 22 : 20, R = W >= 200 ? 64 : W >= 160 ? 58 : 40; return [[0, L], [1, W - L - R - 2], [2, R]]; }
    return W >= 84 ? [[1, W - 37], [S.focus === 0 ? 0 : 2, 36]] : [[S.focus, W]]; };
  const widthOf = p => (slots().find(s => s[0] === p) || [p, S.W >= 84 ? 36 : S.W])[1];
  const body = () => S.H - 9;
  const stageRows = () => S.W < 84 ? 0 : body() >= 20 ? Math.floor(body() * .42) : 5;
  const stageSeen = () => S.wide || (stageRows() > 0 && slots().some(s => s[0] === 2));
  const view = p => body() - 3 - (p === 2 ? stageRows() : 0);

  // ---- queue ----
  const seq = l => LISTS[l][1].map((_, i) => i);
  const ctxTracks = () => LISTS[S.ctx.list][1];
  const upcoming = () => S.ctx.order.slice(S.ctx.pos + 1).map((i, k) => ({ tr: ctxTracks()[i], pos: S.ctx.pos + 1 + k, idx: i }));
  // The queue cursor belongs to a track, not a row number, so it stays put when the queue changes.
  const idOf = r => r && (r.act ? 'more' : r.q !== undefined ? r.tr : r.f || `${S.ctx.list}:${r.idx}`);
  const held = f => (...a) => { const id = idOf(current(2)), n = S.sel[2]; f(...a); const all = rows(2), i = picks(2).findIndex(k => idOf(all[k]) === id); S.sel[2] = i >= 0 ? i : n; reveal(2); };
  const setCtx = (list, idx) => { if (list !== S.ctx.list) { S.ctx = { list, order: seq(list), pos: idx }; if (S.shuffle) shuffleRest(); } else S.ctx.pos = S.ctx.order.indexOf(idx); };
  const set = (tr, paused) => { S.now = tr; S.cur = { tr, list: S.ctx.list, idx: S.ctx.order[S.ctx.pos] }; S.changed = S.t; S.at = 0; S.paused = paused; S.pending = null; S.ended = false; };
  const begin = held((tr, commit, paused = false) => { S.hist.push(S.cur); if (S.hist.length > 100) S.hist.shift(); commit(); set(tr, paused); });
  const need = tr => tr.src === 'YT' ? 3 : 1;
  const ready = tr => S.prep.tr === tr && S.prep.s >= need(tr);
  const launch = (tr, commit) => { if (tr.src === 'YT' && !ready(tr)) S.pending = { tr, commit, n: 0, hold: false }; else begin(tr, commit); };
  const play = (tr, commit = () => {}) => {
    if (tr.failed) return say(`${cut(tr.t, 30)} can't be played because YouTube no longer has it. Press x to remove it.`, true);
    if (!S.online) return say(`You're offline, so ${cut(tr.t, 30)} can't start. Songs resume when you reconnect.`, true);
    launch(tr, () => { S.fwd = []; commit(); }); };
  const goBackTo = f => ({ tr: f.tr, commit: () => { S.fwd = S.fwd.slice(0, S.fwd.indexOf(f)); setCtx(f.list, f.idx); } });
  // The one rule for what plays next. The Next line and the player both use it.
  const nextUp = () => {
    if (S.fwd.length) return goBackTo(S.fwd[S.fwd.length - 1]);
    const tr = S.added.find(t => !t.failed); if (tr) return { tr, commit: () => { S.added = S.added.filter(t => t !== tr); } };
    const u = upcoming()[0]; if (u) return { tr: u.tr, commit: () => { const o = S.ctx.order; o.splice(o.indexOf(u.idx), 1); o.splice(S.ctx.pos + 1, 0, u.idx); S.ctx.pos++; } };
    return S.repeat === 2 ? { tr: ctxTracks()[S.ctx.order[0]], commit: () => { S.ctx.pos = 0; } } : null; };
  const next = held((auto = false) => {
    if (S.pending) { S.pending.commit(); S.pending = null; } // skip the one that was starting
    if (!S.online) { if (auto) { S.paused = true; S.at = S.now.d; } return say("You're offline, so the next song can't start.", true); }
    const u = nextUp(); if (u) return launch(u.tr, u.commit);
    S.paused = true; S.at = S.now.d; S.ended = true; say(`The queue has finished. Press space to play ${LISTS[S.ctx.list][0]} again.`); });
  // Going back remembers the songs you left, so next returns to them in order.
  const prev = held(() => {
    if (S.pending) { S.pending = null; return say('Cancelled.'); }
    if (S.at > 3 || !S.hist.length) { S.at = 0; S.ended = false; return S.hist.length ? undefined : say('This is the first song you played.'); }
    const cur = S.cur, h = S.hist.pop(); setCtx(h.list, h.idx); const u = upcoming()[0];
    if (S.fwd.length || cur.list !== h.list || cur.tr !== (u && u.tr)) { S.fwd.push(cur); S.prep = { tr: cur.tr, s: 9 }; }
    set(h.tr, false); });
  const cancel = () => { S.pending = null; if (S.at >= S.now.d) { S.paused = true; say('Cancelled. Press space to carry on with the queue.'); } else say(`Cancelled. ${cut(S.now.t, 40)} keeps playing.`); };
  const toggle = () => {
    if (S.pending) { S.pending.hold = !S.pending.hold; if (S.at < S.now.d) S.paused = S.pending.hold; return say(S.pending.hold ? `${cut(S.pending.tr.t, 30)} will start paused.` : `${cut(S.pending.tr.t, 30)} will play when it is ready.`); }
    if (S.ended) { const l = S.ctx.list; begin(ctxTracks()[S.ctx.order[0]], () => { S.ctx.pos = 0; }); return say(`Playing ${LISTS[l][0]} again from the start.`); }
    S.paused = !S.paused; };
  const shuffleRest = () => { const o = S.ctx.order, a = S.ctx.pos + 1; for (let i = o.length - 1; i > a; i--) { const j = a + Math.floor(Math.random() * (i - a + 1)); [o[i], o[j]] = [o[j], o[i]]; } };
  const toggleShuffle = held(() => { S.shuffle = !S.shuffle; if (S.shuffle) { shuffleRest(); return say(`Shuffle on. The rest of ${LISTS[S.ctx.list][0]} is in a new order.`); } const c = S.ctx.order[S.ctx.pos]; S.ctx.order = seq(S.ctx.list); S.ctx.pos = c; say('Shuffle off.'); });
  const toggleRepeat = () => { S.repeat = (S.repeat + 1) % 3; say(['Repeat off.', 'Repeating this song.', `Repeating ${LISTS[S.ctx.list][0]}.`][S.repeat]); };
  const add = held((tr, first) => { const c = { ...tr }; if (first) S.added.unshift(c); else S.added.push(c); S.flash = { tr: c, t: S.t }; remember(() => { S.added = S.added.filter(t => t !== c); return `Took ${cut(tr.t, 40)} out of the queue.`; }); say(`${first ? 'Playing next' : 'Added to the queue'}: ${cut(tr.t, 50)}. Press u to undo.`); });
  const remove = held(tr => { const at = S.added.indexOf(tr); if (at < 0) return; S.added.splice(at, 1); remember(() => { S.added.splice(Math.min(at, S.added.length), 0, tr); return `Put back ${cut(tr.t, 40)}.`; }); say(`Removed ${cut(tr.t, 50)}. Press u to undo.`); });
  // A double-click on + or x counts once.
  const once = (tr, f) => () => { const again = Date.now() - S.clicked.t < 450 && (f === remove || S.clicked.tr === tr); if (again) return; S.clicked = { t: Date.now(), tr }; f(tr); };
  const clear = held(() => { const was = S.added; if (!was.length) return say('There is nothing to clear.'); S.added = []; remember(() => { S.added = [...was, ...S.added]; return `Put back ${count(was.length, 'song')}.`; }); say(`Cleared ${count(was.length, 'added song')}. Press u to undo.`); });
  const undo = held(() => { const f = S.undo.pop(); say(f ? f() : 'There is nothing to undo.'); });
  const swap = held(d => { const r = current(2); if (!r || r.q === undefined) return say('Select a song you added, then move it.'); const j = r.q + d; if (j < 0 || j >= S.added.length) return; leave(2); [S.added[r.q], S.added[j]] = [S.added[j], S.added[r.q]]; });
  const jump = r => play(r.tr, () => { const i = S.ctx.order.indexOf(r.idx), skipped = i - S.ctx.pos - 1; if (i < 0) return;
    const { now, cur, at, paused, added, fwd } = S, ctx = { ...S.ctx, order: [...S.ctx.order] }, hist = S.hist.slice(0, -1);
    if (skipped > 0) { remember(() => { Object.assign(S, { now, cur, at, paused, added, fwd, ctx, hist, pending: null, ended: false, changed: S.t }); return `Back to ${cut(now.t, 40)}.`; }); say(`Skipped ${count(skipped, 'song')}. Press u to undo.`); }
    S.ctx.pos = i; });
  const seek = s => { S.at = Math.max(0, Math.min(S.now.d, s)); if (S.at < S.now.d) S.ended = false; };
  const vol = d => { S.muted = false; const was = S.vol; S.vol = Math.max(0, Math.min(MAXVOL, S.vol + d)); if (was <= 100 && S.vol > 100) say('Louder than 100%. Loud songs may distort.'); };
  // Equalizer. Changing anything turns it on. Your own settings stay available beside the presets.
  const eqSet = (name, gain) => { S.eq = { ...S.eq, on: true, name, gain: [...gain] }; };
  const eqBand = (b, db) => { const gain = [...S.eq.gain]; gain[b] = Math.max(-12, Math.min(12, db)); S.eq.mine = gain; eqSet('Custom', gain); };
  const eqStep = d => { const names = [...Object.keys(PRESETS), ...(S.eq.mine ? ['Custom'] : [])], n = names[(names.indexOf(S.eq.name) + d + names.length) % names.length]; eqSet(n, PRESETS[n] || S.eq.mine); };
  const eqToggle = () => { S.eq.on = !S.eq.on; say(S.eq.on ? `Equalizer on: ${S.eq.name}.` : 'Equalizer off.'); };
  const eqReset = () => { const was = S.eq; S.eq = { on: was.on, name: 'Flat', gain: [...PRESETS.Flat], mine: was.mine }; remember(() => { S.eq = was; return 'Equalizer settings are back.'; }); say('Every band is at 0. Press u to undo.'); };
  const eqRows = () => [{ eq: 'on' }, { eq: 'preset' }, { h: '' }, ...HZ.map((_, b) => ({ eq: 'band', b })), { h: '' }, { act: 'Set every band to 0', run: eqReset }];
  const mute = () => { S.muted = !S.muted; say(S.muted ? 'Muted. Press m for sound.' : `Volume ${S.vol}%.`); };

  // ---- rows in each pane ----
  const match = (l, text) => { const w = text.toLowerCase().split(/\s+/).filter(Boolean); return l.filter(({ tr }) => w.every(x => `${tr.t} ${tr.a}`.toLowerCase().includes(x))); };
  const apart = (a, b) => { let p = [...Array(b.length + 1).keys()]; for (let i = 1; i <= a.length; i++) { const q = [i]; for (let j = 1; j <= b.length; j++) q[j] = Math.min(q[j - 1] + 1, p[j] + 1, p[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1)); p = q; } return p[b.length]; };
  // The closest known title for a search that found nothing, one slip of the finger away.
  const guess = text => { const words = text.toLowerCase().split(/\s+/).filter(Boolean); if (!words.length || text.length > 40) return null; let best = null, far = Infinity;
    for (const tr of [...SPT, ...EXTRA, ...YTT]) { const own = `${tr.t} ${tr.a}`.toLowerCase().split(/[\s,()]+/).filter(Boolean); const d = words.reduce((n, w) => n + Math.min(...own.map(o => Math.min(apart(w, o), apart(w, o.slice(0, w.length))))), 0); if (d < far) { far = d; best = tr; } }
    return far <= Math.max(1, Math.floor(text.replace(/\s/g, '').length / 3)) ? best : null; };
  const wrap = (text, w) => { const o = ['']; for (const x of text.split(' ')) { const l = o[o.length - 1]; if (l && width(l) + 1 + width(x) > w) o.push(x); else o[o.length - 1] = l ? `${l} ${x}` : x; } return o; };
  const waiting = () => S.mode === 'search' && S.online && !!S.text.trim() && !isLink() && S.t - S.asked < 900;
  const isLink = () => /^https?:\/\/\S+$/i.test(S.text.trim());
  const spin = () => S.fx === 2 ? '' : SPIN[Math.floor(S.t / 100) % SPIN.length] + ' ';
  const searchRows = () => { if (!S.text.trim()) return [{ h: 'Type a song or artist, or paste a playlist link.' }, { h: `${LISTS[S.list][0]}, Spotify and YouTube are searched together.` }];
    if (isLink()) return [{ h: 'LINK' }, { act: 'Open this link', src: /youtu/i.test(S.text) ? 'YT' : /spotify/i.test(S.text) ? 'SP' : undefined, run: () => say('Mockup only. The real player will open this link as a playlist.') }];
    const here = match(LISTS[S.list][1].map((tr, i) => ({ tr, i })), S.text), mine = here.length ? [{ h: `IN ${LISTS[S.list][0].toUpperCase()}`, n: count(here.length, 'result') }, ...here, { h: '' }] : [];
    const room = Math.max(4, Math.min(9, Math.floor((view(1) - mine.length) / 2))); let any = here.length, all = S.online;
    const part = (name, label, list, wait) => { const found = match(list.map(tr => ({ tr })), S.text), h = { h: name };
      if (!S.online) return [h, { h: `  Can't reach ${label}. You're offline.`, w: 1 }];
      if (S.t - S.asked < (found.length > room - 2 ? 900 : wait)) { all = false; return [h, { h: `  ${spin()}Searching ${label}...` }]; }
      any += found.length; return found.length ? [{ ...h, n: count(found.length, 'result') }, ...found] : [h, { h: `  Nothing on ${label} matches.` }]; };
    const top = part('SPOTIFY', 'Spotify', [...EXTRA, ...SPT], 350); while (top.length < room - 1) top.push({ h: '' });
    const o = [...mine, ...top, { h: '' }, ...part('YOUTUBE', 'YouTube', YTT, 900)];
    if (all && !any) { const g = guess(S.text); return [{ h: 'Nothing matches. Check the spelling, or try fewer words.' }, { h: '' }, ...(g ? [{ act: `Search for ${g.t} instead`, src: g.src, run: () => { S.text = g.t; S.asked = S.t; S.typing = 'text'; fresh1(); } }] : [])]; }
    return o; };
  const HELP = { Find: [['/', 'search everything'], ['up, down, enter', 'pick a result and play it'], ['w', 'go to the playing song'], ['1  2  3', 'library, list, up next'], ['tab, arrows', 'move between panes and rows'], ['page up, down', 'move a page'], ['g  G', 'first row, last row']],
    Play: [['enter', 'play the selected song'], ['space', 'pause or play'], ['n  p', 'next, previous'], [',  .', 'back or forward 10 seconds'], ['-  =  m', 'volume down, up (to 200%), mute'], ['E', 'equalizer'], ['s  r', 'shuffle, repeat']],
    Queue: [['a  A', 'add to the end, play next'], ['x, delete', 'remove'], ['J  K', 'move down, move up'], ['c', 'clear the songs you added'], ['u', 'undo, as many times as you like']],
    Look: [['v', 'choose a visualizer'], ['V  b', 'next or previous visualizer'], ['z', 'visualizer on the full screen'], ['e', 'effects: full, calm, off'], ['t', 'themes']],
    Mouse: [['click', 'select a row, or press a button'], ['double-click', 'play a song'], ['click the arrow', 'play the selected song'], ['wheel', 'scroll, or volume over the player']],
    Other: [['i', 'accounts and memory'], ['esc', 'close, or cancel a starting song'], ['q', 'quit'], ['o', 'mockup only: pretend to be offline']] };
  const helpRows = () => { const w = widthOf(1), two = w >= 104, col = two ? Math.floor((w - 2) / 2) : w, part = names => names.flatMap(n => [[n], ...HELP[n].flatMap(([k, d]) => wrap(d, col - 20).map((x, i) => [i ? '' : k, x])), []]);
    if (!two) return part(Object.keys(HELP)).map(c => ({ h: '', kv: [c], col })); const a = part(['Find', 'Play', 'Mouse']), b = part(['Queue', 'Look', 'Other']); return [...Array(Math.max(a.length, b.length))].map((_, i) => ({ h: '', kv: [a[i] || [], b[i] || []], col })); };
  const service = (logo, name, state, act, notes) => { const w = widthOf(1) - 15, lines = notes.flatMap(([t, warn]) => wrap(t, w).map(x => ({ h: x, warn })));
    const o = [{ h: '', name, state }, act ? { act } : { h: '' }, ...lines]; while (o.length < 3) o.push({ h: '' }); return [...o.map((r, i) => ({ ...r, logo: i < 3 ? [logo, i] : [] })), { h: '' }]; };
  const setupRows = () => [...service('sp', 'Spotify', S.acct.sp ? 'signed in' : 'signed out', S.acct.sp ? 'Sign out of Spotify' : 'Sign in to Spotify', [['Needs Spotify Premium. Signing in opens your browser once.']]),
    ...service('yt', 'YouTube', S.acct.yt ? 'Premium connected' : 'ready, no account needed', S.acct.yt ? 'Disconnect YouTube Premium' : 'Connect YouTube Premium', [['Premium adds higher audio quality where YouTube offers it. It uses your login from Firefox or a cookies file.'], ['It also uses about 390 MB for some seconds per song, and YouTube could restrict the account.', 1]]),
    ...service('am', 'Apple Music', 'not available', null, [["Apple's playback tools are made for its own platforms and for web pages, so termi-play can't play it."]]),
    { h: `Memory in use: ${S.pending && S.pending.tr.src === 'YT' ? '134 MB while finding audio' : '46 MB'} (example)`, plain: 1 }];
  const midRows = () => S.mode === 'search' ? searchRows() : S.mode === 'help' ? helpRows() : S.mode === 'setup' ? setupRows() : S.mode === 'eq' ? eqRows()
    : S.mode === 'styles' ? VIS.map((_, i) => ({ vis: i }))
    : S.mode === 'theme' ? [...THEMES.map((_, i) => ({ theme: i })).filter(x => depth >= 8 || x.theme === PLAIN), { h: '' }, { h: depth < 8 ? 'This terminal shows too few colours for the others.' : `In use: ${THEMES[S.saved].name}` }]
    : LISTS[S.list][1].map((tr, i) => ({ tr, i }));
  const libRows = () => [{ h: 'SPOTIFY' }, ...[0, 1, 2, 3].map(l => ({ l })), { h: '' }, { h: 'YOUTUBE' }, ...[4, 5, 6].map(l => ({ l })), { h: '' }, { link: 1 }];
  const queueRows = () => { const up = upcoming(), few = 5;
    return [...(S.fwd.length ? [{ h: 'RETURN TO' }, ...S.fwd.slice(-3).reverse().map(f => ({ tr: f.tr, f })), { h: '' }] : []),
      { h: 'ADDED BY YOU', tools: S.added.length > 0 }, ...(S.added.length ? S.added.map((tr, q) => ({ tr, q })) : [{ h: '  Press a on any song to add it.' }]), { h: '' },
      { h: `THEN FROM ${LISTS[S.ctx.list][0].toUpperCase()}` }, ...(up.length ? S.all ? up : up.slice(0, few) : [{ h: S.repeat === 2 ? '  Starts again from the top.' : '  Nothing. This is the last song.' }]), ...(up.length > few ? [{ act: S.all ? 'Show fewer' : `Show ${up.length - few} more`, run: () => { S.all = !S.all; reveal(2); } }] : [])]; };
  const rows = p => [libRows, midRows, queueRows][p]();
  const can = r => r && r.h === undefined;
  const picks = p => rows(p).map((r, i) => can(r) ? i : -1).filter(i => i >= 0);
  const current = p => rows(p)[picks(p)[S.sel[p]]];
  const clampOff = p => { S.off[p] = Math.max(0, Math.min(rows(p).length - view(p), S.off[p])); };
  // The cursor is always on a row you can see: reveal() moves the view to it, inView() moves it into the view.
  const reveal = p => { const ix = picks(p), v = view(p); S.sel[p] = Math.max(0, Math.min(ix.length - 1, S.sel[p])); if (ix.length) { const i = ix[S.sel[p]]; if (S.sel[p] === 0 && i < v) S.off[p] = 0; else if (i < S.off[p]) S.off[p] = i; else if (i >= S.off[p] + v) S.off[p] = i - v + 1; } clampOff(p); };
  const inView = p => { const ix = picks(p), v = view(p); while (ix[S.sel[p]] < S.off[p] && S.sel[p] < ix.length - 1) S.sel[p]++; while (ix[S.sel[p]] >= S.off[p] + v && S.sel[p] > 0) S.sel[p]--; };
  const leave = p => { S.trails = [...S.trails.filter(r => S.t - r.t < 280), { p, i: picks(p)[S.sel[p]], t: S.t }].slice(-6); };
  const scroll = (p, d) => { S.off[p] += d; clampOff(p); inView(p); };
  const preview = () => { const r = current(1); if (r && r.theme !== undefined) setTheme(r.theme); if (r && r.vis !== undefined) S.vis = r.vis; };
  const move = (p, d) => { if (!picks(p).length || (S.mode === 'setup' && p === 1 && picks(1).length && Math.abs(d) > 1)) return scroll(p, d); leave(p); S.sel[p] += d; reveal(p); if (p === 1) preview(); };
  const go = p => { S.focus = p; S.typing = ''; };
  const fresh1 = () => { S.sel[1] = 0; S.off[1] = 0; };

  // ---- views ----
  const unpreview = () => { setTheme(S.saved); S.vis = S.visSaved; };
  const turn = () => { S.view = S.t; S.trails = []; };
  // Themes, visualizers, help and accounts open over the current view and give it back when closed.
  const overlay = m => { if (S.mode === m) return; unpreview(); S.stack.push({ mode: S.mode, focus: S.focus, sel: S.sel[1], off: S.off[1] }); S.mode = m; S.wide = false; go(1); fresh1(); turn(); };
  const closeOverlay = () => { unpreview(); turn(); S.typing = ''; const v = S.stack.pop(); if (v) { S.mode = v.mode; S.focus = v.focus; S.sel[1] = v.sel; S.off[1] = v.off; reveal(1); } };
  const closeAll = () => { while (S.stack.length) closeOverlay(); S.wide = false; };
  const show = m => S.mode === m ? closeOverlay() : overlay(m);
  const themes = () => { const open = S.mode !== 'theme'; show('theme'); if (open) { S.sel[1] = depth < 8 ? 0 : S.saved; reveal(1); } };
  const noFx = () => S.fx === 2 && (say('Effects are off. Press e to turn them on.'), true);
  const styles = () => { if (S.mode !== 'styles' && noFx()) return; const open = S.mode !== 'styles'; show('styles'); if (open) { S.sel[1] = S.vis; reveal(1); } };
  const stepVis = d => () => { if (noFx()) return; S.vis = S.visSaved = (S.vis + d + VIS.length) % VIS.length; if (S.mode === 'styles') { S.sel[1] = S.vis; reveal(1); } if (!stageSeen()) say(`Visualizer: ${VIS[S.vis][0]}. Press z to see it.`); };
  const fill = () => { if (!S.wide && noFx()) return; S.wide = !S.wide; S.typing = ''; turn(); };
  const nextFx = () => { S.fx = (S.fx + 1) % 3; if (S.fx === 2) { S.wide = false; if (S.mode === 'styles') closeOverlay(); } say(['Effects: full.', 'Effects: calm. Short feedback only, and a slower visualizer.', 'Effects: off. Nothing moves except the time.'][S.fx]); };
  const setTheme = i => { if (i === S.theme) return; if (S.fx < 2) S.fade = { from: S.theme, t: S.t }; S.theme = i; };
  const open = l => { closeAll(); turn(); S.typing = ''; S.list = l; S.place = null; S.mode = 'tracks'; fresh1(); };
  const search = () => { closeAll(); if (S.mode !== 'search') { S.place = { focus: S.focus, sel: S.sel[1], off: S.off[1] }; S.mode = 'search'; fresh1(); turn(); } S.focus = 1; S.typing = 'text'; S.fresh = !!S.text; };
  const leaveSearch = () => { S.mode = 'tracks'; S.typing = ''; turn(); const b = S.place || { focus: 1, sel: 0, off: 0 }; S.place = null; S.focus = b.focus; S.sel[1] = b.sel; S.off[1] = b.off; reveal(1); };
  const back = () => { if (S.wide) fill(); else if (S.stack.length) closeOverlay(); else if (S.mode === 'search') leaveSearch(); else if (S.pending) cancel(); };
  const same = (a, b) => a.src === b.src && a.t === b.t && a.a === b.a && a.d === b.d;
  const where = () => { const l = S.ctx.list, i = LISTS[l][1].findIndex(t => same(t, S.now)); if (i < 0) return say(`${cut(S.now.t, 40)} isn't in ${LISTS[l][0]}. You added it yourself.`); open(l); S.focus = 1; S.sel[1] = i; reveal(1); };
  const online = () => { S.online = !S.online; S.asked = S.t; say(S.online ? 'Back online.' : 'Pretending to be offline. Press o to reconnect.'); };
  const addLink = () => { S.text = ''; search(); say('Paste a playlist link into the search box.'); };
  const activate = p => { const r = current(p); if (!r) return;
    if (r.eq) { if (r.eq === 'on') eqToggle(); else if (r.eq === 'preset') eqStep(1); else eqBand(r.b, 0); }
    else if (r.theme !== undefined) { S.saved = r.theme; closeOverlay(); say(`Theme set to ${THEMES[S.saved].name}.`); }
    else if (r.vis !== undefined) { S.visSaved = S.vis = r.vis; closeOverlay(); say(`Visualizer set to ${VIS[r.vis][0]}.${stageSeen() ? '' : ' Press z to see it.'}`); }
    else if (r.link) addLink();
    else if (p === 0) { open(r.l); S.focus = 1; }
    else if (r.run) r.run();
    else if (r.act) say(`Mockup only. "${r.act}" will start here.`);
    else if (p === 2) { if (r.q !== undefined) play(r.tr, () => { S.added = S.added.filter(t => t !== r.tr); }); else if (r.f) launch(r.tr, goBackTo(r.f).commit); else jump(r); }
    else if (r.i !== undefined) { const l = S.list; play(r.tr, () => { S.ctx = { list: l, order: seq(l), pos: r.i }; if (S.shuffle) { shuffleRest(); say(`Shuffle is on, so the rest of ${LISTS[l][0]} follows in a new order.`); } }); }
    else play(r.tr); };
  // Enter in the search box plays the highlighted result. Too early, and it plays the first one when it arrives.
  const submit = () => { const r = current(1); S.fresh = false; if (r) { S.want = false; S.typing = ''; activate(1); } else if (waiting()) { S.want = true; say('The first result will play when it arrives.'); } else { S.want = false; say(S.text.trim() ? 'Nothing to play. Change the search, or press esc to close it.' : 'Type a song or artist first.'); } };

  // ---- input ----
  const edit = f => { S.text = f(S.fresh ? '' : S.text).slice(0, 200); S.fresh = false; S.want = false; S.asked = S.t; fresh1(); };
  const clean = s => s.replace(/[\r\n\t]+/g, ' ').replace(/[^\P{C}\u200d]/gu, '');
  const paste = s => { hush(); if (S.typing) edit(t => t + clean(s).trim()); else say('Pasted text was ignored. Press / first to search for it.'); };
  const arrows = { '\x1b[A': -1, '\x1b[B': 1, '\x1bOA': -1, '\x1bOB': 1 };
  const alias = { '\x1bOC': '\x1b[C', '\x1bOD': '\x1b[D', '\x1bOH': 'g', '\x1b[H': 'g', '\x1b[1~': 'g', '\x1b[7~': 'g', '\x1bOF': 'G', '\x1b[F': 'G', '\x1b[4~': 'G', '\x1b[8~': 'G', '\n': '\r', '\x1b[3~': 'x', '+': '=' };
  // In the equalizer, left and right change the selected line instead of the pane.
  const nudge = d => { if (S.focus !== 1 || S.mode !== 'eq') return false; const r = current(1); if (r && r.eq === 'band') eqBand(r.b, S.eq.gain[r.b] + d); else if (r && r.eq === 'preset') eqStep(d); else if (r && r.eq) eqToggle(); return true; };
  const right = () => nudge(1) || go(Math.min(2, S.focus + 1)), left = () => nudge(-1) || go(Math.max(0, S.focus - 1));
  const page = d => move(S.focus, d * (view(S.focus) - 1));
  const songOr = (r, f) => S.focus < 2 && r && r.tr ? f(r.tr) : say(S.focus === 2 && r ? 'That song is already in the queue.' : 'Select a song first.');
  const volume = d => { if (!S.muted && S.vol === (d > 0 ? MAXVOL : 0)) return say(d > 0 ? 'Volume is at its highest, 200%.' : 'Volume is at 0.'); vol(d); };
  const map = { j: () => move(S.focus, 1), k: () => move(S.focus, -1), '\x1b[6~': () => page(1), '\x1b[5~': () => page(-1), g: () => move(S.focus, -1e6), G: () => move(S.focus, 1e6),
    '\t': () => go((S.focus + 1) % 3), '\x1b[Z': () => go((S.focus + 2) % 3), '\x1b[C': right, '\x1b[D': left, l: right, h: left, 1: () => go(0), 2: () => go(1), 3: () => go(2),
    '\r': () => activate(S.focus), ' ': toggle, n: () => next(), p: () => prev(), '/': search, w: where, t: themes, v: styles, V: stepVis(1), b: stepVis(-1), z: fill, e: nextFx, '?': () => show('help'), i: () => show('setup'), E: () => show('eq'), '\x1b': back, o: online,
    s: toggleShuffle, r: toggleRepeat, ',': () => seek(S.at - 10), '.': () => seek(S.at + 10), '-': () => volume(-5), '=': () => volume(5), m: mute, u: undo, c: clear,
    a: r => songOr(r, t => add(t)), A: r => songOr(r, t => add(t, true)), x: r => S.focus === 2 && r && r.q !== undefined ? remove(r.tr) : say('Only songs you added can be removed. They are in Up next.'),
    J: () => S.focus === 2 ? swap(1) : say('Songs are moved in Up next. Press 3 to go there.'), K: () => S.focus === 2 ? swap(-1) : say('Songs are moved in Up next. Press 3 to go there.'),
    q: (r, asked) => { if (S.paused || asked) S.quit = true; else ask('q', 'Music is playing. Press q again to quit.'); } };
  const FULL = new Set(['V', 'b', 'z', 'e', '\x1b', ' ', 'n', 'p', ',', '.', '-', '=', 'm', 's', 'r', 'v', 't', 'i', 'E', '?', '/', 'q', 'u', 'w', '1', '2', '3']);
  const key = k => {
    if (k === '\x03') { S.quit = true; return; }
    if (small() && !' npqm'.includes(k)) return;
    if (S.typing) {
      if (k === '\x1b') { hush(); S.want = false; return back(); }
      if (k === '\r' || k === '\n') { hush(); return submit(); }
      if (arrows[k]) { S.fresh = false; return move(1, arrows[k]); }
      if (k === '\x1b[6~' || k === '\x1b[5~') return move(1, (k === '\x1b[6~' ? 1 : -1) * (view(1) - 1));
      if (k === '\t') { S.typing = ''; S.fresh = false; return; }
      if (k === '\x15') return edit(() => '');
      if (k === '\x17') return edit(t => t.replace(/\S+\s*$/, ''));
      if (k === '\x7f' || k === '\b') return edit(t => graphemes(t).slice(0, -1).join(''));
      if (k[0] !== '\x1b' && clean(k)) { hush(); edit(t => t + clean(k)); }
      return; }
    k = alias[k] || k;
    if (S.wide) { if (arrows[k] || !FULL.has(k)) return; if ('123/w'.includes(k)) { S.wide = false; turn(); } }
    if (arrows[k]) return move(S.focus, arrows[k]);
    if (!Object.hasOwn(map, k)) return;
    const asked = S.ask === k; hush(); S.want = false; map[k](current(S.focus), asked); };
  const paneAt = x => { let at = 0; for (const [p, w] of slots()) { if (x < at + w) return p; at += w + 1; } return slots()[slots().length - 1][0]; };
  const mouse = (b, x, y, down) => {
    if (small()) return;
    if (b === 64 || b === 65) { const d = b === 65 ? 1 : -1; if (y >= S.H - 7) return vol(-5 * d); if (S.wide) return; const p = paneAt(x); return p === 1 && (S.mode === 'theme' || S.mode === 'styles') ? move(1, d) : scroll(p, 3 * d); }
    if (b !== 0 || !down) return;
    const h = S.hits.filter(h => h.y === y && x >= h.x && x < h.x + h.w).pop();
    if (h) { const was = S.ask; hush(); S.ask = was; S.want = false; h.fn(x - h.x, h.w); if (S.ask === was) S.ask = ''; } };
  const tick = () => {
    const u = nextUp(); if (u) { if (S.prep.tr !== u.tr) S.prep = { tr: u.tr, s: 0 }; else S.prep.s++; }
    if (S.pending && ++S.pending.n >= need(S.pending.tr)) { const { tr, commit, hold } = S.pending; return begin(tr, commit, hold); }
    if (S.paused) return;
    S.at = Math.min(S.now.d, S.at + 1);
    // A chosen song that is still starting is never dropped: wait for it at the end of this one.
    if (S.at >= S.now.d && !S.pending) { if (S.repeat === 1) S.at = 0; else next(true); } };

  // ---- motion ----
  const since = t0 => S.t - t0;
  const ease = (t0, ms) => S.fx === 2 ? STEPS : Math.min(STEPS, Math.round((1 - (1 - Math.max(0, Math.min(1, since(t0) / ms))) ** 3) * STEPS));
  const loud = () => Math.max(...S.band, ...S.peak, ...S.vu);
  const real = () => Math.min(S.now.d, S.at + (S.paused ? 0 : S.acc / 1000));
  const gliding = () => Math.abs(real() - S.shown) > .4;
  // Everything that is on its way somewhere. Each has a start time and a length, so a late frame never slows it down.
  const CASCADE = 260, STAGGER = 9, FADE = 400, volGoal = () => S.muted ? 0 : S.vol, eqGoal = b => S.eq.gain[b];
  const moving = () => (S.fade && since(S.fade.t) < FADE) || since(S.changed) < 700 || (S.flash && since(S.flash.t) < 900) || since(S.view) < CASCADE + STAGGER * Math.min(40, body()) || S.trails.some(r => since(r.t) < 280)
    || since(S.lineAt) < 300 || since(S.visAt) < 350 || since(S.art.at) < 500 || S.vol0 !== volGoal() || S.eq0.some((g, b) => g !== eqGoal(b)) || S.glide.some((g, p) => Math.round(g) !== S.off[p]) || (S.msg && (since(S.msgAt) < 250 || (!S.bad && since(S.msgAt) > 5650))) || gliding();
  // Lists roll to their new place. One-row steps are immediate, and so is a different list.
  const settle = () => { const k = `${S.mode}|${S.list}|${S.text}|${S.W}x${S.H}|${S.all}|${S.ctx.list}`, jump = S.fx === 2 || k !== S.place0; S.place0 = k; [0, 1, 2].forEach(p => { if (jump || Math.abs(S.off[p] - S.glide[p]) <= 1.05) S.glide[p] = S.off[p]; }); };
  // Frames a second the current screen needs. 0 means only the once-a-second clock.
  const rate = () => { if (small()) return 0; if (S.fx === 2) return waiting() ? 4 : 0;
    if (moving()) return 30;
    if (stageSeen() && (!S.paused || loud() > 0)) return S.fx === 0 ? 30 : 15;
    return S.pending || waiting() ? 15 : 0; };
  // Bars rise fast and fall with gravity, peaks hang before dropping, and needles swing with weight.
  const physics = ms => { const k = ms / 1000, goal = S.paused ? 0 : 1; S.energy += (goal - S.energy) * (1 - Math.exp(-ms / 120));
    const up = 1 - Math.exp(-ms / 55), fall = 1 - Math.exp(-ms / 170);
    for (let i = 0; i < 64; i++) { const e = i / 63 * 9, j = Math.min(8, Math.floor(e)), db = S.eq.on ? S.eq.gain[j] + (S.eq.gain[j + 1] - S.eq.gain[j]) * (e - j) : 0, want = Math.min(1, level(i / 4, 16, S.vt, S.energy) * 10 ** (db / 28)), b = S.band[i]; S.band[i] = b + (want - b) * (want > b ? up : fall);
      if (S.band[i] >= S.peak[i]) { S.peak[i] = S.band[i]; S.hold[i] = 0; } else { S.hold[i] += ms; if (S.hold[i] > 260) S.peak[i] = Math.max(S.band[i], S.peak[i] - (S.hold[i] - 260) * .0022 * k * 1.4); } }
    [0, 1].forEach(c => { const want = S.energy * .1 + sample(S.band, .05 + c * .04) * .5 + sample(S.band, .4 - c * .12) * .6; S.swing[c] += ((want - S.vu[c]) * 190 - S.swing[c] * 21) * k; S.vu[c] = Math.max(0, S.vu[c] + S.swing[c] * k); });
    if (S.paused && S.energy < .01 && loud() < .015) { S.energy = 0; S.band.fill(0); S.peak.fill(0); S.vu = [0, 0]; S.swing = [0, 0]; } };
  const sample = (a, f) => { const p = Math.max(0, Math.min(.9999, f)) * 63, i = Math.floor(p); return a[i] + (a[i + 1] - a[i]) * (p - i); };
  const advance = ms => { S.t += ms; const seen = stageSeen(); if (S.fx < 2 && !seen && !S.paused) S.vt += Math.min(ms, 400);
    // a short memory of recent levels, one every 60 ms, for styles that show time passing
    if (S.fx < 2 && seen) for (let left = Math.min(ms, 400); left > 0; left -= 8) { const d = Math.min(8, left); if (!S.paused) S.vt += d; physics(d); if (S.vt - S.pastAt >= 60) { S.pastAt = S.vt; S.past.unshift(S.band.slice()); if (S.past.length > 80) S.past.pop(); } }
    if (S.fade && since(S.fade.t) >= FADE) S.fade = null;
    [0, 1, 2].forEach(p => { S.glide[p] += (S.off[p] - S.glide[p]) * (1 - Math.exp(-ms / 75)); });
    S.eq0 = S.eq0.map((g, b) => { const to = eqGoal(b); return S.fx === 2 || Math.abs(to - g) < .15 ? to : g + (to - g) * (1 - Math.exp(-ms / 80)); });
    const v = volGoal(); S.vol0 = S.fx === 2 || Math.abs(v - S.vol0) < .6 ? v : S.vol0 + (v - S.vol0) * (1 - Math.exp(-ms / 80));
    if (S.want && !waiting()) { S.want = false; if (S.mode === 'search') submit(); }
    if (S.msg && !S.bad && since(S.msgAt) >= 6000) hush();
    for (S.acc += ms; S.acc >= 1000; S.acc -= 1000) tick();
    const now = real(); if (!S.paused) S.shown += ms / 1000; S.shown = S.fx === 2 ? S.at : Math.abs(now - S.shown) < .05 ? now : S.shown + (now - S.shown) * (1 - Math.exp(-ms / 70)); };
  const look = () => { if (!S.fade) return THEMES[S.theme]; const a = THEMES[S.fade.from], b = THEMES[S.theme]; if (!a.bg || !b.bg) return b; const k = ease(S.fade.t, FADE) / STEPS; return Object.fromEntries(Object.values(ROLE).concat('bg', 'pane', 'sel').map(x => [x, blend(a[x], b[x], k)])); };
  const size = (w, h) => { if (w === S.W && h === S.H) return [0, 1, 2].forEach(clampOff); S.W = w; S.H = h; if (!small()) [0, 1, 2].forEach(reveal); };

  // ---- drawing ----
  // A line is a list of [style, text, clickHandler, surface, reveal]. fit() pads or cuts it to an exact width, and never cuts the right side.
  const len = l => l.reduce((n, s) => n + width(s[1]), 0);
  const fit = (l, w, right = [], g) => { const room = w - len(right), o = []; let n = 0; for (const s of l) { const c = cut(s[1], room - n); o.push([s[0], c, ...s.slice(2)]); n += width(c); if (c !== s[1]) break; } return [...o, ['', ' '.repeat(Math.max(0, room - n)), undefined, g], ...right]; };
  const on = (l, g) => l.map(([s, t, f, have, r]) => [s, t, f, have || g, r]);
  const press = k => () => key(k);
  const FULLNAME = { SP: 'Spotify', YT: 'YouTube' }, KEY = { SP: 'sp', YT: 'yt' };
  const logo = (src, f) => [`L:${KEY[src]}`, src, f];
  const big = (name, row, rows, w, f) => [`L:${name}:${rows}:${row}`, (row ? '' : { sp: ' SP', yt: ' YT', am: ' AM' }[name]).padEnd(w), f];
  const PANE = ['h4', 'h2', 'h6'], NAME = () => ['Library', S.mode === 'search' ? 'Results' : LISTS[S.list][0], 'Up next'];
  // Key hints: the few that matter for the row you are on. One that doesn't work right now loses its cap but keeps its place.
  const hintList = () => { const r = current(S.focus), has = !!(r && r.tr), mine = has && r.q !== undefined, esc = ['esc', 'close', '\x1b'];
    if (S.wide) return [['V', 'next', 'V'], ['b', 'back', 'b'], ['v', 'choose', 'v'], esc];
    if (S.typing) return [['enter', 'play', '\r'], ['up/down', 'choose'], ['ctrl+U', 'clear', '\x15', !!S.text], esc];
    if (S.focus === 1 && (S.mode === 'theme' || S.mode === 'styles')) return [['up/down', 'try'], ['enter', 'keep', '\r'], ['esc', 'go back', '\x1b']];
    if (S.focus === 1 && S.mode === 'help') return [['up/down', 'scroll', '', rows(1).length > view(1)], esc];
    if (S.focus === 1 && S.mode === 'eq') return [['left/right', 'change'], ['enter', r && r.eq === 'band' ? 'set to 0' : 'change', '\r'], ['up/down', 'next band'], esc];
    if (S.focus === 1 && S.mode === 'setup') return [['enter', 'choose', '\r'], esc];
    if (S.focus === 0) return [['enter', 'open', '\r'], ['tab', 'next pane', '\t']];
    if (S.focus === 2) return [['enter', r && r.act ? 'show' : 'play', '\r', !!r && !(has && r.tr.failed)], ['x', 'remove', 'x', mine], ['J/K', 'move', '', mine && S.added.length > 1], ['tab', 'next pane', '\t']];
    return [['enter', 'play', '\r', !!r], ['a', 'add', 'a', has], ['A', 'play next', 'A', has], S.mode === 'search' ? esc : ['tab', 'next pane', '\t']]; };
  const hint = ([k, label, send, works = true]) => { const f = works && send ? press(send) : undefined; return [[works ? 'C:accent' : 'd', ` ${k} `, f], ['d', ` ${label}  `, f]]; };
  const hints = room => { const o = []; let n = 0; for (const h of hintList()) { const s = hint(h), w = len(s); if (n + w > room) break; o.push(...s); n += w; } return o; };
  const field = (s, w) => { let g = graphemes(s), t = s; while (width(t) > w) { g = g.slice(1); t = '…' + g.join(''); } return t; };
  const stage = (w, h) => VIS[S.vis][1](w, h, { t: S.vt, lv: (i, n) => sample(S.band, i / Math.max(1, n - 1)), peak: (i, n) => sample(S.peak, i / Math.max(1, n - 1)), vu: S.vu, past: k => S.past[k], drift: Math.min(1, (S.vt - S.pastAt) / 60), now: S.now, done: Math.min(1, S.shown / S.now.d) });
  const visTitle = [() => ['C:h3', ` ${VIS[S.vis][0].padEnd(9)} `, press('v')], () => ['d', ` ${String(S.vis + 1).padStart(2)}/${VIS.length}`, press('v')]];

  // Two tiny bars that move with the music beside the playing song.
  const beat = () => S.paused || S.fx === 2 || !stageSeen() ? ' ♪ ' : `${[.12, .55].map(f => '▁▂▃▄▅▆▇█'[Math.min(7, Math.floor(sample(S.band, f) * 8))]).join('')} `;
  const shown = (l, k, g = 'bg') => k >= STEPS ? l : l.map(([s, t, f, have]) => [s, t, f, have || g, k]);

  const pane = (p, w) => { const all = rows(p), v = view(p), off = Math.max(0, Math.min(all.length - v, Math.round(S.glide[p]))), ix = picks(p), o = [], tm = 7;
    const hidden = (list, word) => { const n = list.filter(can).length || (ix.length ? 0 : list.length); return fit([['d', n ? `      ${n} more ${word}` : '']], w); };
    o.push(hidden(all.slice(0, off), 'above'));
    for (let i = off; i < off + v; i++) { const r = all[i]; if (!r) { o.push(fit([], w)); continue; }
      if (r.kv) { o.push(fit(r.kv.flatMap(c => c.length === 1 ? [['H4', pad(`  ${c[0]}`, r.col)]] : c.length ? [['a', `  ${c[0].padEnd(17)}`], ['', pad(c[1], r.col - 19)]] : [['', ' '.repeat(r.col)]]), w)); continue; }
      const nth = ix.indexOf(i), sel = S.focus === p && (!S.typing || p === 1) && nth === S.sel[p] && nth >= 0, ground = sel ? 'sel' : undefined, ink = s => sel ? 'r' : s;
      const was = S.fx < 2 && S.trails.findLast(r => r.p === p && r.i === i && since(r.t) < 280), ghost = was ? `g:${STEPS - ease(was.t, 280)}` : '';
      const id = r.tr || r.act || r.eq && r.eq + r.b, pick = () => { const again = S.click && S.click.p === p && S.click.r === id && Date.now() - S.click.t < 450; if (S.sel[p] !== nth) leave(p); go(p); S.sel[p] = nth; S.click = { p, r: id, t: Date.now() }; preview(); if (p === 0 || r.act || r.theme !== undefined || r.vis !== undefined || r.eq === 'on' || (again && r.eq !== 'preset')) activate(p); };
      const start = () => { go(p); S.sel[p] = nth; activate(p); }, mark = sel ? ['r', ' ► ', start] : ['', '   ', pick];
      if (r.logo) { const [name, row] = r.logo, art = name ? big(name, row, 3, 6) : ['', ' '.repeat(6)];
        if (r.act) { o.push(fit([['', '  '], art, ['', ' '], mark, [ink('a'), `${r.act} `, pick]], w)); continue; }
        o.push(fit([['', '  '], art, ['', '    '], ...(r.name ? [['b', r.name], ['d', `   ${r.state}`]] : [[r.warn ? 'e' : 'd', r.h]])], w)); continue; }
      if (r.h !== undefined) { const src = { SPOTIFY: 'SP', YOUTUBE: 'YT' }[r.h], style = r.w ? 'e' : r.plain ? '' : src ? 'b' : /^[A-Z ]+[A-Z]$/.test(r.h) ? `H${PANE[p][1]}` : 'd';
        const moves = r.tools && !S.typing ? [['a', ' ↑ ', () => { S.focus = 2; swap(-1); }], ['a', ' ↓ ', () => { S.focus = 2; swap(1); }], ['a', ' clear ', () => clear()]] : [];
        o.push(fit(src ? [['', ' '], logo(src), [style, `  ${r.h}`]] : [[style, ` ${r.h}`]], w, r.n ? [['d', `${r.n} `]] : moves)); continue; }
      if (r.link || p === 0) { const now = r.l === S.ctx.list, open = r.l === S.list && S.mode !== 'search'; o.push(on([mark, [ink(ghost || (r.link ? 'd' : open ? 'b' : '')), pad(cut(r.link ? '+ Add a link' : LISTS[r.l][0], w - 6), w - 6), pick], [ink('H3'), now ? ' ♪ ' : '   ', pick]], ground)); continue; }
      if (r.theme !== undefined || r.vis !== undefined) { const th = r.theme !== undefined ? THEMES[r.theme] : null, [n, d] = th ? [th.name, th.note] : [VIS[r.vis][0], ABOUT[r.vis]], room = th && th.hues && w >= 56 ? 13 : 0;
        o.push(fit([mark, [ink(ghost), pad(n, 15), pick], [ink('d'), pad(cut(d, w - 19 - room), w - 18 - room), pick], ...(room ? [...th.hues.split(' ').map(c => ['c:' + c, '██', pick]), ['', ' ']] : [])], w, [], ground).map((s, k) => on([s], s[0][0] === 'c' ? undefined : ground)[0])); continue; }
      if (r.eq) { const name = r.eq === 'band' ? HZ[r.b] : r.eq === 'on' ? 'Equalizer' : 'Preset', head = [mark, [ink(ghost || (r.eq === 'band' ? '' : 'b')), pad(name, 11), pick]];
        if (r.eq === 'on') { o.push(on(fit([...head, [S.eq.on ? 'C:h3' : 'C:accent', S.eq.on ? ' on  ' : ' off ', pick]], w, [], ground), ground)); continue; }
        if (r.eq === 'preset') { const step = d => () => { S.focus = p; S.sel[p] = nth; eqStep(d); }; o.push(on(fit([...head, ['a', ' ◄ ', step(-1)], ['b', pad(S.eq.name, 13), pick], ['a', ' ► ', step(1)]], w, [], ground), ground)); continue; }
        // A line with 0 in the middle. Click anywhere on it to set the band.
        const half = Math.max(6, Math.min(24, Math.floor((w - 25) / 2))), at = half + Math.round(S.eq0[r.b] / 12 * half), lo = Math.min(at, half), hi = Math.max(at, half), line = [...Array(half * 2 + 1)].map((_, x) => x === at ? '┃' : x > lo && x < hi || x === half && lo !== hi ? '━' : x === half ? '┼' : '─').join('');
        const cell = (from, to, s) => [s, line.slice(from, to), dx => { S.focus = p; S.sel[p] = nth; eqBand(r.b, Math.round((from + dx - half) / half * 12)); }], tone = S.eq.on ? rainbow(r.b / 9, true) : 'd', db = S.eq.gain[r.b];
        o.push(on(fit([...head, cell(0, lo, 'k'), cell(lo, hi + 1, tone), cell(hi + 1, half * 2 + 1, 'k'), [ink(S.eq.on ? '' : 'd'), `${db > 0 ? '+' : ''}${db} dB`.padStart(8), pick]], w, [], ground), ground)); continue; }
      if (r.act) { o.push(on(fit([mark, ['', '   ', pick], ...(r.src ? [logo(r.src, pick), ['', '  ', pick]] : []), [ink('a'), r.act, pick]], w, [], ground), ground)); continue; }
      // The button sits beside the song it acts on, and columns stop growing once they fit, so the eye never crosses a wide gap.
      const t = r.tr, here = p === 1 && same(t, S.now), inner = w - 12, artist = inner - tm >= 34, tw = artist ? Math.min(46, Math.floor((inner - tm) * .6)) : inner - tm, aw = artist ? Math.min(32, inner - tm - tw) : 0;
      const A = pad(cut(t.t, tw - 1), tw), B = aw ? pad(cut(t.a, aw - 1), aw) : '', T = cut(t.failed ? 'failed' : fmt(t.d), tm).padStart(tm), lit = S.flash && S.flash.tr === t && since(S.flash.t) < 900 && S.fx < 2 ? `M:accent:fg:${ease(S.flash.t, 900)}` : '';
      const one = sel ? 'r' : ghost || (t.failed ? 'e' : lit), part = one ? [[one, A + B + T, pick]] : [[here ? 'H3' : '', A, pick], [here ? 'h3' : 'm:dim:h4:13', B, pick], ['d', T, pick]];
      const btn = p === 1 ? [ink('d'), '+  ', once(t, add)] : r.q !== undefined ? [ink('d'), 'x  ', once(t, remove)] : ['', '   ', pick];
      o.push(on(fit([here && !sel ? ['H3', beat(), pick] : mark, btn, logo(t.src, pick), ['', '  ', pick], ...part], w, [], ground), ground)); }
    o.push(hidden(all.slice(off + v), 'below')); return o; };

  const draw = () => {
    const { W, H } = S, out = [], bodyH = body(); S.hits = []; settle();
    if (S.focus !== S.line) { S.line = S.focus; S.lineAt = S.t; } if (S.vis !== S.visWas) { S.visWas = S.vis; S.visAt = S.t; }
    const art = COVER.get(coverKey(S.now)) || 0; if (art !== S.art.id) S.art = { id: art, old: S.art.id, at: S.t };
    if (small()) { for (let i = 0; i < H; i++) out.push(fit([['b', i === 1 ? ' Make this window larger (at least 56 by 18).' : i === 2 ? ` ${S.now.t}` : i === 3 ? ` ${S.paused ? 'paused' : 'playing'}  ${fmt(S.at)} / ${fmt(S.now.d)}` : i === 4 ? ' space, n, p, m and q still work.' : '']], W)); return out; }
    const cols = slots(), focused = p => S.focus === p && !S.wide;
    // The line over and under the active pane lights up from its middle outwards.
    const glow = (p, w) => { if (!focused(p)) return [['l', '─'.repeat(w)]]; const on = Math.round(w * ease(S.lineAt, 300) / STEPS), a = (w - on) >> 1; return [['l', '─'.repeat(a)], ['H' + PANE[p][1], '─'.repeat(on)], ['l', '─'.repeat(w - on - a)]]; };
    const rule = c => { if (S.wide) return [['l', '─'.repeat(W)]]; return cols.flatMap(([p, w], i) => [...(i ? [['l', c]] : []), ...glow(p, w)]); };
    // Each pane's name is a tab. Where panes share a place, their tabs sit side by side.
    const tab = (p, w) => { const f = () => go(p), name = cut(NAME()[p], w); return focused(p) ? [`C:${PANE[p]}`, ` ${p + 1} ${name} `, f] : ['H' + PANE[p][1], ` ${p + 1} ${name} `, f]; };
    const tabs = (p, w) => cols.length === 3 ? [tab(p, p === 1 ? w - 18 : w - 6)] : cols.length === 2 ? p === 1 ? [tab(1, w - 20)] : [tab(0, 9), ['', ' '], tab(2, 9)] : [tab(0, 9), ['', ' '], tab(1, 16), ['', ' '], tab(2, 9)];
    const close = [['a', ' esc ', back], ['d', 'close ', back]];
    const OVER = { help: 'Keys and mouse', theme: 'Themes', setup: 'Accounts', eq: 'Equalizer', styles: 'Visualizers' };
    const column = (p, w) => {
      if (p !== 1) { const sh = p === 2 && cols.length > 1 ? stageRows() : 0, o = [];
        if (sh) { const art = S.fx === 2 ? [fit([['d', ' Effects are off. Press e for the visualizer.']], w), ...[...Array(sh - 3)].map(() => fit([], w))] : stage(w, sh - 2).map(l => shown(l.map(([s, x]) => [s, x, fill]), ease(S.visAt, 350), 'pane')); o.push(fit([['', ' '], visTitle[0](), visTitle[1]()], w, [['a', ' z ', fill], ['d', 'full screen ', fill]]), ...art, fit([], w)); }
        return [...o, fit([['', ' '], ...tabs(p, w)], w), ...pane(p, w)]; }
      const title = OVER[S.mode] ? fit([['', ' '], ['C:h2', ` ${OVER[S.mode]} `]], w, close) : fit([['', ' '], ...tabs(1, w)], w, S.mode === 'search' ? close : [['d', `${count(LISTS[S.list][1].length, 'song')} `]]);
      return [title, ...pane(1, w)]; };

    // Top line: the search box is always there.
    const seenSearch = S.mode === 'search', typing = S.typing, box = typing ? 'sel' : 'pane', tools = W >= 120 ? [['H2', ' E ', press('E')], ['', 'Equalizer  ', press('E')], ['H3', ' v ', press('v')], ['', 'Visualizer  ', press('v')], ['H6', ' t ', press('t')], ['', 'Theme  ', press('t')], ['H4', ' i ', press('i')], ['', 'Accounts ', press('i')]] : W >= 84 ? [['H6', ' t ', press('t')], ['', 'Theme  ', press('t')], ['H4', ' i ', press('i')], ['', 'Accounts ', press('i')]] : [];
    const name = W >= 84 ? [['', ' '], ...[...'termi-play'].map((c, i) => [rainbow(i / 9, true), c]), ['d', ' mockup  ']] : [['', ' ']], bw0 = W - len(name) - len(tools) - 2, enter = () => { if (S.typing) S.fresh = false; else search(); };
    const body0 = seenSearch && (S.text || typing) ? [[typing ? (S.fresh ? 'C:accent' : 'r') : 'b', field(S.text, bw0 - 8), enter], ...(typing && !S.fresh ? [['r', '_', enter]] : [])] : [['d', W >= 84 ? 'Search songs and artists, or paste a link' : 'Search', enter]];
    out.push([...name, ...on(fit([['C:h2', ' / ', enter], ['', ' ', enter], ...body0], bw0, [], box).map(s => [s[0], s[1], s[2] || enter, s[3]]), box), ['', '  '], ...tools], rule('┬'));

    const seen = ease(S.view, CASCADE), rowSeen = i => ease(S.view + STAGGER * Math.min(40, i), CASCADE);
    if (S.wide) out.push(fit([['', ' '], visTitle[0](), visTitle[1]()], W, [['a', ' esc ', fill], ['d', 'close ', fill]]), fit([], W), ...stage(W, bodyH - 2).map(l => l.map(([s, x]) => [s, x, press('V'), 'bg', Math.min(seen, ease(S.visAt, 350))])));
    else { const parts = cols.map(([p, w]) => column(p, w).map((l, y) => p === 1 ? shown(l, rowSeen(y)) : on(l, 'pane')));
      for (let i = 0; i < bodyH; i++) out.push(parts.flatMap((c, k) => [...(k ? [['l', '│']] : []), ...(c[i] || fit([], cols[k][1]))])); }
    out.push(rule('┴'));

    // Player: the song on the left, buttons in the centre, sound on the right.
    const three = (l, c, r) => { const x = Math.floor((W - len(c)) / 2), room = W - x - len(c); if (len(r) > room) r = []; return [...fit(l, x - 1), ['', ' '], ...c, ['', ' '.repeat(room - len(r))], ...r]; };
    const toggled = (on, text, k) => [on ? 'C:accent' : 'd', ` ${text} `, press(k)];
    const cells = W >= 120 ? 20 : 10, per = MAXVOL / cells, level10 = S.vol0 / per, whole = Math.floor(level10 + .01), part = level10 - whole >= .25 ? 1 : 0, setVol = x => { S.muted = false; S.vol = (x + 1) * per; if (S.vol > 100) say('Louder than 100%. Loud songs may distort.'); };
    const slider = W < 84 ? [] : (() => { const bar = '━'.repeat(whole) + (part ? '╸' : ''), rest = cells - bar.length, mid = cells / 2; return [['H4', bar.slice(0, mid)], ['e', bar.slice(mid)], ['k', '─'.repeat(Math.max(0, mid - bar.length))], ['k', '┄'.repeat(Math.min(rest, mid))]].filter(s => s[1]); })();
    let sx = 0; const sound = [[S.muted ? 'e' : 'd', ' vol', press('m')], ['H4', ' - ', press('-')], ...slider.map(([s, x]) => { const o = sx; sx += x.length; return [s, x, dx => setVol(o + dx)]; }), ['H4', ' + ', press('=')], [S.muted || S.vol > 100 ? 'e' : '', (S.muted ? 'muted' : `${S.vol}%`).padStart(5) + ' ', press('m')]];
    const src = S.now.src, fresh = ease(S.changed, 450), pic = S.art.id ? `:${S.art.id}:${S.art.old}:${ease(S.art.at, 500)}` : '', front = row => { const [s, t] = big(KEY[src], row, 3, 6); return [s + pic, t, press('w')]; }, lit = since(S.changed) < 600 && S.fx < 2 ? `M:accent:fg:${ease(S.changed, 600)}` : 'b';
    out.push(three([['', ' '], front(0), ['', '  '], ...shown([[lit, S.now.t, press('w')]], fresh)],
      [['C:h5', ' ◄◄ ', press('p')], ['', ' '], S.paused ? ['C:h2', ' ►  play  ', press(' ')] : ['C:h3', ' ▌▌ pause ', press(' ')], ['', ' '], ['C:h5', ' ►► ', press('n')]], sound));
    out.push(three([['', ' '], front(1), ['', '  '], ...shown([['h3', S.now.a], ['d', '  on ']], fresh), logo(src), ['d', ` ${FULLNAME[src]}`]], [toggled(S.shuffle, `shuffle ${S.shuffle ? 'on ' : 'off'}`, 's'), ['', ' '], toggled(S.repeat, `repeat ${['off  ', 'song ', 'list '][S.repeat]}`, 'r')], W < 84 ? [] : [[S.eq.on ? 'C:h2' : 'd', ` equalizer ${pad(S.eq.on ? S.eq.name : 'off', 12)} `, press('E')], ['', ' ']]));
    const tw = Math.max(7, fmt(S.now.d).length), bw = W - 2 * tw - 13, full = Math.max(0, Math.min(1, S.shown / S.now.d)) * bw, k = Math.floor(full), half = k < bw && full - k >= .5 ? 1 : 0, jumpTo = o => (x, w) => seek((x + o) / (bw - 1) * S.now.d);
    out.push([['', ' '], front(2), ['', ` ${fmt(S.at).padStart(tw)}  `], ...[...Array(Math.ceil(k / 3))].map((_, i) => [rainbow(i * 3 / bw, true), '━'.repeat(Math.min(3, k - i * 3)), jumpTo(i * 3)]), [rainbow(k / bw, true), half ? '╸' : '', jumpTo(k)], ['k', '─'.repeat(bw - k - half), jumpTo(k + half)], ['', `  ${fmt(S.now.d).padStart(tw)} `]]);
    const u = nextUp(), song = tr => [logo(tr.src), ...shown([['', `  ${tr.t}`], ['m:dim:h4:13', `  ${tr.a}`]], fresh)];
    out.push(S.pending ? fit([['a', ` ${spin() || '  '}Starting `], ...song(S.pending.tr)], W, [['a', `  ${(W < 84 ? '' : S.pending.hold ? 'will start paused' : 'finding audio').padStart(W < 84 ? 0 : 17)} ${String(S.pending.n).padStart(2)} s `], ['C:accent', ' cancel ', cancel], ['', ' ']])
      : S.repeat === 1 ? fit([['d', ' Again      '], ...song(S.now)], W) : u ? fit([['d', ' Next       '], ...song(u.tr)], W, [[S.online && ready(u.tr) ? 'h3' : 'd', `   ${!S.online ? 'offline' : ready(u.tr) ? 'ready' : 'preparing'} `]]) : fit([['d', ' Nothing queued. Press / to find a song.']], W));
    const line = [[S.bad ? 'e' : 'b', ` ${S.bad ? '! ' : ''}${S.msg}`]]; out.push(S.msg ? fit(shown(line, Math.min(ease(S.msgAt, 250), S.bad ? STEPS : STEPS - ease(S.msgAt + 5650, 350))), W) : [['l', '─'.repeat(W)]]);
    const end = S.typing ? [] : hint(['?', 'all keys', '?']);
    out.push(fit(hints(W - len(end) - 1), W, end));
    out.forEach((l, y) => { let x = 0; for (const [, t, fn] of l) { const w = width(t); if (fn && w) S.hits.push({ x, y, w, fn }); x += w; } });
    return out; };
  return { S, key, mouse, paste, tick, size, draw, advance, rate, look, next: () => { const u = nextUp(); return u && u.tr; } };
}
const toPlain = ls => ls.map(l => l.map(s => s[1]).join(''));
const toAnsi = (ls, theme = 0, depth = 24) => ls.map(l => l.map(([s, t, , ground, reveal]) => t && `\x1b[0;${code(theme, s, ground, depth, reveal)}m${t}`).join('') + '\x1b[0m');
// Sends only the cells that changed since the last frame. art is the size of a cell in image dots, or null where the terminal can't show images.
const painter = depth => { let old = [], art = null;
  const picture = (s, w, ground, theme) => { const [, name, rows = 1, row = 0, id, old, k] = s.split(':'), bg = theme[ground || 'bg']; if (bg && id && COVERS[id - 1]) return coverSixel(+id, +old, k / STEPS, w * art[0], art[1] * rows, rgb(bg), row * art[1], art[1]); return bg && sixel(name, w * art[0], art[1] * rows, rgb(bg), row * art[1], art[1]); };
  return { reset: () => { old = []; }, images: cell => { art = depth >= 24 ? cell : null; old = []; }, paint: (ls, theme) => { let s = '';
    const now = ls.map((l, y) => { const was = old[y], c = [], ch = [];
      for (const [st, t, , ground, reveal] of l) { if (!t) continue; const k = code(theme, st, ground, depth, reveal);
        if (st[0] === 'L' && art && theme.bg) { const k = code(theme, 'd', ground, depth); c.push(k); ch.push({ id: st + theme[ground || 'bg'], n: t.length, img: () => picture(st, t.length, ground, theme) }); for (let i = 1; i < t.length; i++) { c.push(k); ch.push(''); } continue; }
        // Terminals disagree about the width of some scripts and emoji, so those clear their space first and then place the cursor exactly.
        if (HARD.test(t)) { for (const g of graphemes(t)) { const n = cell(g); if (!n) continue; c.push(k); ch.push(HARD.test(g) ? { id: g, n, txt: g } : g); for (let i = 1; i < n; i++) { c.push(k); ch.push(''); } } continue; }
        for (const x of t) { c.push(k); ch.push(x); } }
      const id = v => typeof v === 'object' ? v.id : v, same = i => was && was.c[i] === c[i] && id(was.ch[i]) === id(ch[i]);
      // A whole run of a complex script is redrawn together, so its letters can join.
      const hard = i => typeof ch[i] === 'object' && ch[i].txt !== undefined || ch[i] === '';
      for (let i = 0; i < c.length; i++) { if (same(i)) continue; while (i > 0 && (ch[i] === '' || (hard(i) && hard(i - 1)))) i--; let end = i; for (let j = i + 1; j < c.length && j - end < 7; j++) if (!same(j)) end = j; while (end + 1 < c.length && (ch[end + 1] === '' || (hard(end) && hard(end + 1)))) end++;
        s += `\x1b[${y + 1};${i + 1}H`; let last = null;
        while (i <= end) { if (c[i] !== last) s += `\x1b[0;${last = c[i]}m`; const v = ch[i];
          if (typeof v !== 'object') { s += v; if (LOOSE.test(v) && i < end) s += `\x1b[${i + 2}G`; i++; continue; }
          if (v.img) { s += `${' '.repeat(v.n)}\x1b[${i + 1}G${v.img()}`; i += v.n; if (i <= end) s += `\x1b[${y + 1};${i + 1}H`; continue; }
          let j = i, run = ''; while (j <= end && hard(j) && c[j] === c[i]) { if (ch[j] !== '') run += ch[j].txt; j++; } s += `${' '.repeat(j - i)}\x1b[${i + 1}G${run}\x1b[${j + 1}G`; i = j; } }
      return { c, ch }; });
    old = now; return s && s + '\x1b[0m'; } }; };
// Turns raw terminal input into keys, clicks and pastes. feed() returns how long to wait before flush(), or 0.
const decoder = (app, report = () => {}) => { let buf = '', pasted = null;
  const feed = d => { buf += d;
    for (;;) {
      if (pasted !== null) { const i = buf.indexOf('\x1b[201~'); if (i < 0) { const n = Math.max(0, buf.length - 5); pasted += buf.slice(0, n); buf = buf.slice(n); return 1000; } const p = pasted + buf.slice(0, i); pasted = null; buf = buf.slice(i + 6); app.paste(p); continue; }
      if (!buf) return 0;
      let m; const take = () => { buf = buf.slice(m[0].length); };
      if ((m = /^\x1b\[<(\d+);(\d+);(\d+)([Mm])/.exec(buf))) { take(); app.mouse(+m[1], m[2] - 1, m[3] - 1, m[4] === 'M'); continue; }
      if ((m = /^\x1b\[(?:\?([\d;]*)c|6;(\d+);(\d+)t)/.exec(buf))) { take(); report(m); continue; }
      if (buf.startsWith('\x1b[200~')) { pasted = ''; buf = buf.slice(6); continue; }
      if ((m = /^(\x1b\[[0-9;]*[A-Za-z~]|\x1bO[A-Z])/.exec(buf))) { take(); app.key(m[0]); continue; }
      if (/^\x1b(\[[<?0-9;]*|O)?$/.test(buf)) return 50; // the rest may still be on its way
      if (buf[0] === '\x1b') { if (buf[1] === '\x1b') { buf = buf.slice(1); app.key('\x1b'); } else { m = /^\x1b[\s\S]/u.exec(buf); take(); } continue; } // alt with a key does nothing
      // Several different characters at once is a paste from a terminal that doesn't mark them.
      m = /^[^\x1b\x03]+/.exec(buf); if (m && [...m[0]].length > 3 && new Set(m[0]).size > 1 && !/^[\x7f\b\r\n\t]/.test(m[0])) { take(); app.paste(m[0]); continue; }
      m = /^[\s\S]/u.exec(buf); take(); app.key(m[0]); } };
  const flush = () => { const b = buf, p = pasted; buf = ''; pasted = null; if (p !== null) app.paste(p + b); else if (b === '\x1b') app.key(b); };
  return { feed, flush }; };
module.exports = { create, VIS, toPlain, toAnsi, THEMES, near, XTERM, width, painter, decoder, sixel, readPng, fetchCover, keepCover, COVER };

if (require.main === module) {
  const out = process.stdout, inp = process.stdin;
  if (!out.isTTY || !inp.isTTY) { console.error('Run this in a terminal window.'); process.exit(1); }
  // NO_COLOR keeps bold and reverse video but drops every colour.
  const depth = process.env.NO_COLOR ? 1 : out.getColorDepth(), windows = process.platform === 'win32', oldTitle = process.title;
  const app = create({ depth }), screen = painter(depth), input = decoder(app, m => { if (m[1]) { if (m[1].split(';').includes('4')) { images = true; screen.images(cellSize); } } else { cellSize = [+m[3], +m[2]]; if (images) screen.images(cellSize); } });
  let images = false, cellSize = [10, 20]
  let last = performance.now(), timer = null, due = last, wait = null;
  const repaint = () => { app.size(out.columns, out.rows); const s = screen.paint(app.draw(), app.look()); if (s) out.write('\x1b[?2026h' + s + '\x1b[?2026l'); };
  const step = () => { const now = performance.now(); app.advance(now - last); last = now; };
  const loop = () => { clearTimeout(timer); const fps = app.rate(), gap = fps ? 1000 / fps : 1000 - app.S.acc, now = performance.now(); due = fps && now - due < gap * 2 ? due + gap : now + gap; timer = setTimeout(() => { step(); repaint(); loop(); }, Math.max(0, due - now)); };
  const after = () => { if (app.S.quit) process.exit(0); repaint(); loop(); };
  // Covers for this song and the next one, so the next is ready in time.
  setInterval(() => { if (!images || !app.S.online) return; const n = app.next(); for (const tr of [app.S.now, app.S.pending && app.S.pending.tr, n]) if (tr && !COVER.has(coverKey(tr))) fetchCover(tr).then(ok => { if (ok) { step(); repaint(); loop(); } }); }, 400);
  process.on('exit', () => { out.write('\x1b[?2004l\x1b[?1006l\x1b[?1000l\x1b[0m\x1b[?25h\x1b[?1049l' + (windows ? '' : '\x1b[23;0t')); if (windows) process.title = oldTitle; });
  for (const s of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(s, () => process.exit(0));
  out.write((windows ? '' : '\x1b[22;0t\x1b]0;termi-play mockup\x07') + '\x1b[?1049h\x1b[?25l\x1b[2J\x1b[?1000h\x1b[?1006h\x1b[?2004h\x1b[c\x1b[16t'); if (windows) process.title = 'termi-play mockup';
  inp.setRawMode(true); inp.setEncoding('utf8');
  inp.on('data', d => { clearTimeout(wait); step(); const ms = input.feed(d); if (ms) wait = setTimeout(() => { step(); input.flush(); after(); }, ms); after(); });
  out.on('resize', () => { out.write('\x1b[0m\x1b[2J'); screen.reset(); repaint(); });
  if (process.argv[2] === 'visualizer') { app.S.wide = true; app.S.vis = app.S.visSaved = Math.max(0, VIS.findIndex(v => v[0].toLowerCase() === (process.argv[3] || '').toLowerCase())); }
  app.S.view = app.S.changed = app.S.lineAt = 0; // the screen fades in on start
  repaint(); loop();
}

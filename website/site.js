'use strict';
// The drawing. first.js has run before this, and its names are used here too.
const S = window.SCREENS, W = S.w, H = S.h;
const clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
const smooth = v => { v = clamp(v); return v * v * (3 - 2 * v); };
root.classList.toggle('still', calm.matches || paused);

const still = () => calm.matches || paused;

// ---- TermiPlay's screens, drawn from what the program itself drew ----

const FPS = 15;
const signs = Object.fromEntries(Object.entries(S.signs).map(([k, src]) => { const i = new Image(); i.src = src; return [k, i]; }));
const spread = runs => { const a = []; for (let i = 0; i < runs.length; i += 2) for (let n = runs[i]; n--;) a.push(runs[i + 1]); return a; };
const unpack = screens => { for (const s of screens) if (s) s.cells = spread(s.runs); };
for (const g of S.groups) unpack(g.screens);
// Only the first screen came with the page. The others come when it stands.
function more() {
  const e = document.createElement('script');
  e.src = 'screens-more.js';
  e.onload = () => {
    S.groups.forEach((g, i) => { unpack(MORE_SCREENS[i]); g.screens.push(...MORE_SCREENS[i]); });
    for (const v of views) if (v.which) v.paint(v.look || look);
  };
  document.head.append(e);
}

// A theme as the program has it: the pens of every cell, and its colours by role.
function dress(name) {
  for (const g of S.groups) {
    const i = g.themes.findIndex(t => t[0] === name);
    if (i >= 0) return { name, g, light: g.themes[i][2], roles: g.themes[i][4].map(c => '#' + c), pens: g.colors.map(c => { const s = c[i]; return { fg: '#' + s.slice(0, 6), bg: '#' + s.slice(6, 12), bold: s.length % 2 === 1 }; }) };
  }
}

const tinted = new Map();
function icon(name, fg) {
  const key = name + fg;
  if (!tinted.has(key)) {
    const c = new OffscreenCanvas(48, 48), x = c.getContext('2d');
    x.drawImage(signs[name], 0, 0);
    x.globalCompositeOperation = 'source-in';
    x.fillStyle = fg;
    x.fillRect(0, 0, 48, 48);
    tinted.set(key, c);
  }
  return tinted.get(key);
}

class View {
  constructor(canvas) {
    this.canvas = canvas;
    this.cw = +(canvas.dataset.cell || 14);
    this.ch = this.cw * 2;
    this.x = canvas.getContext('2d');
    this.crop([0, 0, W, H]);
    this.which = +canvas.dataset.screen;
    this.look = null;
    this.old = [];
    this.seen = false;
    this.sweep = null;
  }
  // Only this part of the screen is kept: column, row, columns and rows.
  crop([x, y, w, h]) {
    this.canvas.width = w * this.cw;
    this.canvas.height = h * this.ch;
    this.x.setTransform(1, 0, 0, 1, -x * this.cw, -y * this.ch);
  }
  get screen() { return this.look.g.screens[this.which]; }
  // Draws everything, at once or from the top row down as the program does.
  paint(look, which = this.which, ms = 0) {
    this.look = look;
    this.which = which;
    this.old = [];
    if (!this.screen) { this.x.fillStyle = look.roles[0]; this.x.fillRect(0, 0, W * this.cw, H * this.ch); return; }
    if (ms && !still()) this.sweep = { from: performance.now(), ms, row: 0 };
    else { this.sweep = null; this.rows(0, H); }
  }
  rows(a, b) {
    const s = this.screen, c = this.x;
    for (let y = a; y < b; y++) this.cells(y * W, s.text.slice(y * W, y * W + W), s.cells.slice(y * W, y * W + W));
    c.save();
    c.beginPath();
    c.rect(0, 0, W * this.cw, b * this.ch);
    c.clip();
    for (const p of s.pics) if (p[5] === 0 && p[1] < b && p[1] + p[4] > a) this.pic(p);
    c.restore();
  }
  tick(now, n) {
    if (!this.screen) return;
    if (this.sweep) {
      const w = this.sweep, to = Math.min(H, Math.ceil((now - w.from) / w.ms * H));
      if (to > w.row) { this.rows(w.row, to); w.row = to; }
      if (to === H) this.sweep = null;
    } else if (n !== null) this.frame(n);
  }
  frame(n) {
    const s = this.screen;
    if (!s.later.length) return;
    // Put back what the last frame changed, then make this frame's changes.
    for (const [at, n] of this.old) this.cells(at, s.text.slice(at, at + n), s.cells.slice(at, at + n));
    this.old = s.later[n % s.later.length].map(([at, text, runs]) => { this.cells(at, text, spread(runs)); return [at, text.length]; });
  }
  cells(at, text, pens) {
    const c = this.x, { cw, ch } = this, look = this.look, x0 = at % W, y = Math.floor(at / W) * ch, thin = Math.max(1, Math.round(ch / 14));
    for (let i = 0; i < pens.length;) {
      let j = i + 1;
      while (j < pens.length && pens[j] === pens[i]) j++;
      c.fillStyle = look.pens[pens[i]].bg;
      c.fillRect((x0 + i) * cw, y, (j - i) * cw, ch);
      i = j;
    }
    c.textBaseline = 'alphabetic';
    for (let i = 0; i < pens.length; i++) {
      const sign = text[i], code = sign.charCodeAt(0);
      if (sign === ' ') continue;
      const pen = look.pens[pens[i]], x = (x0 + i) * cw;
      c.fillStyle = pen.fg;
      // Blocks and lines are drawn, so they join without gaps.
      if (code > 0x2580 && code < 0x2589) { const h = ch * (code - 0x2580) / 8; c.fillRect(x, y + ch - h, cw, h); }
      else if (code > 0x2590 && code < 0x2594) { c.globalAlpha = (code - 0x2590) / 4; c.fillRect(x, y, cw, ch); c.globalAlpha = 1; }
      else if (code === 0x2580) c.fillRect(x, y, cw, ch / 2);
      else if (sign === '─') c.fillRect(x, y + (ch - thin) / 2, cw, thin);
      else if (sign === '│') c.fillRect(x + (cw - thin) / 2, y, thin, ch);
      else if (code >= 0x2800 && code < 0x2900) {
        for (let b = 0; b < 8; b++) if ((code - 0x2800) >> b & 1) c.fillRect(x + cw * (b === 7 || b > 2 && b < 6 ? .64 : .14), y + ch * (.07 + .25 * (b > 5 ? 3 : b % 3)), cw * .24, cw * .24);
      } else { c.font = `${pen.bold ? 700 : 400} ${cw * 1.68}px "Cascadia Mono", Consolas, monospace`; c.fillText(sign, x, y + ch * .75); }
    }
  }
  pic([x, y, name, w, rows, , pen]) {
    const c = this.x, { cw, ch } = this, p = this.look.pens[pen], [kind, a, b, d] = name.split(' '), X = x * cw, Y = y * ch;
    c.fillStyle = p.fg;
    if (kind === 'Line') {
      // Thicker where the song is loud, when that is known.
      const on = a / 10 * cw, thin = ch * (b ? [.1, .1, .2, .2, .3, .3, .4, .4][b - 1] : 1 / 14), thick = Math.max(ch * (b ? [.2, .2, .3, .3, .4, .4, .5, .6][b - 1] : .2), b ? thin + 2 : 0);
      c.fillRect(X, Y + (ch - thick) / 2, on, thick);
      c.globalAlpha = .35;
      c.fillRect(X + on, Y + (ch - thin) / 2, cw * w - on, thin);
    } else if (kind === 'Wedge') {
      const on = d / 10 * cw;
      for (let q = 0; q < cw; q += 2) {
        const tall = (.12 + .88 * (+a * cw + q) / (b * cw)) * ch * .68;
        c.globalAlpha = q < on ? 1 : .3;
        c.fillRect(X + q, Y + ch * .84 - tall, 2, tall);
      }
    } else {
      const bw = w * cw, bh = rows * ch, side = Math.min(bw, bh), l = X + (bw - side) / 2, t = Y + (bh - side) / 2;
      if (kind === 'Cover') cover(c, l, t, side);
      else if (signs[name]) c.drawImage(name.startsWith('Icon') ? icon(name, p.fg) : signs[name], l, t, side, side);
    }
    c.globalAlpha = 1;
  }
}

// A made-up cover for a made-up song: lanterns over water.
function cover(c, x, y, s) {
  c.save();
  c.translate(x, y); c.scale(s, s);
  c.beginPath(); c.rect(0, 0, 1, 1); c.clip();
  c.fillStyle = '#1d2450'; c.fillRect(0, 0, 1, .64);
  c.fillStyle = '#10163a'; c.fillRect(0, .64, 1, .36);
  for (const [a, b, r] of [[.3, .36, .15], [.68, .25, .1], [.78, .5, .065]]) {
    c.fillStyle = '#ffb347'; c.beginPath(); c.ellipse(a, b, r * .82, r, 0, 0, 7); c.fill();
    c.fillStyle = '#ff7a4d'; c.fillRect(a - r * .4, b + r * .8, r * .8, r * .25);
    c.globalAlpha = .55; c.fillRect(a - r * .6, .72, r * 1.2, .03); c.fillRect(a - r * .35, .8, r * .7, .025); c.globalAlpha = 1;
  }
  c.restore();
}

const views = all('canvas.screen').map(c => new View(c)), hero = views[0];

// A close view: a part of the screen, and a camera that travels to the next one.
class Lens {
  constructor(el) {
    this.el = el;
    this.view = views.find(v => el.contains(v.canvas));
    this.cam = this.goal = null;
  }
  aim(el) {
    const [x, y, w, h] = el.dataset.view.split(',').map(Number), which = +el.dataset.to;
    this.goal = { x, y, w, h };
    if (!this.cam || still()) this.cam = { ...this.goal };
    if (which !== this.view.which) this.view.paint(look, which, 280);
    this.place();
  }
  // Exactly these columns and rows, as large as fits: no letter is cut in half.
  place() {
    if (!this.cam) return;
    const { x, y, w, h } = this.cam, { clientWidth: a, clientHeight: b } = this.el, k = Math.min((a - 16) / (w * 10), (b - 16) / (h * 20)), c = this.view.canvas.style;
    c.transform = `translate(${(a - w * 10 * k) / 2}px, ${(b - h * 20 * k) / 2}px) scale(${k}) translate(${-x * 10}px, ${-y * 20}px)`;
    c.clipPath = `inset(${y * 20}px ${(W - x - w) * 10}px ${(H - y - h) * 20}px ${x * 10}px)`;
  }
  move(dt) {
    const { cam, goal } = this, keys = ['x', 'y', 'w', 'h'];
    if (!cam || keys.every(k => goal[k] === cam[k])) return;
    for (const k of keys) cam[k] = Math.abs(goal[k] - cam[k]) < .01 ? goal[k] : cam[k] + (goal[k] - cam[k]) * (1 - Math.exp(-dt * 7));
    this.place();
  }
}
const tour = new Lens($('.walk .lens'));

// ---- the large bars: they stand on the window, and lean towards the pointer ----

const bars = all('canvas.bars').map(canvas => ({ canvas, far: canvas.classList.contains('far'), seen: false, levels: [], kick: 0, born: 0 }));
let pointer = -1;
addEventListener('pointermove', e => { pointer = e.pointerType === 'mouse' ? e.clientX : -1; }, { passive: true });
function drawBars(b, t, dt) {
  const k = b.canvas, w = k.clientWidth, h = k.clientHeight, x = k.getContext('2d');
  if (!w || !h) return;
  if (k.width !== w || k.height !== h) { k.width = w; k.height = h; }
  x.clearRect(0, 0, w, h);
  const cw = Math.max(26, innerWidth / 34), ch = cw * .62, n = Math.ceil(w / cw), left = k.getBoundingClientRect().left, beat = (t * 1.7) % 1;
  // The part of a hero bar that is hidden behind the window still counts as height.
  const hidden = k.closest('.full') && !narrow.matches ? 192 : 0, rise = calm.matches ? 1 : 1 - (1 - clamp((t - b.born) / .7)) ** 4;
  b.kick *= Math.exp(-dt * 5);
  for (let i = 0; i < n; i++) {
    const u = i / n, shift = b.far ? 2.4 : 0;
    let loud = (.14 + .5 * u) * (.5 + .28 * Math.sin(t * 1.3 + i * 1.7 + shift) + .22 * Math.sin(t * 2.1 + i * .6 + shift)) + .16 * (1 - beat) ** 2 * clamp(1 - Math.abs(u - .74) * 5);
    if (b.far) loud = loud * .8 + .22;
    if (pointer >= 0 && !b.far) loud += .26 * Math.exp(-(((left + (i + .5) * cw - pointer) / (cw * 2.2)) ** 2));
    loud = clamp(loud + b.kick * .4 * (.5 + .5 * Math.sin(i * 2.3)), .03);
    const was = b.levels[i] ?? loud, now = b.levels[i] = was + (loud - was) * clamp(dt * (loud > was ? 16 : 6));
    const tall = Math.round((hidden + now * rise * (h - hidden)) / ch);
    x.fillStyle = look.roles[6 + Math.floor(u * 6)];
    for (let r = 0; r < tall; r++) {
      x.globalAlpha = (light() ? .24 : .3) * (1 - r / tall * .5);
      x.fillRect(i * cw + 3, h - (r + 1) * ch + 3, cw - 6, ch - 6);
    }
  }
  x.globalAlpha = 1;
}

// ---- the blocks become the player ----

const melt = $('.melt'), proof = $('.proof'), MANY = Math.round(467 / 4), FEW = Math.round(15 / 4), ROUND = Math.round(47 / 4);
let meltWas = '';
function drawMelt(p, force) {
  const w = melt.clientWidth, h = melt.clientHeight, dpr = Math.min(2, devicePixelRatio || 1), big = w > 700;
  const key = [Math.round(proof.getBoundingClientRect().top), w, h, look.name].join();
  // The window in it plays on, so the last part is always drawn.
  if (key === meltWas && !force && p < .76) return;
  meltWas = key;
  if (melt.width !== Math.round(w * dpr) || melt.height !== Math.round(h * dpr)) { melt.width = Math.round(w * dpr); melt.height = Math.round(h * dpr); }
  const c = melt.getContext('2d');
  c.setTransform(dpr, 0, 0, dpr, 0, 0);
  c.clearRect(0, 0, w, h);
  const css = getComputedStyle(root), [bulk, mine, dim, fg] = ['--bulk', '--mine', '--dim', '--fg'].map(n => css.getPropertyValue(n).trim());
  const cols = big ? 22 : 12, rows = Math.ceil(MANY / cols), bw = Math.min(w / cols, h / rows / 1.4), bh = bw * 1.4, gx = (w - bw * cols) / 2, gy = (h - bh * rows) / 2, gap = bw * .12;
  const place = i => [gx + i % cols * bw + gap / 2, gy + Math.floor(i / cols) * bh + gap / 2, bw - gap, bh - gap];
  const outline = (x, y, a, b) => { c.strokeStyle = dim; c.lineWidth = 2; c.strokeRect(x + 1, y + 1, Math.max(0, a - 2), Math.max(0, b - 2)); };
  c.font = `600 ${parseFloat(css.fontSize)}px "Albert Sans", sans-serif`;
  c.textBaseline = 'top';
  const say = (t, x, y) => { c.fillStyle = fg; c.fillText(t, x, y); };
  const note = $('.key span');
  if (still()) {
    note.style.opacity = 1;
    note.textContent = 'One block is 4 MB';
    // Without motion, both amounts stand side by side.
    const k = big ? .78 : .68, s = bw * k, right = w;
    for (let i = 0; i < MANY; i++) { c.fillStyle = bulk; const [x, y, a, b] = place(i); c.fillRect((x - gx) * k, y, a * k, b); }
    for (let i = 0; i < FEW + ROUND; i++) {
      const row = Math.floor(i / 4), at = [right - (4 - i % 4) * s, gy + row * bh + gap / 2 + (i < FEW ? 0 : bh), s - gap * k, bh - gap];
      if (i < FEW) { c.fillStyle = mine; c.fillRect(...at); } else outline(...at);
    }
    c.textAlign = 'right';
    say('TermiPlay', right, gy + bh + 2);
    ['the terminal', 'window'].forEach((t, i) => say(t, right, gy + 5 * bh + 4 + i * parseFloat(css.fontSize) * 1.25));
    c.textAlign = 'left';
    return;
  }
  // The blocks start to come while the stage is still arriving.
  const r = proof.getBoundingClientRect(), early = innerHeight * .7, fill = clamp((68 - r.top + early) / (early + (r.height - innerHeight) * .15)) * MANY;
  // One after the other: the heavy blocks go, the others take their colours, their names come and go, and only then they travel.
  const drain = smooth((p - .16) / .25) * (MANY - FEW - ROUND), sort = smooth((p - .41) / .06), move = smooth((p - .46) / .05), names = smooth((p - .49) / .04) * (1 - smooth((p - .61) / .04)), flat = smooth((p - .65) / .14), open = smooth((p - .77) / .2);
  // The window they become. On phones it is the queue and the player below it, large enough to read.
  const wide = big ? W : 38, cell = big ? Math.min((w - 4) / W, (h - 4) / H / 2) : (w - 4) / wide, row = cell * 2, from = big ? 0 : 2, below = big ? 6 : 4, above = big ? 36 : Math.min(15, Math.floor((h - 4) / row) - below), high = above + below;
  const ww = wide * cell, wh = high * row, wx = (w - ww) / 2, wy = (h - wh) / 2, ly = wy + (above + .5) * row;
  if (open > 0) {
    // Whole rows at a time, outwards from the line.
    const up = Math.round(above * open), down = Math.round(below * open), { cw, ch } = hero;
    const draw = (y, n, to, cols = wide) => { if (n > 0) c.drawImage(hero.canvas, 0, y * ch, cols * cw, n * ch, wx, wy + to * row, cols * cell, n * row); };
    draw(from + above - up, up, above - up, big ? W : 37);
    draw(36, big ? down : Math.min(3, down), above);
    // The player's last row, as far as its words fit.
    if (!big && down > 3) draw(39, 1, above + 3, 27);
  }
  const left = 1 - smooth((open - .1) / .3);
  note.style.opacity = left;
  note.textContent = 'One block is 4 MB';
  // From the last to the first, so the four of TermiPlay lie above the others.
  for (let i = MANY; i--;) {
    const stays = i < FEW + ROUND, size = clamp(fill - i) * (stays ? 1 : 1 - clamp(drain - (MANY - 1 - i)));
    if (size <= 0) continue;
    let [x, y, a, b] = place(i);
    const go = to => { [x, y, a, b] = [x, y, a, b].map((v, n) => v + (to[n] - v) * flat); };
    c.globalAlpha = 1;
    if (!stays) { c.fillStyle = bulk; c.fillRect(x, y + b * (1 - size) / 2, a, b * size); continue; }
    if (i >= FEW && !big) { const to = place(i - FEW + 2 * cols); x += (to[0] - x) * move; y += (to[1] - y) * move; }
    if (i < FEW) {
      const th = Math.max(3, row / 5);
      go([wx + i * ww / FEW, ly - th / 2, ww / FEW + .5, th]);
      c.globalAlpha = left;
    } else {
      // The outlined ones become the frame: one at the left, five along the top, five along the bottom, one at the right.
      const n = i - FEW - 1, side = ww / 5;
      go(n < 0 ? [wx - 2, wy - 2, 2, wh + 4] : n < 5 ? [wx + n * side - 1, wy - 2, side + 2, 2] : n < 10 ? [wx + (n - 5) * side - 1, wy + wh, side + 2, 2] : [wx + ww, wy - 2, 2, wh + 4]);
      c.globalAlpha = sort;
      outline(x, y, a, b);
      c.globalAlpha = 1 - sort;
    }
    c.fillStyle = bulk;
    c.fillRect(x, y, a, b * size);
    if (i < FEW) { c.globalAlpha = left * sort; c.fillStyle = mine; c.fillRect(x, y, a, b * size); }
  }
  c.globalAlpha = names;
  if (c.globalAlpha > 0) {
    say('TermiPlay', place(0)[0], gy + bh + 2);
    if (big) say('the terminal window', place(FEW)[0], gy + bh + 2); else say('the terminal window', place(0)[0], gy + 3 * bh + 2);
  }
  c.globalAlpha = 1;
}
function proofAt() { const r = proof.getBoundingClientRect(); return clamp((68 - r.top) / (r.height - innerHeight)); }

// ---- colours ----

const rgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16));
const hex = c => '#' + c.map(v => Math.round(v).toString(16).padStart(2, '0')).join('');
const mix = (a, b, k) => hex(rgb(a).map((v, i) => v + (rgb(b)[i] - v) * k));
const shine = h => { const [r, g, b] = rgb(h).map(v => { v /= 255; return v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4; }); return .2126 * r + .7152 * g + .0722 * b; };
const contrast = (a, b) => { const [x, y] = [shine(a), shine(b)].sort((p, q) => q - p); return (x + .05) / (y + .05); };
// The colour itself if it can be read on all of these, otherwise moved towards black or white until it can.
function readable(c, on, least = 4.6) {
  const end = shine(on[0]) > .18 ? '#000000' : '#ffffff';
  for (let k = 0; k <= 1; k += .05) { const t = mix(c, end, k); if (on.every(b => contrast(t, b) >= least)) return t; }
  return end;
}

// Red to orange, and not a grey.
const warm = h => { const [r, g, b] = rgb(h), top = Math.max(r, g, b), low = Math.min(r, g, b); return r === top && top - low > 50 && g - b < (top - low) * .72 && b - g < (top - low) * .5; };

const HOME = { dark: 'Festival', light: 'Paper' };
let look, chosen = null, before = null;
function palette(l) {
  const [bg, , fg, dim, line, key, ...hues] = l.roles, pane = mix(bg, fg, .07), on = [bg, pane], text = readable(fg, on, 7), lead = readable(key, on);
  const v = { '--bg': bg, '--pane': pane, '--fg': text, '--dim': readable(dim, on), '--rule': mix(line, fg, .12), '--key': lead, '--on-key': contrast(lead, '#000000') > contrast(lead, '#ffffff') ? '#000000' : '#ffffff', '--mine': readable(hues[3], on), '--bulk': readable(hues.find(warm) || '#ff7a6b', on) };
  // Heavy is always a warm colour and light never is, whatever a theme calls its first colours.
  if (warm(hues[3])) v['--mine'] = readable(hues.find(h => !warm(h)) || '#45e0c0', on);
  hues.forEach((h, i) => { v['--h' + (i + 1)] = h; });
  return v;
}
function wear() {
  look = dress(chosen || HOME[light() ? 'light' : 'dark']);
  if (chosen) root.dataset.theme = look.light ? 'light' : 'dark';
  root.removeAttribute('style');
  const vars = chosen ? palette(look) : null;
  for (const k in vars) root.style.setProperty(k, vars[k]);
  root.style.setProperty('--screen', look.roles[0]);
  views.forEach(v => v.paint(look));
  bars.forEach(b => drawBars(b, performance.now() / 1000, .1));
  drawMelt(proofAt(), true);
  all('.picks button').forEach(b => { const on = b.dataset.name === look.name; b.setAttribute('aria-checked', on); b.tabIndex = on ? 0 : -1; if (on) b.hidden = false; });
  $('.wearing span').textContent = `This page is wearing ${look.name}.`;
  $('.back').hidden = !chosen && !before;
  $('.back').textContent = chosen ? "Back to TermiPlay's own" : `Back to ${before}`;
  $('.switch').setAttribute('aria-pressed', light());
  return vars;
}
// The new colours cross the page in columns.
function change(from, set) {
  const go = () => { set(); const vars = wear(); store.set('look', JSON.stringify({ name: chosen, light: light(), vars })); };
  if (!document.startViewTransition || calm.matches) { go(); return; }
  root.dataset.from = from > innerWidth / 2 ? 'right' : 'left';
  document.startViewTransition(go);
}
const middle = e => { const r = e.getBoundingClientRect(); return r.left + r.width / 2; };
$('.switch').onclick = e => change(middle(e.currentTarget), () => { root.dataset.theme = light() ? 'dark' : 'light'; before = chosen || before; chosen = null; });
$('.back').onclick = e => { change(middle(e.currentTarget), () => { [chosen, before] = chosen ? [null, chosen] : [before, null]; }); };
matchMedia('(prefers-color-scheme: light)').addEventListener('change', e => { if (!store.get('look')) { root.dataset.theme = e.matches ? 'light' : 'dark'; wear(); } });

const picks = $('.picks'), every = $('.every'), FIRST = ['Festival', 'Paper', 'Mist', 'Midnight', 'Tokyo Night', 'Catppuccin Latte', 'Gruvbox', 'Hackerman'];
const rank = t => { const i = FIRST.indexOf(t[0]); return i < 0 ? FIRST.length : i; };
S.groups.flatMap(g => g.themes).sort((a, b) => rank(a) - rank(b) || a[2] - b[2] || a[0].localeCompare(b[0])).forEach((t, n) => {
  const b = document.createElement('button'), c = t[4];
  b.type = 'button';
  b.setAttribute('role', 'radio');
  b.dataset.name = t[0];
  b.style.setProperty('--i', n);
  b.hidden = n >= FIRST.length;
  // The colours come from the program and are six hexadecimal digits each.
  b.innerHTML = `<svg width="42" height="28" aria-hidden="true"><rect width="42" height="28" fill="#${c[0]}"/>${[[5, 9], [0, 15], [1, 11], [3, 17]].map(([m, tall], k) => `<rect class="bar" x="${5 + k * 8.5}" y="${23 - tall}" width="6.5" height="${tall}" fill="#${m === 5 ? c[5] : c[6 + m]}"/>`).join('')}</svg>`;
  b.append(t[0]);
  b.onclick = () => change(middle(b), () => { chosen = t[0]; });
  picks.append(b);
});
// A set of buttons is one stop for Tab, and the arrow keys go through it.
const rove = box => box.addEventListener('keydown', e => {
  const list = all('button:not([hidden])', box), at = list.indexOf(document.activeElement);
  const to = { ArrowRight: at + 1, ArrowDown: at + 1, ArrowLeft: at - 1, ArrowUp: at - 1, Home: 0, End: list.length - 1 }[e.key];
  if (to === undefined || at < 0) return;
  e.preventDefault();
  // Further up, a key would end the gliding that this starts.
  e.stopPropagation();
  const b = list[(to + list.length) % list.length];
  b.focus({ preventScroll: box !== picks });
  b.click();
});
[picks, $('.place'), ...all('.tries')].forEach(rove);

every.hidden = false;
function showAll(on = true) {
  all('button', picks).forEach((b, i) => { b.hidden = !on && i >= FIRST.length && b.getAttribute('aria-checked') !== 'true'; });
  every.setAttribute('aria-expanded', on);
  every.textContent = on ? 'Show fewer' : 'Show all 38 themes';
}
every.onclick = () => showAll(every.getAttribute('aria-expanded') !== 'true');

// ---- pausing ----

pause.onclick = () => {
  paused = !paused;
  store.set('paused', paused ? '1' : null);
  showPause();
  // The block scene is shorter when it stands still. What is being read stays where it is.
  const seen = all('main > section').find(s => s.getBoundingClientRect().bottom > innerHeight * .4) || proof, top = seen.getBoundingClientRect().top;
  to = null;
  root.classList.toggle('still', still());
  scrollBy(0, seen === proof ? seen.getBoundingClientRect().top - 68 : seen.getBoundingClientRect().top - top);
  drawMelt(proofAt(), true);
};
showPause();

// ---- what the scroll position decides ----

const steps = all('.walk li'), verse = all('.verse p'), links = all('.top nav a, .top .get').sort((a, b) => $(a.hash).compareDocumentPosition($(b.hash)) & 4 ? -1 : 1), parts = links.map(a => $(a.hash)), played = $('.played i'), dots = steps.map(s => {
  const b = document.createElement('button');
  b.type = 'button';
  b.textContent = s.dataset.name;
  b.onclick = () => {
    held = null;
    // The text comes to the middle, as far as the picture can stay in its place for it.
    const r = s.getBoundingClientRect(), walk = $('.walk').getBoundingClientRect(), stage = $('.stage'), under = parseFloat(getComputedStyle(stage).top);
    const y = scrollY + clamp(r.top + r.height / 2 - innerHeight / 2, walk.top - under, walk.bottom - under - stage.offsetHeight);
    if (calm.matches) scrollTo(0, y); else glide(y);
  };
  return $('.place').appendChild(b);
}), apart = $('.apart');
let step = null, line = -2, part = -2;
// An entry becomes the current one. One that was chosen with a button stays until the page is scrolled on.
let held = null;
function enter(at) {
  step = at;
  steps.forEach((s, i) => { s.classList.toggle('now', s === at); dots[i].tabIndex = s === at ? 0 : -1; if (s === at) dots[i].setAttribute('aria-current', 'step'); else dots[i].removeAttribute('aria-current'); });
  if (!narrow.matches) tour.aim(at);
}
function follow() {
  played.style.transform = `scaleX(${clamp(scrollY / Math.max(1, root.scrollHeight - innerHeight))})`;
  const mid = innerHeight * .45;
  const at = steps.findLast(s => s.getBoundingClientRect().top < mid) || steps[0];
  if (held !== null && Math.abs(scrollY - held) > 40) held = null;
  if (at !== step && held === null) enter(at);
  const sung = verse.findLastIndex(p => p.getBoundingClientRect().top < innerHeight * .62);
  if (sung !== line) { line = sung; verse.forEach((p, i) => { p.classList.toggle('sung', i <= sung); p.classList.toggle('now', i === sung); }); apart.dataset.line = sung; }
  const here = parts.findLastIndex(p => p.getBoundingClientRect().top < innerHeight * .4);
  if (here !== part) { part = here; links.forEach(a => a.hash === links[here]?.hash ? a.setAttribute('aria-current', 'true') : a.removeAttribute('aria-current')); }
}

// An entry with more than one picture.
all('.swap').forEach(s => { const tries = all('.tries button', s); tries.forEach(b => { b.onclick = () => { tries.forEach(o => { o.setAttribute('aria-checked', o === b); o.tabIndex = o === b ? 0 : -1; }); s.dataset.to = b.dataset.to; if (b.dataset.view) { s.dataset.view = b.dataset.view; s.dataset.near = b.dataset.near; } held = scrollY; enter(s); if (s.own) { const top = b.getBoundingClientRect().top; own(s); scrollBy(0, b.getBoundingClientRect().top - top); } }; }); });

// On phones every entry has its own picture, above its text. They are made when they are needed.
function own(s) {
  s.dataset.near.split(' ').forEach((part, i) => {
    let v = s.own[i];
    if (!v) {
      const c = document.createElement('canvas');
      c.className = 'own';
      c.dataset.cell = 16;
      if (i) c.setAttribute('aria-hidden', true);
      else { c.setAttribute('role', 'img'); c.setAttribute('aria-label', `TermiPlay: ${$('h3', s).textContent}`); }
      $('h3', s).before(c);
      views.push(v = s.own[i] = new View(c));
      watch.observe(c);
    }
    v.crop(part.split(',').map(Number));
    v.paint(look, +s.dataset.to);
  });
}
function phone() {
  step = null;
  if (narrow.matches) for (const s of steps) if (!s.own) { s.own = []; own(s); }
}

// ---- arriving, once ----

const waiting = [...all('#tour h2, #themes h2, #install h2, #inspired h2'), ...all('.rest, .picks, .wide table, .credits, .line')];
all('.rest > .lists li, .credits div').forEach(e => e.style.setProperty('--i', [...e.parentElement.children].indexOf(e)));
const arrive = new IntersectionObserver(es => es.forEach(e => { if (e.isIntersecting) { e.target.classList.remove('wait'); arrive.unobserve(e.target); } }), { rootMargin: '1000000px 0px -18% 0px' });
const watch = new IntersectionObserver(es => es.forEach(e => {
  const v = views.find(v => v.canvas === e.target || v.canvas.closest('.lens') === e.target) || bars.find(b => b.canvas === e.target);
  if (v) v.seen = e.isIntersecting; else proof.seen = e.isIntersecting;
}), { rootMargin: '60px' });
[...views.map(v => v.canvas.closest('.lens') || v.canvas), ...bars.map(b => b.canvas), proof].forEach(e => watch.observe(e));

// ---- smooth scrolling ----
// Only links and buttons glide. Anything the reader does ends it.

// Browsers round where the page is, so the exact place is kept here.
let to = null, at = 0;
const glide = y => { if (to === null) at = scrollY; to = clamp(y, 0, root.scrollHeight - innerHeight); };
['wheel', 'pointerdown', 'touchstart', 'keydown', 'popstate'].forEach(n => addEventListener(n, () => { to = null; }, { passive: true }));
addEventListener('click', e => {
  const a = e.target.closest('a[href^="#"]'), goal = a && $(a.hash);
  if (!goal || a.classList.contains('skip') || e.ctrlKey || e.metaKey || e.shiftKey) return;
  e.preventDefault();
  if (location.hash !== a.hash) history.pushState(null, '', a.hash);
  const y = a.hash === '#top' ? 0 : goal.getBoundingClientRect().top + scrollY - (goal.matches('section') ? 60 : $('.top').offsetHeight + 24), head = $('h1, h2', goal) || goal;
  if (calm.matches) scrollTo(0, y); else glide(y);
  head.tabIndex = -1;
  head.focus({ preventScroll: true });
});

// ---- one clock for everything that moves ----

const layers = bars.filter(b => b.canvas.closest('.full'));
let last = 0, shown = -1;
function tick(ms) {
  const dt = Math.min(.05, (ms - last) / 1000);
  last = ms;
  if (to !== null) {
    at += (to - at) * (1 - Math.exp(-dt * 11));
    if (Math.abs(to - at) < .8) { scrollTo(0, to); to = null; } else scrollTo(0, at);
  }
  follow();
  if (!calm.matches) {
    if (!paused && scrollY < innerHeight * 1.5 && !narrow.matches) {
      // The bars sink behind the window, the far ones faster.
      for (const b of layers) b.canvas.style.transform = `translate3d(0, ${Math.min(scrollY * (b.far ? .34 : .18), 190)}px, 0)`;
    }
    tour.move(dt);
    const p = proof.seen ? proofAt() : 0;
    if (proof.seen) drawMelt(p);
    const n = Math.floor(ms / 1000 * FPS), next = n !== shown && !paused ? n : null;
    shown = n;
    for (const v of views) if (v.sweep || v.seen || v === hero && p > .76) v.tick(performance.now(), next);
    if (!paused || bars.some(b => ms / 1000 - b.born < 1)) for (const b of bars) if (b.seen) drawBars(b, ms / 1000, dt);
  }
  else if (!paused) {
    // Less motion was asked for; pressing Play asks for the pictures all the same.
    const n = Math.floor(ms / 1000 * FPS);
    if (n !== shown) { shown = n; for (const v of views) if (v.seen) v.tick(ms, n); }
  }
  requestAnimationFrame(tick);
}
addEventListener('resize', () => { if (!look) return; tour.place(); drawMelt(proofAt(), true); bars.forEach(b => drawBars(b, performance.now() / 1000, .1)); });

// ---- start ----

try { const k = JSON.parse(store.get('look')); if (k?.name && dress(k.name)) chosen = k.name; } catch { /* an old or broken note: start fresh */ }
const ready = Promise.allSettled([document.fonts.load('400 24px "Cascadia Mono"'), document.fonts.load('700 24px "Cascadia Mono"'), document.fonts.load('400 24px "Cascadia Mono"', '─'), ...Object.values(signs).map(i => i.decode().catch(() => {}))]);
ready.finally(() => {
  wear();
  if (scrollY < 200) hero.paint(look, 0, 800);
  bars.forEach(b => { b.born = performance.now() / 1000; });
  all('[data-logo]').forEach(c => c.getContext('2d').drawImage(signs[c.dataset.logo], 0, 0, 48, 48));
  phone();
  narrow.addEventListener('change', phone);
  follow();
  // Only now may anything hide, so a page whose script failed shows everything.
  waiting.forEach(e => { e.classList.add('wait'); arrive.observe(e); });
  root.classList.add('js');
  // The blocks only have a size from here on.
  drawMelt(proofAt(), true);
  requestAnimationFrame(tick);
  // The other screens come when the tour is a screen and a half away.
  const near = new IntersectionObserver(es => { if (es.some(e => e.isIntersecting)) { near.disconnect(); more(); } }, { rootMargin: '150% 0px' });
  [$('#tour'), $('#themes')].forEach(e => near.observe(e));
});
document.addEventListener('copied', () => bars.forEach(b => { if (b.seen) b.kick = 1; }));

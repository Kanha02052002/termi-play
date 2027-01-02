'use strict';
// What has to work at once: copying, the menu, light and dark. The drawing follows in screens.js and site.js.
const root = document.documentElement;
const calm = matchMedia('(prefers-reduced-motion: reduce)'), narrow = matchMedia('(max-width: 860px), (max-width: 53em)');
const $ = (q, e = document) => e.querySelector(q), all = (q, e = document) => [...e.querySelectorAll(q)];
const store = { get(k) { try { return localStorage.getItem('termi-play.' + k); } catch { return null; } }, set(k, v) { try { v === null ? localStorage.removeItem('termi-play.' + k) : localStorage.setItem('termi-play.' + k, v); } catch { /* private windows: not kept */ } } };
const light = () => root.dataset.theme === 'light';
let paused = calm.matches || store.get('paused') === '1';

// site.js puts its own functions in place of these two, which also know the other themes and the pictures.
$('.switch').onclick = () => {
  const on = light() ? 'dark' : 'light';
  root.removeAttribute('style');
  delete root.dataset.own;
  root.dataset.theme = on;
  $('.switch').setAttribute('aria-pressed', light());
  store.set('look', JSON.stringify({ name: null, light: light() }));
};
$('.switch').setAttribute('aria-pressed', light());
const pause = $('.pause');
function showPause() {
  const name = paused ? 'Play the moving pictures' : 'Pause the moving pictures';
  pause.classList.toggle('on', paused);
  pause.setAttribute('aria-label', name);
  pause.title = name;
}
pause.onclick = () => { paused = !paused; store.set('paused', paused ? '1' : null); showPause(); };
showPause();

// ---- the sections, on small screens ----

const menu = $('.menu'), nav = $('#sections');
function fold(open) { nav.classList.toggle('open', open); menu.setAttribute('aria-expanded', open); }
menu.onclick = () => fold(!nav.classList.contains('open'));
addEventListener('click', e => { if (!menu.contains(e.target)) fold(false); });
addEventListener('keydown', e => { if (e.key === 'Escape' && nav.classList.contains('open')) { fold(false); menu.focus(); } });

// ---- copying and sending ----

const system = navigator.userAgentData?.platform || navigator.platform || '';
$('.other').hidden = !system || /win/i.test(system) || matchMedia('(pointer: coarse)').matches;

const touch = matchMedia('(pointer: coarse)').matches;
all('.copy').forEach(b => b.onclick = async () => {
  const row = b.closest('.line'), command = $('code', row), next = $('.steps p', row.parentElement.matches('li') ? row : row.parentElement);
  // What to do next takes the place of the small line below. It is there before it is filled, so that it is read out.
  const then = t => { next?.closest('.next')?.classList.add('done'); setTimeout(() => { (next || $('.said')).textContent = t; }, 50); };
  try { await navigator.clipboard.writeText(command.textContent); b.textContent = 'Copied'; then(next ? 'Copied. Now do this:' : 'Copied'); row.classList.add('hit'); document.dispatchEvent(new Event('copied')); }
  catch { getSelection().selectAllChildren(command); b.textContent = touch ? 'Hold to copy' : 'Press Ctrl+C'; then(touch ? 'Hold the line, copy, then:' : 'Press Ctrl+C, then:'); }
  setTimeout(() => { b.textContent = 'Copy'; row.classList.remove('hit'); }, 2500);
});
if (matchMedia('(pointer: coarse) and (max-width: 860px)').matches) {
  const address = location.href.split('#')[0];
  $('.acts .send').hidden = $('.touch').hidden = false;
  $('.acts a.main').hidden = true;
  root.classList.add('phone');
  $('.pc').open = false;
  // As with Copy, the button itself says what happened.
  const tell = (b, t) => { b.style.minWidth = `${b.offsetWidth}px`; b.textContent = $('.said').textContent = t; setTimeout(() => { b.textContent = 'Send myself the link'; b.style.minWidth = ''; $('.said').textContent = ''; }, 2500); };
  all('.send').forEach(b => b.onclick = async () => {
    try {
      if (navigator.share) await navigator.share({ title: 'TermiPlay', url: address });
      else { await navigator.clipboard.writeText(address); tell(b, 'Link copied'); }
    } catch (e) { if (e.name !== 'AbortError') prompt('Copy this link, and open it on your PC:', address); }
  });
}
// A link to something folded unfolds it.
function unfold(goal) { for (let d = goal?.closest('details'); d; d = d.parentElement.closest('details')) d.open = true; }
function arrived() { const goal = document.getElementById(location.hash.slice(1)); if (goal?.closest('details')) { unfold(goal); goal.scrollIntoView(); } }
addEventListener('hashchange', arrived);
arrived();
root.classList.add('ready');

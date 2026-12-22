// uttr.'s page: the welcome, then speech coming in and leaving typed.
// The sentences are made up; nothing here is anyone's dictation.
const root = document.documentElement;
const still = matchMedia('(prefers-reduced-motion: reduce)').matches;

// The stream. What is said is the typed text without its capitals and punctuation.
const TYPED = 'Remind me to water the plants when I get home tonight. Three eggs, oat milk, coffee, and something sweet for after dinner. Running ten minutes late, save me a seat by the window. ';
const SAID = TYPED.toLowerCase().replace(/[.,]/g, '');
const SPEED = 42; // pixels a second

const hero = document.querySelector('.hero');
const flow = hero.querySelector('.flow');
const [pathIn, pathOut] = flow.querySelectorAll('path');
const [said, typed] = flow.querySelectorAll('textPath');
const [ruleSaid, ruleTyped] = flow.querySelectorAll('.rule');

// Where a part sits inside the hero, whatever is moving it at the moment.
const place = (part) => {
  let x = 0, y = 0;
  for (let at = part; at && at !== hero; at = at.offsetParent) { x += at.offsetLeft; y += at.offsetTop; }
  return { x, y, w: part.offsetWidth, h: part.offsetHeight };
};
// The length one passage takes before it repeats.
const period = (rule, text) => {
  rule.textContent = text + text;
  const twice = rule.getComputedTextLength();
  rule.textContent = text;
  return twice - rule.getComputedTextLength();
};

let lay = null;
function fit() {
  const W = hero.offsetWidth;
  if (!W) return;
  const pill = place(hero.querySelector('.pill')), head = place(hero.querySelector('h1'));
  const cx = pill.x + pill.w / 2, cy = pill.y + pill.h / 2;
  const n = (value) => value.toFixed(1);

  if (head.x >= 320) {
    // Room beside the headline: the speech turns a loop there before it comes down to the pill.
    const r = Math.min(head.x * 0.3, 112);
    const lx = head.x / 2, ly = head.y + head.h / 2 + r * 0.3;
    const turn = Math.min(Math.max(Math.atan2(cy - ly - r, cx - lx), 0.4), 0.9);
    const ex = lx - r * Math.sin(turn), ey = ly + r * Math.cos(turn);
    const reach = Math.hypot(cx - ex, cy - ey);
    pathIn.setAttribute('d', `M -40 ${n(ly + r)} L ${n(lx)} ${n(ly + r)} A ${n(r)} ${n(r)} 0 0 0 ${n(lx)} ${n(ly - r)} A ${n(r)} ${n(r)} 0 0 0 ${n(ex)} ${n(ey)}`
      + ` C ${n(ex + Math.cos(turn) * reach * 0.4)} ${n(ey + Math.sin(turn) * reach * 0.4)} ${n(cx - reach * 0.4)} ${n(cy - reach * 0.03)} ${n(cx)} ${n(cy)}`);
  } else {
    // No room for the loop: the speech comes in high and bends once on its way down.
    // It never starts above the buttons' bottom edge.
    const acts = place(hero.querySelector('.actions'));
    const rise = Math.min(W * 0.36, 150, (cy - acts.y - acts.h - parseFloat(getComputedStyle(flow).fontSize)) / 1.1);
    pathIn.setAttribute('d', `M -40 ${n(cy - rise)} C ${n(cx * 0.95)} ${n(cy - rise * 1.1)} ${n(cx * 0.05)} ${n(cy + rise * 0.05)} ${n(cx)} ${n(cy)}`);
  }
  const far = W + 40 - cx, lift = Math.min(Math.max(W * 0.1, 64), 132);
  pathOut.setAttribute('d', `M ${n(cx)} ${n(cy)} C ${n(cx + far * 0.32)} ${n(cy + lift * 0.06)} ${n(cx + far * 0.6)} ${n(cy - lift * 0.5)} ${n(W + 40)} ${n(cy - lift)}`);

  const lengthIn = pathIn.getTotalLength(), passageIn = period(ruleSaid, SAID), passageOut = period(ruleTyped, TYPED);
  if (!passageIn || !passageOut) return;
  // One passage more than the path holds, so the stream never shows an end.
  const copies = Math.ceil(lengthIn / passageIn) + 1;
  said.textContent = SAID.repeat(copies);
  typed.textContent = TYPED.repeat(Math.ceil(pathOut.getTotalLength() / passageOut) + 1);
  lay = { lengthIn, passageIn, passageOut, copies };
  draw(performance.now());
}

// Both streams move one passage in the same time, so the words that go into the pill are the ones that come out.
function draw(now) {
  const part = still ? 0.4 : (now / 1000 * SPEED / lay.passageIn) % 1;
  said.setAttribute('startOffset', lay.lengthIn - (lay.copies - part) * lay.passageIn);
  typed.setAttribute('startOffset', -(1 - part) * lay.passageOut);
}

new ResizeObserver(fit).observe(hero);
document.fonts.ready.then(fit);
if (!still) requestAnimationFrame(function step(now) { if (lay) draw(now); requestAnimationFrame(step); });

// The welcome: the name rises, its period opens into the pill and listens, then the name goes up to its corner.
if (root.dataset.intro === 'in') {
  const intro = document.querySelector('.intro'), big = intro.querySelector('.big'), mark = document.querySelector('.wordmark');
  const timers = [], stop = new AbortController();
  const at = (ms, step) => timers.push(setTimeout(step, ms));
  const end = () => { timers.forEach(clearTimeout); stop.abort(); delete root.dataset.intro; };
  // Any click, key or scroll goes straight to the page.
  const skip = () => { timers.forEach(clearTimeout); stop.abort(); intro.classList.add('fade'); root.dataset.intro = 'go'; setTimeout(end, 350); };
  intro.addEventListener('click', skip, { signal: stop.signal });
  for (const type of ['keydown', 'wheel', 'touchmove']) addEventListener(type, skip, { signal: stop.signal, passive: true });

  const sized = getComputedStyle(big);
  Promise.race([document.fonts.load(`600 1em ${sized.fontFamily}`).catch(() => {}), new Promise((done) => setTimeout(done, 1200))]).then(() => {
    if (stop.signal.aborted) return;
    // Where the period's ink sits, in ems, so the pill starts exactly on it.
    const pen = document.createElement('canvas').getContext('2d');
    pen.font = `600 100px ${sized.fontFamily}`;
    const ink = pen.measureText('.'), dot = intro.querySelector('.dot');
    dot.style.setProperty('--left', `${-ink.actualBoundingBoxLeft / 100}em`);
    dot.style.setProperty('--bottom', `${-ink.actualBoundingBoxDescent / 100}em`);
    dot.style.setProperty('--wide', `${(ink.actualBoundingBoxLeft + ink.actualBoundingBoxRight) / 100}em`);
    dot.style.setProperty('--tall', `${(ink.actualBoundingBoxAscent + ink.actualBoundingBoxDescent) / 100}em`);

    // The welcome is on its way: the page's own five-second way out stands down.
    clearTimeout(window.introTimer);
    // Every step counts from the first frame drawn, so a tab opened in the background plays in order.
    requestAnimationFrame(() => requestAnimationFrame(() => {
      if (stop.signal.aborted) return;
      intro.classList.add('up');
      at(750, () => intro.classList.add('wide', 'open'));
      at(1700, () => intro.classList.remove('wide'));
      at(2250, () => {
        // Line the big name up with the small one: scale by their sizes, move by their corners.
        const box = big.getBoundingClientRect(), first = big.firstElementChild.getBoundingClientRect(), to = mark.getBoundingClientRect();
        const small = getComputedStyle(mark), k = parseFloat(small.fontSize) / parseFloat(sized.fontSize);
        big.style.transform = `translate(${to.left - box.left - (first.left - box.left) * k}px, ${to.top + parseFloat(small.paddingTop) - box.top - (first.top - box.top) * k}px) scale(${k})`;
        root.dataset.intro = 'go';
      });
      at(3300, end);
    }));
  });
}

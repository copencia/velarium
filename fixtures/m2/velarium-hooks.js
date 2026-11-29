// Acceptance hooks for automated runs on the Velarium host. They observe the
// fixture from outside React and never change what the fixture renders.
//
// The host evaluates window.velariumFixtureLayout() after each load and
// window.velariumFixtureReport() when the window is closed (host/src/main.rs).
// scripts/servo-host-m2-smoke.sh drives real mouse and keyboard input; the
// steps that have no real input path in the host are scripted here:
//   home    -> the runner clicks Details; on that hashchange this script calls
//              history.back() and then history.forward() and records each view
//   form    -> the runner clicks the input, types and presses Enter; after the
//              submit this script reloads the page once
//   reload  -> after the reload this script records the stored value, the
//              fetch result and computed styles, then sets the title to done
// Progress is kept in sessionStorage, which Servo keeps per webview and origin
// across reloads. A fresh webview starts at "home" and clears fixture storage.

const STATE_KEY = 'velarium-m2-harness';
const STORAGE_KEY = 'velarium-fixture'; // the key src.jsx persists to
const TITLE_HISTORY = 'velarium-m2-history';
const TITLE_DONE = 'velarium-m2-done';

const $ = (selector) => document.querySelector(selector);
const view = () => $('h2')?.textContent ?? null;
const outputs = () => [...document.querySelectorAll('output')].map((o) => o.textContent);

function load() {
  try { return JSON.parse(sessionStorage.getItem(STATE_KEY)) || null; }
  catch (e) { return { phase: 'error', error: 'sessionStorage: ' + e }; }
}
function save() {
  try { sessionStorage.setItem(STATE_KEY, JSON.stringify(state)); }
  catch (e) { state.error = 'sessionStorage: ' + e; }
}
function fail(message) {
  state.phase = 'error';
  state.error = message;
  save();
  document.title = TITLE_DONE;
}

// Resolves once predicate() is truthy, polling for up to `ms`.
function until(predicate, ms = 5000) {
  return new Promise((resolve, reject) => {
    const started = Date.now();
    (function poll() {
      let value;
      try { value = predicate(); } catch (e) { return reject(e); }
      if (value) return resolve(value);
      if (Date.now() - started > ms) return reject(new Error('timed out'));
      setTimeout(poll, 25);
    })();
  });
}

function nextHashChange(ms = 5000) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('no hashchange')), ms);
    addEventListener('hashchange', () => { clearTimeout(timer); resolve(location.hash); }, { once: true });
  });
}

let state = load();
if (!state) {
  // First document in this webview: start from empty fixture storage.
  try { localStorage.removeItem(STORAGE_KEY); } catch {}
  state = { phase: 'home', loads: 0 };
}
state.loads = (state.loads || 0) + 1;
save();

addEventListener('DOMContentLoaded', () => {
  if (state.phase === 'home') {
    until(() => view())
      .then(() => { state.initial = { hash: location.hash, view: view() }; save(); })
      .catch((e) => fail('initial render: ' + e.message));
  } else if (state.phase === 'reload') {
    afterReload().catch((e) => fail('after reload: ' + e.message));
  }
});

// home: the runner's click on Details is the first hashchange.
addEventListener('hashchange', () => {
  if (state.phase !== 'home') return;
  state.phase = 'history';
  save();
  historySteps().catch((e) => fail('history: ' + e.message));
}, { once: true });

async function historySteps() {
  state.details = { hash: location.hash, view: await until(() => view() === 'Details' && view()) };
  let change = nextHashChange();
  history.back();
  await change;
  state.back = { hash: location.hash, view: await until(() => view() === 'Home' && view()) };
  change = nextHashChange();
  history.forward();
  await change;
  state.forward = { hash: location.hash, view: await until(() => view() === 'Details' && view()) };
  state.phase = 'form';
  save();
  document.title = TITLE_HISTORY;
}

// form: the runner focuses the input, types and presses Enter. React handles
// submit on its root; this listener on window runs after it.
addEventListener('submit', (event) => {
  if (state.phase !== 'form') return;
  const input = $('input');
  state.submit = {
    defaultPrevented: event.defaultPrevented,
    focusedInput: document.activeElement === input,
    input: input.value,
  };
  until(() => outputs()[0] === input.value)
    .then(() => {
      state.submit.stored = outputs()[0];
      try { state.submit.localStorage = localStorage.getItem(STORAGE_KEY); } catch {}
      state.phase = 'reload';
      save();
      location.reload();
    })
    .catch((e) => fail('submit: ' + e.message));
});

async function afterReload() {
  let navigationType = null;
  try { navigationType = performance.getEntriesByType('navigation')[0]?.type ?? null; } catch {}
  await until(() => view());
  // src.jsx reads localStorage in an effect after the first render.
  const stored = await until(() => outputs()[0] || false).catch(() => outputs()[0]);
  const network = await until(() => outputs()[1] !== 'pending' && outputs()[1]).catch(() => outputs()[1]);
  const main = getComputedStyle($('main'));
  const body = getComputedStyle(document.body);
  const h1 = $('h1').getBoundingClientRect();
  state.reload = { navigationType, hash: location.hash, view: view(), stored, fetch: network };
  state.styles = {
    mainDisplay: main.display,
    mainRowGap: main.rowGap,
    bodyFontFamily: body.fontFamily,
    bodyFontSize: body.fontSize,
    headingSize: { width: Math.round(h1.width), height: Math.round(h1.height) },
  };
  state.phase = 'done';
  save();
  document.title = TITLE_DONE;
}

const centre = (selector) => {
  const element = $(selector);
  if (!element) return null;
  const r = element.getBoundingClientRect();
  return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) };
};
window.velariumFixtureLayout = () => ({
  phase: state.phase,
  details: centre('nav a[href="#/details"]'),
  input: centre('input'),
  devicePixelRatio,
});
window.velariumFixtureReport = () => ({ ...load(), live: { view: view(), outputs: outputs() } });

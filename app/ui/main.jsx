import { useCallback, useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import './main.css';
import logo from '../icons/128x128.png';

const inApp = '__TAURI_INTERNALS__' in window;
// Outside the app (a browser tab on the dev server) the page runs on made-up numbers, to judge the look.
// Loaded only there, so none of it is in the built app.
const call = (name, args) => {
  if (inApp) return invoke(name, args);
  if (import.meta.env.DEV) return import('./demo.js').then((demo) => demo.demoCall(name, args));
  return Promise.reject(new Error('not in the app'));
};

/// The typing speed the time saved is measured against.
const TYPING_WORDS_A_MINUTE = 40;

const TABS = [['home', 'Home'], ['history', 'History'], ['settings', 'Settings']];

/// The modifier keys, by the names the keyboard gives them. Left and right are different keys to hold.
const MODIFIERS = ['ControlLeft', 'ControlRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight', 'ShiftLeft', 'ShiftRight'];

const count = (n) => Math.round(n).toLocaleString();
const dayKey = (date) => `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
const daysAgo = (n) => {
  const date = new Date();
  date.setDate(date.getDate() - n);
  return date;
};

/// The last seven days, oldest first: true where something was dictated.
const lastWeek = (days) => Array.from({ length: 7 }, (_, i) => days.has(dayKey(daysAgo(6 - i))));

/// Days in a row up to today, or up to yesterday when today has not started yet.
function streak(days) {
  let back = days.has(dayKey(new Date())) ? 0 : 1;
  let run = 0;
  while (days.has(dayKey(daysAgo(back)))) {
    run += 1;
    back += 1;
  }
  return run;
}

/// Listens for a custom hold key, and hands back how to stop listening. `done` gets the key codes
/// joined by "+", modifiers first in the order they went down ("AltRight+Backslash", "F13"), or
/// nothing when Esc or leaving the window ended it. The page never sees Fn: that one stays a preset.
function listenForKey(done) {
  const held = new Set();
  const end = (name) => {
    stop();
    done(name);
  };
  const down = (event) => {
    event.preventDefault();
    if (event.repeat || !event.code) return;
    if (event.code === 'Escape') end();
    else if (MODIFIERS.includes(event.code)) {
      held.add(event.code);
      // AltGr arrives as a made-up left Control and then right Alt: only the Alt is a key being held.
      if (event.key === 'AltGraph') held.delete('ControlLeft');
    } else end([...held, event.code].join('+'));
  };
  // A modifier let go before any other key went down is the hold key by itself.
  const up = (event) => {
    event.preventDefault();
    if (held.has(event.code)) end([...held].join('+'));
  };
  const leave = () => end();
  const stop = () => {
    window.removeEventListener('keydown', down, true);
    window.removeEventListener('keyup', up, true);
    window.removeEventListener('blur', leave);
  };
  window.addEventListener('keydown', down, true);
  window.addEventListener('keyup', up, true);
  window.addEventListener('blur', leave);
  return stop;
}

/// Time not spent typing the same words: [number, unit].
function timeSaved(words, seconds) {
  const minutes = Math.max(0, words / TYPING_WORDS_A_MINUTE - seconds / 60);
  if (minutes >= 90) return [(minutes / 60).toLocaleString(undefined, { maximumFractionDigits: 1 }), 'hours'];
  const whole = Math.round(minutes);
  return [String(whole), whole === 1 ? 'minute' : 'minutes'];
}

function App() {
  const [tab, setTab] = useState(window.uttrTab || 'home');
  const [info, setInfo] = useState(null);
  const refresh = useCallback(() => call('overview').then(setInfo, () => {}), []);

  useEffect(() => {
    refresh();
    window.addEventListener('focus', refresh);
    const stops = inApp ? [listen('changed', refresh), listen('tab', ({ payload }) => setTab(payload))] : [];
    return () => {
      window.removeEventListener('focus', refresh);
      stops.forEach((stop) => stop.then((off) => off()));
    };
  }, [refresh]);

  const ready = !!info && info.hasKey && info.accessibility !== false && (info.microphone === null || info.microphone === 'allowed');
  // While a switch is still off, keep looking: it is flipped in another window.
  useEffect(() => {
    if (!info || ready) return undefined;
    const timer = setInterval(refresh, 1500);
    return () => clearInterval(timer);
  }, [!info, ready, refresh]);

  if (!info) return null;
  const hold = info.holdLabel || 'the key';
  return (
    <div className="app">
      <header className="bar" data-tauri-drag-region>
        <div className="wordmark" data-tauri-drag-region><img src={logo} alt="" />uttr</div>
        <nav className="tabs" role="tablist" aria-label="Sections" style={{ '--at': TABS.findIndex(([id]) => id === tab) }}>
          <span className="thumb" aria-hidden="true" />
          {TABS.map(([id, label]) => (
            <button key={id} role="tab" aria-selected={tab === id} onClick={() => setTab(id)}>{label}</button>
          ))}
        </nav>
        <p className="status" data-ready={ready} data-tauri-drag-region>
          <span data-tauri-drag-region>{ready ? `Ready. Hold ${hold} and talk.` : 'Finish setting up to begin.'}</span>
        </p>
      </header>
      <main>
        {tab === 'home' && <Home info={info} ready={ready} hold={hold} refresh={refresh} openHistory={() => setTab('history')} />}
        {tab === 'history' && <History info={info} hold={hold} />}
        {tab === 'settings' && <Settings info={info} refresh={refresh} />}
      </main>
    </div>
  );
}

function Home({ info, ready, hold, refresh, openHistory }) {
  const stats = info.stats ?? {};
  const words = stats.totalWords ?? 0;
  const seconds = stats.totalSeconds ?? 0;
  const days = new Set(stats.activeDays ?? []);
  const [saved, unit] = timeSaved(words, seconds);
  const week = lastWeek(days);
  const run = streak(days);
  const apps = Object.entries(stats.wordsByApp ?? {}).sort((a, b) => b[1] - a[1]).slice(0, 5);
  const recent = (info.history ?? []).slice(0, 5);

  return (
    <div className="page">
      {!ready && (
        <section className="card setup" aria-labelledby="setup-title">
          <h1 id="setup-title">Finish setting up</h1>
          <p className="lead">Then hold {hold} anywhere and talk. Let go and the words are typed where your cursor is.</p>
          <Permissions info={info} refresh={refresh} />
          <KeyField info={info} refresh={refresh} />
        </section>
      )}

      <section className="card hero" aria-labelledby="saved-title">
        <div>
          <h1 id="saved-title" className="label">Time saved</h1>
          <p className="big"><span>{saved}</span> {unit}</p>
          <p className="note">
            {words > 0
              ? `Against typing the same ${count(words)} words at ${TYPING_WORDS_A_MINUTE} words a minute.`
              : 'Dictate a few times and your totals show up here.'}
          </p>
        </div>
        <figure className="week">
          <div className="bars" role="img" aria-label={`Dictated on ${week.filter(Boolean).length} of the last 7 days`}>
            {week.map((on, i) => <span key={i} data-on={on} />)}
          </div>
          <figcaption>
            <strong>{run} day streak</strong>
            <span>One bar for each of the last 7 days. Today is on the right.</span>
          </figcaption>
        </figure>
      </section>

      <section className="tiles" aria-label="Totals">
        <Tile value={count(words)} label="Words dictated" />
        <Tile value={seconds > 0 ? count(words / (seconds / 60)) : '0'} label="Words a minute" />
        <Tile value={count(stats.dictations ?? 0)} label="Dictations" />
        <Tile value={count(days.size)} label="Days used" />
      </section>

      {apps.length > 0 && (
        <section className="card" aria-labelledby="where-title">
          <h2 id="where-title">Where you dictate</h2>
          <ul className="apps">
            {apps.map(([name, n]) => (
              <li key={name}>
                <span className="name">{name}</span>
                <span className="track"><span className="fill" style={{ width: `${Math.max(1.5, (n / apps[0][1]) * 100)}%` }} /></span>
                <span className="n">{count(n)}</span>
              </li>
            ))}
          </ul>
        </section>
      )}

      <section className="card" aria-labelledby="recent-title">
        <div className="heading">
          <h2 id="recent-title">Recent</h2>
          {recent.length > 0 && <button className="quiet" onClick={openHistory}>All history</button>}
        </div>
        {recent.length > 0 ? <Rows items={recent} /> : <p className="empty">Nothing yet. Hold {hold} and talk.</p>}
      </section>
    </div>
  );
}

function Tile({ value, label }) {
  return (
    <div className="card tile">
      <p className="value">{value}</p>
      <p className="label">{label}</p>
    </div>
  );
}

function History({ info, hold }) {
  const history = info.history ?? [];
  if (history.length === 0) {
    return <div className="page"><section className="card"><h1 className="title">History</h1><p className="empty">Nothing yet. Hold {hold} and talk.</p></section></div>;
  }
  const today = dayKey(new Date());
  const yesterday = dayKey(daysAgo(1));
  const groups = [];
  for (const item of history) {
    const date = new Date(item.at * 1000);
    const key = dayKey(date);
    if (groups.at(-1)?.key !== key) {
      const label = key === today ? 'Today' : key === yesterday ? 'Yesterday' : date.toLocaleDateString(undefined, { month: 'long', day: 'numeric', year: 'numeric' });
      groups.push({ key, label, items: [] });
    }
    groups.at(-1).items.push(item);
  }
  const words = history.reduce((sum, item) => sum + item.text.split(/\s+/).filter(Boolean).length, 0);
  return (
    <div className="page">
      <section className="card">
        <div className="heading">
          <h1 className="title">History</h1>
          <p className="note">The last {count(history.length)} dictations, {count(words)} words. Click one to copy it.</p>
        </div>
        {groups.map((group) => (
          <div key={group.key} className="day">
            <h2>{group.label}</h2>
            <Rows items={group.items} />
          </div>
        ))}
      </section>
    </div>
  );
}

/// Dictations as rows. A click copies one: the way back to words that landed nowhere.
function Rows({ items }) {
  const [copied, setCopied] = useState(null);
  const copy = (item) => call('copy', { text: item.text }).then(() => {
    setCopied(item.at);
    setTimeout(() => setCopied((now) => (now === item.at ? null : now)), 1400);
  }, () => {});
  return (
    <ul className="rows">
      {items.map((item, i) => (
        <li key={`${item.at}.${i}`}>
          <button onClick={() => copy(item)}>
            <time>{new Date(item.at * 1000).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })}</time>
            <span className="said">{item.text}</span>
            <span className="from" data-copied={copied === item.at} aria-live="polite">{copied === item.at ? 'Copied' : item.app ?? ''}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

function Settings({ info, refresh }) {
  return (
    <div className="page">
      <HoldKey info={info} refresh={refresh} />

      <section className="card" aria-labelledby="key-title">
        <h2 id="key-title" className="title">AssemblyAI</h2>
        <KeyField info={info} refresh={refresh} />
      </section>

      {info.mac && (
        <section className="card" aria-labelledby="allow-title">
          <h2 id="allow-title" className="title">Permissions</h2>
          <Permissions info={info} refresh={refresh} />
        </section>
      )}

      {info.feedback && (
        <section className="card beside" aria-labelledby="feedback-title">
          <div>
            <h2 id="feedback-title" className="title">Feedback</h2>
            <p className="note">What went wrong, or what you wish it did. It opens a new issue on GitHub.</p>
          </div>
          <button className="tinted" onClick={() => call('open', { what: 'feedback' })}>Send feedback</button>
        </section>
      )}

      <footer className="about">
        <p>uttr {info.version}. Free and open source, under the MIT license.</p>
      </footer>
    </div>
  );
}

/// The presets, and Custom: any key or keys the page can see. A hold key in use that is no preset is a custom one.
function HoldKey({ info, refresh }) {
  const [listening, setListening] = useState(false);
  const [error, setError] = useState('');
  const custom = !info.holdKeys.some((key) => key.name === info.holdKey);
  // The app answers a key it will not take with one sentence, shown under the choices.
  const choose = (name) => {
    setListening(false);
    setError('');
    call('set_hold_key', { name }).then(refresh, (why) => setError(String(why)));
  };
  useEffect(() => {
    if (!listening) return undefined;
    // The app lets its own hold key through to this window meanwhile, and starts no dictation with it.
    const hearing = (on) => call('hearing_key', { on }).catch(() => {});
    hearing(true);
    const stop = listenForKey((name) => (name ? choose(name) : setListening(false)));
    return () => { stop(); hearing(false); };
  }, [listening]);

  return (
    <section className="card" aria-labelledby="hold-title">
      <h1 id="hold-title" className="title">Hold key</h1>
      <p className="note">Hold it to talk, let go to type. Esc while holding throws the dictation away.</p>
      <div className="choices" role="radiogroup" aria-labelledby="hold-title">
        {info.holdKeys.map((key) => (
          <button key={key.name} role="radio" aria-checked={key.name === info.holdKey} onClick={() => choose(key.name)}>
            {key.label}
          </button>
        ))}
        <button role="radio" aria-checked={custom} aria-describedby="hold-said" data-listening={listening} onClick={() => { setError(''); setListening(!listening); }}>
          {custom ? `Custom: ${info.holdLabel}` : 'Custom'}
        </button>
      </div>
      <p id="hold-said" className="hearing" role="status">{listening ? 'Press the key or keys you want to hold. Esc to stop.' : ''}</p>
      <p className="said-wrong" role="alert">{error}</p>
    </section>
  );
}

/// The two switches macOS keeps. Other systems have none, and nothing is drawn.
function Permissions({ info, refresh }) {
  const steps = [];
  if (info.microphone) {
    steps.push({
      title: 'Microphone',
      detail: 'uttr listens only while you hold the key.',
      done: info.microphone === 'allowed',
      label: info.microphone === 'ask' ? 'Allow' : 'Open settings',
      act: () => (info.microphone === 'ask' ? call('ask_microphone') : call('open', { what: 'microphone' })),
    });
  }
  if (info.accessibility !== null) {
    steps.push({
      title: 'Accessibility',
      detail: 'Lets uttr see the hold key and type for you.',
      done: info.accessibility,
      label: 'Open settings',
      act: () => call('open', { what: 'accessibility' }),
    });
  }
  return (
    <ul className="steps">
      {steps.map((step) => (
        <li key={step.title} data-done={step.done}>
          <Mark done={step.done} />
          <div>
            <p className="name">{step.title}</p>
            <p className="note">{step.detail}</p>
          </div>
          {step.done ? <span className="state">On</span> : <button className="tinted" onClick={() => step.act().then(refresh, refresh)}>{step.label}</button>}
        </li>
      ))}
    </ul>
  );
}

function KeyField({ info, refresh }) {
  const [key, setKey] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const save = async (event) => {
    event.preventDefault();
    setBusy(true);
    setError('');
    try {
      await call('save_key', { key });
      setKey('');
      await refresh();
    } catch (why) {
      setError(String(why));
    }
    setBusy(false);
  };
  return (
    <form className="key" onSubmit={save}>
      <div className="steps">
        <div data-done={info.hasKey} className="row">
          <Mark done={info.hasKey} />
          <div>
            <label className="name" htmlFor="key">AssemblyAI key</label>
            <p className="note">
              {info.hasKey
                ? 'A key is saved on this computer. Paste another to replace it.'
                : 'AssemblyAI turns what you say into text. Get a key through this invite link and a new account starts with $100 in free credits. The key is saved on this computer and sent only to AssemblyAI.'}
            </p>
          </div>
          <button type="button" className="tinted" onClick={() => call('open', { what: 'key' })}>Get a key</button>
        </div>
      </div>
      <div className="field">
        <input id="key" type="password" autoComplete="off" spellCheck={false} placeholder="Paste your key" value={key} onChange={(event) => setKey(event.target.value)} aria-describedby="key-said" />
        <button className="primary" disabled={busy || !key.trim()}>{busy ? 'Checking' : 'Save'}</button>
      </div>
      <p id="key-said" className="said-wrong" role="alert">{error}</p>
    </form>
  );
}

function Mark({ done }) {
  return (
    <svg className="mark" width="20" height="20" viewBox="0 0 20 20" aria-hidden="true">
      <circle cx="10" cy="10" r="10" />
      {done && <path d="M5.8 10.4l2.8 2.8 5.6-6" fill="none" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />}
    </svg>
  );
}

createRoot(document.getElementById('root')).render(<App />);

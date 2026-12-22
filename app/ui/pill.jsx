import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { VoiceBeam } from 'voice-glow';
import './pill.css';

const inApp = '__TAURI_INTERNALS__' in window;

// The glow at its fullest, on the glow's own 0 to 1 scale: past this it washes over the words.
// The voice at its loudest reaches it.
const FULLEST = 0.2;

function Pill() {
  const [state, setState] = useState('idle'); // idle | listening | working
  const [words, setWords] = useState('');
  const level = useRef(0);
  const [notice, setNotice] = useState(null); // { title, message, action: { label, what } | null }
  const [reading, setReading] = useState(false); // the pointer is on the notice: it stays

  useEffect(() => {
    if (!inApp) return demo(setState, setWords, level, setNotice);
    // Sent before this page was listening (at launch, say): still to be shown.
    invoke('waiting_notice').then((waiting) => waiting && setNotice(waiting));
    let last = 'idle';
    const stops = [
      listen('state', ({ payload }) => {
        // A new hold takes the notice away. Only the change into listening does: the app repeats the
        // state during a hold, and a notice about the dictation before it may arrive then.
        if (payload === 'listening' && last !== 'listening') setNotice(null);
        // A calm, steady glow while the text is on its way; nothing at rest.
        if (payload !== 'listening') level.current = payload === 'working' ? 0.6 : 0;
        last = payload;
        setState(payload);
      }),
      listen('level', ({ payload }) => { level.current = payload; }),
      // The app clears the words when a hold begins; state events repeat during one.
      listen('words', ({ payload }) => setWords(payload)),
      listen('notice', ({ payload }) => { setReading(false); setNotice(payload); }),
    ];
    return () => stops.forEach((stop) => stop.then((off) => off()));
  }, []);

  const dismiss = () => setNotice(null);
  // The app is told where the card is, or that it is gone: the window takes clicks only there.
  const card = useRef(null);
  useLayoutEffect(() => {
    if (!inApp) return;
    // Its laid-out box: the card is still growing in when this runs.
    const box = card.current;
    invoke('notice_card', { card: box ? [box.offsetLeft, box.offsetTop, box.offsetWidth, box.offsetHeight] : null });
  }, [notice]);
  // A notice leaves by itself, but not while it is being read.
  useEffect(() => {
    if (!notice || reading) return undefined;
    const timer = setTimeout(dismiss, 8000);
    return () => clearTimeout(timer);
  }, [notice, reading]);

  const shown = state !== 'idle';
  return (
    <div className="stage">
      {notice && (
        <div className="notice" role="alert" ref={card} onMouseEnter={() => setReading(true)} onMouseLeave={() => setReading(false)}>
          <h1>{notice.title}</h1>
          <button className="close" aria-label="Dismiss" onClick={dismiss}>
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M1 1l8 8M9 1l-8 8" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" /></svg>
          </button>
          <p>{notice.message}</p>
          {notice.action && (
            <button className="act" onClick={() => { if (inApp) invoke('open', { what: notice.action.what }); dismiss(); }}>
              {notice.action.label}
            </button>
          )}
        </div>
      )}
      <div className="pill" data-shown={shown} data-state={state} role="status">
        {/* The glow keeps voice-glow's own colors: only its size and the pill's shape are set here. */}
        <VoiceBeam
          type="pill"
          scale={1.1}
          theme="auto"
          level={() => level.current * FULLEST}
          idle={0.12}
          active={shown}
          borderRadius={22}
        >
          <div className="body">
            <div className="line">
              <span className="words" data-waiting={!words}>{words || (state === 'listening' ? 'Listening' : '')}</span>
            </div>
          </div>
        </VoiceBeam>
      </div>
    </div>
  );
}

// Outside the app (a browser tab on the dev server): a made-up voice, to judge the look.
function demo(setState, setWords, level, setNotice) {
  if (!import.meta.env.DEV) return undefined;
  // ?notice shows a notice instead: with=button for one that has a way forward.
  const ask = new URLSearchParams(location.search);
  if (ask.has('notice')) {
    setNotice(ask.get('notice') === 'button'
      ? { title: 'Is your microphone muted?', message: "uttr didn't pick up any sound.", action: { label: 'Sound settings', what: 'sound' } }
      : { title: "Didn't catch that", message: "There was sound, but it didn't come through as words. Try again a little closer to the microphone.", action: null });
    return undefined;
  }
  // ?level=0.4 holds the voice at one loudness, 0 to 1 as the app sends it.
  if (ask.has('level')) {
    setState('listening');
    setWords('Testing one two three');
    level.current = Number(ask.get('level'));
    return undefined;
  }
  const said = 'Testing one two three this is what the words look like while I am still talking'.split(' ');
  const started = performance.now();
  setState('listening');
  const timer = setInterval(() => {
    const t = (performance.now() - started) / 1000;
    level.current = Math.min(1, Math.max(0, Math.sin(t * 7) * 0.5 + Math.sin(t * 2.3) * 0.35 + 0.25));
    setWords(said.slice(0, Math.floor(t * 2.5) % (said.length + 4)).join(' '));
  }, 33);
  return () => clearInterval(timer);
}

createRoot(document.getElementById('root')).render(<Pill />);

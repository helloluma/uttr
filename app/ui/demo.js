// Made-up numbers for looking at the window in a browser tab on the dev server.
// Never part of the built app: main.jsx reaches this only in development.
// ?setup shows the first-run state, ?empty a window with nothing dictated yet.

const ask = new URLSearchParams(location.search);
const today = new Date();
const day = (back) => {
  const date = new Date(today);
  date.setDate(today.getDate() - back);
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
};
const at = (back, hour, minute) => {
  const date = new Date(today);
  date.setDate(today.getDate() - back);
  date.setHours(hour, minute, 0, 0);
  return Math.floor(date / 1000);
};

const holdKeys = [{ name: 'Fn', label: 'Fn (Globe)' }, { name: 'OptRight', label: 'Right Option' }, { name: 'CmdRight', label: 'Right Command' }, { name: 'CtrlRight', label: 'Right Control' }];
// What the page sends for a custom key, in words. Any other code shows without its "Key" or "Digit".
const WORDS = {
  ControlLeft: 'Left Control', ControlRight: 'Right Control', AltLeft: 'Left Option', AltRight: 'Right Option',
  MetaLeft: 'Left Command', MetaRight: 'Right Command', ShiftLeft: 'Left Shift', ShiftRight: 'Right Shift', Backslash: '\\',
};
const holdLabel = (name) => holdKeys.find((key) => key.name === name)?.label
  ?? name.split('+').map((code) => WORDS[code] ?? code.replace(/^(Key|Digit)/, '')).join(' + ');

const state = {
  holdKey: 'Fn',
  hasKey: !ask.has('setup'),
  accessibility: !ask.has('setup'),
  microphone: ask.has('setup') ? 'ask' : 'allowed',
};

const history = [
  [0, 16, 42, 'Notes', 'Pick up the dry cleaning before six and ask about the blue jacket.'],
  [0, 15, 8, 'Mail', 'Thanks for the quick turnaround. Thursday at ten works for me, and I will bring the printed copies.'],
  [0, 9, 31, 'Messages', 'Running ten minutes late, start without me.'],
  [1, 18, 2, 'Notes', 'Garden plan: tomatoes along the south fence, basil in the two pots by the door, and move the rosemary out of the shade.'],
  [1, 11, 47, 'Pages', 'The second chapter opens at the harbor, just after the storm has cleared.'],
  [3, 14, 15, 'Mail', 'Could you send the measurements for the shelf again? I wrote them on something I can no longer find.'],
].map(([back, hour, minute, app, text]) => ({ at: at(back, hour, minute), text, seconds: text.split(' ').length / 2.4, app }));

export async function demoCall(name, args) {
  if (name === 'save_key') {
    await new Promise((done) => setTimeout(done, 600));
    if (args.key.trim().length < 8) throw 'AssemblyAI did not accept that key.';
    state.hasKey = true;
  }
  if (name === 'set_hold_key') {
    const codes = args.name.split('+');
    const key = codes.at(-1);
    // A key that types something, with nothing in front that stops it typing: the app refuses it the same way.
    const typed = !holdKeys.some((preset) => preset.name === args.name) && !/^(Control|Alt|Meta|Shift)(Left|Right)$|^F\d+$/.test(key)
      && !codes.slice(0, -1).some((code) => /^(Control|Alt|Meta)/.test(code));
    if (typed) throw 'Add Control, Option or Command in front of that key, so it can still be typed.';
    state.holdKey = args.name;
  }
  if (name === 'ask_microphone') state.microphone = 'allowed';
  if (name === 'open' && args.what === 'accessibility') state.accessibility = true;
  if (name !== 'overview') return null;
  const empty = ask.has('empty') || ask.has('setup');
  return {
    version: '0.1.0',
    mac: true,
    holdKeys,
    ...state,
    holdLabel: holdLabel(state.holdKey),
    feedback: true,
    stats: empty ? null : {
      totalWords: 48210,
      totalSeconds: 24890,
      dictations: 2140,
      wordsByApp: { Notes: 21480, Mail: 12950, Messages: 7410, Pages: 4630, Safari: 1740 },
      activeDays: [0, 1, 3, 4, 5, 6, 8, 9].map(day),
    },
    history: empty ? [] : history,
  };
}

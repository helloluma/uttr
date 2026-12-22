<img src="app/icons/128x128@2x.png" width="88" alt="The uttr icon: seven white bars on a black tile">

# uttr.

Hold a key, talk, let go. uttr types what you said. Free.

![The uttr window with sample numbers: time saved, words dictated, and the apps you dictate in](docs/window.png)

## What it does

uttr sits in the menu bar. Hold the key and talk, in any app. Let go, and what you said is typed where the cursor is: an email, a chat, a document, a terminal.

- **You see the words as you say them.** A small pill at the bottom of the screen shows them while the key is down, with a glow that moves with your voice.
- **Esc throws it away.** Press Esc while holding and nothing is typed.
- **The key is yours to pick.** On a Mac it is fn until you change it. Settings offers a few others, or press any key or keys of your own.
- **It says what went wrong.** A muted microphone, a permission that is switched off, a dictation AssemblyAI could not finish: a card names it and offers the way to sort it out.
- **What you said is kept.** Every dictation is saved in History on your computer before it is typed. Click one to copy it.
- **It keeps count.** Words dictated, words a minute, time saved against typing, and the apps you dictate in.
- **Your clipboard comes back.** The words are pasted in, then the text or picture you had copied is put back.

## Why

There are good dictation apps you pay for every month. I wanted one built the way I want it, with nothing in it I don't use. So I made it, and it is free.

## What you need

- A Mac or a Windows PC.
- An [AssemblyAI](https://assemblyai.cello.so/YtDFA5qwwLb) key. AssemblyAI turns the audio into text and bills by the hour of audio. Sign up through that link and a new account starts with $100 in free credits. It is my invite link, so AssemblyAI credits me too when you use it. Here is [their pricing](https://www.assemblyai.com/pricing).
- To build it: [Rust](https://rustup.rs), [Node.js](https://nodejs.org) 22, and [what Tauri asks for on your system](https://tauri.app/start/prerequisites/).

## Install

On a Mac with Apple silicon (M1 or later, macOS 12.3 or later): download **[uttr for Mac](https://github.com/helloluma/uttr/releases/latest/download/uttr-mac.zip)**, open the zip and drag uttr into your Applications folder. It is signed and notarized by Apple, so it opens with a double-click.

There is no Windows download yet, so there you build it. The first build takes a few minutes. The Mac steps are here too if you would rather build it yourself.

On a Mac:

```sh
git clone https://github.com/helloluma/uttr
cd uttr/app
npm ci
APPLE_SIGNING_IDENTITY="-" npm run tauri build -- --bundles app
cp -R ../target/release/bundle/macos/uttr.app /Applications/
open /Applications/uttr.app
```

On Windows, in PowerShell:

```powershell
git clone https://github.com/helloluma/uttr
cd uttr\app
npm ci
npm run tauri build -- --no-bundle
..\target\release\uttr.exe
```

## Set up

1. Open uttr. Its window walks you through the rest.
2. Paste your AssemblyAI key. uttr checks it with AssemblyAI before saving it.
3. On a Mac, switch on Microphone and Accessibility when asked. Accessibility is what lets uttr see the hold key and type for you.
4. Hold the key and talk.

On a Mac, a build signed with `-` is a new app to macOS every time you rebuild, so it can ask for Accessibility again. Set `APPLE_SIGNING_IDENTITY` to the name of a certificate of your own and the permission stays.

## What leaves your computer

- **Your voice, to AssemblyAI.** Only what you say while the key is held is sent. How AssemblyAI handles it is in their terms.
- **Nothing else.** No account with uttr, no analytics, no server of ours.

History, your settings and your AssemblyAI key are plain files in the app's folder on your computer: `~/Library/Application Support/com.edwardguillen.uttr` on a Mac, `%APPDATA%\com.edwardguillen.uttr` on Windows. A dictation AssemblyAI could not take is kept there as audio, in `unsent`.

## Status

Early. Built and used on a Mac with Apple silicon on macOS 26.

On Windows it builds and its tests pass on every change (see [Actions](https://github.com/helloluma/uttr/actions)). Nobody has dictated with it on a PC yet. If you try it there, [say how it went](https://github.com/helloluma/uttr/issues/new).

Known limits:

- The pill does not show over another app's full-screen space on a Mac.
- On Windows the one key offered is Right Ctrl (any key of your own still works), and "the apps you dictate in" stays empty.
- A key of your own is named by its place on a QWERTY keyboard.

## Feedback

Settings has a Send feedback button. It opens a [new issue](https://github.com/helloluma/uttr/issues/new) here with your version and system already written in.

## What it is built on

- **Rust** and [Tauri](https://tauri.app) for the app. The window and the pill are small pages inside it.
- **[AssemblyAI](https://www.assemblyai.com)'s streaming speech to text.**
- [voice-glow](https://www.npmjs.com/package/voice-glow) for the glow, [handy-keys](https://docs.rs/handy-keys) for the hold key, [cpal](https://docs.rs/cpal) for the microphone.

`site/` is the landing page.

## License

MIT. See [LICENSE](LICENSE). The landing page's font, Geist, is under the SIL Open Font License (`site/fonts/OFL.txt`).

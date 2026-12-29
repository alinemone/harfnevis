# Harfnevis · حرف‌نویس

Private, offline speech to text for 75 languages. Speak into any program, transcribe files, and search everything you said. Your voice stays on your computer or your own server.

Speech recognition by [tinyasr](https://github.com/dkaraush/tinyasr).

- **Dictate anywhere** (desktop): press `Ctrl+Alt+Space` in any program, speak, press again. The text is typed at the cursor. The shortcut can be any keys or a middle or side mouse button, and more shortcuts can have a language of their own. A small round button starts it and grows into a thin bar with stop and send (Enter) while you speak; right-click it for the language or to close it. With the button closed, the tray icon turns red while listening.
- **Voice commands**: "new line", "new paragraph", "question mark", "exclamation mark", and "delete that" after a pause; in Persian «خط بعد»، «پاراگراف بعد»، «علامت سؤال»، «علامت تعجب»، «پاکش کن».
- **Replacements**: "when I say … write …", for names the model misspells or for whole texts such as a signature.
- **Live text** while you speak, in the app or a browser.
- **Files**: mp3, m4a, ogg/opus voice messages, wav, flac, webm, mp4, mkv and more, to text or subtitles (SRT, VTT).
- **Archive**: search all transcripts, click a word to hear it, correct the text.
- **Watched folders**: recordings that appear there are transcribed automatically.
- **OpenAI-compatible API** for other programs.
- **Several languages at once**: with automatic language, every sentence may be in another installed language. (A sentence itself is in one: single English words inside Persian speech can get lost.)
- Persian and English interface.

## Install

Downloads for every system are on the [releases page](https://github.com/alinemone/harfnevis/releases).

| | |
|---|---|
| Windows | `Harfnevis_…_x64-setup.exe` |
| macOS | `Harfnevis_…_universal.dmg` |
| Linux | `.AppImage`, `.deb` or `.rpm` |
| Server or terminal | `harfnevis-server-…` for your system: one file, nothing else needed |

The app downloads the model for your language at the first start (about 35 MB). After that it works offline.

The desktop app looks for a new version at the start and once a day, and installs it when you click. That is its only connection besides model downloads.

The installers are not signed with a paid certificate yet, so Windows and macOS warn at the first start. On macOS, allow the microphone and, for dictation, *Accessibility* in the privacy settings. On Linux, dictation needs X11.

## Server

```bash
HARFNEVIS_KEY=a-long-secret docker compose up -d
```

or without Docker:

```bash
harfnevis serve --host 0.0.0.0 --key a-long-secret --install fa
```

Put a reverse proxy with https in front: browsers allow the microphone only on https (or on the same computer). It must pass WebSockets on `/live` and must not buffer `/api/events`.

It needs a machine where you can run a program or a container (a VPS). Shared PHP hosting cannot run it.

## Command line

```bash
harfnevis models add fa                      # install a language
harfnevis transcribe voice.ogg               # show the text
harfnevis transcribe -f srt -r ~/Videos      # subtitles next to every video
harfnevis serve                              # web app on http://127.0.0.1:8178
```

## Use it from other programs

Wherever a program asks for OpenAI speech to text:

- Base URL: `http://127.0.0.1:8178/v1` (from Docker on the same computer: `http://host.docker.internal:8178/v1`)
- API key: the server's key, or anything if it has none
- Model: any name, such as `whisper-1`

```bash
curl http://127.0.0.1:8178/v1/audio/transcriptions -F file=@voice.ogg -F model=whisper-1
```

`json`, `text`, `srt`, `vtt`, `verbose_json` and `stream=true` are supported. `/v1/chat/completions` answers `input_audio` messages with their transcript; it is not a chat model.

## Settings from the environment

`HARFNEVIS_DATA`, `HARFNEVIS_HOST`, `HARFNEVIS_PORT`, `HARFNEVIS_KEY`, `HARFNEVIS_INSTALL`, `HARFNEVIS_THREADS`, and `HARFNEVIS_MODEL_URL` (a mirror for the model files).

## Build

Needs [Rust](https://rustup.rs) and a C compiler.

```bash
cargo build --release                        # server and command line
cd desktop && npx @tauri-apps/cli@2 build    # desktop app and installer (see below)
cargo test --workspace
```

Update packages are signed: without the key (`TAURI_SIGNING_PRIVATE_KEY`), add `--config '{"bundle":{"createUpdaterArtifacts":false}}'` to the desktop build.

What comes next is in [PLAN.md](PLAN.md).

## License

[GPL-3.0-or-later](LICENSE), as tinyasr and its models. The interface font is [Vazirmatn](https://github.com/rastikerdar/vazirmatn) (OFL).

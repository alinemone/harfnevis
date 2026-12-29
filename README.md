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

| System | File |
|---|---|
| Windows | `Harfnevis_…_x64-setup.exe` |
| macOS 11 or newer, Apple silicon (M series) and Intel | `Harfnevis_…_universal.dmg` |
| Ubuntu 22.04 or newer, Debian 12 or newer | `Harfnevis_…_amd64.deb` (ARM: `arm64`) |
| Fedora and similar | `Harfnevis-…x86_64.rpm` (ARM: `aarch64`) |
| Other Linux | `Harfnevis_…_amd64.AppImage` (ARM: `aarch64`) |
| Server or terminal | `harfnevis-server-…` for your system: one file, nothing else needed |

[راهنمای نصب به فارسی](#نصب-به-فارسی)

### Windows

Open the file and follow the installer. If Windows shows a blue warning, choose *More info*, then *Run anyway*: the installer has no paid certificate.

### macOS

1. Open the `.dmg` and drag Harfnevis into *Applications*.
2. The app has no paid Apple signature, so macOS blocks it, or says that it is damaged. Run this once in *Terminal*, only for a file you downloaded from the releases page above:

   ```bash
   xattr -dr com.apple.quarantine /Applications/Harfnevis.app
   ```

3. Open Harfnevis from *Applications* and allow the microphone when asked.
4. To type into other programs, turn Harfnevis on in *System Settings → Privacy & Security → Accessibility*, then quit and open it again. If typing stops after an update, remove it from that list and add it again.

### Linux

In the folder of the downloaded file:

```bash
sudo apt install ./Harfnevis_*.deb           # Ubuntu, Debian
sudo dnf install ./Harfnevis-*.rpm           # Fedora
chmod +x Harfnevis_*.AppImage && ./Harfnevis_*.AppImage    # others, without installing
```

If the AppImage does not start and mentions FUSE, install `libfuse2` (`libfuse2t64` on Ubuntu 24.04 and newer).

Dictation into other programs needs X11: with Wayland, choose the "Xorg" session on the login screen if there is one.

### After installing

The app downloads the model for your language at the first start (about 35 MB). After that it works offline.

The desktop app looks for a new version at the start and once a day, and installs it when you click. That is its only connection besides model downloads.

<div dir="rtl">

### نصب به فارسی

فایل سیستم خودتان را از [صفحهٔ انتشارها](https://github.com/alinemone/harfnevis/releases) بگیرید.

**ویندوز:** فایل `x64-setup.exe` را باز کنید. اگر پنجرهٔ آبی هشدار آمد، اول More info و بعد Run anyway را بزنید.

**مک (سری M و اینتل):**

1. فایل `universal.dmg` را باز کنید و Harfnevis را داخل پوشهٔ Applications بکشید.
2. برنامه امضای پولی اپل ندارد، پس مک جلویش را می‌گیرد یا می‌گوید خراب است. فقط برای فایلی که از همین صفحه گرفته‌اید، یک بار این دستور را در Terminal بزنید:

</div>

```bash
xattr -dr com.apple.quarantine /Applications/Harfnevis.app
```

<div dir="rtl">

3. برنامه را از Applications باز کنید و اجازهٔ میکروفون را بدهید.
4. برای تایپ در برنامه‌های دیگر، در System Settings ← Privacy & Security ← Accessibility حرف‌نویس را روشن کنید، بعد برنامه را ببندید و دوباره باز کنید. اگر بعد از به‌روزرسانی تایپ نکرد، آن را از این فهرست حذف و دوباره اضافه کنید.

**لینوکس:** در پوشهٔ فایل دانلودشده، دستور مربوط به سیستم خود را بزنید:

</div>

```bash
sudo apt install ./Harfnevis_*.deb           # Ubuntu, Debian
sudo dnf install ./Harfnevis-*.rpm           # Fedora
chmod +x Harfnevis_*.AppImage && ./Harfnevis_*.AppImage    # others
```

<div dir="rtl">

تایپ در برنامه‌های دیگر روی لینوکس به X11 نیاز دارد. اگر سیستم شما Wayland است و در صفحهٔ ورود گزینهٔ Xorg هست، آن را انتخاب کنید.

بار اول، برنامه مدل زبان شما را دانلود می‌کند (حدود ۳۵ مگابایت) و بعد از آن بدون اینترنت کار می‌کند.

</div>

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

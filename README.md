# Focus Planner

An ADHD-friendly planner: one inbox, one task list, a 1–3 task daily cap, gentle
check-ins, focus timer, "just start" timer, reminders that don't nag, calendar feeds,
and a minimal mode for rough days. Everything stays on your own computer — no account.

## Download (Windows 10 / 11)

Grab **FocusPlanner-windows.zip** from the [latest release](../../releases/latest).

1. Extract the zip (right-click > Extract All). Don't run it from inside the zip.
2. Double-click `Install Focus Planner.bat`. It installs to your user folder and adds
   Desktop + Start menu shortcuts. No admin needed.
   (Or just run `FocusPlanner.exe` directly — keep `WebView2Loader.dll` next to it.)

**"Windows protected your PC"?** The app isn't code-signed. Click *More info > Run anyway*.

Data is saved in `%LOCALAPPDATA%\FocusPlanner`.
Uninstall: delete `%LOCALAPPDATA%\Programs\FocusPlanner`, that data folder, and the two shortcuts.

### Tips
- Press **C** anywhere to capture a thought, **P** to park a distraction.
- The home screen asks one question at a time; "Show my full day" and the "More" menu have everything else.
- Google Calendar: Calendar > "Add Google Calendar" and paste your calendar's
  "Secret address in iCal format" (Google Calendar settings > your calendar > Integrate calendar).
  Keep that link private.
- Back up any time: More > Settings > Download backup.

## Browser version (Mac / Linux / no install)

Needs Python 3. In [`web/`](web), double-click `start.bat` (Windows) or run:

```
python server.py
```

It opens http://localhost:8080. Opening `index.html` directly also works, minus calendar feeds and Google sign-in.

## Building from source (Rust)

Rust + WebView2 (tao/wry), with a small local server (tiny_http) that serves the UI and
fetches .ics calendar feeds. The whole UI is [`assets/index.html`](assets/index.html).

```
cargo build --release
```

- `rust-toolchain.toml` pins the GNU toolchain (`stable-x86_64-pc-windows-gnu`), which also
  needs MinGW binutils on PATH (e.g. WinLibs) for `dlltool`/`as`. Or delete
  `rust-toolchain.toml` and build with MSVC if you have the Visual Studio C++ build tools + Windows SDK.
- Copy `WebView2Loader.dll` (from `target\release\build\webview2-com-sys-*\out\x64`) next to the built `FocusPlanner.exe`.

The optional "Helper" page can use a local AI model through [Ollama](https://ollama.com)
(e.g. `ollama pull qwen3.5:9b`). Everything works without it.

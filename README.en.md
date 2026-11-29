# Voidnix

[简体中文](./README.md) | **English**

> The Chinese [README](./README.md) is the primary documentation.

A launcher for macOS. Modular architecture, minimal design, native performance.

Website: <https://voidnix.app>

![Voidnix](site/public/og-image-en.png)

## Tech Stack

Tauri + Rust | Vue 3 + Vite + Bun | UnoCSS | Pinia | SQLite

## User Guide

### Installation

- Requires Apple Silicon and macOS 26 or later
- Download the `.dmg` from the [latest Release](https://github.com/litiantaos/Voidnix/releases/latest), open it and drag `Voidnix` into the `/Applications` folder
- The app is signed but not notarized, so Gatekeeper blocks the first launch by design: open **System Settings → Privacy & Security** and click **Open Anyway** — once is enough
- The DMG is hosted on GitHub, and some extension dependencies (proxy core mihomo, video ffmpeg, etc.) are downloaded from GitHub when first enabled; mind your network environment

### Basics

- Runs in the background after launch, no Dock icon
- Lives in the menu bar; the icon is on by default and can be turned off in Settings. The menu groups app actions with extension sections: System Status is shown by default, while Proxy and Keep Awake sections are opted into in their own settings
- `Option+Space` toggles the main window; it hides automatically on focus loss
- `↑↓` move through the list, `Enter` run, `Escape` steps back a level: subview → module → main screen → hide window (after a cross-extension jump it returns to the source extension first)
- `Cmd+Enter` shows the result action menu (apps, files/folders)
- When a right-side accessory area is present, `Tab` moves focus between the search bar and its controls

### Global Search

- The default list shows apps ranked by usage frequency, recently used screens, and a hint that opens the full tools list
- As you type, apps, files/folders and extensions are searched; results are grouped apps → extensions → files → clipboard → web search
- Type `/` to browse all tools
- `//query` searches Google, `//b query` Bing, `//example.com` opens a link

### Calculator

Type a math expression anywhere for an instant answer (e.g. `1+2*3`); `Enter` copies the result; open the module for history.

### Currency

Type an amount and currency for instant conversion (e.g. `100 USD`, `20000 JPY`); the module shows all currencies and reference rates.

### IP

Inside the module: an empty query shows your public IP; type an IP to look up its location.

### Timestamp

Inside the module: an empty query shows the current time; enter a Unix timestamp or a date to convert both ways.

### UUID

Generates UUID v4 / NanoID inside the module.

### Base64

Encode and decode text inside the module.

### Notes

`Option+N` opens a scratchpad. Content is saved as you type and restored on relaunch; it can be cleared in Settings. Every character is animated — typed characters pop in, deleted ones drift away, reflows slide into place, and the cursor trails elastically — including during IME composition.

### Clipboard

Text, images and files are recorded automatically in the background. `Option+C` opens the history with search, favorites, multi-select and editing; `Enter` pastes; retention is configurable in days.

### AI Providers

Manage AI endpoints, keys and models in one place. A provider must declare an OpenAI Chat Completions endpoint and can optionally add OpenAI Responses and Anthropic Messages endpoints, with multiple keys per provider; Zhipu shows its 5h / 7d quotas plus a 30-day usage curve, and DeepSeek shows the account balance. Translate, Agent and AI Gateway all read credentials from this hub — nothing is exported to your shell environment.

### Translate

`Option+T` grabs the current selection and translates it, or you can type directly inside the module. Chinese↔English direction flips automatically; results can be spoken aloud; Youdao or AI engines can be configured, with multiple engines side by side. Requires Accessibility permission to read the selection (falling back to a simulated copy when the focused element exposes no selected text).

### AI Gateway

One local entry point for all your AI tools (off by default; enable it in the AI Gateway settings). Once running, it serves every configured provider and model on `http://127.0.0.1:8788`, speaks Anthropic Messages, OpenAI Responses and OpenAI Chat Completions, rotates keys when one is exhausted or rejected, and keeps a session pinned to one key so upstream prompt caches stay warm. Any compatible tool can point at that address with a placeholder key; use `voidnix-<tool>` as the key to label it in the live flow view. Claude Code can be taken over with one toggle, which rewires `~/.claude/settings.json` and restores it when disabled.

### AI Agent

`Option+A` opens chat with tool calling (web search with a Tavily key, command execution). Sessions are saved and restored across restarts; provider and model are configurable; commands ask for approval per call by default (can be turned off in Agent settings).

### Screenshot

`Option+S` captures a region, then lets you annotate it, run OCR and QR recognition, pin it to the screen, take a scrolling screenshot, or record the region (system audio / microphone, frame rate; stop from the screenshot shortcut or the menu bar). In the selection stage, press `F` for full screen, `C` to pick and copy a color, or `R` to restore the last selection. With the clip-editor toggle on (the default), a finished recording opens in the clip editor. Saves to Downloads by default; the path is configurable. Requires Screen Recording permission.

### Finder Tools

`Option+F` copies paths, opens in Terminal, creates new files, toggles hidden files, and opens items with another app — inside Finder. With files selected you can also hand them to Video, Image or Archive. Requires Automation permission to control Finder (Accessibility for the hidden-file toggle).

### Window Management

Once enabled, moving the pointer to the top center of any screen summons the snap panel with custom sizes; in multi-screen setups the last group of the panel migrates windows across screens, with layouts computed relative to the window's screen. Requires Accessibility (device control) permission; without it, layouts fall back to Automation (Apple Events).

### Proxy

Download the mihomo core → add subscriptions → enable (TUN mode; the first enable asks for the admin password, after which daily toggling runs without re-prompting). Switch nodes, test latency, and pick rule modes; connections / rules / logs are available from the search-bar accessory. An optional menu bar section shows the current node and toggles the connection.

### Video Processing

Compress, convert, or extract audio; the built-in clip editor trims with in/out points, multiple segments and sources, speed changes, pause detection and export. A static FFmpeg core is downloaded on demand when the system has none.

### Image Processing

Remove backgrounds (macOS Vision foreground segmentation — the same engine behind Photos' Lift Subject; an optional Bria cloud model handles hair and complex edges) and stitch images into long strips (horizontal / vertical, with spacing and overlap, unified sizing); copy or save results.

### Archive

Compress files and folders to zip or 7z (optional AES-256 encryption) and extract zip / 7z / rar / tar / tar.gz / tar.bz2 / tar.xz / tar.zst / iso archives. An archive can be browsed without extracting, and system junk / hidden files can be filtered out.

### Terminal Autosuggestions

Once enabled, zsh shows frecency-ranked suggestions from your history as you type: `→` accepts, `Tab` cycles alternatives, `Ctrl+X` toggles, `Ctrl+C` clears.

### Keep Awake

Keeps the system from sleeping, including with the lid closed; the first enable installs a small privileged helper and asks for the admin password once. The screen can follow the system or stay at zero brightness when the lid is open; with the lid closed you can let the display sleep or keep it at zero brightness for remote access. With the lid open, hold the left mouse button for 2 seconds (or use the menu/settings) to leave zero-brightness mode. Disables itself when the battery drops below 20%.

### System Status

An overview of device, CPU, memory, disk, battery, thermals, processes and network; a menu bar line (on by default) shows CPU / memory / temperature.

### Clean Mode

Blanks the screen and locks keyboard and mouse (requires Accessibility permission to install the input tap). **Press and hold the left mouse button for 2 seconds** to exit.

### Homebrew

A package panel: browse installed formulae / casks and available upgrades, update with one click and automatic cleanup, start/stop/restart services, view package details (dependencies / dependents), and uninstall.

### Settings

Appearance and UI language, launch shortcut, launch at login, menu bar icon, check for updates, quit; "Welcome guide" replays the onboarding guide with its privacy permission panel (Screen Recording, Accessibility, Full Disk Access), and an advanced entry cleans up leftover Voidnix shell injections and legacy files.

## License

[MIT](LICENSE)

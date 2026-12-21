# Voidnix

**English** · [简体中文](README.md) · [Website](https://voidnix.app/en/) · [Download](https://github.com/litiantaos/Voidnix/releases)

Voidnix is a native macOS launcher with 26 built-in extensions. Press `Option+Space` to find apps and files, search clipboard history, calculate, or convert currencies.

![Voidnix](site/public/og-image-en.png)

## Installation and permissions

Requires Apple Silicon and macOS 26 or later. Download and open the disk image ending in `-darwin-aarch64-native.dmg`, then drag `Voidnix.app` to `/Applications`. If macOS blocks an unnotarized build, verify its source before going to “System Settings → Privacy & Security” and choosing “Open Anyway”.

Grant access as needed on first launch. Reopen the permissions panel anytime from “Settings → Welcome guide”.

| Permission | Used for |
| --- | --- |
| Accessibility | Window management, translating selections, and Clean Mode. Listed as “Device Control and Data Access” in macOS 27 and “System & App Protection Override” in 27.3 and later |
| Full Disk Access | Searching protected folders |
| Screen & System Audio Recording | Screenshots, recordings, and window thumbnails |

## Launcher

Voidnix runs in the menu bar without a Dock icon. Press the launcher shortcut again or switch to another window to hide it. The shortcuts below are the defaults.

| Key | Action |
| --- | --- |
| `↑` `↓` · `Enter` | Move through the list and run the selection. Navigation wraps at either end |
| `Cmd+Enter` | Open the actions menu for the selected app, file, or folder |
| `Tab` · `Shift+Tab` | Move focus forward or backward between the search field and the controls on its right |
| `Esc` | Go back one level, returning to the original tool after a handoff. On the home screen, hide the window |

### Search

Leave the field blank for recent pages and frequently used apps. Type to search apps, tools, folders, files, and clipboard history. Type `/` to browse all tools and keep typing to filter them.

Type `//swift` to search Google, `//b swift` to search Bing, or `//example.com` to open a website directly.

### Quick answers

Select a result from any of these tools and press `Enter`. A successful copy shows a notification and hides the launcher.

| Tool | Usage |
| --- | --- |
| Calculator | Type `1+2*3` in the launcher to calculate. Open the tool to revisit calculations you copied. |
| Currency | Enter `100 USD` or `1万美元` (10,000 US dollars) in the launcher to convert. Open the tool for other currencies and reference rates. |
| Base64 | Type `SGVsbG8=` in the launcher to decode it to `Hello`. Open the tool to encode text or decode shorter strings. |
| Timestamp | Leave blank for the current time, or convert between dates and Unix timestamps in seconds or milliseconds. |
| IP Info | Leave blank to look up your public IP, or enter an address to see its location and ISP. |
| UUID | Each visit generates a new UUID v4 and a 21-character NanoID. |

## Notes and clipboard

### Notes

Press `Option+N` to take notes. Your text is saved automatically and restored on relaunch. Click the eye icon to toggle Markdown preview. You can copy individual code blocks from the preview and clear the note in Notes settings.

### Clipboard

Press `Option+C` to search clipboard history or filter by type. Press `Enter` to paste. Use `Shift+↑` or `Shift+↓` to select multiple text entries or multiple files for pasting together. Press `Cmd+Enter` to open the menu and favorite an item, edit text, or pin an image. Image previews fit the available width and scroll vertically for tall images.

Open the launcher with its shortcut within 3 seconds of copying text to prefill and select it. Adjust retention in Clipboard settings. Automatic cleanup preserves favorites.

## Translation and AI

### AI Providers

Manage models and keys for Translate, Agent, and the gateway. Each new provider requires a Chat Completions URL and an API key. Responses and Anthropic Messages URLs are optional. Each provider supports multiple keys.

Select a key and press `Cmd+Enter` to paste the key, endpoint, or model name. Check 5-hour and 7-day quotas and the last 30 days of usage for Zhipu, or the remaining balance for DeepSeek.

### Translate

Press `Option+T` to translate selected text, or type directly. The default direction switches automatically between Chinese and English. Configure Youdao or AI models to compare results side by side and hear translations read aloud.

### AI Agent

Press `Option+A` to open a conversation. Type `/` to start a new chat, switch models, or browse history. Web search requires a Tavily API key. Conversations save automatically. Agent asks before each shell command by default. You can change this in Agent settings.

### AI Gateway

The gateway is off by default. Enable it and point clients that support the protocols above to `http://127.0.0.1:8788`. A placeholder key such as `voidnix-editor` identifies the client in the flow diagram. The gateway routes requests by model and rotates keys when a quota runs out.

Enabling Claude Code integration backs up and updates the relevant settings in `~/.claude/settings.json`. Disabling it restores the managed entries.

## Capture and files

### Screenshot

Press `Option+S` to start a capture. Before selecting a region, press `F` for full screen, `C` to copy the color under the pointer, or `R` to restore the previous region. Annotate the selection, recognize text or QR codes, pin the image, or take a scrolling screenshot. Press `Enter` to copy.

For region recording, choose the frame rate and audio sources. System audio is on and the microphone is off by default. Press the capture shortcut again or stop from the menu bar. Recordings go to Downloads and open in the editor by default. You can change both settings.

### Finder Tools

In Finder, press `Option+F` to copy a path, open Terminal, create a file, toggle hidden files, or choose an app. Send selected files directly to the video, image, or archive tools. Controlling Finder requires Automation access. Toggling hidden files also requires Accessibility.

### Video Tools

Compress videos, convert formats, or extract audio. In the editor, combine clips from multiple sources, set in and out points, adjust speed, detect pauses, and export. Download FFmpeg on demand if it is missing.

### Image Tools

Remove backgrounds locally with Vision, or configure a Bria token to upload images for cloud processing. Stitch images horizontally or vertically with a common height or width, and adjust gaps or overlap. Copy or save the result.

### Archive

Create ZIP or 7z archives with optional AES-256 encryption. Browse and extract ZIP, 7z, RAR, TAR, TAR.GZ, TAR.BZ2, TAR.XZ, TAR.ZST, and ISO files. Filter out system clutter and hidden files.

## Windows and system

### Window Manager

Both panels are off by default. Enable them independently.

- **Layout Panel** — Move the pointer to the top center of a display to choose a layout or custom size. With multiple displays, you can move windows between screens.
- **Switcher Panel** — Press `Option+Tab` to cycle through recent windows, including minimized windows and those on other desktops. Hold `Option` and use the arrow keys to select. Release the modifier or press `Enter` to switch, or press `Esc` to cancel. You can also click a thumbnail.

### Keep Awake

First use requires administrator approval to install a helper. Keep your Mac awake even with the lid closed. With the lid open, choose system brightness or zero brightness. With the lid closed, choose display sleep or zero brightness. With the lid open, hold the left mouse button for 2 seconds to exit zero brightness. Keep Awake turns off when running on battery below 20%.

### Clean Mode

The screen goes black and keyboard and mouse input are blocked for cleaning. **Hold the left mouse button or press and hold the trackpad for 2 seconds to exit.**

### System Status

Inspect device details, CPU, memory, disk, battery, temperature, processes, and network activity. The menu bar shows a CPU, memory, and temperature summary by default.

## Network and developer tools

### Proxy

Download mihomo, add a subscription, and enable the proxy. First use requires administrator approval. TUN handles IP traffic across the Mac. Switch nodes, test latency, use rule mode, and inspect connections, rules, and logs. An active proxy keeps running when you quit the app.

### Terminal Autosuggestions

Enabling suggestions adds a startup entry to `~/.zshrc`. New zsh windows suggest commands from history. Press `→` to accept, `Tab` to cycle, `Ctrl+X` to toggle suggestions, and `Ctrl+C` to clear the current input.

### Homebrew

Browse installed formulae and casks, dependencies, and available updates. Upgrade packages with automatic cleanup, uninstall packages, and start, stop, or restart services.

## Settings

Change appearance, language, launcher shortcut, launch at login, and menu bar visibility. Check for updates or quit the app. Enable menu bar controls for Proxy and Keep Awake in their respective tools. “Clean up leftovers” removes Voidnix startup entries from `~/.zshrc` and `~/.zprofile` along with their backups.

## Development

The Swift and AppKit interface calls the Rust engine through UniFFI. Set up the toolchain in [Build and release](docs/release.md), then run `bun install --frozen-lockfile` and `bun run dev` from the project root for an isolated preview. Before committing, run `bun run check:build` followed by `bun run precommit`.

[Architecture](docs/architecture.md) · [Website development](site/README.md) · [MIT license](LICENSE)

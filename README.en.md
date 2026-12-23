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
| IP Info | Leave blank to look up your public IP, or enter a valid IPv4 or IPv6 address to see its location and ISP. Voidnix identifies private, loopback and other special addresses locally. Public IP lookups use [IPWhois](https://ipwhois.io/documentation) over HTTPS, with place names in the app’s language. |
| UUID | Each visit generates a new UUID v4 and a 21-character NanoID. |

#### How Timestamp interprets dates

- A 10-digit number is Unix seconds and a 13-digit number is milliseconds. Dates without a time zone use local time. A year (1 to 4 digits) or year and month (such as `2024-02`) starts at local midnight on the first day of that year or month.
- Years are literal. `0023-01-01` means January 1, AD 23. Invalid dates such as `2024-02-30` and `2024-00-01` return no result.
- An explicit time zone offset determines the instant. Skipped local times return no result. Use explicit offsets to distinguish repeated times. In New York, for example, `2024-03-10 02:30` does not exist, and `2024-11-03T01:30:00-04:00` and `2024-11-03T01:30:00-05:00` are an hour apart.

## Notes and clipboard

### Notes

Press `Option+N` to take notes. Your text is saved automatically and restored on relaunch. Click the eye icon to toggle Markdown preview. You can copy individual code blocks from the preview and clear the note in Notes settings.

Notes checks the original Markdown file for changes when you open it. It saves after a brief pause in typing and submits pending edits when you leave Notes. See [File conflicts](#file-conflicts) if both you and another app edit the note.

### Clipboard

Press `Option+C` to search clipboard history or filter by type. Press `Enter` to paste. Use `Shift+↑` or `Shift+↓` to select multiple text entries or multiple files for pasting together. Press `Cmd+Enter` to open the menu and favorite an item, edit text, or pin an image. Image previews fit the available width and scroll vertically for tall images.

Launcher search covers the latest 500 entries and matches the first 200 characters of each text entry. Clipboard history searches the full text of all retained entries. Favorites searches all favorites. Previews load on demand. Pasting and editing use the full content.

Open the launcher with its shortcut within 3 seconds of copying text to prefill and select the first 200 characters of the new entry. Restarting the app or pasting from history won’t trigger autofill.

In Clipboard settings, keep entries for 15 days, 30 days (the default), 90 days, or keep the latest 5,000 entries. Automatic cleanup preserves favorites.

## Translation and AI

### AI Providers

Manage models and keys for Translate, Agent, and the gateway. Each new provider requires a Chat Completions URL and an API key. Responses and Anthropic Messages URLs are optional. Each provider supports multiple keys.

Use HTTPS for remote models. Local models can use HTTP. For Chat Completions and Responses, enter a base URL such as `https://api.example.com/v1` or the full endpoint. Voidnix preserves query parameters.

If a save or deletion conflicts with an external change, Voidnix keeps your form entries and leaves the file untouched. Cancel the edit, then leave and reopen AI Providers to load the configuration from disk.

Select a key and press `Cmd+Enter` to paste the key, endpoint, or model name. When you paste an API key from this menu, Voidnix marks it as sensitive on the system clipboard and skips it when saving clipboard history or prefilling the search field. Endpoints and model names are still treated as ordinary text.

Check 5-hour and 7-day quotas and the last 30 days of usage for Zhipu, or the remaining balance for DeepSeek.

### Translate

Press `Option+T` to translate selected text, or type directly. The default direction switches automatically between Chinese and English. Configure Youdao or AI models to compare results side by side and hear translations read aloud.

### AI Agent

Press `Option+A` to open a conversation. Type `/` to start a new chat, switch models, or browse history. Conversations save automatically. Each request sends up to 100 messages to the model, including the system prompt, tool calls, and tool results. Web search requires a Tavily API key.

By default, Agent asks before every command, including read-only commands. Turn off approval in Agent settings to run commands directly. The built-in prompt follows this setting. Custom prompts stay unchanged.

### AI Gateway

The gateway is off by default. Enable it and point clients that support the protocols above to `http://127.0.0.1:8788`. A placeholder key such as `voidnix-editor` identifies the client in the flow diagram. When a key runs out of quota, the gateway rotates to the next key from the same provider.

The gateway matches requests by protocol and model name, ignoring context suffixes such as `[1m]`. If several providers offer the same model over the same protocol, the gateway reports a conflict and rejects that request. Other protocols and models remain available.

Enabling Claude Code integration backs up and updates the relevant settings in `~/.claude/settings.json`. Voidnix keeps any existing backup of the original file. If you edit a managed field, the next sync displays a warning and skips the client configuration update. Gateway routes still update.

Claude Code tier menus list only Messages models that match a single provider. If a selected tier or every candidate has a name conflict, Voidnix pauses sync and keeps your selections and client file intact. Sync resumes on the next refresh after you resolve the conflict.

Disabling integration restores only fields that still match the values Voidnix last wrote, preserving your edits. If the endpoint or placeholder token has changed, Voidnix leaves the original credentials out of the new configuration. Invalid settings stop the write.

Refreshing routes leaves the configuration file untouched when gateway settings stay the same. If a save conflicts with an external edit, you can reload the file, confirm an overwrite, or cancel. Cancel keeps your unsaved edits so you can resolve the conflict when you reopen AI Gateway or quit Voidnix.

## Capture and files

### Screenshot

Press `Option+S` to start a capture. Before selecting a region, press `F` for full screen, `C` to copy the color under the pointer, or `R` to restore the previous region. Annotate the selection, recognize text or QR codes, pin the image, or take a scrolling screenshot. Press `Enter` to copy.

For region recording, choose the frame rate and audio sources. System audio is on and the microphone is off by default. Press the capture shortcut again or stop from the menu bar. Recordings go to Downloads and open in the editor by default. You can change both settings.

### Finder Tools

In Finder, press `Option+F` to copy a path, open Terminal, create a file, toggle hidden files, or choose an app. Send selected files directly to the video, image, or archive tools. Controlling Finder requires Automation access. Toggling hidden files also requires Accessibility.

### Video Tools

Compress videos, convert formats, or extract audio. In the editor, combine clips from multiple sources, set in and out points, adjust speed, detect pauses, and export. Voidnix looks for FFmpeg and FFprobe in absolute directories on `PATH`, then in standard Homebrew directories. If the tools are missing, you can download them on demand. The video tools do not inherit the launcher’s proxy or debug variables. Version and metadata checks time out after 30 seconds each. Each transcoding, silence detection, or export process has a six-hour limit.

### Image Tools

Remove backgrounds locally with Vision, or configure a Bria token to upload images for cloud processing. The token is saved when you finish editing. Stitch images horizontally or vertically with a common height or width, and adjust gaps or overlap. Copy or save the result.

When removing backgrounds from multiple images, Voidnix numbers conflicting filenames automatically, for example `photo.nobg.png` and `photo.nobg 2.png`. Existing files are preserved even if only one image succeeds. Saving a single image or a stitched result again updates the file with the same name.

### Archive

Create ZIP or 7z archives with optional AES-256 encryption. Browse and extract ZIP, 7z, RAR, TAR, TAR.GZ, TAR.BZ2, TAR.XZ, TAR.ZST, and ISO files. Filter out system clutter and hidden files.

## Windows and system

### Window Manager

Both panels are off by default. Enable them independently.

- **Layout Panel** — Move the pointer to the top center of a display to choose a layout or custom size. With multiple displays, you can move windows between screens.
- **Switcher Panel** — Press `Option+Tab` to cycle through recent windows, including minimized windows and those on other desktops. Hold `Option` and use the arrow keys to select. Release the modifier or press `Enter` to switch, or press `Esc` to cancel. You can also click a thumbnail.

If macOS cannot report window states, the switcher shows only windows it can confirm are on screen. When thumbnails are unavailable, you can still choose by app icon and title. If macOS cannot focus a specific window, it may only activate the app.

### Keep Awake

First use requires administrator approval to install a helper. Keep your Mac awake even with the lid closed. With the lid open, choose system brightness or zero brightness. With the lid closed, choose display sleep or zero brightness. With the lid open, hold the left mouse button for 2 seconds to exit zero brightness. Keep Awake turns off when running on battery below 20%.

### Clean Mode

The screen goes black and keyboard and mouse input are blocked for cleaning. **Hold the left mouse button or press and hold the trackpad for 2 seconds to exit.**

### System Status

Inspect device details, CPU, memory, disk, battery, temperature, processes, and network activity. The menu bar shows a CPU, memory, and temperature summary by default.

## Network and developer tools

### Proxy

Download mihomo, add a subscription, and enable the proxy. First use requires administrator approval. TUN handles IP traffic across the Mac. Switch nodes, test latency, use rule mode, and inspect connections, rules, and logs. An active proxy keeps running when you quit the app. When you reopen Voidnix, it checks the saved TUN approval, ports, and controller credentials before managing the existing connection.

Voidnix checks the nodes before updating or switching subscriptions. When a reload is needed, it waits for the core to confirm before saving. The page and menu show the new selection only after the switch succeeds. If the reload result is unclear or saving fails after a reload, Voidnix tries to restore the last working configuration. If recovery fails, it reports that the running state is unconfirmed.

Renaming a subscription skips the download. When you change an existing subscription’s URL, Voidnix downloads and validates the new data before saving the URL, node details, and cache together. If the change fails, the original subscription stays in place and the form keeps your input for another try. You can leave the URL blank to create a draft. Once a subscription has nodes, you can no longer clear its URL.

When you delete the active subscription, Voidnix switches to the first remaining subscription in the list that passes validation. If only empty drafts remain, stop the core first. Deleting any other subscription requires no reload. Voidnix saves the list and selection together before clearing the old cache. If cleanup fails, the deletion stands and Voidnix alerts you separately.

While the core is running, Voidnix keeps the current settings and alerts you if the active subscription, mode, ports, or controller credentials change on disk. Stop the core to reload the file. Turning the proxy off can leave the core running in direct mode. Changes to menu bar visibility or automatic updates can load while the core runs.

### Terminal Autosuggestions

Enabling suggestions adds a startup entry to `~/.zshrc`. New zsh windows suggest commands from history. Voidnix checks this entry at startup and when you open the tool to show whether suggestions are enabled. If you remove the entry, Voidnix leaves it disabled. Press `→` to accept, `Tab` to cycle, `Ctrl+X` to toggle suggestions, and `Ctrl+C` to clear the current input.

By default, the recency weight falls to about 36.8% of its previous value every 7 days, halving in about 4.85 days. Set `ZSH_AS_HALF_LIFE_DAYS` (`--half-life-days`) before the startup entry to adjust the decay time constant. The value must be at least `0.000001` days and remain finite when converted to seconds. `ZSH_AS_FAIL_PENALTY` (`--fail-penalty`) controls how much command failures affect ranking. It ranges from 0 to 1 and defaults to 0.8.

### Homebrew

Browse installed formulae and casks, dependencies, and available updates. Upgrade packages with automatic cleanup, uninstall packages, and start, stop, or restart services.

If Homebrew is still updating or writing files when you quit, Voidnix waits for it to finish. After 5 seconds, a prompt lets you cancel quitting while Homebrew continues.

When Voidnix runs `brew`, it limits command lookup to the standard system and Homebrew directories. It passes through user and locale information, common proxy variables, and selected Homebrew settings such as mirrors, cache paths, and analytics preferences. It leaves out the launcher's custom `PATH`, debug variables, and GitHub tokens.

## Settings

Change appearance, language, launcher shortcut, launch at login, and menu bar visibility. Check for updates or quit the app. Enable menu bar controls for Proxy and Keep Awake in their respective tools.

“Clean up leftovers” removes Voidnix startup entries from `~/.zshrc` and `~/.zprofile` along with their backups. If either file contains an unknown Voidnix marker or the command after a marker is missing or modified, cleanup stops and explains why. Both files and their backups stay unchanged.

### Credentials and backups

Voidnix stores AI provider, Tavily, Youdao, and Bria credentials in the macOS Keychain. Each tool’s configuration stores only references. When opening an older configuration, Voidnix saves and verifies the credentials in Keychain before replacing the plain text in the file. If access fails, unlock Keychain, allow access, and retry.

Restoring the configuration folder alone does not restore Keychain items. Re-enter missing credentials in the corresponding tool. You also need to re-enter keys if you edit a provider’s endpoint directly on disk. If a Messages provider has no usable key, the gateway preserves Claude Code integration files and continues updating available routes.

The proxy controller credential remains in plain text in local configuration. Older backups, proxy subscriptions, and Claude Code integration backups may also contain secrets. Encrypt your backups. For troubleshooting, share only the excerpts needed after removing sensitive values.

### File conflicts

If a tool’s files can’t be read at launch, Voidnix shows the location and what to check. Fix the issue and click **Retry**, or choose **Skip for Now**. Voidnix keeps the files and tries again at the next launch. During an automatic restart after an update, Voidnix skips the tool and lets you know. When AI Providers is unavailable, the gateway also pauses to preserve client settings. Voidnix stops launching if global settings or shared databases can’t be loaded or a data directory fails its safety checks.

Notes and each set of preferences save only to their original files. This applies to preferences for Settings, Archive, Keep Awake, Finder Tools, Screenshot, System Status, Proxy, Video Tools, and Window Manager.

Voidnix checks the file when you enter a tool, reopen its page, or open its settings. If you have no unsaved edits, it loads external changes automatically. It does not continuously monitor open files. Preference changes take effect immediately and save the entire configuration in the background.

Voidnix checks the file again before saving, including changes from the menu bar or background tasks. If the contents match, it skips the write. If both sides changed the file and their contents differ, it pauses the write and prompts you to choose. You can resolve background conflicts the next time you edit that item or quit.

- **Reload** discards unsaved edits and reads the file from disk. If the file was deleted, the note becomes empty or the preferences return to their defaults.
- **Overwrite File** replaces the file with your current edits or recreates it at its original location. If the file changes again before the write, Voidnix asks again.
- **Cancel** keeps your unsaved edits and leaves the file untouched. Canceling during quit returns you to the app.

## Development

The Swift and AppKit interface calls the Rust engine through UniFFI. Set up the toolchain in [Build and release](docs/release.md), then run `bun install --frozen-lockfile` and `bun run dev` from the project root for an isolated preview. Before committing, run `bun run check:build` followed by `bun run precommit`.

[Architecture](docs/architecture.md) · [Website development](site/README.md) · [MIT license](LICENSE)

# SlopFlow

SlopFlow is a local-first dictation app for Windows 11. Hold a key, talk, release, and the text
is typed into whatever app has focus. Speech recognition and text cleanup run on your own
machine. It is a personal replacement for cloud dictation tools, tuned for quiet or mumbled speech
over Bluetooth earbuds.

SlopFlow is a fork of [Handy](https://github.com/cjpais/Handy) v0.10.3 by CJ Pais (MIT).

## Privacy

- **Zero telemetry.** SlopFlow sends no analytics, crash reports or usage data.
- **Local-only inference.** Speech recognition runs in-process. The optional cleanup language
  model is a local server bound to `127.0.0.1` only. Your audio and text never leave your PC.
- **Network use is limited to what you ask for:** downloading models you pick, and (off by
  default) checking for app updates.
- **Sensitive windows are never stored or learned from.** Password fields, private/incognito
  windows and apps on the exclusion list (password managers by default) are not captured, saved
  or used for learning.

## Hardware it targets

Windows 11 x64. Developed on a Ryzen 7 5700X, 32 GB RAM, RTX 4060 8 GB, with AirPods Pro as the
main microphone and a Plantronics Blackwire 3220 USB headset as the backup. Other hardware should
work (Vulkan GPU or CPU); it just is not what the defaults are tuned for.

## Install

Pick one:

- **Installer (NSIS), recommended.** Per-user install, no administrator rights needed. Creates a
  Start Menu shortcut named SlopFlow.
- **MSI.** For managed or scripted installs.
- **Portable zip.** `SlopFlow-<version>-portable-x64.zip`. Unzip anywhere and run `slopflow.exe`.
  Settings, models, history and logs stay in the `Data\` folder next to the exe (the `portable`
  marker file in that folder turns this on). Nothing is written to the registry by the zip itself.

## First run

1. On first launch SlopFlow walks you through permissions and picks a speech model. Models are
   downloaded once and then run offline.
2. **Push-to-talk:** hold **Caps Lock**, speak, release. Your text is pasted at the cursor.
   Caps Lock no longer shifts letters on a plain press; **Shift + Caps Lock** toggles the real
   Caps Lock state.
3. **AirPods:** when a Bluetooth headset's microphone is active Windows switches it to the
   Hands-Free (HFP) profile, which is narrow-band and drops audio quality for a moment. SlopFlow
   conditions the audio for this and can keep the mic session warm briefly (Smart Session Hold)
   so the start of your first word is not clipped. Choose AirPods (Hands-Free) as the mic
   profile in the SlopFlow settings page. If the start of sentences is cut off, check the level
   meter on the Diagnostics page.

## Quality modes

- **Balanced** (default): GPU speech recognition plus a small cleanup model, around 3 GB of VRAM.
- **Max Quality**: larger models for the best accuracy, roughly 4.5 to 6 GB of VRAM. Falls back to
  Balanced with a notice if there is not enough free VRAM.
- **Gaming**: CPU speech recognition and rule-based cleanup only, so the GPU stays free. SlopFlow
  can switch to this automatically when a full-screen GPU app is running or VRAM is under
  pressure.

## The learning loop

SlopFlow can learn from your corrections: after a dictation it watches for a short window to see
whether you edited the pasted text, keeps the corrections that look like real fixes, and uses them
as a personal dictionary and as examples for future cleanup. All of it is stored locally.

- **Pause learning:** SlopFlow page, Learning section, "Pause learning". SlopFlow keeps working but
  stops learning from edits.
- **Review:** approve or delete individual learned corrections.
- **Purge:** "Delete history older than N days" or "Delete everything" in the Your data section
  removes stored dictations and learned corrections. Export is available there too.
- Password fields, private windows and excluded apps are never learned from.

## Where your data lives

| What                                                 | Installed                 | Portable           |
| ---------------------------------------------------- | ------------------------- | ------------------ |
| Settings (`settings_store.json`, `slopflow.json`)    | `%APPDATA%\SlopFlow`      | `Data\` by the exe |
| Models, history, learning DB, audio clips, logs, LLM | `%LOCALAPPDATA%\SlopFlow` | `Data\` by the exe |

## Uninstall

Use Windows Settings, Apps, or the uninstaller in the install folder. The uninstaller shows a
"delete application data" checkbox that is **off by default**: leave it off to keep your settings,
models and learned data for a reinstall, or tick it to remove them. For the portable zip, delete the
folder.

## Building from source

Windows 11 with native MSVC is the only supported build host (do not cross-compile). Prerequisites,
commands and the architecture notes are in [AGENTS.md](AGENTS.md); platform build details are in
[BUILD.md](BUILD.md). In short:

```powershell
bun install
bun run tauri dev      # development
bun run tauri build    # NSIS and MSI installers
.\scripts\package-portable.ps1   # portable zip from a finished release build
```

## Credits and licence

SlopFlow is MIT licensed, see [LICENSE](LICENSE) and [NOTICE](NOTICE). It is based on
[Handy](https://github.com/cjpais/Handy) by CJ Pais. Speech recognition uses
transcribe.cpp and ggml, and the voice activity detector is Silero VAD. Thank you to
those projects and their contributors.

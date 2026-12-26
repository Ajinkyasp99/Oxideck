# OxiDeck: laptop, phone and tablet as one workspace

Dec 22, 2026 · @Ajinkya

OxiDeck (proposed name) makes the laptop the hub, with one Android app that adapts to phone and tablet. Devices pair once by QR code, then find each other on Wi-Fi. The assumed main goal is to watch and control AI tasks running on the PC from any device.

## What each device needs

| Device | What to build | Job |
| --- | --- | --- |
| Laptop | Background service (Rust or Go) and tray icon | Pairing, screen streaming, clipboard, AI task tracking |
| Phone (Android) | Android app, with Kotlin for the system parts | Task alerts, approve or reply, quick PC control |
| Tablet (Android) | Same app, wide layout | PC screen beside the live task list |

All traffic is encrypted, only paired devices can connect, and a lost device can be removed with one tap.

## Platform limits to design around

| Area | Limit | Way around it |
| --- | --- | --- |
| Phone and tablet screen | A normal Android app needs [fresh user consent for each capture session](https://developer.android.com/media/grow/media-projection), so it can’t reconnect silently | Use scrcpy, a free mirroring tool that works through wireless debugging |
| Auto-connect | Android 17 [remembers trusted networks and reconnects](https://www.androidauthority.com/android-17-adb-wi-fi-2-0-3678411/); older versions may need wireless debugging switched on again | Aim for Android 17 and show a clear reconnect prompt on older versions |
| Clipboard, phone to PC | Apps [can’t read the clipboard in the background](https://discuss.kde.org/t/clipsync-only-work-one-way-not-both/50350.md) since Android 10; PC to phone is easy | Use [scrcpy’s clipboard sync](https://github.com/Genymobile/scrcpy/releases?page=2&sid=ou424S) while connected, with a Send button as backup |
| Laptop screen on Ubuntu Wayland | Capture [needs a person’s approval, and saved approvals fail on a locked screen](https://pinggy.io/blog/remote_desktop_into_wayland_without_a_vps/) | Approve once at the laptop and keep the session unlocked |

## Build options

The recommended option is a custom hub on top of proven engines. It keeps the effort on pairing, sync and AI features instead of video streaming.

| Option | How it works | Trade-off |
| --- | --- | --- |
| Combine existing apps | RustDesk, scrcpy and KDE Connect | Can be tried today, but means three apps and three setups |
| **Custom hub on proven engines (recommended)** | scrcpy handles Android screens, WebRTC streams the laptop, and the hub adds pairing, sync and AI features | More work than existing apps, but one setup and one app |
| Everything from scratch | Custom streaming, control and sync | Full control, but months of work on streaming that already exists |

## Feature ideas

- **AI task cards:** see what is running, waiting, done or failed in Claude Code, Codex and OxiShell without opening the full screen.
- **Approve from the phone:** “Codex wants to run this command”, then Allow, Deny or Reply.
- **Screenshot to AI:** take a screenshot on the phone and send it straight into the PC’s AI session.
- **Shared shelf:** the last 50 texts, screenshots and files on every device, skipping copies marked as passwords.
- **Voice prompt:** speak on the phone and it types on the PC.
- **Away mode:** the same app works outside the home network over Tailscale.

## Release plan

Version 1 is useful without any screen streaming, which leaves the hardest work for last.

1. **Version 1:** QR pairing, auto-connect, text and screenshot sync, and AI task cards with approve and reply.
2. **Version 2:** view and control the laptop from the phone and tablet.
3. **Version 3:** view and control the phone and tablet from the laptop, then from each other through the hub.

## Name

OxiDeck is the suggested name because it matches OxiShell and suggests a control deck. Alternatives are OxiLink, TriDeck and Saathi. A quick web search found no OxiDeck app, but the Play Store, domains and trademarks still need checking. Several “Oxi” apps are for oximeters.

## Open questions

- [x] Is this for personal devices only, or for the Play Store?

  Wireless debugging is fine for personal use. A public app would need a different design for phone control, because that setup is too technical for most people.
- [ ] Is watching and controlling AI tasks the main goal?
- [ ] Which name should the project use?

# OxiDeck

[![Latest release](https://img.shields.io/github/v/release/Ajinkyasp99/Oxideck?display_name=tag)](https://github.com/Ajinkyasp99/Oxideck/releases/latest)
[![CI](https://github.com/Ajinkyasp99/Oxideck/actions/workflows/ci.yml/badge.svg)](https://github.com/Ajinkyasp99/Oxideck/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Your Linux laptop, Android phone and Android tablet as one deck. Answer your AI agents from the sofa, use the laptop's screen on the tablet, and pass text and files between all three, on your own Wi-Fi and without an account.

![OxiDeck on a laptop, a tablet and a phone](marketing-website/assets/social-preview.jpg)

See what it does on the [website](https://ajinkyasp99.github.io/Oxideck/).

## Install

You need Ubuntu 24.04 or later on the laptop, and Android 16 or later on the phone or tablet. Showing the laptop's screen and picking up what you copy need an X11 session.

1. Get `oxideck_amd64.deb` from the [latest release](https://github.com/Ajinkyasp99/Oxideck/releases/latest), then run this in your download folder:

   ```sh
   sudo apt install ./oxideck_amd64.deb
   oxideck-hub install
   ```

2. Get `oxideck.apk` from the same page on your phone or tablet, and open it.
3. Open OxiDeck on the laptop, choose **Pair your phone or tablet**, and scan the code with the Android app.
4. To see your Claude Code and Codex tasks, run `oxideck-hub hooks install`. In Codex, type `/hooks` once and trust the new hooks.
5. Start an agent with `deck claude` or `deck codex` to reply to it from the phone.

After an update, run `oxideck-hub install` again to restart the hub.

If you built OxiDeck yourself before, run `/usr/bin/oxideck-hub install` the first time. It replaces the copy in `~/.local/bin` and keeps your paired devices and settings.

To remove OxiDeck, take out its hooks and service before the package:

```sh
oxideck-hub uninstall
sudo apt remove oxideck
```

## Build from source

The laptop app needs [Rust](https://rustup.rs) and these libraries:

```sh
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev
cd hub
cargo build --release
target/release/oxideck-hub install
```

This copies the programs to `~/.local/bin`. To make a package instead, run `scripts/build-deb.sh`; it writes to `dist/`. The programs also use `xclip`, `avahi-daemon`, the GStreamer plugins (base, good, bad and ugly), and `adb` with `scrcpy` to show a phone on the laptop. The package installs these for you.

The Android app needs JDK 17 and the Android SDK:

```sh
cd android
./gradlew assembleRelease
```

The app is then in `android/app/build/outputs/apk/release/`.

## Folders

| Folder | What is in it |
| --- | --- |
| `hub/` | The laptop app, in Rust |
| `android/` | The phone and tablet app, in Kotlin |
| `docs/` | The [messages between them](docs/protocol.md), and [how to release](docs/RELEASING.md) |
| `marketing-website/` | The website, plain HTML, CSS and JavaScript |

`scripts/apt-packages.txt` lists what the laptop app's tests need on Ubuntu. With those installed, run `cargo test` in `hub/`.

To see the website while you change it, run `python3 -m http.server --directory marketing-website`. Test it with `node --test tests/marketing-website.test.mjs`.

## Contributing

Issues and pull requests are welcome. Only the author merges them into `main`. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

OxiDeck is under the [MIT License](LICENSE). These files from others keep their own license:

- The Figtree font in the Android app: [SIL Open Font License 1.1](android/app/src/main/assets/licenses/Figtree-OFL.txt)
- The Geist font on the website: [SIL Open Font License 1.1](marketing-website/assets/OFL-Geist.txt)
- The Gradle wrapper (`android/gradlew` and `android/gradle/wrapper/`): [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0)

Both downloads contain the licenses of the libraries in them: the package in `/usr/share/doc/oxideck/`, and the Android app in [`assets/licenses/`](android/app/src/main/assets/licenses/THIRD-PARTY.txt).

[OxiShell](https://github.com/Ajinkyasp99/oxishell) is a separate program under GPL-3.0-or-later. OxiDeck only talks to it while it runs, and its apps contain none of its code. The website reuses parts of OxiShell's website and its icon, by the same author, who offers those parts here under the MIT License too.

<div align="center">

<img src="assets/rustycord-avatar.png" alt="Rustycord" width="128">

# Rustycord

**A native Discord client written in Rust, with more than 300 Vencord and Equicord plugins built in.**

<a href="https://github.com/Sefdi/Rustycord/releases/latest"><img src="https://img.shields.io/badge/Download%20for%20Windows-5865F2?style=for-the-badge&logo=windows&logoColor=white" alt="Download for Windows"></a>

![Version](https://img.shields.io/badge/version-0.6.4-2B2D31?style=for-the-badge&labelColor=5865F2)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-2B2D31?style=for-the-badge&labelColor=5865F2)
![Built with](https://img.shields.io/badge/Rust%20%2B%20GPUI-2B2D31?style=for-the-badge&logo=rust&logoColor=white)
![License](https://img.shields.io/badge/license-GPL--3.0--or--later-2B2D31?style=for-the-badge&labelColor=5865F2)

**[Why Rustycord](#why-rustycord) · [Download](#download-and-install) · [Plugins](#plugins) · [Features](#features) · [Security](#security) · [Privacy](#privacy) · [Updates](#automatic-updates) · [Status](#status) · [Building](#building-from-source) · [Docs](#documentation) · [Credits](#credits)**

**English** · [Русский](README.ru.md)

</div>

Rustycord is a Discord desktop client for Windows that is not a web page in a window. There is no Electron and no
Chromium behind the interface: every screen is native Rust, drawn on the GPU with
[GPUI](https://github.com/zed-industries/zed), the UI framework of the Zed editor. The plugins you know from
[Vencord](https://github.com/Vendicated/Vencord) and [Equicord](https://github.com/Equicord/Equicord) are already
inside, ported to Rust and compiled into the app, and every one of them is off until you turn it on.

> [!WARNING]
> Rustycord is an unofficial client. It is not made, supported or endorsed by Discord. Third-party clients are against
> Discord's Terms of Service, so using one is your own decision, on your own account.

## Why Rustycord

- **Native.** The whole interface is Rust code rendered on the GPU. Web content runs only where it has to stay web
  content (the captcha, Activities and embedded video players), in a separate WebView2 host.
- **Plugins built in.** 329 plugins from Vencord and Equicord ship with the client, ported to Rust. They are not
  injected and do not patch Discord's code, so a Discord update cannot break them the way it breaks a client-mod
  patch. They update together with the app.
- **Light.** On the maintainer's PC Rustycord uses 80 to 230 MB of memory, depending on what is open. The official
  client used about 1 GB there.
- **Hardened.** Downloads, uploads, plugin settings, local RPC, web views and updates were reviewed and tightened.
  See [Security](#security) for the full list.
- **Private.** There is no Rustycord server, no Rustycord account and no analytics. The client talks to Discord, and
  to other services only when you use a feature that needs them.
- **Familiar.** Each screen is modelled on a pinned build of the official client, so there is nothing new to learn.
  Rustycord changes what you can do, not where things are.

## Download and install

Install with one command in PowerShell:

```powershell
irm https://raw.githubusercontent.com/Sefdi/Rustycord/main/install.ps1 | iex
```

It downloads the latest `rustycord-setup.exe`, checks it against the release checksum and starts it. Or do it by
hand:

1. Download `rustycord-setup.exe` from [Releases](https://github.com/Sefdi/Rustycord/releases/latest).
2. Run it. It installs for your user only, without administrator rights, into `%LOCALAPPDATA%\Programs\rustycord`.
   **Change** picks another folder, and the desktop shortcut is optional. A Start Menu shortcut and an
   Apps & features entry are always added.
3. Windows SmartScreen may warn on the first run, because the executable is not code-signed yet. Choose
   **More info**, then **Run anyway**.
4. The setup checks for the Microsoft WebView2 Runtime, which the captcha and Activities need. Windows 10 and 11
   usually have it. If it is missing, the setup opens Microsoft's download page; it never downloads anything itself.

Running a newer setup over an existing install updates it in place and keeps your settings. Your settings and
sign-in live in `%LOCALAPPDATA%\rustycord`. The uninstaller removes exactly what the setup created and asks whether
to keep that folder.

**Portable copy.** `cargo xtask package` also produces a portable folder: `rustycord.exe` next to its `app\assets`
folder. A portable copy never updates itself. See [docs/installer.md](docs/installer.md) for every detail of the
setup.

## Plugins

Open **Settings > Rustycord > Plugins**. Every plugin has a card with a switch and its own settings, which unfold inside
the card, and a search box finds a plugin quickly.

- **Off by default.** Every plugin is off until you turn it on. The one exception is MessageClickActions, which gives
  you double-click to edit and talks only to Discord.
- **One master switch.** The switch on the **Rustycord** page turns all plugins off at once.
- **Off means stock.** With plugins off, Rustycord looks and behaves like the client without any plugin code.
  `cargo xtask plugins-off` checks this on a set of scenarios and fails on a single differing pixel.
- **Bring your setup.** **Backup & Restore** imports a Vencord or Equicord settings backup as it is, because plugin
  ids and setting names match the originals. Only plugin settings are read: Quick CSS, themes and the rest of the data
  store are never touched, since that store can hold other services' login tokens.
- **No silent network calls.** A plugin that talks to a service other than Discord says so on its card, in
  [PLUGINS.md](PLUGINS.md) and in [PRIVACY.md](PRIVACY.md), and only does it while it is on.

A few of them:

| Plugin | What it does |
| - | - |
| MessageLoggerEnhanced | Keeps deleted and edited messages visible, with their history |
| BetterFolders | Shows server folders in their own sidebar |
| Translate | Translates a message with one click |
| PermissionsViewer | Shows who has which permission in a server, channel or role |
| PlatformIndicators | Shows whether someone is on desktop, web or mobile |
| ShowMeYourName | Shows usernames next to nicknames |
| SilentTyping | Hides your typing indicator |
| NoReplyMention | Turns off the reply ping by default |
| ClearURLs | Strips tracking parameters from links you send |
| ImageZoom | A magnifier for images in the viewer |
| ViewIcons | Opens avatars, banners and server icons in full size |
| ReviewDB | Reads and writes user reviews on profiles |
| Timezones | Shows other people's local time |
| CallTimer | Shows how long you have been in a call |
| FileUpload | Uploads large files to a file host of your choice |

Every plugin is a port of a Vencord or Equicord plugin and keeps the original's name, behaviour, authors and licence.
The full list, with the status, settings, source file and authors of each one, is in [PLUGINS.md](PLUGINS.md).

### Your own plugins (planned)

Rustycord will load plugins written by its users, in JavaScript, from a plugins folder. They will run in a sandbox
and see only what the Rustycord plugin API gives them, so a plugin can never read your token. BetterDiscord plugins
cannot run as they are, because Rustycord has no web page and no React to patch, but their ideas can be ported to
this API.

## Features

### Chat and social

- Servers, channels, categories, threads and forums, with the member list loaded as it scrolls.
- **Messages:** replies, reactions, embeds, polls, uploads with previews, paste, stickers and custom emoji.
- **Message tools:** slash commands, search with filters, the image and video viewer, markdown with spoilers, code
  blocks and mentions.
- **Voice messages:** play, record and send.
- **Direct messages:** DMs and group DMs, friends, message requests, profiles and the right-click menus.
- **Server settings:** roles, AutoMod, Community, Onboarding, member safety, invites, bans, emoji, stickers, the
  audit log and Events.
- **Presence:** game detection with Registered Games, Rich Presence through Discord's local pipe (so games that talk
  to Discord show up as your activity), Spotify activity cards and Listen Along.
- **Languages:** the official interface translations.

### Voice, video and Go Live

- Voice calls in servers, DMs and group DMs, with ringing and the incoming call card.
- **End-to-end encryption** (DAVE), working together with the official clients.
- **Audio processing:** noise suppression with DeepFilterNet, echo cancellation and Reduce Room Echo.
- **Controls:** push to talk that works while another window has focus, per-user volume and the soundboard.
- **Video:** watching and sending Go Live, and the camera, with hardware H.264 encoding and decoding through Media
  Foundation.
- **Screen sharing on Windows 10:** when DXGI capture reports an unsupported display, Rustycord falls back to GDI, so
  a whole-screen share works without the yellow Windows Graphics Capture border.
- **Clips:** save the last seconds of your own stream with a keybind.
- **Diagnostics:** the voice connection popout shows live ping and packet loss.

### Themes and appearance

- Local themes.
- Stream quality labels and a Push-to-Talk indicator.
- Rustycord artwork by default, with an **Original** option under **Settings > Appearance**.

### Settings

The settings window has the official pages, and every choice there takes effect. A separate **Rustycord** group sits
before Developer and Log Out:

- **Rustycord:** the master switch for all plugins.
- **Plugins:** the plugin cards.
- **Backup & Restore:** import and export of plugin settings.
- **Updates:** version, last check, download progress, Restart to Update and the update channel (Stable or Nightly).
- **Report a Bug:** where the log files are, with Open Folder and Copy Path.

### Desktop integration

- An installer with an uninstaller and automatic updates.
- Start with Windows, start minimized and close to tray.
- A tray icon with voice indicators and a manual update check.
- Taskbar badges and flashing, and Windows notifications.
- One instance at a time, and spellcheck.

## Security

Rustycord keeps the upstream client's design and tightens the places where outside data comes in.

- **Attachments.** Downloaded file names are validated, and an existing file is never overwritten.
- **Uploads.** FileUpload sends files only to the host you configured, in the fallback order you set.
- **Plugin settings.** Imports are validated before anything is applied, and fields that hold credentials are left out
  of exports.
- **Network.** Redirect targets, retries and message sizes are limited. Local RPC traffic is constrained to what Rich
  Presence needs.
- **Web views.** Messages from a WebView are checked against the origin they are allowed to come from.
- **Bypass plugins.** FakeNitro, LimitlessScreenshare and EquibopStreamFixes ship turned off. Turning them on is
  your choice, and it is against Discord's terms.
- **Installer.** The Windows installer verifies locally signed releases.
- **Supply chain.** Build dependencies and the GPUI snapshot are pinned.
- **Your token.** It is kept in Windows Credential Manager, encrypted by Windows for your user account, and never in
  Rustycord's own files, logs or backups. It is only ever sent to Discord: picture and file downloads, plugin services
  and update checks never carry it.

Found a security problem? Please do not post the details in a public issue. Open an issue asking for a private
contact, or use GitHub's private vulnerability reporting if it is enabled for the repository.

## Privacy

Rustycord talks to Discord. It does not talk to us: there is no Rustycord server, so there is nothing of yours that we
receive, keep or could sell.

- **Discord** gets what it needs to work (your messages, actions and presence) and the same client-information header
  the official app sends. Rustycord does not send the official app's background analytics, metrics or crash reports.
- **Other sites get nothing of your Discord identity.** Requests to any host that is not Discord's use a separate,
  plain connection: a generic browser user agent, no Discord headers, no cookies and no token.
- **On your PC** Rustycord keeps settings, a start cache and picture caches in `%LOCALAPPDATA%\rustycord`. Logs are
  written only while Debug Logging is on, plus a crash log if the app crashes. Nothing is uploaded unless you click
  Upload Logs.

| Destination | Why | On by default? |
| - | - | - |
| Discord (API, gateway, CDN, media proxy, voice) | Everything the client does | Yes |
| GitHub API and downloads | Update checks and update downloads, installed copies only | Yes |
| Spotify, Twitch, YouTube and GIF image hosts | Activity pictures, players and previews, as in the official app | Yes |
| hCaptcha, Activities (`*.discordsays.com`) | A captcha Discord asks for, an Activity you launch | When needed |
| YouTube, Twitch and TikTok players | A video embed you press Play on | When you press Play |
| Services of individual plugins | Only while that plugin is on | No |

[PRIVACY.md](PRIVACY.md) lists every connection the app can make, plugin by plugin, and what each one receives.

## Automatic updates

Only an installed copy updates itself. Portable folders and development builds never replace their own files.

- **When:** once at start, then every hour, and whenever you press **Check for Updates**.
- **Where:** the GitHub releases of this repository. The Stable channel takes the latest release, the Nightly channel
  takes the rolling `nightly` pre-release.
- **Checks before anything runs:** the download must come over HTTPS from GitHub's own hosts, match the size and
  SHA-256 digest GitHub reports, and carry an update manifest signed with the project's Ed25519 release key, which is
  built into the app. A file that fails any check is deleted and never run.
- **Installing:** when an update is ready, the title bar shows **Update Ready!**. Clicking it runs the verified setup
  silently, swaps the files with rollback on failure and starts the new version. If you are in a call, it asks first.

## Status

Rustycord is pre-1.0. Windows 10 and 11 are the supported platforms; Linux builds are experimental.

Known gaps:

- **Login:** phone verification and suspended accounts lead to Discord's own pages, which are not built yet.
- **Voice and video:** Krisp only loads in Discord's own signed app, so Rustycord uses DeepFilterNet. Games in
  exclusive fullscreen and lowering resolution on a weak connection are still open Go Live cases.
- **Game Overlay:** some widgets and menus are missing.
- **Activities:** launching works; most SDK commands beyond the basics are untested.
- **Nitro, Shop, Discover and Quests:** several pages and dialogs are partial or missing.
- **Other:** invite, gift and template deep links are recognised but open nothing yet, and there is no screen reader
  support yet.
- **Platforms:** macOS is not supported.

## Building from source

**Requirements**

- Windows x64 and Git.
- Rust through `rustup`. The toolchain is pinned in `rust-toolchain.toml` (1.98.1, `x86_64-pc-windows-msvc`, with
  rustfmt and clippy) and installs itself on the first build.
- The MSVC build tools (Visual Studio Build Tools with the C++ workload).
- For BoringSSL, which every connection to Discord is built on: CMake, NASM and LLVM (for `libclang`; set
  `LIBCLANG_PATH` to its `bin` folder if it is not on `PATH`). CMake also needs `mt.exe` from the Windows SDK on
  `PATH`.

> [!TIP]
> Keep the build folders on a path without spaces. Some C build scripts behind BoringSSL fail on paths with spaces.

**GPUI** is built from a pinned Zed commit with one patch on top, in the gitignored `vendor/zed`:

```bash
git clone https://github.com/zed-industries/zed vendor/zed
git -C vendor/zed checkout b5cd310b3b54dfc659fcc06453e6358843dfe216
cd vendor/zed
git apply ../../patches/gpui.patch
cd ../..
```

**Build and run**

```bash
cargo build --release -p rustycord
```

Run `target\release\rustycord.exe` from the repository root, so it finds `app\assets`.

**Package an installer**

```bash
cargo xtask package
```

This writes `rustycord-setup.exe` and a portable folder to `rustycord-dist` next to the repository. The first run
creates a release signing key in `%USERPROFILE%\rustycord-release-keys` (or the folder in `RUSTYCORD_RELEASE_KEYS`),
writes its public key into `app/src/release_key.rs` and stops. Commit that change on your own branch and run it
again. If you publish your own builds, set `RUSTYCORD_UPDATE_REPOSITORY=https://github.com/<you>/<repo>` so your
copies look for updates in your releases. A build signed with your key refuses official releases, and official builds
refuse yours.

**Linux (experimental)**

The workspace builds on x86_64 Linux and runs under X11. Screen sharing, the camera, the tray, system-wide keybinds,
the overlay, clips and web content are not available there yet. On Ubuntu 24.04:

```bash
sudo apt-get install build-essential clang libclang-dev cmake nasm pkg-config libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libx11-dev libx11-xcb-dev libvulkan-dev libasound2-dev libdbus-1-dev \
  libfontconfig-dev libfreetype-dev libssl-dev libzstd-dev libglib2.0-dev libspeechd-dev
RUSTUP_TOOLCHAIN=1.98.1 cargo build --release -p rustycord
```

`cargo xtask package-linux` writes a tarball to `rustycord-dist/linux`; `--arch` adds an Arch package and
`--appimage` a self-updating AppImage.

**Workspace commands** (`cargo xtask <command>`)

| Command | What it does |
| - | - |
| `package` | Builds the installer and a portable folder. `--channel nightly` builds a tester build. |
| `package-linux` | The Linux tarball, with `--arch` the Arch package and `--appimage` the AppImage. |
| `plugins-off` | Proves that the app with plugins off matches the app without plugin code. |
| `parity [--screen X]` | Layout and pixel comparison of a screen against the official captures. |
| `drift` | Re-captures screens and compares them with the official ones. |
| `perf` | Startup and frame-time measurements against the budgets. |
| `replay serve <folder>` | Serves a recorded session as a local Discord. |
| `headless <exe> ...` | Runs a program on a hidden desktop, for captures. |
| `gaps` | Lists interface text of the pinned build that Rustycord never shows. |

`parity`, `drift`, `gaps` and the capture tools read a local `design/` folder that is not in the repository.
Building, running, `cargo test` and `package` do not need it.

## Documentation

| Document | What is in it |
| - | - |
| [PLUGINS.md](PLUGINS.md) | Every plugin: status, settings, source and what it needs |
| [PRIVACY.md](PRIVACY.md) | Every connection the app makes and what each one receives |
| [docs/installer.md](docs/installer.md) | How the installer, uninstaller, portable copy and signing work |

## Project layout

```
app/              the GPUI application (binary `rustycord`)
  src/ui/         screens, settings pages, menus, popouts, plugin hooks
  src/plugins/    the plugin registry and Backup & Restore
  src/updater.rs  automatic updates
  assets/         icons, branding, sounds, animations, plugin data
crates/
  dc-auth         login: password, two-factor, captcha, QR, Credential Manager
  dc-gateway      gateway connection
  dc-http         REST client and the TLS layer
  dc-state        client state stores
  dc-markdown     message markdown
  dc-intl         interface languages
  dc-tokens       design tokens
  dc-voice        voice and video connections, DAVE encryption
  dc-winaudio     Windows audio
  dc-media        camera, screen and system-audio capture, H.264
  dc-clips        clips of your own stream
  dc-hotkey       system-wide push to talk
  dc-detect       game detection
  dc-rpc          local RPC server for Rich Presence
  dc-overlay      game overlay
  dc-webhost      WebView2 host for Activities, the captcha and players
  dc-webauthn     passkeys and security keys
  dc-proto        wire formats and client identity
  dc-release      signed update manifest
  dc-setup        the Windows installer and uninstaller
xtask/            build and test tooling (cargo xtask)
tools/            Node and Python scripts for extraction and captures
tests/            parity maps, fixtures and scenarios
patches/          the patch applied to GPUI
docs/             installer notes
```

## Contributing

- **Rust only** in the product. Node and Python belong in `tools/`.
- **The official client is the reference** for how things look and behave. Colors, sizes and timings come from the
  design tokens, never from literals.
- **A change comes with a test:** a unit test for logic, a replay for protocol, a parity map for UI.
- **Before sending:** `cargo fmt`, `cargo clippy -- -D warnings` and `cargo test`.
- **Never commit or post a token**, not in an issue, a screenshot or a log. Logs can name user ids, so read a log
  before attaching it.
- **Bug reports:** **Settings > Rustycord > Report a Bug** shows which log files to attach.

## Credits

Rustycord stands on the work of these projects. Thank you to their authors and contributors.

- **[Gravecord](https://github.com/LoreanXavier/gravecord)** by LoreanXavier and contributors (GPL-3.0-or-later).
  Rustycord is built on its code.
- **[Vencord](https://github.com/Vendicated/Vencord)** by Vendicated and contributors, and
  **[Equicord](https://github.com/Equicord/Equicord)** by its contributors (both GPL-3.0-or-later). The built-in plugins
  reimplement their plugins' behaviour from their sources, and keep their licence. [PLUGINS.md](PLUGINS.md) names the
  original file and authors of every plugin, and each port names its source in its own header.
- **[GPUI](https://github.com/zed-industries/zed)** (Apache-2.0), the UI framework of the Zed editor.
- **[Serein](https://github.com/ViceVerse-cz/Serein)** (MIT OR Apache-2.0): parts of the voice engine, the credential
  store, echo cancellation, DM calls, camera capture, H.264 and the Chromium TLS handshake are adapted from it, on
  [wreq](https://github.com/0x676e67/wreq) and [wreq-util](https://github.com/0x676e67/wreq-util) (Apache-2.0).
- **[Yapfast](https://github.com/yapfast/yapfast)** (GPL-3.0), read as a protocol reference. No code was copied.
- **[ClearURLs](https://github.com/ClearURLs/Rules)** rules (LGPL-3.0).
- **[DeepFilterNet](https://github.com/Rikorose/DeepFilterNet)** (MIT OR Apache-2.0) for noise suppression.

Fonts and some artwork load at run time from Discord's own servers, as they do in the official client. No extracted
Discord assets are stored in this repository.

## Star history

[![Star History Chart](https://api.star-history.com/svg?repos=Sefdi/Rustycord&type=Date)](https://star-history.com/#Sefdi/Rustycord&Date)

## Disclaimer

Discord is a trademark of Discord Inc. and is mentioned here only to describe what the client does. Rustycord is
not affiliated with or endorsed by Discord Inc.

<details>
<summary>Using Rustycord violates Discord's terms of service</summary>

Third-party clients are against Discord's Terms of Service. Accounts are rarely actioned for using one, but the
risk is real and it is yours: use Rustycord on an account you can afford to lose, and stay away from plugins that
automate actions or unlock paid features if that risk matters to you.

</details>

## License

Rustycord is free software under the GNU General Public License, version 3 or (at your option) any later version.
See [LICENSE](LICENSE). Anyone may use, change and share it; a changed version that is shared must stay open under the
same terms.

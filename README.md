# Tiro

A tray app for Fedora KDE Plasma that records online meetings as two Tracks (You: your microphone; Others: whatever plays through your speakers), transcribes them live, through OpenRouter or locally on your GPU, and summarizes them afterwards. An Android app records in-person Meetings from a phone on the table, transcribing them through OpenRouter.

## Install

### From a release

Download the RPM from the [latest release](https://github.com/drittich/tiro/releases/latest), then install it:

```sh
sudo dnf install ./Tiro-0.9.1-1.x86_64.rpm
```

The RPM pulls in `opus`, PipeWire (`pipewire`, `pipewire-libs`, `pipewire-utils`), `pulseaudio-utils` (for `pactl`) and `vulkan-loader` (for local transcription on the GPU). The Silero VAD model is built into the binary. A Local model is downloaded only if you choose [local transcription](#transcribe-locally). See [Which systems it runs on](#which-systems-it-runs-on) before installing on anything other than Fedora KDE Plasma.

Start **Tiro** from the application launcher. To start it at login, tick **Start Tiro when I log in** in Settings: this writes `~/.config/autostart/tiro.desktop`, which starts Tiro in the tray without opening its window. Untick it to remove the file.

### The phone app

Download `Tiro-0.9.1-arm64.apk` from the same release on an Android 15 or later phone (`arm64-v8a`), open it, and allow your browser or file manager to install apps if Android asks. Then enter your OpenRouter API key in **Settings**. Later versions install over it and keep its Meetings. See [Building the Android app](#building-the-android-app) for what it does.

### Build from source

You need Node.js, Rust (`cargo`, usually in `~/.cargo/bin`), `rpm-build`, `opus-devel`, `cmake`, `clang`, and for the GPU backend `vulkan-headers`, `vulkan-loader-devel` and `glslc`. The script first checks that Tiro still cross-compiles for Android (`scripts/check-android.sh`), so you also need the Android NDK (found through `ANDROID_NDK_HOME`, or under `ANDROID_HOME`, by default `~/Android/Sdk`) and `rustup target add aarch64-linux-android`. From the repo root:

```sh
npm install
scripts/build-rpm.sh
```

The script asks whether to raise the minor version, builds the RPM, and prints the command to install it, for example:

```sh
sudo dnf install ./target/release/bundle/rpm/Tiro-0.9.1-1.x86_64.rpm
```

See [Versions](#versions) for how the version changes on each build.

### Which systems it runs on

Tiro has been tested only on **Fedora 44 and 45 with KDE Plasma 6, on x86_64**. The release RPM is built on Fedora and names Fedora's packages as dependencies.

| System | Status |
|---|---|
| Fedora 44 or 45, KDE Plasma 6 | Tested. Install the release RPM. |
| Other Fedora-based KDE systems (e.g. Fedora Kinoite with `rpm-ostree install`) | Should work with the release RPM, but untested. |
| Fedora with another desktop (GNOME, etc.) | Untested. Recording, transcription and summaries need only PipeWire, but browser meeting detection and screenshots need KWin, so they won't work. GNOME needs the AppIndicator extension to show the tray icon. |
| Other RPM distros (openSUSE, RHEL and its rebuilds) | The release RPM won't install as is, because its dependencies use Fedora's package names. Build from source. Untested. |
| Debian, Ubuntu, Arch and others | No package. Building from source may work where the requirements below are met, but it's untested. |
| ARM (aarch64) | No release build. |

### Update

Tiro checks GitHub for a newer release at startup and once a day, and notifies you once per new version (never during a Meeting). Choose **Update to …** in the tray menu, or **Update…** in the notification or in Settings: Tiro downloads the RPM to your Downloads folder and installs it through the system's password prompt. Then quit Tiro and start it again. If the password prompt can't install it, Settings shows the `sudo dnf install …` command to run instead. Turn off **Check for updates** in Settings to stop all requests to GitHub.

To update by hand, quit Tiro from its tray menu, then install the newer RPM the same way, either downloaded from [Releases](https://github.com/drittich/tiro/releases) or built with `scripts/build-rpm.sh`. Each version has a new number, so `dnf install` upgrades the installed one. Your settings and Meetings are kept.

### Uninstall

```sh
sudo dnf remove tiro
```

This removes the program but keeps your data. To remove that too, delete `~/.config/tiro` (settings and API key), `~/.local/share/tiro` (Meetings) and `~/.config/autostart/tiro.desktop`.

## Set your OpenRouter API key

Either paste the key into **Settings → OpenRouter API key**, or create the file yourself:

```sh
mkdir -p ~/.config/tiro
printf '%s\n' 'sk-or-v1-…' > ~/.config/tiro/openrouter.key
chmod 600 ~/.config/tiro/openrouter.key
```

Tiro refuses a key file that other users can read. The key is stored nowhere else.

## Transcribe locally

**Settings → Transcription** chooses where Chunks are transcribed:

- **Cloud** (the default) sends them to OpenRouter, using zero-data-retention providers only. Transcription costs about $0.22 per hour of audio with the default model.
- **Local** runs Whisper ([whisper.cpp](https://github.com/ggml-org/whisper.cpp)) on this machine. It's free, and no audio leaves the machine.

The first time you choose Local, download a model with one click. Both are 8-bit (`q8_0`) builds, saved in `~/.local/share/tiro/models/`:

| Model | Download | |
|---|---|---|
| `large-v3-turbo` | 0.9 GB | Fast, and nearly as accurate. The default. |
| `large-v3` | 1.7 GB | More accurate, but slower. |

Downloads show progress, can be cancelled and resumed, and are checked against a pinned SHA-256. You can delete either model to free disk space. While the chosen model isn't downloaded, Tiro won't start recording.

Tiro runs the model on the GPU with the most free memory that has room for it, preferring a discrete GPU, and Settings shows which. Any GPU with a Vulkan driver works: NVIDIA's proprietary driver, or Mesa for AMD and Intel. On the GPU, transcription keeps up live with room to spare: an RTX 3060 transcribes a 20-second Chunk with `large-v3-turbo` in about a second, using about 1.3 GB of its memory. If no GPU has room, for example while a game is using it, Tiro runs on the CPU instead. On the CPU, transcription is slower than the Meeting, so the Transcript and Summary arrive after it ends: with `large-v3-turbo` on a 12-core machine, roughly 40–50 minutes after a one-hour Meeting. Chunks wait in a queue, so no audio is lost.

Tiro never falls back to the cloud. If local transcription fails, the Chunks stay on disk and **Retry failed Chunks** tries again with whichever mode is selected then.

## Use headphones

Without headphones your microphone picks up the remote voices, and the You Track would repeat much of what Others said. Tiro reduces this in two ways:

- **Echo-cancel**: if PipeWire's echo-cancel module is installed (it ships with `pipewire` on Fedora), the You Track records an echo-cancelled copy of your mic. If the module isn't available, the plain mic is recorded instead.
- **Echo dedupe**: You words that match what Others said at the same moment are dropped from the Transcript.

Both are fallbacks. Headphones give the cleanest Transcript, and they keep your short interjections ("yeah", "okay") from being mistaken for echo.

## Meeting detection

When Teams (`teams-for-linux`), Zoom, or a browser showing Teams, Zoom or Meet has had your microphone open for about 10 s, a notification asks whether to record. Tiro never starts recording unless you accept. When the meeting's microphone stream ends, it asks whether to stop, and stops on its own after a minute without an answer. For browsers, the meeting is confirmed from the window title, so the meeting tab must be the one showing at least once while the microphone is open.

## Meeting screenshots

Tiro can save screenshots of the meeting app's window while a Meeting records. It's off by default: turn on **Capture screenshots of the meeting window** in Settings and accept the dialog. Anything drawn in that window is captured, including shared screens, video, chat and the app's own notifications.

While recording, Tiro checks the window every 2 seconds and saves a screenshot when its content changes and then holds still, such as a new slide. Video or scrolling that never holds still gets at most one screenshot a minute. Screenshots are saved as WebP files in the Meeting's `screenshots/` folder, named by their number and their time in the Meeting, for example `00007-000152250.webp` for screenshot 7 at 2:32.25. They're deleted with the Meeting.

Tiro uses the window detection found the meeting in, or after a manual start, any meeting app's window. If there isn't one, the Live view says so and nothing is captured. If three captures in a row fail, the Live view says so too, until one works again; the first failure's reason is in Tiro's log (`journalctl --user -t tiro`). A minimized window isn't captured, because KWin keeps returning its last frame.

Screenshots use KWin's `org.kde.KWin.ScreenShot2`, which refuses every app whose `.desktop` file doesn't allow it. KWin finds that file by matching the running executable against an absolute `Exec=` path, with no `$PATH` lookup. The RPM's `Tiro.desktop` has `Exec=/usr/bin/tiro` and the key, so installed builds need no setup.

For a dev build, create `~/.local/share/applications/tiro-dev.desktop`, with `Exec=` set to the absolute path of `target/debug/tiro` in your checkout:

```ini
[Desktop Entry]
Type=Application
Name=Tiro (dev)
Exec=/home/you/src/tiro/target/debug/tiro
NoDisplay=true
X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2
```

KWin picks the file up within seconds. You don't need to log out or run `kbuildsycoca6`.

## Rename or delete a Meeting

In **Meetings**, hover over a Meeting and choose **Rename** or **Delete**. You can also edit the title at the top of an open Meeting, or delete it with the **Delete** button there. Deleting removes the Meeting's folder from `~/.local/share/tiro`, with its Transcript, Summary, Notes and audio, and cannot be undone. You can't delete a Meeting while it is recording or transcribing, or while it is being retried or summarized.

## Requirements

- Linux with PipeWire (`pw-record`, `pw-dump`, `pactl`); tested on Fedora 44 and 45
- KDE Plasma 6 (KWin) for browser meeting detection and screenshots
- `opus-devel` to build
- An OpenRouter API key in `~/.config/tiro/openrouter.key` (mode `0600`), which you can set in Settings. Summaries need it; transcription doesn't if you choose Local.
- For local transcription on a GPU, a Vulkan driver and `vulkan-loader`. `cmake`, `clang`, `vulkan-headers`, `vulkan-loader-devel` and `glslc` to build.

Silence is skipped with the bundled [Silero VAD](https://github.com/snakers4/silero-vad) model (MIT, `crates/core/models/`). It runs on ONNX Runtime, which is downloaded and linked statically at build time.

## Development

```sh
npm install
npm run tauri dev
cargo test
npm test
```

Below 480 px wide (narrower than the desktop window can be), and always on Android, the UI switches to the phone layout (`src/lib/layout.svelte.ts`).

### Versions

`scripts/build-rpm.sh` builds the RPM into `target/release/bundle/rpm/`. Each build raises the patch number (0.1.1 → 0.1.2) and asks whether to raise the minor number instead (0.1.1 → 0.2.0). The version lives in the workspace `Cargo.toml` and `package.json`; if the build fails, both are put back. Commit the version change with the rest of your work. `npm run tauri build -- --bundles rpm --features vulkan` builds the same RPM without changing the version; leave out `--features vulkan` and local transcription runs on the CPU only.

The `ort` crate downloads ONNX Runtime from `cdn.pyke.io` during the first build and caches it in `~/.cache/ort.pyke.io`, so building needs network access once. To build offline, point `ORT_LIB_LOCATION` at a local static ONNX Runtime build.

Set `TIRO_LIVE_TESTS=1` to also run the test that calls OpenRouter.

whisper.cpp is compiled from source on the first build, which takes a few minutes (most of it Vulkan shaders, with `--features vulkan`). Plain `cargo build` and `npm run tauri dev` build without the GPU backend, so local transcription runs on the CPU. Add `--features vulkan` to use the GPU. The local-transcription test that loads a real model is ignored by default. To run it:

```sh
TIRO_TEST_MODEL=~/.local/share/tiro/models/ggml-large-v3-turbo-q8_0.bin \
  cargo test --release -p tiro-core --features vulkan --test local_transcriber -- --ignored
```

### Building the Android app

The phone app (a Nothing Phone (3), Android 15 or later, `arm64-v8a`) is the same Tauri app, built from `src-tauri/gen/android`. It records in-person Meetings: the phone lies on the table and records the room as one Room Track, in a foreground service that keeps going with the screen off and the phone locked, started from the app or a Quick Settings tile and stopped from either or from the notification. It can record from a wired or Bluetooth headset mic instead. The phone is cloud-only: Chunks go to OpenRouter (Cloud transcription), and Local transcription isn't built for Android (ADR-0007). Transcripts, Summaries, Notes, Tags, Search, Ask and Spend work as on the desktop, in a layout made for the phone, and a Meeting's Markdown export can be shared or saved. Besides the NDK and Rust target above, you need the Android SDK with platform 37 and build-tools (under `ANDROID_HOME`, by default `~/Android/Sdk`) and JDK 21 (`JAVA_HOME`, or `~/.local/opt/jdk-21`).

An APK is signed with your own key, which stays outside the repo. Create it once, and back it and its password up: a later APK signed with another key can't install over the first one, and uninstalling Tiro deletes its Meetings.

```sh
mkdir -p ~/.config/tiro-release && chmod 700 ~/.config/tiro-release
keytool -genkeypair -keystore ~/.config/tiro-release/tiro-release.jks -alias tiro \
  -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Tiro"
```

Then tell the build where it is, in `~/.config/tiro-release/android-signing.properties` (`chmod 600` it):

```properties
storeFile=~/.config/tiro-release/tiro-release.jks
storePassword=…
keyAlias=tiro
```

(`keyPassword` too, if the key's password differs from the keystore's.) Or set `TIRO_ANDROID_KEYSTORE`, `TIRO_ANDROID_KEYSTORE_PASSWORD`, `TIRO_ANDROID_KEY_ALIAS` and `TIRO_ANDROID_KEY_PASSWORD` instead.

`scripts/build-rpm.sh --apk` raises the version and builds the RPM and the APK together. `scripts/build-apk.sh` builds just the APK at the current version. Either way the APK is `target/android/Tiro-<version>-arm64.apk`, with the workspace version as its version name and a version code derived from it (major × 1000000 + minor × 1000 + patch), so each newer APK installs over the last and keeps its Meetings and settings:

```sh
adb install -r target/android/Tiro-0.9.1-arm64.apk
```

On the phone the Meetings live in the app's internal storage, and the key is encrypted with a key held in the Android Keystore.

## License

MIT. See [LICENSE](LICENSE).

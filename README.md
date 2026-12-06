# Battlefront Eternal — Android Port

A native Android port of **[Battlefront Eternal](https://github.com/centrevilletech/battlefront-eternal)** — the open-source Rust engine that runs *Star Wars: Battlefront* (2004) and *Star Wars: Battlefront II* (2005) from your own Steam or GOG copies, using OpenGL ES 3.0, a fixed 60 Hz simulation, Slint UI, and AAudio output.

> **Upstream attribution:** This repository is a fork of [centrevilletech/battlefront-eternal](https://github.com/centrevilletech/battlefront-eternal) (created and directed by Josh Lambert, GPL-3.0-only). All core simulation, rendering, sound, and game-compatibility work originates from upstream Battlefront Eternal; this fork focuses on the native Android host (`bfe-android` / `android/`) and standalone `.bfepack` content builders (`bfe-packer` / `android-packer/`).

**No original game assets are included in this repository or distributed with any APK.** You must supply your own legal Steam or GOG copy of *Star Wars: Battlefront* (2004) and/or *Star Wars: Battlefront II* (2005).

---

## What This Port Adds

- **Native Android Game Host (`android/` + `rust/bfe-android`)**
  - Runs the full Rust engine directly on `arm64-v8a` (`minSdk = 28`, `targetSdk = 35`) via `ANativeWindow`, OpenGL ES 3.0, Slint (`renderer-femtovg`), and low-latency 48 kHz AAudio (`HeadlessAudio` fallback if unavailable).
  - Uncompressed, 16 KB page-aligned native libraries (`-Wl,-z,max-page-size=16384`, `useLegacyPackaging = false`) compatible with Android 15+ 16 KB page-size devices.
  - Multi-touch gameplay overlay (`TouchOverlayView`): virtual movement thumbstick, right-side look zone, floating drag-to-aim and fixed fire buttons, weapon/secondary/stance/zoom/block controls, and compact Hero Offer bar (`ACCEPT` / `DECLINE` with countdown).
  - In-app `.bfepack` importer supporting SWBF1, SWBF2, or dual-game packs stored privately in app storage. If an import fails, **Save import log** exports the latest attempt's source file name, progress, and error as a text file.
- **Portable `.bfepack` Content Builders**
  - **Desktop CLI / interactive builder (`rust/bfe-packer`)** extracts and converts your local SWBF1/SWBF2 installation into a portable `.bfepack` archive. The Windows and Linux x86-64 bundles include Python for standard packing.
  - **On-device Android Packer (`android-packer/`)**: standalone Android app (`com.battlefront.eternal.packer`) combining Chaquopy Python 3.12 with `libbfe_packer.so` (`arm64-v8a`, `x86_64`) to build `.bfepack` archives directly on a phone or tablet.

---

## Quick Start (Players)

1. **Obtain a `.bfepack` archive from your own game copy** *(one-time setup)*:
   - On **Windows / Linux**, use `BattlefrontEternal-Packer-win-x64.exe` or `BattlefrontEternal-Packer-linux-x64`, respectively. Open the packer without arguments for interactive setup, or pass the root of the full game installation on the command line. The following examples use the source build's executable name, `bfe-packer`:
     ```sh
     bfe-packer --swbf2 /path/to/SWBF2 --out Battlefront-Eternal-SWBF2.bfepack
     # or combine both games into one archive:
     bfe-packer --swbf1 /path/to/SWBF1 --swbf2 /path/to/SWBF2 --out Battlefront-Eternal-content.bfepack
     ```
   - On **Android**, install the current **BFE Packer** APK (`BattlefrontEternal-Packer-v0.1.0-fixed.apk`) and select the copied game folder. Copy the complete `GameData` directory, including the original game executable.
2. **Install the Android game APK** (`BattlefrontEternal-Rust-v0.1.1-arm64.apk`, Android 9.0 / API 28+, `arm64-v8a`, OpenGL ES 3.0+).
3. **Import your `.bfepack`** when prompted (or from the setup/content screen). Once extracted into the app's private storage, menus and Instant Action / Multiplayer launch directly.

---

## Repository Layout

| Path | Purpose |
| :--- | :--- |
| [`android/`](android/) | Android game app (`com.battlefront.eternal.rust`, Kotlin UI, touch HUD, JNI bridge) |
| [`android-packer/`](android-packer/) | Standalone on-device `.bfepack` builder APK (`com.battlefront.eternal.packer`, Java + Chaquopy) |
| [`rust/bfe-android/`](rust/bfe-android/) | Native Android host crate (`libbfe_android.so` `cdylib`: JNI, EGL/GLES 3.0, AAudio, Slint host) |
| [`rust/bfe-packer/`](rust/bfe-packer/) | Portable `.bfepack` builder binary (`bfe-packer`) and Android JNI library (`libbfe_packer.so`) |
| [`rust/`](rust/) | Upstream Battlefront Eternal Rust workspace (sim, renderer, audio, client, shell, content tools) |
| [`tools/`](tools/) | Python data preparation pipeline used when packaging retail SWBF1/SWBF2 data into `.bfepack` |
| [`docs/`](docs/) | Upstream architecture, crate map, modding ([MODS.md](docs/MODS.md)), and desktop documentation |

---

## Building from Source

### Prerequisites

- **Rust toolchain**: pinned by [`rust/rust-toolchain.toml`](rust/rust-toolchain.toml) (`1.99.0`), with Android targets (`rustup target add aarch64-linux-android` and optionally `x86_64-linux-android`)
- **`cargo-ndk`**: `cargo install cargo-ndk`
- **Android SDK & NDK r27** (platform API 28–35; verified with NDK `27.2.12479018`)
- **JDK 21** (required by Android Gradle Plugin `9.1.1` / Gradle `9.3.1`)
- **Python 3.12+** for preparing desktop runtime bundles or running a desktop packer built without `embed-python`. The bundled desktop packers and Android packer provide their own Python.

### 1. Build the Android Game APK (`arm64-v8a`)

Set `ANDROID_HOME` and `ANDROID_NDK_HOME` for your environment, then compile `libbfe_android.so` with 16 KB page alignment and assemble the APK:

```sh
cd rust
RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384" \
  cargo ndk -t arm64-v8a -P 28 -o ../android/app/src/main/jniLibs build --profile android-release -p bfe-android

cd ../android
./gradlew assembleRelease
```

The release APK is written to `android/app/build/outputs/apk/release/app-release.apk` (signed with debug signing config by default — configure your own keystore in `android/app/build.gradle` before publishing).

### 2. Build the Portable Desktop Packer (`bfe-packer`)

```sh
cd rust
cargo build --release -p bfe-packer
```

Output binary: `rust/target/release/bfe-packer` (or `bfe-packer.exe` on Windows).

To bundle CPython in the x86-64 packer, build a runtime ZIP for the target OS and
pass its absolute path as `BFE_EMBED_PYTHON_ZIP` to Cargo. The helper uses the
same pinned CPython release and SHA-256 checksums as the desktop toolchain.

On Windows (PowerShell):

```powershell
python build/native/bundle-packer-python.py x86_64-pc-windows-msvc release/packer-python-win-x64.zip
$env:BFE_EMBED_PYTHON_ZIP = (Resolve-Path release/packer-python-win-x64.zip).Path
cargo build --manifest-path rust/Cargo.toml --release --locked -p bfe-packer --bin bfe-packer --features embed-python
```

On Linux:

```sh
python3 build/native/bundle-packer-python.py x86_64-unknown-linux-gnu release/packer-python-linux-x64.zip
BFE_EMBED_PYTHON_ZIP="$PWD/release/packer-python-linux-x64.zip" \
  cargo build --manifest-path rust/Cargo.toml --release --locked -p bfe-packer --bin bfe-packer --features embed-python
```

The resulting packer selects its bundled Python automatically. `--python`
still allows an explicit override.
Enhanced Sound has its own optional Python and FFmpeg dependencies.

### 3. Build the On-Device Android Packer APK (`android-packer`)

```sh
cd rust
RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384" \
  cargo ndk -t arm64-v8a -t x86_64 -P 28 -o ../android-packer/app/src/main/jniLibs build --release -p bfe-packer

cd ../android-packer
./gradlew assembleRelease
```

Output APK: `android-packer/app/build/outputs/apk/release/app-release.apk`.

---

## Updating from upstream

The Rust simulation and its schema generator track the original Battlefront Eternal repository. The Android host and packers are integrated in this branch, so updates bring in the simulation and the matching client, content and schema changes together.

```sh
git fetch --no-tags upstream main
git merge upstream/main
```

Run the simulation regression test and check the Android ARM64 build after resolving any conflicts. When `tools/content-version.json` changes, check existing packs against the new build and regenerate content with the matching packer where required.

## Android controllers

Connect an Android-compatible gamepad over Bluetooth or USB. In the menus, use the d-pad or left stick to navigate, the bottom face button to confirm, and the right face button to go back. In Instant Action, up and down select the map, left cycles the mode, right cycles the era, the left face button adds the map to the playlist, and the bottom face button launches it. On the deployment screen, use the bumpers to select a command post and the bottom face button to spawn.

Battles use the original controller layouts for infantry, vehicles and starfighters. Start opens the pause menu. Controller Options has stick settings and per-seat button layouts. Android hides the on-screen battle controls while it recognizes a connected controller and restores them on disconnect. Menus remain touch-enabled. Android controller vibration is currently unavailable.

## Upstream Docs & Multiplayer

Most gameplay behavior, dedicated server setup, and modding support match upstream Battlefront Eternal:

- Online multiplayer & dedicated servers: [MULTIPLAYER.md](MULTIPLAYER.md)
- Contributing & issue reporting: [CONTRIBUTING.md](CONTRIBUTING.md)
- Crate overview & engine architecture: [`docs/`](docs/)

---

## License & Acknowledgments

- **License:** GNU General Public License, version 3 only (`GPL-3.0-only`). See [LICENSE](LICENSE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
- **Upstream Project:** [Battlefront Eternal](https://github.com/centrevilletech/battlefront-eternal) by Josh Lambert and contributors (`battlefronteternal.com`).
- **Format References & Tooling:** PrismaticFlower's [swbf-unmunge](https://github.com/PrismaticFlower/swbf-unmunge), Slint (`GPL-3.0-only`), and FFmpeg / KTX-Software components noted in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

### Independent Project & Trademarks

Battlefront Eternal and this Android port are independent fan projects and are not affiliated with or endorsed by Lucasfilm, Disney, Electronic Arts, Aspyr, Valve, GOG, or Google. *Star Wars*, *Battlefront*, Steam, GOG, and Android are trademarks of their respective owners.

No original game files are included in this repository or distributed with any APK. Prepared `.bfepack` game data is generated solely from the user's own legal copy of *Star Wars: Battlefront* (2004) or *Star Wars: Battlefront II* (2005).

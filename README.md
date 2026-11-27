# Battlefront Eternal (Android Port)

This repository is an Android port fork of
[centrevilletech/battlefront-eternal](https://github.com/centrevilletech/battlefront-eternal),
branched from upstream commit `65299190be08bb03cdcb95f302bc0d7157ec17d6` on the
`android-port` branch.

Battlefront Eternal is a fan-made engine for *Star Wars: Battlefront* (2004),
with *Star Wars: Battlefront II* (2005) planned. It plays the original game's
maps, armies, sounds and music from your own Steam or GOG copy, through a new
renderer, a new audio engine, a rebuilt front end and new netcode.

This repository holds the desktop app, the Android shell and the engine: the
WebGL renderer (built on Three.js), the fixed-step simulation and bots, the
audio engine, the menus, touch controls, the multiplayer client and the tools
that prepare game data from your copy. No original game files are included or
distributed.

Original Battlefront Eternal code and documentation were written largely with
AI coding assistants, directed and play-tested by Josh Lambert. Upstream
website and downloads: <https://battlefronteternal.com>.

## Android port additions (`android-port`)

- **Engine-only Android shell (`android/`, `src/android/`).** A Kotlin and
  AndroidX WebView host (`org.battlefronteternal.android.dev`) serving the
  Vite-built JS/WebGL2/WASM/Worker engine alongside a private imported
  content root under a single trusted HTTPS origin (`https://appassets.androidplatform.net`).
- **Desktop `.bfepack` archive importer (`PackStore.kt`).** Imports content
  archives exported from the matching desktop build via the system picker,
  verifying ZIP64 headers, sizes, CRCs, SHA-256 checksums, and alias targets in
  atomic staged generations with corruption recovery.
- **Touch controls and mobile UI (`src/android/touch.js`, `src/menus/`, `src/spawn-screen/`).**
  Multi-touch movement/throttle pad, drag-to-look camera, floating and fixed fire
  buttons, context-aware layouts for infantry, ground vehicles, turrets and
  starfighters, plus touch-friendly menus, pause, and spawn screens.
- **Mobile CPU and GPU scalability (`src/settings.js`, `src/runtime/frame-pacing.js`, graphics modules).**
  Optional `30 Hz` simulation rate (`Game Options -> Simulation Rate`), `1/60`
  ground vehicle substepping in `30 Hz` mode, adaptive `Auto Frame Limit` at
  30 FPS, `Ultra Low` quality preset, lower draw-distance tiers, and toggles
  for foliage, particles, haze/snow, rain, water/steam, debris and dynamic lights.
- **Vehicle camera, handling and gameplay fixes (`src/vehicles.js`, `src/ai/classic/spawning.js`).**
  360-degree aim-orbit chase camera for ground vehicles and walkers, calmer
  player vehicle turn rates, `Vehicle Sensitivity` slider, 2x zoom in vehicles
  and turrets, and duplicate hero prevention when Instant Action heroes are enabled.

## What works today

Development desktop previews run on Windows 10 and 11 (64-bit) and on Linux
(x64 and ARM64). The Android debug APK targets offline Instant Action with an
imported `.bfepack` on Android 10+ (API 29+, `targetSdk 36`); see
[docs/android.md](docs/android.md) for emulator qualification notes and open
physical-device checks.

- **Battles.** Instant Action on all 16 original maps plus Jabba's Palace, in
  every era each one offers: 17 maps and 30 battles. Bots fight, capture
  command posts, drive and fly by the original game's rules.
- **Vehicles.** Speeders, tanks, starfighters, AT-ATs, AT-TEs and the other
  command vehicles, with their seats, weapons and damage effects.
  Destructible objectives, the locals and map interactives such as Ewok log
  traps and the snowspeeder's tow cable.
- **Graphics.** Classic and Enhanced looks: cascaded shadows, reflective
  water, weather, Enhanced destruction effects, upscaling, and presets from
  Ultra Low / Minimum up to High. Simulation runs at 60 Hz (or 30 Hz locally
  when selected), independent of the rendering frame rate.
- **Sound.** Original (2004) and Enhanced (2026) modes, with 3D audio on
  headphones and speaker layouts up to 7.1.4.
- **Multiplayer (desktop).** Server-authoritative battles at 60 Hz over an
  encrypted UDP transport, up to 32 versus 32 with bots filling empty slots.
- **Your copy stays yours.** Desktop tools find your Steam, GOG Galaxy or
  Heroic copy and prepare data locally; for Android, export a `.bfepack` on PC
  and import it into the app once.

## Build the Android APK

Prerequisites:

- **Node.js 24** with npm
- **JDK 21 or 25** (`JAVA_HOME` set, e.g. Android Studio's JBR)
- **Android SDK** (`ANDROID_HOME` set) with Platform `37.0` and Build-Tools `36.0.0`

From a clean checkout on the `android-port` branch:

```powershell
# Windows PowerShell
npm.cmd ci
npm.cmd test
npm.cmd run build:android
Push-Location android
.\gradlew.bat :app:assembleDebug :app:testDebugUnitTest
Pop-Location
node tools/check-android-apk.mjs
```

```bash
# Linux / macOS
npm ci
npm test
npm run build:android
(cd android && ./gradlew :app:assembleDebug :app:testDebugUnitTest)
node tools/check-android-apk.mjs
```

`npm run build:android` bundles the engine into `dist-android/` (`publicDir: false`)
so no retail game assets can enter the APK. Gradle packages those generated
assets together with `LICENSE`, `THIRD-PARTY-NOTICES.md`, and
`tools/content-version.json`.

The debug APK is written to:

- `android/app/build/outputs/apk/debug/app-debug.apk` (application ID `org.battlefronteternal.android.dev`)

Install to a connected phone or emulator:

```powershell
$adb = Join-Path $env:ANDROID_HOME 'platform-tools\adb.exe'
& $adb devices -l
& $adb -s REPLACE_WITH_ADB_SERIAL install -r .\android\app\build\outputs\apk\debug\app-debug.apk
```

### Preparing and importing game data for Android

1. On a PC with your own Steam or GOG copy of *Star Wars: Battlefront* (2004),
   run `npm run desktop` (with Python and FFmpeg available) to prepare the game
   data, then click **Export Content** in the main menu to save a `.bfepack`.
   (CLI alternative: see [docs/android.md](docs/android.md) for `tools/prepare.py`
   and `tools/content-archive.mjs export`.)
2. Copy the `.bfepack` to your Android device or emulator (`Downloads`), open the
   app, tap **Choose .bfepack**, and keep the app open until verification finishes.

## Build for desktop from source

You need Node.js 24 with npm, Python 3, and your own copy of the game.

```bash
npm ci
npm test          # unit tests; no game files needed
npm run desktop   # builds and starts the desktop app
```

`npm run desktop` bundles the dedicated server runtime from
[battlefront-eternal-server](https://github.com/centrevilletech/battlefront-eternal-server)
at the revision pinned in `build/host-runtime.json`, builds the engine and
starts the app. On first launch it finds your copy of the game and prepares
its data.

The [development guide](docs/development.md) covers the browser development
build, preparing data with the Python tools, controls and testing.

## Documentation

- [Android port architecture, build, import and qualification](docs/android.md)
- [Development and playtesting](docs/development.md)
- [Desktop app and packaging](docs/desktop.md)
- [Dedicated server updates and the server archive](docs/server-updates.md)
- [Game file formats](docs/formats.md)
- [Runtime architecture](docs/runtime-architecture.md)
- [Multiplayer design](MULTIPLAYER.md) and the [UDP transport](docs/native-udp-transport.md)
- [Rendering](docs/rendering.md) and [audio](docs/audio.md)
- [Classic AI](docs/ai.md) and [Enhanced AI](docs/ai-enhanced.md)
- [Vehicles](docs/vehicles.md) and [menus](docs/menus.md)

## Upstream related repositories

- [centrevilletech/battlefront-eternal](https://github.com/centrevilletech/battlefront-eternal):
  upstream engine repository.
- [battlefront-eternal-server](https://github.com/centrevilletech/battlefront-eternal-server):
  the dedicated server, `bfeserver`.
- [battlefront-eternal-master](https://github.com/centrevilletech/battlefront-eternal-master):
  the server directory and connection signaling.
- [battlefront-eternal-relay](https://github.com/centrevilletech/battlefront-eternal-relay):
  the relay for players who can't connect directly.

## Contributing

Bug reports and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md)
first: never commit original game files or code taken from the original
games. Report security problems privately as described in
[SECURITY.md](SECURITY.md).

## License

Battlefront Eternal is free software, licensed under the GNU General Public
License, version 3 only. See [LICENSE](LICENSE). Third-party components and
their licenses are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Acknowledgments

Thanks to Josh Lambert and the Battlefront Eternal project, and to
PrismaticFlower, whose [swbf-unmunge](https://github.com/PrismaticFlower/swbf-unmunge)
was a valuable reference while documenting the game's data formats.

## Independent project and trademarks

Battlefront Eternal is an independent fan project. It is not affiliated with
or endorsed by Lucasfilm, Disney, Electronic Arts, Aspyr, Valve, GOG or the
developers and publishers of the original games. Star Wars, Battlefront,
Steam and GOG are trademarks of their respective owners.

No original game files are included in this repository or distributed with
the app or APK. The app prepares or imports its game data from the player's own
Steam or GOG copy of *Star Wars: Battlefront* (2004), and that prepared data
stays on the player's machine.

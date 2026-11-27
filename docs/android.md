# Android debug port

The Android app uses the existing game page, Three.js renderer and transferable-buffer local world worker. It mounts the generated engine and one private content generation on the same HTTPS origin. The Android menu offers offline Instant Action and a content picker.

**Game Options → Simulation Rate** selects 60 Hz (default) or 30 Hz for the next local battle. In 30 Hz mode each world step covers two units on the existing 60 Hz command timeline, and vehicle collision retains its own substeps. **Video Options → Auto Frame Limit** allows Android to cap drawing at 30 FPS for the rest of a local battle when simulation falls behind. It applies immediately, respects a lower user frame limit, and keeps the saved frame limit for the next battle.

## Build on Windows

Install Node.js 24, the Android SDK platform 37.0 and Android SDK Build-Tools 36.0.0. Set JAVA_HOME to a supported JDK, such as Android Studio's JBR 25, and ANDROID_HOME to the SDK path. The Gradle wrapper pins Gradle 9.3.1 and checks the distribution SHA-256. The app pins AGP 9.1.1 and targets API 36. API 29 is the proposed minimum pending qualification.

From the repository directory containing package.json:

~~~powershell
npm.cmd ci
npm.cmd test
npm.cmd run build:android
Push-Location android
.\gradlew.bat :app:assembleDebug :app:testDebugUnitTest
Pop-Location
node tools/check-android-apk.mjs
~~~

The Android Vite build writes to **dist-android** with Vite's public directory disabled. Gradle stages those generated engine assets, the GPL license, the third-party notices, and the engine's content version record. Run the Android Vite build again whenever frontend sources change. Browser and desktop bundles have separate output directories. The debug APK is **android/app/build/outputs/apk/debug/app-debug.apk** and the application ID is **org.battlefronteternal.android.dev**.

~~~powershell
$adb = Join-Path $env:ANDROID_HOME 'platform-tools\adb.exe'
& $adb devices -l
$deviceSerial = 'REPLACE_WITH_ADB_SERIAL'
& $adb -s $deviceSerial shell getprop ro.build.version.release
& $adb -s $deviceSerial shell getprop ro.product.cpu.abilist
& $adb -s $deviceSerial shell dumpsys webviewupdate
& $adb -s $deviceSerial shell df -h /data
& $adb -s $deviceSerial install -r .\android\app\build\outputs\apk\debug\app-debug.apk
~~~

For Battlefront Test Phone, confirm the serial with **adb -s SERIAL emu avd name** before installation. A debug capability probe can be opened after force-stopping the app:

~~~powershell
$app = 'org.battlefronteternal.android.dev'
& $adb -s $deviceSerial shell am force-stop $app
& $adb -s $deviceSerial shell am start -n "$app/org.battlefronteternal.android.GameActivity" --ez bfeProbe true
& $adb -s $deviceSerial logcat -d -s BattlefrontEternal:I
~~~

The regular emulator executable passed functional checks on the Windows host. If Quick Boot stalls, close that AVD and use Device Manager's Cold Boot action. The successful command-line run used:

~~~powershell
& "$env:ANDROID_HOME\emulator\emulator.exe" -avd Battlefront_Test_Phone -qt-hide-window -no-snapshot-load -no-snapshot-save -gpu host
~~~

## Import and play

1. On a PC, run **npm.cmd run desktop** from the matching source with Python and FFmpeg available. Let the desktop app prepare the owned 2004 installation, then choose **Export Content** in its main menu and save a .bfepack. The developer CLI uses the same exporter. For an already prepared folder, run **node tools/content-archive.mjs export PREPARED_FOLDER DESTINATION.bfepack**.
2. Copy the export to private storage on the phone or emulator, then use **Choose .bfepack** in the Android app and select it through the system picker. Keep the app open until verification completes. The app copies the provider stream to a private ZIP first. Plan space for the source archive on the device, the private temporary archive, the new extracted generation, any active prior generation, and a 64 MiB margin. Alias copies are included in the estimate. The import screen reports the space check at each stage.
3. Choose **Continue to menu**, then **Singleplayer → Instant Action**. Tap Bespin Cloud City, tap **Add**, pick an era, and tap **Launch**. Select a class and friendly post and tap **Spawn**. Tap and drag the movement pad for digital movement, drag the right side to look, and hold the fire buttons. The movement pad becomes throttle and roll in the pilot seat. The buttons change for vehicle and turret seats. Use **Pause** or Android Back to open the pause menu.
4. Use **Import Content** from the main menu to replace a pack. The current pack remains available if replacement fails. A verified replacement becomes visible when you continue to the menu, which starts a new WebView session.

In battle, the movement pad and weapon and camera controls sit on the left. Fire has a larger target at the right edge, beside aim and the main combat actions. The radar sits above the movement pad, the latest notifications appear between the two control groups, and the pause icon sits to the right of the ticket counter.

For command-line preparation on Windows, set PYTHONUTF8 to avoid console encoding errors with the stock catalog. The exporter uses the same code as the desktop menu.

~~~powershell
$env:BFE_GAME_DIR = 'C:\Program Files (x86)\Steam\steamapps\common\Star Wars Battlefront (Classic 2004)'
$env:BFE_CONTENT_DIR = Join-Path $PWD '.tmp\prepared'
$env:PYTHONUTF8 = '1'
python tools/prepare.py --no-enhanced-sound
node tools/content-archive.mjs export $env:BFE_CONTENT_DIR .tmp\stock.bfepack
~~~

## Mount, import, and lifecycle

The Activity uses AndroidX WebKit's exact-origin main-frame message listener for status, picker, cancel and continue operations. The WebView serves generated assets through WebViewAssetLoader and resolves maps, sides, common and audio separately in a private content root. The content handler validates decoded paths and returns bounded file streams for byte ranges. WebView performs its own seek before delivering an intercepted response. The stream acknowledges that seek without reading the prefix a second time. Preparation and provenance records stay outside the served namespaces. The debug probe includes a synthetic WAV and worker round trip. Debug WebView inspection is enabled for this APK.

The ZIP64 reader verifies central-directory membership, file type, size, CRC and SHA-256, then reconstructs validated aliases. It stages all output under the app's no-backup directory. An atomic generation rename and atomic active marker replacement keep incomplete imports out of the game. A running WebView pins its mounted generation. Startup recovery removes abandoned staging and unreferenced importer-owned generations.

Backgrounding and focus interruptions clear touch state and use the existing local pause path. The player explicitly resumes a paused battle. The next Activity instance opens the menu or setup and keeps imported packs and local settings. Android first run chooses Minimum graphics, a 30 FPS rendering cap, original stereo, and Classic AI at the existing full battle size. The player can change the presentation settings.

## Physical arm64 qualification

Run the probe and import a privately prepared pack on at least one Adreno and one Mali device. Record GPU, WebView, OS version, ABI, display resolution, render scale, settings, free storage, and thermal state. Test Bespin infantry and a turret, Theed ground vehicles, and a Hoth or other flight-capable mission. Test both landscape directions, simultaneous move/aim/fire, entering and exiting seats while another pointer is held, results and a second match, import cancellation and corrupted replacement, airplane mode, and a restart after process death.

Use a cold run and repeat warm run for each map. Record timestamps at app start, usable menu and spawn. Enable the existing **profileRuntime=1** query option in a debug session to separate simulation and presentation measurements. Capture **adb shell dumpsys meminfo org.battlefronteternal.android.dev**, WebView logs, and an Android trace during a 20–30 minute run. Record renderer and tick p50/p95/p99, time below 30 FPS, and simulation debt or dropped ticks alongside peak memory. Record measurements separately for each physical configuration and the emulator.

For a debug APK connected over ADB, use Chrome's device inspector to open the game WebView. From the main page console, run the following and enter Instant Action as usual:

~~~js
location.replace("/?screen=main&profileRuntime=1")
~~~

While the battle runs, use **__bf.runtimeProfile.report()** for CPU phase and callback interval quantiles, **__bf.graphics.profiler.report()** for available GPU timings, and **await __bf.client.host.call("inspect")** for the authoritative tick. Take two tick readings 30 seconds apart while the app remains active. An Android system trace can measure actual display intervals and scheduler stalls independently of the WebView render submission.

## Qualification record

The source input was the supplied Battlefront Eternal 0.1.0 snapshot without Git metadata. The original package-lock.json SHA-256 is **5e87d57be696ffa3aeeb6e65dd638be775b8caada43064bb23dd82e6152ce91e**. Builds and regression tests used Node 24.22.2, npm 10.9.8, JBR 25.0.3, Gradle 9.3.1, AGP 9.1.1, SDK 37.0 and Build-Tools 36.0.0. The host used a temporary Google Maven mirror because the official endpoint timed out. The project retains the standard repositories.

- **Host baseline.** Locked install and browser and desktop builds passed. The original Node run had 2,059 passes, 14 failures and 215 skips. The final run had 2,061 passes, 13 failures and 215 skips. The remaining failure names also occurred in the baseline. A separate IPv4 loopback UDP echo passed.
- **APK.** A clean wrapper build and five Android JVM tests passed. The package audit found 227 entries and verified that the engine, module worker, Basis WASM and notices were included. The signed debug APK contains no native libraries or retail content. The APK with the revised touch layout has SHA-256 **52456e61b953d1e5ac95efafb14a5d56d666c450e81955e37d26fa810b9c8f73**.
- **Device.** Battlefront Test Phone, ADB serial **emulator-5554**, Android 17, x86_64 with arm64-v8a translation, Google WebView 149.0.7827.5, and a 2400 × 1080 landscape display. WebGL 2 reported Android Emulator OpenGL ES Translator backed by a GeForce RTX 5070 Laptop GPU. No physical device was attached.
- **Local origin.** The probe passed secure context, SHA-256, module worker and buffer transfer, Basis WASM, AudioWorklet, and a WAV seek to 0.75 s. Open-ended, closed and suffix ranges returned 206 with matching byte counts. Invalid and unsatisfiable ranges returned 416. A real 23,874,804-byte imported audio bank returned a zero-byte HEAD body and two 16-byte tail reads matching the PC source. A separate 64 × 64 Khronos Basis KTX2 fixture decoded and uploaded without a WebGL error.
- **Content.** The Steam installation was read in place. Private preparation and export stayed under the workspace's ignored .tmp directory. The playable test folder was .tmp/prepared-core and the desktop-format archive was .tmp/stock-core.bfepack. The 4,659-file export used 1,718,101,307 bytes for the archive and 2,321,031,392 bytes for the payload. It included all playable assets and selected menu movies. The AVD verified it in about 68 seconds via Downloads. The Bespin map and common asset hashes matched desktop. Bespin Cloud City and Theed both spawned through browser Instant Action in Clone Wars as Republic versus CIS.
- **Bespin.** On the AVD, a warm menu was usable in about 0.4 s from local navigation. The worker was ready about 4.0 s after Launch and the player spawned about 16.5 s after navigation. The worker content hash matched desktop. Simultaneous touch move, look and fire advanced position and aim. Release and cancellation cleared holds. Pause held the world at tick 116 until resume.
- **Bespin emulator sample.** At Minimum, render scale 0.5, 30 FPS cap and 50 Classic AI bots, a 30.05 s sample recorded 900 draw submissions and 1,802 advancing authoritative ticks. Draw intervals were 33.3/33.4/33.5 ms at p50/p95/p99, with 0.9% of sampled time in intervals above 33.8 ms. A separate worker sample measured step and publication cost at 2.5/4.4/6.7 ms at p50/p95/p99. The debugger's heap query preceded a baseline of 19 dropped ticks and eight ticks of debt. No further ticks dropped in the following 30.01 s sample, and debt cleared. The render profiler also recorded a 1.06 s CPU outlier in its retained window. One main-process memory sample was 179,017 KiB PSS and 351,308 KiB RSS. These are emulator draw submissions and a point-in-time memory reading. Physical display timing and sustained arm64 performance remain open.
- **Recovery.** The active generation survived a corrupt replacement, a force-stop during a later import, and an emulator cold boot. Startup removed the abandoned import stage. Android Back and backgrounding suspended the worker. Returning to the Activity required explicit resume and left no held touch input. Bespin reached a live touch spawn and continued advancing ticks with airplane mode enabled.
- **Settings.** The graphics preset survived an APK update. An explicit settings change survived a process restart after a three-second delay. A force-stop immediately after the change discarded the latest value before WebView flushed it.
- **Theed.** On the regular emulator executable, Theed reached a live touch spawn, matched the desktop worker content hash, and returned to the menu through Pause → Quit. At Minimum and scale 0.5 with 44 Classic AI bots, 30.04 s contained 901 draw submissions and 1,802 advancing ticks. Draw interval p50/p95/p99 was 33.3/33.4/33.4 ms. A separate 30.00 s sample of 1,800 authoritative step calls, including publication, measured 3.3/5.1/8.3 ms at p50/p95/p99. One main-process sample was 177,831 KiB PSS and 348,376 KiB RSS.
- **Touch contexts.** Infantry touch crouched, jumped and reloaded during the rematch. Debugger-assisted starts put the player in a two-seat Republic fighter tank on Theed, a landed CIS droid fighter on Bespin Platforms, and a staged built gun turret on Bespin Cloud City. Touch moved the tank, switched seats while a different pointer held fire, cleared that hold, and exited. On Bespin Platforms touch took off, applied throttle and roll together, released them, and exited. The gun turret accepted fire hold, release and exit. Pause → Quit returned the app to the main menu.
- **Results smoke test.** A debugger-staged final ticket triggered the normal end-of-match scoreboard. Tapping Done opened a fresh worker session with the expected map and content hash.
- **Full match.** A separate Bespin Cloud City Clone Wars round ran from the ordinary 200 reinforcements per side with touch input and unchanged gameplay rules. Republic won 30–0. The scoreboard was observed at authoritative tick 33,194, roughly nine minutes and thirteen seconds of simulation. Tapping Done loaded a fresh worker on the same mission with the expected content hash.
- **Host emulator limitation.** Theed's worker reached readiness in airplane mode with the desktop content hash. The Windows host process qemu-system-x86_64-headless.exe then exited with 0xc0000005 before spawn, both in host GPU mode and with SwiftShader at scale 0.25. The regular emulator executable completed the same map's launch and spawn.

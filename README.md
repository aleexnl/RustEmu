# RustEmu

[![Build and test](https://github.com/aleexnl/RustEmu/actions/workflows/ci.yml/badge.svg)](https://github.com/aleexnl/RustEmu/actions/workflows/ci.yml)

An MIT-licensed Rust desktop app and CLI for running multiple Android virtual devices. Each device opens in its own SDK emulator window and keeps its own writable data. RustEmu delegates CPU virtualization, graphics and Android execution to the separately installed Android Emulator.

## Run

1. Install Android Emulator, Android SDK Platform-Tools and a matching Android system image in Android Studio's SDK Manager. Use x86_64 on Intel/AMD or arm64-v8a on Apple Silicon. Enable hardware virtualization. See [Android Emulator acceleration](https://developer.android.com/studio/run/emulator-acceleration).
2. Set ANDROID_HOME to the SDK directory if installed outside the default location. RustEmu checks ANDROID_HOME, then ANDROID_SDK_ROOT, then %LOCALAPPDATA%/Android/Sdk on Windows, ~/Library/Android/sdk on macOS or ~/Android/Sdk on Linux.
3. Launch rustemu.exe on Windows or run ./rustemu on macOS or Linux. To build from source, install stable Rust and the host linker, then run `cargo run --release --locked`. Use `cargo build --release --locked --no-default-features` for CLI only.
4. Enter a base name, choose an image and display size, set **Instances** to 2 and click **Create instances**. Start both. Allow time for Android to finish booting before installing apps. Drop an APK on the manager or paste a path and click **Install** beside the intended device. This uses adb install -r, which can replace an existing app.
5. Stop devices individually or as a group. Closing the manager leaves emulator processes running.

### Linux prerequisites

Your account needs read and write access to /dev/kvm for accelerated Android guests. Run `"$ANDROID_HOME/emulator/emulator" -accel-check` to check availability. On Ubuntu 24.04, the windowed SDK emulator requires libpulse0, and X11 may require libxkbcommon-x11-0 and libxcb-cursor0. If graphics initialization fails on a virtual desktop, try `LIBGL_ALWAYS_SOFTWARE=1 ./rustemu`.

## CLI

Use the exact image identifier printed by `images`. Optional arguments after IMAGE are CPU cores, RAM in MiB, display size and device count. Supported sizes are 720x1280 (default), 1280x720, 1080x1920 and 1920x1080. A count of 2–32 creates fresh devices with numbered suffixes such as player-01 and player-02. Existing names are checked before creation. If a disk error interrupts creation, check the list before retrying.

```sh
rustemu images
rustemu create player android-36/google_apis/x86_64 2 2048 1280x720 2
rustemu create alpha android-36/google_apis/x86_64 2 2048
rustemu create beta android-36/google_apis/x86_64 2 2048
rustemu start alpha
rustemu headless beta
rustemu list
rustemu install alpha ./app.apk
rustemu stop alpha
rustemu stop beta
```

## Control several devices

Check up to 32 rows. Choose **Start** when all are stopped. Once Android has finished booting, choose **Install** to install the same APK on all selected devices, **Stop** to shut them down, or **Control** for a shared touch panel.

Control shows a periodically refreshed screenshot of the first selected device in name order. Screenshots stay in memory on the host. A click sends a tap, and a drag sends a swipe when released. Use matching screen sizes, orientation and app layouts because every device receives the same pixel coordinates. Commands run in parallel and can arrive at slightly different times. Use the actual emulator window for high frame rates.

Select a number from 1 to 9, then click the preview to assign it a tap position. Press that number while the control panel has focus to tap all selected screens. **Clear**, closing the panel or a preview resolution change resets the assignments.

```sh
rustemu group alpha,beta start
# Wait for both Android launchers before sending input.
rustemu group alpha,beta install ./app.apk
rustemu group alpha,beta settings
rustemu group alpha,beta swipe 360 900 360 300 500
rustemu group alpha,beta tap 360 500
rustemu group alpha,beta home
rustemu group alpha,beta stop
```

The CLI also supports headless, back and recent. Swipe duration is in milliseconds. Use a comma-separated list without spaces. The manager checks all device names and their online states before starting. If an operation fails after dispatch, successful actions on other devices remain in effect.

## Clone a device

Stop the source, wait for Android to shut down fully, then select **Clone** on its row. Enter an unused name and choose **Clone instance**. From the CLI use `rustemu clone alpha alpha-copy`. The two devices can then run at the same time.

Cloning copies the local disks and configuration, including installed apps, files, Android identifiers and potentially signed-in accounts. Keep copies private and allow enough disk space. Use batch creation for fresh identities. Custom disk layouts, external backing files and live clones are unsupported. RustEmu skips snapshots and transient locks.

## Data and privacy

RustEmu contains no analytics, accounts, advertising or paid features. It starts the SDK emulator with -no-metrics and -crash-report-mode disabled. The SDK, Android images, Google services and installed apps have separate licenses and network behavior. Prefer a compatible AOSP image without Google services where available. Devices share the host ADB server. Separate storage does not provide a security boundary against host users.

Devices and append-only launch logs live under ~/.rustemu. Set RUSTEMU_HOME to relocate them before creating devices. The manager matches running devices to this directory using the emulator console AVD path. Use a recent SDK emulator supporting the avd path command. Reserve the rustemu_ prefix for this manager. If a launch stays offline, inspect NAME.log and run the SDK emulator with -accel-check. Online status means the emulator console is reachable. Android may still be booting.

## Development

Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test --locked`. CI builds Windows, macOS and Linux binaries without bundling the SDK. Test real Android boots separately. On Windows, two API 36 Google APIs devices booted concurrently with WHPX. A file under /data/local/tmp on one was absent on the other, and stopping one left the other responsive. On Ubuntu 24.04 under WSL2, the Linux CLI passed the same Android boot, isolation and clone test with KVM. The Linux desktop submitted frames on Wayland and the packaged CLI booted an Android guest in a visible X11 emulator window. Android boots on macOS still need verification.

### macOS packaging

Run `bash packaging/macos.sh` on macOS with Xcode command line tools, rustup and Python 3. This builds a universal app for Intel and Apple Silicon in target/dist. The development bundle is ad hoc signed and has no Apple notarization. Finder launches use the default SDK path unless ANDROID_HOME is set in the launch environment.

### Test real Android boots and cloning

Set RUSTEMU_TEST_IMAGE to a compatible identifier from rustemu images, then run:

```sh
cargo test --locked boot_pair -- --ignored --nocapture
```

This opt-in test starts two new headless instances in a temporary directory, waits up to four minutes for Android by default (override with RUSTEMU_TEST_TIMEOUT_SECS on slower hosts), checks the physical resolution and storage isolation, and checks that one device remains usable after stopping the other. It then boots a stopped device and its clone together, verifies a marker file survived and checks that new writes stay isolated. It removes its temporary data on success. A failure may leave test files for inspection.

Early preview. Persistent key profiles, snapshots and a bundled runtime are future work.

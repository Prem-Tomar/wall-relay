# WallRelay

Arrange your monitors, choose a wallpaper or slideshow for each screen, and save the whole setup as a profile. Keep a fixed photo on your laptop while a portrait monitor cycles through a folder of photos. When you reconnect your dock, WallRelay can offer to restore that layout.

[Build on Windows](#windows) · [Build on macOS](#macos) · [Set up your displays](#set-up-your-displays) · [Troubleshooting](#troubleshooting) · [Roadmap](https://github.com/Prem-Tomar/wall-relay/issues/29)

![Wallpapers tab with a laptop, a landscape monitor running a slideshow and a portrait monitor](docs/wallrelay.png)

## Platform support

WallRelay uses Rust, Slint and native desktop APIs. The desktop app runs independently of Python and the optional Go client.

| Build target | Verification status |
| --- | --- |
| Windows 10 and 11 x64 | Windows 11 x64 build, installation and simulated desktop tests passed. Windows 10 and live display changes still need testing. |
| Windows 11 ARM64 | Cross-compiled and packaged. Native hardware testing is pending. |
| macOS 12 or later, Intel and Apple silicon | Build scripts are available for both architectures. Native builds and hardware checks are pending for this revision. |

The [verification report](docs/verification.md) separates simulated tests from physical display checks. The screenshots here use simulated monitors and generated photos.

## Build and launch

Build WallRelay from source with Git and Rust 1.96 or newer. The scripts put executables, app bundles and installers in `dist/`. Both `dist/` and Cargo’s `target/` directory stay out of version control.

Clone the repository and run the commands for your platform from the project root.

```console
git clone https://github.com/Prem-Tomar/wall-relay.git
cd wall-relay
```

### Windows

Install the Rust MSVC toolchain, Visual Studio Build Tools with **Desktop development with C++**, and the Windows SDK. Run the x64 build in PowerShell.

```powershell
.\scripts\build-windows.ps1
.\dist\WallRelay.exe
```

<details>
<summary>Build a Windows installer or target Windows 11 ARM64</summary>

Install Inno Setup 7 and run `.\scripts\build-installer.ps1` to create `dist\WallRelay-Setup.exe`. Use `-Compiler` to supply the path to `ISCC.exe` if needed. Run the installer to install WallRelay for the current user with optional shortcuts and startup at sign-in. Uninstalling from Windows Settings leaves your photos and profiles in place.

For Windows 11 ARM64, add the Visual Studio ARM64 C++ tools and SDK libraries. With the ARM64 linker available, run the following in PowerShell.

```powershell
rustup target add aarch64-pc-windows-msvc
.\scripts\build-installer.ps1 -Arm64
```

To build only the ARM64 executable, run `.\scripts\build-windows.ps1 -Arm64`.

The ARM64 installer build checks the executable architecture and writes `dist\arm64\WallRelay.exe` and `dist\WallRelay-Setup-arm64.exe`. Windows executables and installers are unsigned.

</details>

### macOS

Install the Xcode command line tools, then build for the current Mac.

```sh
./scripts/build-macos.sh
open dist/WallRelay.app
```

The script checks the architecture with `lipo` and signs the bundle locally. The app is not notarized.

<details>
<summary>Build for Intel on Apple silicon</summary>

```sh
rustup target add x86_64-apple-darwin
WALLRELAY_MAC_ARCH=x86_64 ./scripts/build-macos.sh
```

Both builds write to `dist/WallRelay.app`. Copy the first bundle elsewhere if you need both.

</details>

## Set up your displays

### Give each screen its own wallpaper

1. Click **Identify** to show a number on each monitor for four seconds. Press **Esc** to dismiss the numbers early.
2. In **Wallpapers**, select a screen on the map. Choose **Single** → **Choose image…** for a fixed photo, or **Slideshow** → **Add folder** for a rotating collection.
3. Set the interval and **Shuffle** for that screen. Click a thumbnail to show it immediately. The arrows and pause button control only the selected screen.
4. Select another screen and repeat. You can use the same folder on a portrait and a landscape monitor. Each screen shows only matching images.

WallRelay scans subfolders, skips hidden entries and accounts for EXIF rotation. Square images match square screens. Removing a folder from WallRelay leaves the files on disk.

WallRelay keeps visible previews at up to 800 pixels on the longest side and sends the original file to the desktop. **Fill** crops the edges to preserve proportions. On Windows, applying a wallpaper sets the system-wide fit to **Fill** for every monitor. Each extended screen can still show a different photo.

### Preview a layout

| Displays | Profiles |
| --- | --- |
| [![Portrait monitor selected with resolution, refresh rate and rotation controls](docs/displays.png)](docs/displays.png) | [![Work profile preview with three screens and reconnect preferences](docs/profiles.png)](docs/profiles.png) |

1. In **Displays**, select a monitor. Choose a supported resolution and refresh rate, or select **Make main display**.
2. Open **Arrange displays…**. Drag a screen to a free edge or choose its neighbor, side and alignment. The blue outline shows where it will land. Use the arrows for fine adjustments.
3. Choose **Done** to return to your draft or **Cancel** to discard the arrangement.
4. Click **Preview changes** and check that you can see each screen and move the pointer between them.

> Select **Keep changes** within **15 seconds** to save the layout. Choose **Revert** or let the countdown expire to return to the previous layout.

On Windows, you can preview rotation and mirroring where supported. Mirrored screens share the source wallpaper. Extend the desktop again to resume independent playback. Use Windows Display Settings for scaling and macOS System Settings for rotation and mirroring.

### Save a setup for later

In **Profiles**, enter a name such as **Work** and choose **Save current desktop**. To switch back, select **Work**, review the preview and choose **Apply profile**. Wallpaper preferences take effect after you confirm the layout.

Enable **Restore on matching display reconnect** to get a confirmation prompt when those screens return. This is off by default. If you move to a different computer, create a profile there using its display IDs and local photo folders.

## Background playback and shortcuts

By default, closing the window leaves slideshows running. Use the Windows system tray or macOS menu bar to reopen WallRelay, control all slideshows or choose **Quit**. Quitting also releases keyboard shortcuts.

- In **Settings** → **Keyboard shortcuts…**, assign a key combination to identify displays, control one or all slideshows, or preview a profile.
- On Windows, Settings also controls taskbar visibility and minimize behavior. Hiding the taskbar button sends the window to the tray when minimized.
- Startup at sign-in is optional. Put the app in its permanent location before enabling it. If you move the app, disable startup first and enable it again from the new location.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| **Preview changes** is dimmed | Selecting a monitor alone leaves the layout unchanged. Make an edit, snap any disconnected screens to a free edge and choose **Done** in Arrange. |
| A folder looks empty | Check the screen orientation and file access. JPEG, PNG, HEIC, HEIF, TIFF, BMP and WebP support depends on the operating system and installed codecs. |
| A slideshow stops after closing the window | Enable **Close to system tray** on Windows or **Keep running in menu bar** on macOS. |
| The window renders incorrectly | Enable **Use software rendering after restart** in Settings. If the window cannot open, quit WallRelay and run the executable with `--software` as shown below. |
| Brightness or HDR controls are unavailable | Windows shows HDR status where available. Both features are read-only. **Read external brightness** queries a single independent external monitor on demand. Some monitors, docks and cables prevent a reading. |

<details>
<summary>Software rendering and local settings</summary>

WallRelay tries GPU rendering first and falls back to software. To force software rendering for one launch from the project directory, use the command for your build.

| Build | Command |
| --- | --- |
| Windows x64 | `.\dist\WallRelay.exe --software` |
| Windows ARM64 | `.\dist\arm64\WallRelay.exe --software` |
| macOS | `dist/WallRelay.app/Contents/MacOS/WallRelay --software` |

Settings and profiles are stored under the current user account.

| Platform | Settings file | Startup entry |
| --- | --- | --- |
| Windows | `%LOCALAPPDATA%\WallRelay\settings.json` | `WallRelay` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` |
| macOS | `$HOME/Library/Application Support/WallRelay/settings.json` | `$HOME/Library/LaunchAgents/io.github.prem-tomar.wallrelay.plist` |

</details>

## Testing

Run `cargo test --locked` for Rust tests. For the full regression suite, run `python scripts/regression.py` with Python 3 in a graphical session. Use `python3` if that is the Python 3 command on your system. Add `--unit-only` to skip the graphical checks.

The desktop tests generate twelve 8K JPEGs and exercise software and GPU rendering with simulated screens. They leave live wallpapers, display modes and login settings unchanged. The runner writes logs, `summary.txt` and `report.json` to `target/regression/`. Screenshots go to `target/ui-test/`.

To run only the desktop checks, use `.\scripts\test-windows.ps1` on Windows or `./scripts/test-desktop.sh` on macOS. See the [hardware checklist](docs/verification.md#native-hardware-checklist) for tests that require physical displays.

## Contributing

Choose a task from the [implementation roadmap](https://github.com/Prem-Tomar/wall-relay/issues/29) and follow the [contribution guide](CONTRIBUTING.md). If you are working on the optional Go CLI, start with the [local command protocol](docs/desktop-commands.md) and [the read-only commands exercise](https://github.com/Prem-Tomar/wall-relay/issues/25).

## License

[GNU General Public License, version 3 only](LICENSE).

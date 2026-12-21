# WallRelay

WallRelay manages display layouts, wallpapers and independent slideshows. It uses Rust, Slint and native desktop APIs. Build targets include Windows 10 and 11 x64, Windows 11 ARM64 and macOS 12 or later on Intel and Apple silicon. See the [verification matrix](docs/verification.md) for tested configurations.

![WallRelay showing three displays, two landscape and one portrait, with a six-image wallpaper grid](docs/wallrelay.png)

## Build and launch

### Windows

Run `WallRelay-Setup.exe` to install for the current user. The installer offers Start menu and desktop shortcuts and optional startup at sign-in. The gear menu controls sign-in visibility, taskbar visibility, minimize and close behavior, and software rendering. If you hide the taskbar button, minimizing always sends WallRelay to the system tray. To pin the app, right-click WallRelay in Start and choose **Pin to taskbar**.

Install Rust 1.96 or newer with the MSVC toolchain and Visual Studio Build Tools with **Desktop development with C++** and the Windows SDK. Run these commands in PowerShell from the project directory.

```powershell
.\scripts\build-windows.ps1
.\dist\WallRelay.exe
```

To produce `dist\WallRelay-Setup.exe`, install Inno Setup 7 and run `.\scripts\build-installer.ps1`. Use `-Compiler` to specify a custom path to ISCC.exe. Uninstall from Windows Settings. Your wallpaper files and profiles are retained.

For Windows 11 ARM64, install the Visual Studio ARM64 C++ build tools and Windows SDK libraries. Run `rustup target add aarch64-pc-windows-msvc` and then `.\scripts\build-installer.ps1 -Arm64` with the ARM64 linker and libraries available. The script checks the executable architecture and writes `dist\arm64\WallRelay.exe` and `dist\WallRelay-Setup-arm64.exe`.

The installers and executables are unsigned. Keep a portable executable in a permanent location before enabling **Open at login**. Left-click the system tray icon to open the window or right-click it for playback controls and **Quit**. Launching the executable again reopens the running instance.

### macOS

Install the Xcode command line tools and Rust 1.96 or newer. To cross-compile the Intel build on an Apple silicon Mac, first run `rustup target add x86_64-apple-darwin`.

```sh
./scripts/build-macos.sh
open dist/WallRelay.app
```

The script builds for the current architecture by default. Use `WALLRELAY_MAC_ARCH=x86_64 ./scripts/build-macos.sh` for the Intel build on Apple silicon. Each build verifies the architecture with `lipo` and replaces the local app bundle. The bundle has an ad hoc signature and is not notarized. Put it in its permanent location before enabling **Open at login**.

## Set up your displays

1. Select a screen in the map. The arrangement follows your system's display settings.
2. Choose **Single** and **Choose image…** for a fixed photo. For a slideshow, choose **Slideshow** and **Add folder**. You can select multiple folders. WallRelay applies the first matching photo when you set up a new slideshow.
3. Set the interval and shuffle preference. Select a thumbnail to display it immediately. The arrows and pause button affect the selected screen.
4. Open the gear menu for login and background preferences. By default, closing the window leaves slideshows running. Use the Windows system tray or macOS menu bar icon to reopen WallRelay, pause or advance all slideshows, or quit.

WallRelay reads subfolders and skips hidden entries. Removing a folder from a profile leaves the files on disk. Profiles are keyed by display ID so they survive disconnection.

### Display layouts and profiles

WallRelay stays in a resizable window, including when arranging screens. Maximize and full screen are disabled. Minimize and tray preferences still apply.

1. Choose **Identify** to show screen numbers for four seconds. Press Escape to dismiss them sooner. In **Displays**, select a screen by number or click it on the map.
2. Choose **Arrange displays…** to open the large map. Drag a numbered image to a free edge. The blue outline shows where it will land. For precise positioning, choose the display to move, its neighbor and the alignment, then select **Left**, **Right**, **Above** or **Below**. Unavailable positions are dimmed. Nudge with the arrows, undo a move or line up every screen in a row. **Cancel** discards this arrangement. **Done** returns to Displays with your draft.
3. Pick a resolution, refresh rate and main display. On Windows, **Rotation** shows the angle, orientation and resulting resolution. The map updates as you choose an angle. If the new shape leaves a gap or overlap, use **Arrange displays…** to reconnect it. A mirrored screen follows its source wallpaper. Extend it again to restore independent playback.
4. Choose **Preview changes**, check the physical screens and select **Keep changes** within 15 seconds. Choose **Revert** or let the timer expire to undo the changes.
5. Open **Profiles**, enter a name and choose **Save current desktop**. To switch, select a saved entry and choose **Apply profile**. Wallpaper preferences take effect after confirmation. Enable **Restore on matching display reconnect** to prompt for that profile when the same screens reconnect.
6. Open Settings to assign keyboard shortcuts for identification, playback or profile previews. Use **Quit** from the tray or menu bar to end background playback and release shortcuts.

**Why is Preview changes dimmed?** Selecting a monitor or choosing its current rotation leaves the layout unchanged. Choose a different setting or move a display, then select **Done** in Arrange. If the map shows a gap or overlap, use **Arrange displays…** to snap the screens together. When the blue **Preview changes** button is available, it applies the new layout temporarily. Only **Keep changes** saves it.

Windows scaling is shown for reference. Change it in Windows Display Settings. For macOS rotation and mirroring, use System Settings. Windows shows read-only HDR status where available. **Read external brightness** queries an independent external monitor on demand. A monitor, dock or cable may prevent a reading.

### Image handling

- Supported extensions include JPEG, PNG, HEIC, HEIF, TIFF, BMP and WebP. Decoding and wallpaper support depend on the operating system and installed codecs.
- Image orientation includes EXIF rotation. A portrait screen accepts only portrait images, a landscape screen only landscape images, and a square screen only square images.
- **Fill** preserves proportions and crops excess edges. For example, a 16∶9 wallpaper on a 16∶10 display loses some width on both sides.
- Windows uses a shared wallpaper fit setting. Applying a wallpaper in WallRelay sets **Fill** for all displays. Each display can still show a different photo.
- The interface uses GPU acceleration when available and falls back to software. After quitting WallRelay, run `.\dist\WallRelay.exe --software` on Windows or `dist/WallRelay.app/Contents/MacOS/WallRelay --software` on macOS to force software rendering.
- Windows Imaging Component and macOS ImageIO produce previews up to 800 pixels on their longest side. WallRelay retains only visible thumbnails and monitor previews and passes the original file to the desktop.

### Local data

**Open at login** is off by default. Disable it before moving or removing the app. Enabling it again records the new executable path.

| Platform | Settings | Startup entry |
| --- | --- | --- |
| Windows | `%LOCALAPPDATA%\WallRelay\settings.json` | `WallRelay` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` |
| macOS | `~/Library/Application Support/WallRelay/settings.json` | `~/Library/LaunchAgents/io.github.prem-tomar.wallrelay.plist` |

## Testing

Run `python scripts/regression.py` with Python 3 to collect test logs, `summary.txt` and `report.json` in `target/regression`. Use `--unit-only` to skip graphical tests. You can also run `cargo test --locked` and the desktop test directly with `.\scripts\test-windows.ps1` on Windows or `./scripts/test-desktop.sh` on macOS. The desktop app runs independently of Python and the optional CLI. The [local command protocol](docs/desktop-commands.md) describes the Rust interface for client developers.

The desktop test requires a graphical session. It generates twelve 8K JPEGs in `target/Horizons`, opens isolated test windows for both renderers, and writes snapshots to `target/ui-test`. The test simulates two landscape displays and one portrait display without applying real wallpapers or modifying login settings. Check wallpaper changes, display reconnection and launch at login separately on hardware.

## Contributing

Pull requests are welcome. Fork WallRelay, make your changes on a branch, and [open a pull request](https://github.com/Prem-Tomar/wall-relay/compare) against `main`. See the [contribution guide](CONTRIBUTING.md) for testing and review tips.

## License

[GNU General Public License, version 3 only](LICENSE).

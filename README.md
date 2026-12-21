# WallRelay

WallRelay lets you pick a wallpaper or run an independent slideshow on each display. It runs on **Windows 10 and 11** and **Intel Macs running macOS 12 or later**. It uses Rust, Slint and native desktop APIs.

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

The script produces an unsigned executable. Keep it in a permanent location before enabling **Open at login**. Left-click the system tray icon to open the window or right-click it for playback controls and **Quit**. Launching the executable again reopens the running instance.

### macOS

Install the Xcode command line tools and Rust 1.96 or newer. To cross-compile the Intel build on an Apple silicon Mac, first run `rustup target add x86_64-apple-darwin`.

```sh
./scripts/build-macos.sh
open dist/WallRelay.app
```

The script builds an x86-64 app and signs it locally. The app is not notarized. Put it in its permanent location before enabling **Open at login**.

## Set up your displays

1. Select a screen in the map. The arrangement follows your system's display settings.
2. Choose **Single** and **Choose image…** for a fixed photo. For a slideshow, choose **Slideshow** and **Add folder**. You can select multiple folders. WallRelay applies the first matching photo when you set up a new slideshow.
3. Set the interval and shuffle preference. Select a thumbnail to display it immediately. The arrows and pause button affect the selected screen.
4. Open the gear menu for login and background preferences. By default, closing the window leaves slideshows running. Use the Windows system tray or macOS menu bar icon to reopen WallRelay, pause or advance all slideshows, or quit.

WallRelay reads subfolders and skips hidden entries. Removing a folder from a profile leaves the files on disk. Profiles are keyed by display ID so they survive disconnection.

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

Run `cargo test --locked` on either platform. For desktop tests, use `.\scripts\test-windows.ps1` in Windows PowerShell or `./scripts/test-desktop.sh` on macOS.

The desktop test requires a graphical session. It generates twelve 8K JPEGs in `target/Horizons`, opens isolated test windows for both renderers, and writes snapshots to `target/ui-test`. The test simulates two landscape displays and one portrait display without applying real wallpapers or modifying login settings. Check wallpaper changes, display reconnection and launch at login separately on hardware.

## Contributing

Pull requests are welcome. Fork WallRelay, make your changes on a branch, and [open a pull request](https://github.com/Prem-Tomar/wall-relay/compare) against `main`. See the [contribution guide](CONTRIBUTING.md) for testing and review tips.

## License

[GNU General Public License, version 3 only](LICENSE).

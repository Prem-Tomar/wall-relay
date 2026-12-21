# WallRelay

Arrange your monitors, choose a photo, video or slideshow for each screen, and save the whole setup as a profile. Keep a fixed photo on your laptop while a portrait monitor cycles through a folder of photos. When you reconnect your dock, WallRelay can offer to restore that layout.

[Windows](#windows) · [macOS](#macos) · [Feature tour](#set-up-your-displays) · [Profiles](#save-a-setup-for-later) · [Shortcuts](#background-playback-and-shortcuts) · [Troubleshooting](#troubleshooting) · [Roadmap](https://github.com/Prem-Tomar/wall-relay/issues/29)

[![Wallpapers tab with a laptop, a landscape monitor running a slideshow and a portrait monitor](docs/wallrelay.png)](docs/wallrelay.png)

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

Select any screenshot to open it at full size.

### Give each screen its own wallpaper

1. Click **Identify** to show a number on each monitor for four seconds. Press **Esc** to dismiss the numbers early.
2. In **Wallpapers**, select a screen on the map. Choose **Single** → **Choose photo or video…** for a fixed photo or looping video, or **Slideshow** → **Add folder** for a rotating collection.
3. Set the **Photo interval** and **Shuffle** for that screen. Click a thumbnail to show it immediately. The arrows and pause button control only the selected screen.
4. Select another screen and repeat. You can use the same folder on a portrait and a landscape monitor. Each screen shows photos and videos that match its orientation.

| Single wallpaper | Portrait slideshow |
| --- | --- |
| [![Single mode with Horizon-08.jpg selected for the vertical display](docs/single.png)](docs/single.png) | [![Slideshow mode showing six portrait images, a 30-minute interval and Shuffle enabled](docs/portrait.png)](docs/portrait.png) |
| Keep one photo on display 2 while the other screens continue playing. | Switch the same screen to a shuffled slideshow. Use the bottom controls to go back, pause or skip ahead. |

WallRelay scans subfolders, skips hidden entries and accounts for EXIF rotation. Square images match square screens. Removing a folder from WallRelay leaves the files on disk.

WallRelay keeps library previews at up to 800 pixels on the longest side. Still wallpapers use the original files on the desktop.

### Play videos and mixed folders

Choose **Slideshow** → **Add folder** to mix photos and videos in the same folder. A play badge marks videos. Photos stay for the selected interval. Each video plays once and advances when it ends. Leave **Shuffle** off to play in path order and return to the first file after the last one. A single clip loops when it is the only matching file.

Choose **Single** → **Choose photo or video…** to loop a video on the selected display. Use the pause button to freeze a frame and the play button to resume. Videos are muted. Keep WallRelay running in the tray or menu bar. Quitting removes its video layer and reveals the underlying system wallpaper.

WallRelay uses system decoders. Try an H.264 MP4 first. It also scans M4V, MOV, AVI, WMV, MKV and WebM files where supported by the installed codecs. The video layer is limited to 1,920 pixels on the longer side and scaled to the monitor. Windows Span applies to still images. Videos use Fill on their assigned display when Span is selected.

### Make a collage

1. In **Wallpapers**, select a display and click **Collage**. Choose **Add folder…** or **Change folder…**. WallRelay starts with the first slideshow folder if you have one. Portrait and landscape photos can share a collage. Collages ignore videos in mixed folders.
2. With five or more readable photos, WallRelay suggests a layout. **Do it for me** tries a new group of 5–9 photos and arranges them to reduce cropping. Adjust **Spacing** and choose **Apply collage** to start the automatic slideshow.
3. To keep a specific composition, click thumbnails to add or remove photos, drag a photo to move it, or select it and drag its blue corner to resize it. Any of those edits switches the draft to **Fixed layout**. **Auto-align** arranges just your selection and keeps it fixed. **Undo** reverses the last edit.
4. Choose **Apply collage** to save the photos and positions for that display. **Cancel** discards the draft. To restart automatic changes, choose **Edit collage…** → **Do it for me** → **Apply collage**.

| Choose and position photos | Automatic slideshow |
| --- | --- |
| [![Collage editor with selected photos and spacing controls](docs/collage.png)](docs/collage.png) | [![Automatic collage with interval, pause and next batch controls](docs/automatic.png)](docs/automatic.png) |

In automatic mode, set **Change every** or click **Next batch**. WallRelay prepares the next collage in the background. **Card shuffle** gathers the current photos into a stack and deals the next group onto the same screen. With only five photos, the same photos move to different positions. Fixed layouts ignore slideshow timers and skip commands. WallRelay writes a separate PNG for each rendered collage and leaves your source files intact.

### Choose image fit and transitions

**Image fit** offers Fill, Fit, Stretch and Center. Fill crops the edges to preserve proportions. Fit keeps the whole photo visible. Windows also offers Tile and Span and shares the fit setting across displays. On macOS, choose it for each screen. Changing photos preserves your choice.

Use **Transition** and **Duration** to choose from 46 options, including Instant, Random, Card shuffle, fades, wipes, blinds, mosaics and ripples. Durations range from 0.3 to 5 seconds. Click **Preview** or **Replay** to see the effect without changing your wallpaper. Each display remembers separate choices for collages and regular wallpapers.

Desktop animations respect system motion settings. When the desktop cannot show the animation layer, including Windows Span mode, the system handles the wallpaper change directly.

### Choose a display and mode

| Resolution and refresh rate | Monitor map and main display |
| --- | --- |
| [![Display 2 set to a portrait resolution of 4320 × 7680 at 120 Hz](docs/displays.png)](docs/displays.png) | [![Four-screen map with display 4 above the laptop marked Main](docs/stacked.png)](docs/stacked.png) |
| In **Displays**, choose a screen and pick a supported resolution and refresh rate. | Use **Identify** to match the numbers to your desk. Select a screen and choose **Make main display** to move the main role. |

### Arrange and rotate screens

| Snap screens together | Rotate a monitor on Windows |
| --- | --- |
| [![Arrange displays editor with display 2 aligned to the right of display 1 and controls for nudging or undoing a move](docs/arrange.png)](docs/arrange.png) | [![Windows rotation draft showing display 2 turned 90 degrees to 2160 × 3840](docs/rotation.png)](docs/rotation.png) |
| In **Arrange displays…**, drag a screen to a free edge or choose its neighbor, side and alignment. Use the arrows for fine adjustments. | Choose **Rotation** and check the new shape on the map. Here, display 2 turns upright while the other three stay in landscape. |

In Arrange, the blue outline shows where the screen will land. Choose **Done** to return to your draft or **Cancel** to discard the arrangement.

On supported Windows displays, use the **Desktop** menu to mirror a source screen and share its wallpaper. Choose **Extend desktop** to resume independent playback. Use Windows Display Settings for scaling and macOS System Settings for rotation and mirroring.

### Apply a layout

Click **Apply changes** and check that you can see each screen and move the pointer between them.

> Select **Keep changes** within **15 seconds** to save the layout. Choose **Revert** or let the countdown expire to return to the previous layout.

| Confirm or revert | Save a profile and restore it on reconnect |
| --- | --- |
| [![Confirmation dialog over the rotated layout with a 15-second countdown and Revert and Keep changes buttons](docs/rotation-confirm.png)](docs/rotation-confirm.png) | [![Work profile preview with three screens, a list of display changes and the reconnect option](docs/profiles.png)](docs/profiles.png) |
| If a screen goes blank, let the timer run out. | Review changed or missing displays before you apply a saved setup. |

### Save a setup for later

In **Profiles**, enter a name such as **Work** and choose **Save current desktop**. To switch back, select **Work**, review the preview and choose **Apply profile**. Wallpaper preferences take effect after you confirm the layout.

Enable **Restore on matching display reconnect** to get a confirmation prompt when those screens return. This is off by default. If you move to a different computer, create a profile there using its display IDs and local photo folders.

## Background playback and shortcuts

By default, closing the window leaves slideshows running. Use the Windows system tray or macOS menu bar to reopen WallRelay, control all slideshows or choose **Quit**. Quitting also releases keyboard shortcuts.

| Startup, tray and rendering | Keyboard shortcuts |
| --- | --- |
| [![Windows Settings with Close to system tray enabled, startup disabled and GPU rendering active](docs/settings.png)](docs/settings.png) | [![Keyboard shortcuts dialog with Ctrl + Alt + I assigned to Identify displays](docs/shortcuts.png)](docs/shortcuts.png) |
| Open **Settings** to choose startup and window behavior, check the active renderer or switch to software after a restart. | Open **Keyboard shortcuts…**, choose an action and target, then select a combination and click **Assign**. Here, Ctrl + Alt + I identifies displays. |

Shortcuts can control one or all slideshows or preview a profile. Use **Clear selected** to remove one binding or **Reset all** to clear every shortcut.

On Windows, hiding the taskbar button sends the window to the tray when minimized. Startup at sign-in is optional. Put the app in its permanent location before enabling it. If you move the app, disable startup first and enable it again from the new location.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| **Apply changes** is dimmed | Selecting a monitor alone leaves the layout unchanged. Make an edit, snap any disconnected screens to a free edge and choose **Done** in Arrange. |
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

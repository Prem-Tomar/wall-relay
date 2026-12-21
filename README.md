# WallRelay

WallRelay lets you pick a wallpaper or run an independent slideshow on each Mac display. The first build targets **Intel Macs running macOS 12 or later**. It uses Rust, Slint and macOS desktop APIs.

![WallRelay showing three displays, two landscape and one portrait, with a six-image wallpaper grid](docs/wallrelay.png)

## Build and launch

Install the Xcode command line tools and Rust 1.96 or newer. To cross-compile the Intel build on an Apple silicon Mac, first run `rustup target add x86_64-apple-darwin`.

```sh
./scripts/build-macos.sh
open dist/WallRelay.app
```

The script builds an x86-64 app and signs it locally. The app is not notarized. Put it in its permanent location before enabling **Open at login**.

## Set up your displays

1. Select a screen in the map. The arrangement follows macOS Display Settings.
2. Choose **Single** and **Choose image…** for a fixed photo. For a slideshow, choose **Slideshow** and **Add folder**. You can select multiple folders. WallRelay applies the first matching photo when you set up a new slideshow.
3. Set the interval and shuffle preference. Select a thumbnail to display it immediately. The arrows and pause button affect the selected screen.
4. Open the gear menu for login and background preferences. By default, closing the window leaves slideshows running. Use the menu bar icon to reopen WallRelay, pause or advance all slideshows, or quit.

WallRelay reads subfolders and skips hidden entries. Removing a folder from a profile leaves the files on disk. Profiles are keyed by display ID so they survive disconnection.

### Image handling

- Supported extensions include JPEG, PNG, HEIC, HEIF, TIFF, BMP and WebP. Decoding and desktop support depend on the installed macOS version.
- Image orientation includes EXIF rotation. A portrait screen accepts only portrait images, a landscape screen only landscape images, and a square screen only square images.
- **Fill** preserves proportions and crops excess edges. For example, a 16∶9 wallpaper on a 16∶10 display loses some width on both sides.
- The interface uses GPU acceleration when available and falls back to software. Run `dist/WallRelay.app/Contents/MacOS/WallRelay --software` to force software rendering after quitting WallRelay.
- ImageIO produces previews up to 800 pixels on their longest side. Only visible thumbnails and monitor previews are retained. WallRelay passes the original file URL to macOS for desktop rendering.

### Local data

Settings live in `~/Library/Application Support/WallRelay/settings.json`. **Open at login** is off by default. It creates a per-user launch job at `~/Library/LaunchAgents/io.github.prem-tomar.wallrelay.plist`. Disable it before moving or removing the app. Enabling it again records the new executable path.

## Testing

```sh
cargo test --locked
./scripts/test-desktop.sh
```

The desktop test requires a Mac with a graphical session. It generates twelve 8K JPEGs in `target/Horizons`, opens isolated test windows for software and automatic renderer selection, and writes snapshots to `target/ui-test`. The test simulates two landscape displays and one portrait display without applying real wallpapers or modifying login settings. Physical 8K output, actual login launches and wallpaper changes across macOS Spaces still need hardware testing.

## Contributing

Pull requests are welcome. Fork WallRelay, make your changes on a branch, and [open a pull request](https://github.com/Prem-Tomar/wall-relay/compare) against `main`. See the [contribution guide](CONTRIBUTING.md) for testing and review tips.

## License

[GNU General Public License, version 3 only](LICENSE).

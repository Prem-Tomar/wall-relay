#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

export MACOSX_DEPLOYMENT_TARGET=12.0
export CARGO_TARGET_DIR="$PWD/target"
case "$(uname -m)" in
    x86_64)
        cargo build --locked --release
        binary=target/release/wall-relay
        ;;
    arm64)
        cargo build --locked --release --target x86_64-apple-darwin
        binary=target/x86_64-apple-darwin/release/wall-relay
        ;;
    *) echo "An Intel or Apple silicon Mac is required to build." >&2; exit 1 ;;
esac
lipo "$binary" -verify_arch x86_64

app=dist/WallRelay.app
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources" target/WallRelay.iconset
xcrun clang -fobjc-arc -framework AppKit scripts/icon.m -o target/render-icon
target/render-icon ui/icons/logo.svg target/WallRelay.iconset
iconutil -c icns target/WallRelay.iconset -o "$contents/Resources/WallRelay.icns"
cp macos/Info.plist "$contents/Info.plist"
cp LICENSE "$contents/Resources/"
install -m 755 "$binary" "$contents/MacOS/WallRelay"
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "Built $PWD/$app"

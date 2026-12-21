#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

export MACOSX_DEPLOYMENT_TARGET=12.0
export CARGO_TARGET_DIR="$PWD/target"
arch=${WALLRELAY_MAC_ARCH:-$(uname -m)}
case "$arch" in
    x86_64) target=x86_64-apple-darwin ;;
    arm64) target=aarch64-apple-darwin ;;
    *) echo "Use WALLRELAY_MAC_ARCH=x86_64 or arm64." >&2; exit 1 ;;
esac
if [ "$arch" = "$(uname -m)" ]; then
        cargo build --locked --release
        binary=target/release/wall-relay
else
        cargo build --locked --release --target "$target"
        binary=target/$target/release/wall-relay
fi
lipo "$binary" -verify_arch "$arch"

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

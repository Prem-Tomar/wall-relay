#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=12.0
export CARGO_TARGET_DIR="$PWD/target"
export WALLRELAY_FIXTURES="$PWD/target/Horizons"

mkdir -p target
xcrun clang -O2 -fobjc-arc -framework Foundation -framework CoreGraphics -framework ImageIO \
    scripts/fixtures.m -o target/fixtures
target/fixtures
unset WALLRELAY_VIDEO_FIXTURE
if command -v ffmpeg >/dev/null 2>&1; then
    mixed="$PWD/target/Mixed Media"
    mkdir -p "$mixed"
    cp "$WALLRELAY_FIXTURES/Alpenglow-wide.jpg" "$mixed/A.jpg"
    cp "$WALLRELAY_FIXTURES/Ember-wide.jpg" "$mixed/C.jpg"
    export WALLRELAY_VIDEO_FIXTURE="$mixed/B.mp4"
    ffmpeg -hide_banner -loglevel error -f lavfi -i "color=c=red:s=320x180:r=12:d=1,drawbox=y=90:w=320:h=90:color=blue:t=fill,drawbox=x=125:y=50:w=32:h=32:color=green:t=fill:enable='gte(t,0.5)'" -c:v libx264 -pix_fmt yuv420p -y "$WALLRELAY_VIDEO_FIXTURE"
    cargo test --release --locked decode_fixture -- --ignored --nocapture
fi
cargo build --locked --release --features ui-test
target/release/wall-relay --verify --software
target/release/wall-relay --verify

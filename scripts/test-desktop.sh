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
cargo build --locked --release --features ui-test
target/release/wall-relay --verify --software
target/release/wall-relay --verify

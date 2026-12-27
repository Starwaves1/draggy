#!/usr/bin/env bash
# Builds stable-diffusion.cpp for Apple silicon and macOS 14 from the pinned commit. Usage: build-sd-mac.sh <out dir>
set -euo pipefail
commit=37bc88b5e97a213821949732ea66c58ae8ffc784
mkdir -p "$1"
out="$(cd "$1" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export MACOSX_DEPLOYMENT_TARGET=14.0 ZERO_AR_DATE=1

# Git checks what it fetches against the commit, and the commit names the exact submodules.
git init -q "$work/src" && cd "$work/src"
git fetch -q --depth 1 https://github.com/leejet/stable-diffusion.cpp "$commit"
git checkout -q FETCH_HEAD
git submodule update -q --init --depth 1 ggml thirdparty/libwebp thirdparty/libwebm

# Without GGML_NATIVE=OFF the program would be tuned to the chip of the machine that builds it.
flags="-ffile-prefix-map=$work/src=."
cmake -S . -B "$work/build" -DCMAKE_BUILD_TYPE=Release -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET=14.0 \
  -DGGML_NATIVE=OFF -DSD_BUILD_SHARED_LIBS=ON -DSD_SERVER_BUILD_FRONTEND=OFF -DCMAKE_C_FLAGS="$flags" -DCMAKE_CXX_FLAGS="$flags"
cmake --build "$work/build" --config Release -j "$(sysctl -n hw.ncpu)"

mkdir "$work/pack" && cd "$work/pack"
cp "$work/build/bin/sd-server" "$work/build/bin/sd-cli" "$work/build/bin/libstable-diffusion.dylib" .
cp "$work/src/ggml/LICENSE" ggml.txt && cp "$work/src/LICENSE" stable-diffusion.cpp.txt
strip -x sd-server sd-cli libstable-diffusion.dylib
codesign --force -s - libstable-diffusion.dylib sd-server sd-cli
touch -t 202601010000 ./*
zip -qX "$out/sd-master-${commit:0:7}-bin-Darwin-macOS-14.0-arm64.zip" ./*

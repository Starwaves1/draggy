#!/bin/bash
# Starts the pinned image engine and our own build on this Mac and says what happened. Usage: probe.sh <own.zip> <out dir>
own_zip="$1"; out="$2"; mkdir -p "$out"; w="$(mktemp -d)"; mkdir "$w/pinned" "$w/own"
name=sd-master-37bc88b-bin-Darwin-macOS-26.6.2-arm64.zip
say() { echo "$*" | tee -a "$out/result.txt"; }
limit() { perl -e 'alarm shift; exec @ARGV or die "exec: $!"' "$@"; }
attempt() { local label="$1"; shift; limit "$@" > "$out/last.txt" 2>&1; local code=$?; say "$label: exit $code | $(grep -v '^ *$' "$out/last.txt" | head -3 | cut -c1-230 | tr '\n' '~')"; return $code; }
# Renames the one class macOS 14 does not have, so this Mac lacks it too.
without_class() { cp -R "$1" "$1-as14"; perl -pi -e 's/_OBJC_CLASS_\$_MTLResidencySetDescriptor/_OBJC_CLASS_\$_MTLResidencySetDescriptoX/g' "$1-as14"/*.dylib "$1-as14"/sd-server "$1-as14"/sd-cli; codesign --force -s - "$1-as14"/*.dylib "$1-as14"/sd-server "$1-as14"/sd-cli 2>/dev/null; }
facts() { for f in sd-server libstable-diffusion.dylib; do say "$1 $f: $(vtool -arch arm64 -show-build "$2/$f" | awk '/minos|sdk/{printf "%s %s ",$1,$2}') | $(nm -arch arm64 -m "$2/$f" | grep ResidencySetDesc | sed 's/^ *//')"; done; }

say "macOS $(sw_vers -productVersion) $(uname -m), $(sysctl -n machdep.cpu.brand_string)"
curl -sSfL --retry 3 -o "$w/pinned.zip" "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1028-37bc88b/$name"
[ "$(shasum -a 256 "$w/pinned.zip" | cut -d' ' -f1)" = d79e0771c724c265ca11ca313fa87008b1977aa11ea84940e47925f16f64c9c9 ] || { say "the pinned archive has the wrong hash"; exit 1; }
unzip -q "$w/pinned.zip" -d "$w/pinned"; facts pinned "$w/pinned"
attempt "pinned --version" 60 "$w/pinned/sd-server" --version
attempt "pinned --help" 60 "$w/pinned/sd-server" --help
attempt "pinned devices" 60 "$w/pinned/sd-cli" --list-devices
without_class "$w/pinned"; attempt "pinned, class missing as on 14" 60 "$w/pinned-as14/sd-server" --version
[ -f "$own_zip" ] || { say "no build of our own"; exit 1; }
unzip -q "$own_zip" -d "$w/own"; facts own "$w/own"; say "own zip: $(stat -f %z "$own_zip") bytes, $(shasum -a 256 "$own_zip" | cut -d' ' -f1)"
attempt "own --version" 60 "$w/own/sd-server" --version
attempt "own devices" 60 "$w/own/sd-cli" --list-devices
without_class "$w/own"; export GGML_METAL_NO_RESIDENCY=1
attempt "own, class missing as on 14" 60 "$w/own-as14/sd-server" --version
attempt "own devices, class missing" 60 "$w/own-as14/sd-cli" --list-devices
unset GGML_METAL_NO_RESIDENCY

m="$w/model.gguf"
curl -sSfL --retry 3 -o "$m" https://huggingface.co/second-state/stable-diffusion-v1-5-GGUF/resolve/031b5f5df991f511b3f5fa8fed6d99048ababb69/stable-diffusion-v1-5-pruned-emaonly-Q4_0.gguf
[ "$(shasum -a 256 "$m" | cut -d' ' -f1)" = b8944e9fe0b69b36ae1b5bb0185b3a7b8ef14347fe0fa9af6c64c4829022261f ] || { say "the model has the wrong hash"; exit 1; }
draw() { local label="$1" dir="$2" file="$out/$3.png" log="$out/$3.log"; local t=$SECONDS; limit 420 "$dir/sd-cli" -v -m "$m" -p "a red apple on a wooden table, photo" -W 256 -H 256 --steps 12 --seed 7 -o "$file" > "$log" 2>&1; say "$label picture: exit $? after $((SECONDS-t)) s, $(stat -f %z "$file" 2>/dev/null || echo no) bytes | $(grep -i -E 'metal|MTL|error|fail' "$log" | head -4 | cut -c1-160 | tr '\n' '~')"; }
draw own "$w/own" own
GGML_METAL_NO_RESIDENCY=1 draw "own, class missing" "$w/own-as14" own-as14
if ! [ -s "$out/own.png" ]; then draw pinned "$w/pinned" pinned; fi
exit 0

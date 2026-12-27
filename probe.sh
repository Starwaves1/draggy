# What this Mac can do, and what macOS says at the first double click on the downloaded test app.
mkdir -p out; exec > >(tee out/probe.txt) 2>&1
sw_vers; uname -m; sysctl -n hw.memsize hw.ncpu; df -h / | tail -1
system_profiler SPDisplaysDataType | head -20
echo "gatekeeper: $(spctl --status 2>&1)"
swiftc -O app/scripts/walk/mac/hands.swift -o hands
shot() { screencapture -x "out/$1.png" || echo "no picture $1"; }
look() { echo '{"do":"look"}' | ./hands "$1"; }
echo '{"do":"trusted"}' | ./hands $$
shot 00-desktop
zip="$HOME/Downloads/Draggy-Try-3.1.0-try.2-macos-arm64.zip"; mkdir -p "$HOME/Downloads"
gh api "repos/$GITHUB_REPOSITORY/actions/artifacts/$ARTIFACT/zip" > "$zip"
echo "$SHA256  $zip" | shasum -a 256 -c || exit 1
sudo spctl --global-enable; echo "gatekeeper now: $(spctl --status 2>&1)"
# The mark a browser puts on a download; Archive Utility passes it on to what it unpacks.
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$zip"
open "$zip"; app="$HOME/Downloads/Draggy Try.app"
for _ in $(seq 60); do [ -d "$app" ] && ! pgrep -xq "Archive Utility" && break; sleep 1; done; sleep 5
echo "mark on the app: $(xattr -p com.apple.quarantine "$app")"
spctl --assess --verbose=4 "$app"
open "$app"; echo "open: $?"
for n in 1 2 3; do sleep 6; shot "0$n-first-double-click"; done
for name in CoreServicesUIAgent UserNotificationCenter SecurityAgent; do
  for pid in $(pgrep -x "$name"); do echo "== $name $pid"; look "$pid"; done
done
echo "running: $(pgrep -fl 'Draggy Try')"
true

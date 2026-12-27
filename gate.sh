# The first double click on the downloaded app. It runs last, so that its questions cover nothing.
mkdir -p out; exec > >(tee out/gate.txt) 2>&1
within() { perl -e 'alarm shift; exec @ARGV' "$@"; }
zip="$HOME/Downloads/${ZIP_NAME:-Draggy-Try-3.1.0-try.2-macos-arm64.zip}"
sudo spctl --global-enable; echo "gatekeeper now: $(spctl --status 2>&1)"
# The mark a browser puts on a download; Archive Utility passes it on to what it unpacks.
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$zip"
within 30 open "$zip"; app="$HOME/Downloads/Draggy Try.app"
for _ in $(seq 60); do [ -d "$app" ] && ! pgrep -xq "Archive Utility" && break; sleep 1; done; sleep 5
echo "mark on the app: $(xattr -p com.apple.quarantine "$app")"
within 60 spctl --assess --verbose=4 "$app"
node check/gate.mjs "$app"
true

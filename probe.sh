# What this Mac can do, and what macOS says at the first double click on the downloaded test app.
mkdir -p out; exec > >(tee out/probe.txt) 2>&1
sw_vers; uname -m; sysctl -n hw.memsize hw.ncpu; df -h / | tail -1
system_profiler SPDisplaysDataType | head -20
echo "gatekeeper: $(spctl --status 2>&1)"
swiftc -O app/scripts/walk/mac/hands.swift -o hands
# Nobody is there to answer a question of the Mac's, so nothing may wait for one.
within() { perl -e 'alarm shift; exec @ARGV' "$@"; }
shot() { screencapture -x "out/$1.png" || echo "no picture $1"; }
look() { echo '{"do":"look"}' | within 40 ./hands "$1"; }
echo '{"do":"trusted"}' | ./hands $$
shot 00-desktop
zip="$HOME/Downloads/${ZIP_NAME:-Draggy-Try-3.1.0-try.2-macos-arm64.zip}"; mkdir -p "$HOME/Downloads"
gh api "repos/$GITHUB_REPOSITORY/actions/artifacts/$ARTIFACT/zip" > "$zip"
echo "$SHA256  $zip" | shasum -a 256 -c || exit 1
# The screen of an Apple silicon runner is small.
defaults write com.apple.dock autohide -bool true; killall Dock
# Both apps where a person keeps them. This copy never had the mark of a download; gate.sh is about that.
ditto -xk "$zip" /Applications
gh release download "$RELEASED" --repo Lucki74/draggy --pattern "$RELEASED_FILE" --dir "$RUNNER_TEMP" && ditto -xk "$RUNNER_TEMP/$RELEASED_FILE" /Applications
ls -d /Applications/Draggy*; for one in "Draggy Try" Draggy; do codesign --verify --deep --strict "/Applications/$one.app"; echo "$one signed: $?"; done
echo "== the makers' Apple silicon programs, as the app would fetch them; only asked for their version"
get() { curl -fsSL -o "$RUNNER_TEMP/$1" "$2" && echo "$3  $RUNNER_TEMP/$1" | shasum -a 256 -c; }
get claude https://downloads.claude.ai/claude-code-releases/2.1.284/darwin-arm64/claude 50a14c2f50f56668380fdda490167f1d3630d5cc18fb8aed3073c2c7ea7314fe && chmod +x "$RUNNER_TEMP/claude" && HOME="$(mktemp -d)" within 60 "$RUNNER_TEMP/claude" --version
get codex.tar.gz https://github.com/openai/codex/releases/download/rust-v0.157.1/codex-app-server-aarch64-apple-darwin.tar.gz a427487e775e3053feacb9dee699439e36e1dac2fe9516fa5c22e922fcc70d60 && tar -xzf "$RUNNER_TEMP/codex.tar.gz" -C "$RUNNER_TEMP" && HOME="$(mktemp -d)" within 60 "$RUNNER_TEMP/codex-app-server-aarch64-apple-darwin" --version
echo "== reaching GitHub, where the app fetches its engine"
for way in -4 -6 "" ""; do curl $way -sS -o /dev/null -m 40 -w "$way %{http_code} from %{remote_ip}: connected %{time_connect} s, secured %{time_appconnect} s, all %{time_total} s\n" "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=100&page=1"; done
true

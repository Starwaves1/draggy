#!/bin/bash
# Throwaway probe: measures how macOS WKWebView treats VP9/VP8/H.264 clips, then fails on purpose so the log comes back.
[ "$(uname)" = Darwin ] || exit 0
cd "$(dirname "$0")"
echo "== $(sw_vers -productVersion) $(sw_vers -buildVersion) $(uname -m) $(sysctl -n machdep.cpu.brand_string)"
echo "== session: $(launchctl managername 2>/dev/null) console=$(stat -f %Su /dev/console)"
xcrun swiftc -O -o /tmp/draggy-video-probe probe.swift 2>&1 | tail -20
/tmp/draggy-video-probe "$PWD" 2>/tmp/draggy-video-probe.req
echo "== probe exit $?"
echo "== pass 2: VP9 decoder features off"
/tmp/draggy-video-probe "$PWD" novp9 2>>/tmp/draggy-video-probe.req
echo "== probe exit $?"
sort /tmp/draggy-video-probe.req | uniq -c | head -60
rm -f /tmp/draggy-video-probe /tmp/draggy-video-probe.req
exit 1

#!/usr/bin/env bash
# Headless client smoke test for Linux CI (closes D1.1 finding F15).
#
# Proves, on a software renderer, that the client:
#   1. starts and keeps running (no startup panic, e.g. a duplicate plugin),
#   2. draws the UI (Bevy UI render feature enabled),
#   3. picks UI nodes (UI picking feature enabled): a click changes the tab state,
#   4. places a road from a mouse drag (pointer, preview and command pipeline).
#
# Requires: xvfb, mesa-vulkan-drivers, xdotool, imagemagick. Pointer-only on purpose:
# keyboard focus needs a window manager and is covered by native acceptance.
# Coordinates assume the default 1280x720 window.
#
# Usage: scripts/ci/client-smoke.sh [path/to/bekartos-client]
set -euo pipefail

BIN="${1:-target/debug/bekartos-client}"
OUT="${SMOKE_OUT:-smoke-artifacts}"
export DISPLAY="${SMOKE_DISPLAY:-:99}" WGPU_BACKEND="${WGPU_BACKEND:-vulkan}"
mkdir -p "$OUT"

fail() { echo "SMOKE FAIL: $*" >&2; exit 1; }
shot() { import -window root "$OUT/$1.png"; }
# Number of pixels in a WxH+X+Y crop whose gray level is above/below a percentage.
count_bright() { convert "$OUT/$1.png" -crop "$2" +repage -colorspace Gray -threshold "$3%" -format '%[fx:round(mean*w*h)]' info:; }
count_dark() { local w h; w=${2%%x*}; h=${2#*x}; h=${h%%+*}; echo $(( w * h - $(count_bright "$1" "$2" "$3") )); }
diff_mean() { convert "$OUT/$1.png" "$OUT/$2.png" -crop "$3" +repage -compose difference -composite -colorspace Gray -format '%[fx:mean*1000]' info:; }

Xvfb "$DISPLAY" -screen 0 1280x720x24 >"$OUT/xvfb.log" 2>&1 &
XVFB=$!
CLIENT=""
trap 'kill $CLIENT $XVFB 2>/dev/null || true' EXIT
sleep 2

"$BIN" >"$OUT/client.log" 2>&1 &
CLIENT=$!
sleep "${SMOKE_STARTUP_SECONDS:-40}"

kill -0 "$CLIENT" 2>/dev/null || { tail -n 20 "$OUT/client.log" >&2; fail "client exited during startup"; }
! grep -qi "panicked" "$OUT/client.log" || fail "panic in client log"
shot 1-startup

# 2. UI drawn: the picker title is white text on a dark panel; the map has no white.
title_white=$(count_bright 1-startup "260x16+938+22" 80)
[ "$title_white" -gt 40 ] || fail "UI not drawn (white title pixels: $title_white)"

# 3. UI picking: clicking the Medium tab must change that tab's pixels.
xdotool mousemove 1010 55; sleep 3
xdotool mousedown 1; sleep 2; xdotool mouseup 1; sleep 5
shot 2-after-tab-click
tab_change=$(diff_mean 1-startup 2-after-tab-click "48x22+988+45")
awk -v v="$tab_change" 'BEGIN { exit !(v > 20) }' || fail "tab click had no effect (picking disabled?) change=$tab_change"

# 4. Road placement: drag in the world, release, expect a dark road ribbon.
xdotool mousemove 380 400; sleep 3
xdotool mousedown 1; sleep 3
xdotool mousemove 480 400; sleep 3
xdotool mousemove 560 400; sleep 5
xdotool mouseup 1; sleep 8
shot 3-after-road
road_dark=$(count_dark 3-after-road "190x14+376+393" 12)
[ "$road_dark" -gt 300 ] || fail "no road ribbon after drag (dark pixels: $road_dark)"

kill -0 "$CLIENT" 2>/dev/null || fail "client died during interaction"
! grep -qi "panicked" "$OUT/client.log" || fail "panic during interaction"
echo "SMOKE OK (title_white=$title_white tab_change=$tab_change road_dark=$road_dark)"
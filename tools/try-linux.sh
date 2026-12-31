#!/bin/bash
# Uses the built program like a person would, in the X server of DISPLAY: types, saves, crashes, restores.
#   xvfb-run -a tools/try-linux.sh target/release/textforge /tmp/pictures
set -euo pipefail

exe=$(realpath "$1")
out=$2
mkdir -p "$out"
work=$(mktemp -d)
export TEXTFORGE_HOME="$work/home" LANG=en_US.UTF-8 XDG_DATA_HOME="$work/share"
trap 'kill $(jobs -p) 2>/dev/null || true; cat "$work/home/state/textforge.log" 2>/dev/null || true' EXIT

expect() {
    for _ in $(seq 50); do
        "$@" && return
        sleep 0.1
    done
    echo "failed: $*" && exit 1
}
window() {
    for _ in $(seq 100); do
        if id=$(xdotool search --name 'TextForge$' 2>/dev/null | tail -1) && [ -n "$id" ]; then
            sleep 1
            # There is no window manager that would do this.
            expect xdotool windowfocus "$id"
            sleep 0.5
            return
        fi
        sleep 0.1
    done
    echo "no window" && exit 1
}

"$exe" --version | grep textforge

printf 'first line\r\n' >"$work/a.txt"
"$exe" "$work/a.txt" &
window
xdotool type --delay 30 'Hello '
xdotool key ctrl+s
expect grep -q $'^Hello first line\r$' "$work/a.txt"
xdotool key ctrl+End && xdotool type --delay 30 'not saved'
sleep 2
import -window root "$out/linux.png"

# The process ends without a warning. Nothing may be lost.
kill -9 %1 && wait %1 2>/dev/null || true
"$exe" &
window
xdotool key ctrl+a ctrl+c
sleep 0.5
expect test "$(timeout 3 xclip -o -selection clipboard | tr -d '\r' | tail -1)" = 'not saved'
if grep -q 'not saved' "$work/a.txt"; then echo 'the file was changed without a command' && exit 1; fi

# A second start hands its file over to the window that is already open.
echo second >"$work/b.txt"
timeout 10 "$exe" "$work/b.txt"
expect xdotool search --name '^b.txt - TextForge$' >/dev/null
import -window root "$out/linux-restored.png"

"$exe" --register
grep -q "^Exec=\"$exe\" %F" "$XDG_DATA_HOME/applications/io.github.ztxkk.TextForge.desktop"
"$exe" --unregister
test ! -e "$XDG_DATA_HOME/applications/io.github.ztxkk.TextForge.desktop"
echo 'everything works'

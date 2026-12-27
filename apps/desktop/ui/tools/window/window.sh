#!/bin/sh
# Check the core jobs of Diffy in the real window: the real app, the real Rust
# commands and WebKitGTK, in a container with its own display and its own data.
# It needs podman, and Node.js for the page.
#
#     npm ci                          (once, in apps/desktop/ui)
#     tools/window/window.sh          build the page and the app, then check them
#     tools/window/window.sh <app>    check this executable or AppImage instead
#
# It prints PASS or FAIL for each check and exits with 1 when one fails. A failure
# leaves a screenshot, the accessibility tree and diffy.log in target/window.
# The accessibility tree names the app after its file, so the file is always "diffy".
set -eu
here=$(cd "$(dirname "$0")" && pwd -P)
out=$(cd "$here/../../../../.." && pwd -P)/target/window
if [ $# -gt 0 ]; then
  app=$(realpath -e "$1")
  case $app in "$out"/*)
    echo "$app is in the folder that this script clears. Move it first." >&2
    exit 2
    ;;
  esac
fi
rm -rf "$out"
mkdir -p "$out"

if [ $# -gt 0 ]; then
  cp "$app" "$out/diffy"
  chmod +x "$out/diffy"
else
  (cd "$here/../.." && npm run build >&2)
  "$here/container.sh" sh -c 'cargo build -q -p diffy-desktop --features tauri/custom-protocol --locked && cp /target/debug/diffy-desktop target/window/diffy'
fi

"$here/container.sh" timeout 300 sh -c 'dbus-run-session -- sh -c "python3 -W ignore apps/desktop/ui/tools/window/check.py /repo/target/window/diffy /repo/target/window 2>&1" 2>target/window/session.log'

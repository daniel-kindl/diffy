#!/bin/sh
# Run a command of the repository in the container of window.sh. It has the
# libraries that the desktop app needs to compile, so the host does not need them.
# It needs podman and uses four cores at most. The build output stays in the
# volume diffy-window-target.
#
#     apps/desktop/ui/tools/window/container.sh cargo test --workspace --locked
set -eu
here=$(cd "$(dirname "$0")" && pwd -P)
repo=$(cd "$here/../../../../.." && pwd -P)
podman build -q -t diffy-window:22.04 "$here" >/dev/null
exec podman run --rm --init --cpus 4 --security-opt label=disable \
  -v diffy-window-cargo:/opt/cargo/registry -v diffy-window-target:/target \
  -v "$repo:/repo" -w /repo -e CARGO_TARGET_DIR=/target diffy-window:22.04 "$@"

#!/bin/sh
# Run a command of the repository in the container of window.sh. It has the
# libraries that the desktop app needs to compile, so the host does not need them.
# It needs podman and uses four cores at most. Each checkout has its own
# volume for the build output: Cargo compares file times, so with one volume it
# could take the crate of another checkout as up to date.
#
# Delete the volume with the checkout: podman volume rm diffy-window-target-<number>.
# The image keeps the stable Rust of its first build. For the current one:
# podman build --no-cache -t diffy-window:22.04 apps/desktop/ui/tools/window
#
#     apps/desktop/ui/tools/window/container.sh cargo test -p diffy-desktop --locked
set -eu
here=$(cd "$(dirname "$0")" && pwd -P)
repo=$(cd "$here/../../../../.." && pwd -P)
target=diffy-window-target-$(printf %s "$repo" | cksum | cut -d " " -f 1)
podman build -q -t diffy-window:22.04 "$here" >/dev/null
exec podman run --rm --init --cpus 4 --security-opt label=disable \
  -v diffy-window-cargo:/opt/cargo/registry -v "$target:/target" \
  -v "$repo:/repo" -w /repo -e CARGO_TARGET_DIR=/target diffy-window:22.04 "$@"

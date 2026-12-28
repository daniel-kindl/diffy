#!/bin/sh
# Install packages on an Ubuntu runner of the CI: apt-install.sh <package>...
# The manual pages and the sync of each file to the disk cost more time than the
# packages, and a runner needs neither.
set -eu
echo "set man-db/auto-update false" | sudo debconf-communicate > /dev/null
sudo rm -f /var/lib/man-db/auto-update
echo force-unsafe-io | sudo tee /etc/dpkg/dpkg.cfg.d/unsafe-io > /dev/null
# A download from a slow mirror can hang for many minutes, so it gets 90 seconds and two
# more tries. The installation needs no network and has no limit.
fetch() {
  for try in 1 2 3; do
    if sudo timeout 90 apt-get -o Acquire::http::Timeout=15 "$@"; then return; fi
    echo "apt-get $1: try $try failed" >&2
  done
  return 1
}
fetch update -qq
fetch install --no-install-recommends --download-only -qq -y "$@"
sudo apt-get install --no-install-recommends -qq -y "$@"

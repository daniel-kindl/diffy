#!/bin/sh
# Install packages on an Ubuntu runner of the CI: apt-install.sh <package>...
# The manual pages and the sync of each file to the disk cost more time than the
# packages, and a runner needs neither.
set -eu
echo "set man-db/auto-update false" | sudo debconf-communicate > /dev/null
sudo rm -f /var/lib/man-db/auto-update
echo force-unsafe-io | sudo tee /etc/dpkg/dpkg.cfg.d/unsafe-io > /dev/null
sudo apt-get update -qq
sudo apt-get install --no-install-recommends -qq -y "$@"

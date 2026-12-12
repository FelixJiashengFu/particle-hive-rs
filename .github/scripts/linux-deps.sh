#!/bin/bash
# Project dependencies are Ubuntu packages. An outage at an unrelated third-party
# repository on a hosted runner must not block apt's signature verification.
set -euo pipefail
options=(-o Acquire::Retries=3)
if [[ -s /etc/apt/sources.list.d/ubuntu.sources ]]; then
  options+=(-o Dir::Etc::sourcelist=/etc/apt/sources.list.d/ubuntu.sources -o Dir::Etc::sourceparts=-)
fi
sudo apt-get "${options[@]}" update
sudo apt-get "${options[@]}" install -y --no-install-recommends \
  pkg-config libfontconfig1-dev libwayland-dev libxkbcommon-dev libxcb-render0-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev "$@"

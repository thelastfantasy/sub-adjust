#!/usr/bin/env bash
# 编译 GUI（gpui）所需的 Linux 系统库，与 dev/Containerfile 保持一致。
set -euo pipefail
sudo apt-get update
sudo apt-get install -y --no-install-recommends \
    pkg-config clang \
    libasound2-dev libfontconfig-dev libfreetype-dev libwayland-dev \
    libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
    libssl-dev libzstd-dev libvulkan-dev

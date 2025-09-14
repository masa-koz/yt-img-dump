#!/bin/bash

set -eux

export FFMPEG_INCLUDE_DIR=/root/ffmpeg/build/build/include
export FFMPEG_PKG_CONFIG_PATH=/root/ffmpeg/build/build/lib/pkgconfig/

cargo run
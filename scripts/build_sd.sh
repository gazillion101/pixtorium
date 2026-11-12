#!/usr/bin/env bash
# Builds stable-diffusion.cpp's sd-server (the picture generator that runs on
# this computer, OM-29) from its pinned release, for packaging:
#
#   scripts/build_sd.sh linux-x64     Vulkan, in an Ubuntu 24.04 container (glslc is
#                                     not in 22.04): it needs glibc 2.39 or later;
#                                     where it cannot start, the app says picture
#                                     making is not available here
#   scripts/build_sd.sh macos-arm64   Metal, on a Mac (macOS 13 and later)
#
# The result is build/sd/<platform>/: sd-server (one file, ggml inside) and the
# licenses. scripts/package.py copies it into the package. Windows uses the
# project's own prebuilt Vulkan release (package.py fetches it).
set -euo pipefail
SD_TAG="${SD_TAG:-master-1088-32d516c}"
which="${1:?linux-x64 or macos-arm64}"
root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/build/sd/$which"
rm -rf "$out"; mkdir -p "$out"
# A CPU every x86-64 computer since 2013 has: never the builder's own.
x86="-DGGML_NATIVE=OFF -DGGML_AVX=ON -DGGML_AVX2=ON -DGGML_FMA=ON -DGGML_F16C=ON"
common="-DCMAKE_BUILD_TYPE=Release -DSD_WEBP=OFF -DSD_WEBM=OFF -DSD_BUILD_EXAMPLES=ON"
case "$which" in
  linux-x64)
    command -v docker >/dev/null || { echo "docker is needed for the Linux build"; exit 2; }
    docker run --rm --memory=14g --cpus=8 -v "$out:/out" ubuntu:24.04 bash -euxc "
      apt-get update -qq
      DEBIAN_FRONTEND=noninteractive apt-get install -y -qq git cmake g++ make libvulkan-dev glslc spirv-headers ca-certificates >/dev/null
      git clone -q --depth 1 --branch $SD_TAG --recurse-submodules --shallow-submodules https://github.com/leejet/stable-diffusion.cpp /src
      cd /src
      cmake -S . -B build $common -DSD_VULKAN=ON $x86
      cmake --build build --target sd-server -j 8
      cp build/bin/sd-server /out/
      cp LICENSE /out/LICENSE-stable-diffusion.cpp
      cp ggml/LICENSE /out/LICENSE-ggml
      echo $SD_TAG > /out/VERSION
    "
    ;;
  macos-arm64)
    work="$(mktemp -d)"
    git clone -q --depth 1 --branch "$SD_TAG" --recurse-submodules --shallow-submodules \
      https://github.com/leejet/stable-diffusion.cpp "$work/src"
    cmake -S "$work/src" -B "$work/build" $common -DSD_METAL=ON -DCMAKE_OSX_ARCHITECTURES=arm64 \
      -DCMAKE_OSX_DEPLOYMENT_TARGET=13.0
    cmake --build "$work/build" --target sd-server -j 8
    cp "$work/build/bin/sd-server" "$out/"
    cp "$work/src/LICENSE" "$out/LICENSE-stable-diffusion.cpp"
    cp "$work/src/ggml/LICENSE" "$out/LICENSE-ggml"
    echo "$SD_TAG" > "$out/VERSION"
    rm -rf "$work"
    ;;
  *) echo "unknown platform $which"; exit 2;;
esac
ls -l "$out"

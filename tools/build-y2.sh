#!/usr/bin/env bash
# Cross build for the Y2 (armv7 hard float) in a local container: build-y2.sh --example NAME | --bin NAME
set -euo pipefail

case "${1:-}:${2:-}:$#" in
    --example:?*:2 | --bin:?*:2) kind=$1 name=$2 ;;
    *) echo "usage: build-y2.sh --example NAME | --bin NAME" >&2; exit 2 ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)
# One folder per checkout: Cargo names a crate's files the same in every worktree.
out=${CARGO_TARGET_DIR:-$root/tmp/target-own}/y2
mkdir -p "$out"
out=$(cd "$out" && pwd)
toolchain=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml")
# The glibc of the player's image (Y2Linux readme, "Main components").
image_glibc=2.44

# Ubuntu 24.04 and its cross compiler, as Y2Reborn's local cross build uses.
dockerfile="FROM ubuntu:24.04
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends ca-certificates curl gcc libc6-dev gcc-arm-linux-gnueabihf libc6-dev-armhf-cross
ENV PATH=/root/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain $toolchain -c rustfmt -c clippy -t armv7-unknown-linux-gnueabihf"
image=ponticello-y2:$(printf '%s' "$dockerfile" | shasum -a 256 | cut -c1-12)
docker image inspect "$image" >/dev/null 2>&1 || printf '%s\n' "$dockerfile" | docker build -t "$image" -

docker run --rm --name "ponticello-y2-$$" \
    -v "$root:/src:ro" -v "$out:/out" -v ponticello-y2-registry:/root/.cargo/registry -w /src \
    -e CARGO_TARGET_DIR=/out \
    -e CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER=arm-linux-gnueabihf-gcc \
    -e CC_armv7_unknown_linux_gnueabihf=arm-linux-gnueabihf-gcc \
    -e AR_armv7_unknown_linux_gnueabihf=arm-linux-gnueabihf-ar \
    -e CFLAGS_armv7_unknown_linux_gnueabihf='-mtune=cortex-a7 -mfpu=neon-vfpv4 -mfloat-abi=hard' \
    -e CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUSTFLAGS='-C target-cpu=cortex-a7 -C link-arg=-Wl,-z,relro,-z,now' \
    "$image" bash -euo pipefail -c '
        cargo build -j4 --release --locked --target armv7-unknown-linux-gnueabihf -p ponticello-sync "$1" "$2"
        dir=/out/armv7-unknown-linux-gnueabihf/release
        [ "$1" = --example ] && dir=$dir/examples
        needs=$(arm-linux-gnueabihf-readelf -V "$dir/$2" | grep -o "GLIBC_[0-9.]*" | sed s/GLIBC_// | sort -uV | tail -1)
        echo "$2: $(stat -c %s "$dir/$2") bytes, needs GLIBC $needs, the image has $3"
        [ "$(printf "%s\n%s\n" "$needs" "$3" | sort -V | tail -1)" = "$3" ] || { echo "newer than the image" >&2; exit 1; }
    ' build "$kind" "$name" "$image_glibc"

case $kind in
    --example) echo "$out/armv7-unknown-linux-gnueabihf/release/examples/$name" ;;
    --bin) echo "$out/armv7-unknown-linux-gnueabihf/release/$name" ;;
esac

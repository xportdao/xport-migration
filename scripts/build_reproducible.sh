#!/bin/sh
# Reproducible build of a contract's wasm in a pinned container.
#
# Builds from a clean export of a git revision (default HEAD), mounted at the fixed path /project,
# so the result does not depend on the working tree or on where the repository is checked out.
#
#   scripts/build_reproducible.sh [--update] [REVISION]
#
#   --update   copy the built artifacts into $CONTRACT/output/ (wasm, ABI, imports, kleversc)
#   CONTRACT   contract directory, default contract; contract-v2 for the vesting contract
#   PLATFORM   container platform, default linux/arm64: the platform of the committed artifact
set -eu

UPDATE=0
if [ "${1:-}" = "--update" ]; then UPDATE=1; shift; fi
REV="${1:-HEAD}"
CONTRACT="${CONTRACT:-contract}"
PLATFORM="${PLATFORM:-linux/arm64}"
ROOT="$(git rev-parse --show-toplevel)"
IMAGE="xport-migration-build:0.45.1-$(echo "$PLATFORM" | tr '/' '-')"
NAME="$(sed -n 's/^name = "\(.*\)"$/\1/p' "$ROOT/$CONTRACT/Cargo.toml" | head -1)"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
git -C "$ROOT" archive "$REV" "$CONTRACT" | tar -x -C "$WORK"

docker build --platform "$PLATFORM" -f "$ROOT/Dockerfile.build" -t "$IMAGE" "$ROOT" >&2
docker run --rm --platform "$PLATFORM" -v "$WORK/$CONTRACT":/project "$IMAGE" >&2

WASM="$WORK/$CONTRACT/output/$NAME.wasm"
echo "revision:    $(git -C "$ROOT" rev-parse "$REV")"
echo "contract:    $CONTRACT/output/$NAME.wasm"
echo "platform:    $PLATFORM"
echo "size:        $(wc -c < "$WASM" | tr -d ' ') bytes"
echo "blake2b-256: $(b2sum -l 256 "$WASM" | cut -d' ' -f1)"
echo "sha256:      $(shasum -a 256 "$WASM" | cut -d' ' -f1)"

if [ "$UPDATE" = 1 ]; then
    mkdir -p "$ROOT/$CONTRACT/output"
    cp "$WORK/$CONTRACT/output/$NAME".* "$ROOT/$CONTRACT/output/"
    echo "artifacts copied to $CONTRACT/output/"
fi

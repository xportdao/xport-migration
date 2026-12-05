#!/bin/sh
# Reproducible build of contract/output/xport-migration.wasm in a pinned container.
#
# Builds from a clean export of a git revision (default HEAD), mounted at the fixed path /project,
# so the result does not depend on the working tree or on where the repository is checked out.
#
#   scripts/build_reproducible.sh [--update] [REVISION]
#
#   --update   copy the built artifacts into contract/output/ (wasm, ABI, imports, kleversc)
#   PLATFORM   container platform, default linux/arm64: the platform of the committed artifact
set -eu

UPDATE=0
if [ "${1:-}" = "--update" ]; then UPDATE=1; shift; fi
REV="${1:-HEAD}"
PLATFORM="${PLATFORM:-linux/arm64}"
ROOT="$(git rev-parse --show-toplevel)"
IMAGE="xport-migration-build:0.45.1-$(echo "$PLATFORM" | tr '/' '-')"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
git -C "$ROOT" archive "$REV" contract | tar -x -C "$WORK"

docker build --platform "$PLATFORM" -f "$ROOT/Dockerfile.build" -t "$IMAGE" "$ROOT" >&2
docker run --rm --platform "$PLATFORM" -v "$WORK/contract":/project "$IMAGE" >&2

WASM="$WORK/contract/output/xport-migration.wasm"
echo "revision:    $(git -C "$ROOT" rev-parse "$REV")"
echo "platform:    $PLATFORM"
echo "size:        $(wc -c < "$WASM" | tr -d ' ') bytes"
echo "blake2b-256: $(b2sum -l 256 "$WASM" | cut -d' ' -f1)"
echo "sha256:      $(shasum -a 256 "$WASM" | cut -d' ' -f1)"

if [ "$UPDATE" = 1 ]; then
    cp "$WORK"/contract/output/xport-migration.* "$ROOT/contract/output/"
    echo "artifacts copied to contract/output/"
fi

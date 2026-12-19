#!/bin/sh
# Runs the veraPDF CLI from the Docker image in VERAPDF_IMAGE (CI pins it by digest).
# Mounts /tmp (where the tests write their files) and the current directory.
set -eu
: "${VERAPDF_IMAGE:?set VERAPDF_IMAGE, e.g. verapdf/cli:v1.30.4}"
exec docker run --rm -v /tmp:/tmp -v "$PWD:$PWD" -w "$PWD" "$VERAPDF_IMAGE" "$@"

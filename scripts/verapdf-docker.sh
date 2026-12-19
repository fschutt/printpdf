#!/bin/sh
# `verapdf` for machines without a veraPDF install: runs the veraPDF CLI image given in
# VERAPDF_IMAGE (CI pins it by digest). The files to check must be under /tmp (the tests write
# to std::env::temp_dir) or under the current directory, which are the two mounts.
set -eu
: "${VERAPDF_IMAGE:?set VERAPDF_IMAGE, e.g. verapdf/cli:v1.30.4}"
exec docker run --rm -v /tmp:/tmp -v "$PWD:$PWD" -w "$PWD" "$VERAPDF_IMAGE" "$@"

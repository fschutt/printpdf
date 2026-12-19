#!/usr/bin/env bash
# Validates hybrid e-invoices (ZUGFeRD / Factur-X / XRechnung PDFs) with the reference tools:
#
#   veraPDF   PDF/A-3b (ISO 19005-3), the container
#   Mustang   the ZUGFeRD / Factur-X rules: XMP vs. XML (BR-HYBRID-*), XSD, EN 16931 and
#             profile Schematron, arithmetic. Mustang only warns about PDF/A problems since
#             2.19, which is why veraPDF runs on its own.
#   KoSIT     the official XRechnung validator (Koordinierungsstelle für IT-Standards) with the
#             XRechnung configuration, on the XML extracted from the PDF. Profile xrechnung only.
#
# Usage:
#   scripts/validate-einvoice.sh fetch <tools-dir>
#       downloads the pinned Mustang CLI, KoSIT validator and XRechnung configuration and
#       checks their SHA-256 sums
#   scripts/validate-einvoice.sh check <tools-dir> <file.pdf> <en16931|xrechnung> <expected.xml>
#       runs the three validators; exits non-zero on the first failure
#
# Environment: JAVA (default: java), VERAPDF (default: verapdf; CI runs the Docker image).
set -euo pipefail

MUSTANG_VERSION=2.27.0
MUSTANG_URL="https://github.com/ZUGFeRD/mustangproject/releases/download/core-${MUSTANG_VERSION}/Mustang-CLI-${MUSTANG_VERSION}.jar"
MUSTANG_SHA256=731ec37f62048202ca28b0d05c4e66ec96363acd547ae0c39fec1d979a83bb70

KOSIT_VERSION=1.6.3
KOSIT_URL="https://repo1.maven.org/maven2/org/kosit/validator/${KOSIT_VERSION}/validator-${KOSIT_VERSION}-standalone.jar"
KOSIT_SHA256=799e64befca97d4080e03608c80b85dd5a5ecc5f4ae4f35d1116ec2855b9a7c9

# XRechnung 3.0.2, CEN Schematron 1.3.16
KOSIT_CONFIG_VERSION=2026-08-31
KOSIT_CONFIG_URL="https://github.com/itplr-kosit/validator-configuration-xrechnung/releases/download/v${KOSIT_CONFIG_VERSION}/xrechnung-3.0.2-validator-configuration-${KOSIT_CONFIG_VERSION}.zip"
KOSIT_CONFIG_SHA256=2530cd107c414511c5d0462ec10f886910395abfca820db82e83d70bf01221a8

JAVA=${JAVA:-java}
VERAPDF=${VERAPDF:-verapdf}

die() { echo "validate-einvoice: $*" >&2; exit 1; }

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

download() { # url sha256 target
    if [ -f "$3" ] && [ "$(sha256 "$3")" = "$2" ]; then return; fi
    curl -fsSL --retry 3 -o "$3.part" "$1"
    local got; got=$(sha256 "$3.part")
    [ "$got" = "$2" ] || die "checksum of $1 is $got, expected $2"
    mv "$3.part" "$3"
}

fetch() {
    local dir=$1
    mkdir -p "$dir/kosit-config"
    download "$MUSTANG_URL" "$MUSTANG_SHA256" "$dir/mustang.jar"
    download "$KOSIT_URL" "$KOSIT_SHA256" "$dir/kosit.jar"
    download "$KOSIT_CONFIG_URL" "$KOSIT_CONFIG_SHA256" "$dir/kosit-config.zip"
    if [ ! -f "$dir/kosit-config/scenarios.xml" ]; then
        (cd "$dir/kosit-config" && unzip -q -o ../kosit-config.zip)
    fi
    echo "tools in $dir: Mustang $MUSTANG_VERSION, KoSIT $KOSIT_VERSION, XRechnung configuration $KOSIT_CONFIG_VERSION"
}

check() {
    local dir=$1 pdf=$2 profile=$3 expected=$4
    [ -f "$pdf" ] || die "$pdf does not exist"
    [ -f "$dir/mustang.jar" ] || die "run '$0 fetch $dir' first"
    local work; work=$(mktemp -d)
    local name; name=$(basename "$pdf" .pdf)

    echo "== veraPDF (PDF/A-3b): $pdf"
    local status=0
    "$VERAPDF" --flavour 3b --format text "$pdf" > "$work/verapdf.txt" 2>&1 || status=$?
    cat "$work/verapdf.txt"
    if [ "$status" -ne 0 ] || ! grep -q '^PASS' "$work/verapdf.txt"; then
        die "veraPDF: $pdf is not PDF/A-3b"
    fi

    echo "== Mustang $MUSTANG_VERSION validate: $pdf"
    status=0
    (cd "$work" && "$JAVA" -jar "$dir/mustang.jar" --disable-file-logging --no-notices \
        --action validate --source "$(cd "$(dirname "$pdf")" && pwd)/$(basename "$pdf")") > "$work/mustang.xml" 2>&1 || status=$?
    grep -E '<summary|<error|<warning' "$work/mustang.xml" || true
    if [ "$status" -ne 0 ] || ! grep -q '<summary status="valid"/>' "$work/mustang.xml" || grep -q '<error' "$work/mustang.xml"; then
        cat "$work/mustang.xml"
        die "Mustang: $pdf is not a valid e-invoice"
    fi

    echo "== Mustang extract: the embedded XML is the one that went in"
    local extracted="$work/$name.xml"
    (cd "$work" && "$JAVA" -jar "$dir/mustang.jar" --disable-file-logging --action extract \
        --source "$(cd "$(dirname "$pdf")" && pwd)/$(basename "$pdf")" --out "$extracted") > "$work/extract.txt" 2>&1 \
        || { cat "$work/extract.txt"; die "Mustang could not extract the XML of $pdf"; }
    cmp "$extracted" "$expected" || die "the XML in $pdf differs from $expected"

    if [ "$profile" = "xrechnung" ]; then
        echo "== KoSIT $KOSIT_VERSION, XRechnung configuration $KOSIT_CONFIG_VERSION"
        (cd "$work" && "$JAVA" -jar "$dir/kosit.jar" -s "$dir/kosit-config/scenarios.xml" \
            -r "$dir/kosit-config" -o "$work" "$extracted") || die "KoSIT rejects the XRechnung in $pdf"
    fi
    rm -rf "$work"
    echo "OK: $pdf ($profile)"
}

case "${1:-}" in
    fetch) [ $# -eq 2 ] || die "usage: $0 fetch <tools-dir>"; fetch "$2" ;;
    check) [ $# -eq 5 ] || die "usage: $0 check <tools-dir> <file.pdf> <en16931|xrechnung> <expected.xml>"; check "$2" "$3" "$4" "$5" ;;
    *) die "usage: $0 fetch <tools-dir> | check <tools-dir> <file.pdf> <en16931|xrechnung> <expected.xml>" ;;
esac

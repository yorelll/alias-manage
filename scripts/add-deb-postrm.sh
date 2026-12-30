#!/usr/bin/env bash
# Inject the hint-only deb postrm into a Tauri-built .deb package.
#
# Tauri's deb bundler has no postrm configuration, so the prerelease workflow
# repackages the produced .deb with packaging/deb/postrm in DEBIAN/.
# Usage: scripts/add-deb-postrm.sh <path-to.deb> [postrm-source]
set -euo pipefail

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  echo "usage: $0 <path-to.deb> [postrm-source]" >&2
  exit 2
fi

DEB="$1"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
POSTRM="${2:-$SCRIPT_DIR/../packaging/deb/postrm}"

if [ ! -f "$DEB" ]; then
  echo "deb not found: $DEB" >&2
  exit 1
fi
if [ ! -f "$POSTRM" ]; then
  echo "postrm source not found: $POSTRM" >&2
  exit 1
fi
if ! command -v dpkg-deb >/dev/null 2>&1; then
  echo "dpkg-deb is required to add the postrm script" >&2
  exit 1
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
dpkg-deb -R "$DEB" "$WORK/pkg"
install -m 0755 "$POSTRM" "$WORK/pkg/DEBIAN/postrm"
dpkg-deb --build "$WORK/pkg" "$WORK/repacked.deb" >/dev/null
mv "$WORK/repacked.deb" "$DEB"
echo "added postrm to $DEB"

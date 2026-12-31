#!/bin/sh
# Installs TextForge from the extracted archive.
#   ./install.sh                     for the current user, into ~/.local
#   sudo PREFIX=/usr/local ./install.sh   for everyone
#   ./install.sh --uninstall         removes it again, with the same PREFIX
set -eu

prefix="${PREFIX:-$HOME/.local}"
id=io.github.ztxkk.TextForge
here=$(cd "$(dirname "$0")" && pwd)

if [ "${1:-}" = --uninstall ]; then
    rm -f "$prefix/bin/textforge" \
        "$prefix/share/applications/$id.desktop" \
        "$prefix/share/metainfo/$id.metainfo.xml" \
        "$prefix/share/icons/hicolor/scalable/apps/$id.svg" \
        "$prefix/share/icons/hicolor/256x256/apps/$id.png"
    echo "TextForge was removed. Settings are still in ~/.config/textforge."
else
    install -Dm755 "$here/textforge" "$prefix/bin/textforge"
    install -Dm644 "$here/$id.metainfo.xml" "$prefix/share/metainfo/$id.metainfo.xml"
    install -Dm644 "$here/textforge.svg" "$prefix/share/icons/hicolor/scalable/apps/$id.svg"
    install -Dm644 "$here/textforge.png" "$prefix/share/icons/hicolor/256x256/apps/$id.png"
    # The full path works even if the folder is not in PATH.
    mkdir -p "$prefix/share/applications"
    sed "s|^Exec=textforge|Exec=\"$prefix/bin/textforge\"|" "$here/$id.desktop" >"$prefix/share/applications/$id.desktop"
    chmod 644 "$prefix/share/applications/$id.desktop"
    echo "TextForge was installed to $prefix/bin/textforge."
fi

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$prefix/share/applications" || true
fi

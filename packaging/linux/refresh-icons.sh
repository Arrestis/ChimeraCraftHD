#!/bin/sh
# Runs after ChimeraCraft is installed, updated or removed: tells the
# desktop to re-read its icons and menu entries, so the program picture
# shows up straight away. Missing tools and failures are ignored.
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
exit 0

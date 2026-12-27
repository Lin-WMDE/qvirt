#!/bin/sh
# Prints the text of a release: its notes and the checksums of its packages.
#   notes.sh <version> <directory with the packages alone>
set -eu

here=$(dirname "$0")
cat "$here/notes/$1.md"
printf '\n**SHA256**\n\n'
cd "$2"
sha256sum -- * | sed 's/^/    /'

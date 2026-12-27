#!/bin/sh
# Prints the text of a release: its notes and the checksums of its packages.
#   notes.sh <version> <directory with the packages alone>
set -eu

# Before the first word, so that a file it cannot read stops it.
sums=$(cd "$2" && sha256sum -- *)
cat "$(dirname "$0")/notes/$1.md"
printf '\n**SHA256**\n\n'
printf '%s\n' "$sums" | sed 's/^/    /'

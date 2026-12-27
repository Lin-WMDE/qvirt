#!/bin/sh
# Prints the text of a release: its notes and the checksums of its packages. {qvirt-gtk.rpm} in the
# notes is the name of the file of that package.
#   notes.sh <version> <directory with the packages alone>
set -eu

# Before the first word, so that a file it cannot read stops it.
sums=$(cd "$2" && sha256sum -- *)
text=$(cat "$(dirname "$0")/notes/$1.md")
for file in "$2"/*; do
    file=${file##*/}
    case $file in
    *.rpm) package=${file%-*-*}.rpm ;;
    *.deb) package=${file%%_*}.deb ;;
    *) continue ;;
    esac
    text=$(printf '%s\n' "$text" | sed "s/{$package}/$file/g")
done
if printf '%s\n' "$text" | grep -Eo '\{[a-z-]+\.(rpm|deb)\}' >&2; then
    echo "notes.sh: no such packages in $2" >&2
    exit 1
fi
printf '%s\n' "$text"
printf '\n**SHA256**\n\n'
printf '%s\n' "$sums" | sed 's/^/    /'

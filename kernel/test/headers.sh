#!/bin/sh
# Builds the module for every kernel whose headers are installed here, in a directory of its own. A
# warning counts as an error. Loads nothing.
set -eu
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
built=
for headers in /lib/modules/*/build /usr/src/kernels/* /usr/src/linux-*-obj/x86_64/default; do
  [ -e "$headers/Makefile" ] || continue
  echo "== $headers"
  rm -rf "${work:?}/module"
  mkdir "$work/module"
  cp omenhub.c Makefile "$work/module"
  make -C "$work/module" KDIR="$headers" KCFLAGS=-Werror
  [ -s "$work/module/omenhub.ko" ]
  built=yes
done
[ "$built" ] || { echo "there are no headers here" >&2; exit 1; }

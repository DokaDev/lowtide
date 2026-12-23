#!/usr/bin/env bash
# no-demo.sh <binary>: fails unless this is the real lowtide. The demo build (the feature `demo`)
# shows a simulated Mac and carries a fixed marker, which no shipped binary may have in it. ci.yml
# runs this on a demo build too, so that it cannot pass for want of anything to find.
set -euo pipefail

bin=${1:?usage: no-demo.sh <binary>}
marker=LOWTIDE-DEMO-BUILD

version=$("$bin" --version)
# grep says 1 when the marker is not there, and more when it could not look.
found=0
grep -qaF "$marker" "$bin" || found=$?
case $found in
  0)
    echo "$bin is a demo build: it has $marker in it" >&2
    exit 1
    ;;
  1) echo "$bin is the real lowtide ($version)" ;;
  *)
    echo "cannot search $bin" >&2
    exit "$found"
    ;;
esac

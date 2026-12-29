#!/bin/sh
# Teaches small-tiles to play on any board, in two parts, each with its final
# matches. First it learns to see the original map from its inputs instead of
# knowing it by heart (big/anymap.py, START_HOURS, 0.5): nets/small-maps-start.
# Then it practises on the five real boards, 16% of the games each, and 20% on
# random ones (big/live.py, HOURS, 4): nets/small-maps. To pause the second: a
# file `pause` in nets/small-maps; the same command goes on from there.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
P=big/.venv/Scripts/python.exe; X="--exe big/big-maps.exe"; T=nets/small-tiles/final.pt
S=nets/small-maps-start; O=nets/small-maps; B=D:/hexterra/boards/random-1.bin
[ -f $B ] || big/big-maps.exe boards $B --count 102000 --seed 1 --threads 9 || exit 1

# match NET RIVAL [options]: one look, 6 games per setup, tiles and landscapes
match() {
  $P big/match.py "$@" --helper nets/run3/stopped.net $X --own 1 --seed 47 2>&1 | grep -v "W12\|^\[W\|^W0"
}
new="--extra-tiles --landscapes"
if [ ! -f $S/final.pt ]; then
  $P big/anymap.py $T $S --stock D:/hexterra/positions/small-tiles/for-training-small-tiles $X --hours ${START_HOURS:-0.5} >> $S.log 2>&1 || { echo "FAILED, see $S.log"; exit 1; }
  { echo "== against small-tiles, one look, $(date +%H:%M)"
    echo "-- original, base game"; match $S/final.pt $T --setups 300
    echo "-- original, tiles and landscapes"; match $S/final.pt $T --setups 300 $new
    for m in fire-ice-1 fire-ice-2 loon-lakes fjords; do echo "-- $m, tiles and landscapes"; match $S/final.pt $T --setups 100 $new --map $m; done
  } >> $S.log
fi
[ -n "$ONLY_START" ] && exit 0
[ -f $O/final.pt ] || $P big/live.py $S/final.pt $O $X --boards $B --random 0.2 --hours ${HOURS:-4} $MORE >> $O.log 2>&1 || { echo "FAILED, see $O.log"; exit 1; }
[ -f $O/final.pt ] || { tail -3 $O.log; exit 0; }
{ echo "== against small-maps-start, which never saw another board, one look, $(date +%H:%M)"
  echo "-- original, base game"; match $O/final.pt $S/final.pt --setups 300
  echo "-- original, tiles and landscapes"; match $O/final.pt $S/final.pt --setups 300 $new
  for m in fire-ice-1 fire-ice-2 loon-lakes fjords; do echo "-- $m, tiles and landscapes"; match $O/final.pt $S/final.pt --setups 200 $new --map $m; done
  echo "-- random boards it never practised on, tiles and landscapes"; match $O/final.pt $S/final.pt --setups 600 $new --boards $B
  echo "== against small-tiles, original, base game"; match $O/final.pt $T --setups 300
  echo "== against small-tiles, original, tiles and landscapes"; match $O/final.pt $T --setups 300 $new
  date; } >> $O.log
tail -32 $O.log

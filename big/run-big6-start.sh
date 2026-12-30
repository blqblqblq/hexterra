#!/bin/sh
# Teaches big5 to see the original map from its inputs instead of knowing it by
# heart, and gives it the inputs for the extra tiles and landscapes, where it
# copies small-tiles: nets/big6-start, with its matches. Needs the whole card.
# After that small-maps goes on making games for big6 until a file `stop`.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
P=big/.venv/Scripts/python.exe; O=nets/big6-start; B=nets/big5/final.pt; T=nets/small-tiles/final.pt; M=nets/small-maps/final.pt
match() { $P big/match.py "$@" --helper nets/run3/stopped.net --exe big/big-maps.exe --seed 53 2>&1 | grep -v "W12\|^\[W\|^W0"; }
new="--extra-tiles --landscapes"
[ -f $O/final.pt ] || $P big/anymap.py $B $O --new-from $T --stock D:/hexterra/positions/small-tiles/for-training-small-tiles \
  --hours ${HOURS:-2} --batch 512 --choose 256 --report 5 >> $O.log 2>&1 || { echo "FAILED, see $O.log"; exit 1; }
{ echo "== one look, $(date +%H:%M)"
  echo "-- against big5, original, base game"; match $O/final.pt $B --own 1 --setups 200
  echo "-- against big5, the same with its own 4"; match $O/final.pt $B --own 4 --setups 150
  echo "-- against small-tiles, original, tiles and landscapes"; match $O/final.pt $T --own 1 --setups 200 $new
  echo "-- against small-maps, fjords, tiles and landscapes"; match $O/final.pt $M --own 1 --setups 100 $new --map fjords
  date; } >> $O.log
sh big/run-small-maps-games.sh

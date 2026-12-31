#!/bin/sh
# Trains small3 fully, from the best of its first versions (START), on their
# common stock and on the games that this one played itself
# (`run-small3-more-games.sh`): HOURS, 4. A third of what it learns is what big6
# thinks now, a third what it thinks one move later and a third the real result.
# Then the final matches, against small-maps, the version it began as and big6.
# To pause: a file `pause` in nets/small3; the same command goes on from there. The log is
# nets/small3-full.log, as nets/small3.log is of an older network (`small3.sh`).
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
P=big/.venv/Scripts/python.exe; O=nets/small3; L=nets/small3-full.log; S=${START:-nets/small3-real}; M=nets/small-maps/final.pt
R=D:/hexterra/boards/random-1.bin; C=${CLIMB:-$LOCALAPPDATA/Temp/hexterra/release/examples/climb.exe}; D=D:/hexterra/positions
quiet() { grep -v "W12\|^\[W\|^W0"; }
match() { $P big/match.py $O/final.pt $M --helper nets/run3/stopped.net --exe big/big-styles.exe --seed 85 "$@" 2>&1 | quiet; }
[ -f $O/final.pt ] || $P big/lessons.py $S/final.pt $O --stock $D/small-maps/for-training-small3 $D/$(basename $S)/for-training-small3 \
  --exe big/big-styles.exe --mix ${MIX:-1,1,1} --hours ${HOURS:-4} --every 60 >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; exit 1; }
[ -f $O/final.pt ] || exit 0
new="--extra-tiles --landscapes"
{ for own in 1 4; do
    echo "== against small-maps, own $own, $(date +%H:%M)"
    echo "-- original, base game"; match --own $own --setups 200
    for m in original fire-ice-1 fire-ice-2 loon-lakes fjords; do echo "-- $m, tiles and landscapes"; match --own $own --setups 200 $new --map $m; done
    echo "-- random boards it never practised on, tiles and landscapes"; match --own $own --setups 300 $new --boards $R
  done
  for own in 1 4; do for where in "" "--boards $R"; do
    echo "== one table, own $own, auction, ${where:-original}, $(date +%H:%M)"
    $P big/party.py $O/final.pt,look=$own $S/final.pt,look=$own $M,look=$own nets/big6/final.pt,look=$own $new --auction --setups 600 --strongholds $where 2>&1 | quiet
  done; done
  $C 100 $O/final.pt 2>&1 | grep -v "^game\|W12"; date; } >> $L

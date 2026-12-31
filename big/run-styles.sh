#!/bin/sh
# Networks with their own style, to play against (the user, 31 Dec): each goes on
# from START for HOURS on its own games, in which everyone has the goal of that
# style (`Taste`). "plain" is the same training with the usual goal: what a style
# costs is the difference with that one, not with START. Nobody is reminded of
# START, which would pull a style back. A style NAME:GOAL ends in nets/style-NAME.
# To pause: a file `pause` in that folder; the same command goes on from there.
# Afterwards all sit at one table with START, each with its own goal.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
P=big/.venv/Scripts/python.exe; S=${START:-nets/small3/final.pt}; B=D:/hexterra/boards/random-1.bin
STYLES=${STYLES:-plain: towns:town=5 areas:area=1.5 winner:win=0.6 leader:strong=10}
for x in $STYLES; do
  O=nets/style-${x%%:*}; goal=${x#*:}
  [ -f $O/final.pt ] || $P big/live.py $S $O --games D:/hexterra/positions/$(basename $O)/for-training-$(basename $O) \
    --exe big/big-styles.exe --boards $B --random 0.2 --remind 0 --starts 0.75 --taste "$goal" --hours ${HOURS:-1.1} --every 999 >> $O.log 2>&1 \
    || { echo "TRAINING FAILED" >> $O.log; tail -5 $O.log; exit 1; }
  [ -f $O/final.pt ] || exit 0
done
for own in 1 4; do for where in "" "--boards $B"; do
  set -- $S,look=$own
  for x in $STYLES; do set -- "$@" nets/style-${x%%:*}/final.pt,look=$own$(echo "${x#*:}" | sed 's/^./,&/'); done
  echo "== styles, own $own, auction, tiles and landscapes, ${where:-original}, $(date +%H:%M)"
  $P big/party.py "$@" --auction --extra-tiles --landscapes --setups ${SETUPS:-900} $where 2>&1 | grep -v W12
done; done >> nets/results/styles.txt

#!/bin/sh
# A new network against the fixed group of older ones (the user, 31 Dec), some two
# hours, no training. First tables with an auction, extra tiles and landscapes; then the base
# game on the original map, also against networks that know only that. Then the
# disagreement test: who was right in the saved games of the board where a network
# wanted another move than the person. NEW and OLD judge the same moments, and each of
# them plays all of them out once, so that neither is the only referee.
#     sh big/run-group.sh            NEW=nets/small4/final.pt OLD=... sh big/run-group.sh
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
P=big/.venv/Scripts/python.exe; B=D:/hexterra/boards/random-1.bin
NEW=${NEW:-nets/small3/final.pt}; OLD=${OLD:-nets/small-maps/final.pt}; N=$(basename "$(dirname "$NEW")")
GROUP=${GROUP:-small3-now small3-later small3-both small3-real small-maps big6}
BASE=${BASE:-small-maps small2-full big6 big5 big4}
OUT=nets/results/$N-group.txt
table() { # own, names, options
  own=$1 names=$2; shift 2
  set -- $(for x in $names; do echo nets/$x/final.pt,look=$own; done) "$@"
  $P big/party.py $NEW,look=$own "$@" --auction --setups ${SETUPS:-900} 2>&1 | grep -v W12
}
for own in 1 4; do
  for where in "" "--boards $B"; do
    echo "== $N and the group, own $own, auction, tiles and landscapes, ${where:-original}, $(date +%H:%M)"
    table $own "$GROUP" --extra-tiles --landscapes $where
  done
  echo "== $N and older ones, own $own, auction, base game, original, $(date +%H:%M)"
  table $own "$BASE"
done >> $OUT
# `cargo build --release --example disagree` makes this one.
D="${CARGO_TARGET_DIR:-$LOCALAPPDATA/Temp/hexterra}/release/examples/disagree.exe"
GAMES=$(ls games/*.json | grep -v 2026-12-30-dwarves.json)
for player in $OLD $NEW; do for first in $OLD $NEW; do
  [ $first = $NEW ] && second=$OLD || second=$NEW
  f=nets/results/disagree-$N-$(basename "$(dirname $first)")-moments-$(basename "$(dirname $player)")-plays.txt
  "$D" 300 1 $player $first,$second,nets/big6/final.pt $GAMES > $f 2> $f.log; tail -1 $f.log
done; done
echo "done $(date +%H:%M)" >> $OUT

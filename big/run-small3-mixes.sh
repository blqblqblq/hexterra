#!/bin/sh
# Compares what small3 can learn from, an hour each on the same stock (see
# `lessons.py`): how big6 judges a position now, the same after the best move
# from there, half of both, and a third of both and of the real results. Each
# plays matches against small-maps, and `climb` tells whether what it expects
# still rises during a game. Needs the whole card.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
S=${STOCK:-D:/hexterra/positions/small-maps/for-training-small3}; P=big/.venv/Scripts/python.exe; M=nets/small-maps/final.pt
R=D:/hexterra/boards/random-1.bin; C=${CLIMB:-$LOCALAPPDATA/Temp/hexterra/release/examples/climb.exe}
match() { $P big/match.py $1 $M --helper nets/run3/stopped.net --exe big/big-lessons.exe --seed 83 --setups ${SETUPS:-150} --extra-tiles --landscapes --own $2 $3 $4 2>&1 | grep -v "W12\|^\[W\|^W0"; }
for x in ${MIXES:-now:1,0,0 later:0,1,0 both:1,1,0 real:1,1,1}; do
  O=nets/small3-${x%%:*}; L=$O.log
  [ -f $O/final.pt ] || $P big/lessons.py $M $O --stock $S --mix ${x##*:} --hours ${HOURS:-1} --every 90 >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; exit 1; }
  [ -f $O/final.pt ] || exit 0
  { echo "== matches against small-maps, tiles and landscapes, $(date +%H:%M)"
  for own in 1 4; do match $O/final.pt $own; match $O/final.pt $own --boards $R; done
  $C ${GAMES:-100} $O/final.pt 2>&1 | grep -v "^game\|W12"; date; } >> $L
done

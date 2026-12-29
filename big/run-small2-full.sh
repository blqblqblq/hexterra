#!/bin/sh
# Trains small2-full for 2 hours, going on from small1. Like run-small2.sh, but
# options are worth what big5 thinks of the positions after them (`--full`).
# And 80% is learned from its own games, which are better than the others.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
D=D:/hexterra/positions; P=big/.venv/Scripts/python.exe; H=nets/run3/stopped.net; B=nets/big5/final.pt; S=nets/small1/final.pt
O=${OUT:-nets/small2-full}; L=$O.log; N=$O/final.pt; X="--exe big/big-full.exe"
[ -f $B ] || { echo "big5 is not ready"; exit 1; }
# Folders of its own: in small1's everything is judged by big4.
[ -f $N ] || $P big/small.py $B $O --weights $S --dim 128 --layers 4 --heads 4 --rate 1e-3 --own-from 0 --full \
  --own-share 0.8 --tables 384 --own-tables 12288 --asks 50,10 --start 40000 \
  --helped $D/teacher-run3/for-training-small2-full --own $D/small2/for-training-small2-full \
  --players $H,nets/run2/final.net $X --hours ${HOURS:-2} $MORE >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; tail -5 $L; exit 1; }
[ -f $N ] || { tail -3 $L; exit 0; }
{ echo "== final matches, one look, $(date +%H:%M)"
$P big/match.py $N $S --helper $H $X --setups 300 --own 1 --seed 44
$P big/match.py $N nets/small2/final.pt --helper $H $X --setups 300 --own 1 --seed 46
$P big/match.py $N $B --helper $H $X --setups 300 --own 1 --seed 45
$P big/match.py $N nets/run2/final.net --helper $H $X --setups 300 --own 1 --seed 42
date; } 2>&1 | grep -v W12 >> $L
tail -8 $L

#!/bin/sh
# Teaches small2-full the extra tiles, the special landscapes and both turn
# orders, by playing itself and learning at the same time, then plays the final
# matches. HOURS (2) is the whole length. To pause: a file `pause` in
# nets/small-tiles; the same command goes on from there.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
P=big/.venv/Scripts/python.exe; H=nets/run3/stopped.net; S=nets/small2-full/final.pt; X="--exe big/big-tiles.exe"
O=${OUT:-nets/small-tiles}; L=$O.log; N=$O/final.pt
[ -f $N ] || $P big/live.py $S $O $X --hours ${HOURS:-2} $MORE >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; tail -5 $L; exit 1; }
[ -f $N ] || { tail -3 $L; exit 0; }
{ echo "== final matches, one look, $(date +%H:%M)"
for what in "" "--clockwise" "--extra-tiles" "--landscapes" "--extra-tiles --landscapes"; do
  echo "-- ${what:-base game}"
  $P big/match.py $N $S --helper $H $X --setups 300 --own 1 --seed 47 $what
done
date; } 2>&1 | grep -v W12 >> $L
tail -17 $L

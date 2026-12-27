#!/bin/sh
# Trains nets/big3-openings: an hour from big3, to get the stronghold in round 1 right.
# Run it again after a pause. To pause: create the file nets/big3-openings/pause
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
P=big/.venv/Scripts/python.exe; L=nets/big3-openings.log; T=nets/run3/stopped.net; N=nets/big3-openings/final.pt; B=nets/big3/final.pt
[ -f nets/big3-openings/latest.pt ] && MORE="--resume nets/big3-openings/latest.pt"
[ -f $N ] || $P big/train.py --teacher $T --from $B --out nets/big3-openings \
  --positions D:/hexterra/positions/big3-openings/for-training-big3-openings --teacher-positions D:/hexterra/positions/teacher-run3/for-training-big3-openings --hours 1 --rate 5e-4 --keep 27 --start 500000 \
  --openings 0.5 --solo 0.6 --solo-mix 0.4 \
  --choose 128 --look 3 --look-from 0 --every 30 $MORE >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; tail -5 $L; exit 1; }
[ -f $N ] || { tail -3 $L; exit 0; }
{ echo "== final matches, instinct only, $(date +%H:%M)"
$P big/match.py $N $B --helper $T --setups 300 --seed 35 --own 4
$P big/match.py $N nets/big2/final.pt --helper $T --setups 200 --seed 34 --own 4
$P big/match.py $N nets/run2/final.net --helper $T --setups 200 --seed 31
date; } >> $L 2>&1; tail -9 $L

#!/bin/sh
# Trains nets/big3 (big2, with choosing in one look) and plays the final
# matches. Run it again after a pause. To pause: create the file nets/big3/pause
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
P=big/.venv/Scripts/python.exe; L=nets/big3.log; T=nets/run3/stopped.net; N=nets/big3/final.pt
[ -f nets/big3/latest.pt ] && MORE="--resume nets/big3/latest.pt"
[ -f $N ] || $P big/train.py --teacher $T --from nets/big2/final.pt --out nets/big3 \
  --positions D:/hexterra/positions/big3/for-training-big3 --teacher-positions D:/hexterra/positions/teacher-run3/for-training-big3 --hours 8 --rate 1e-3 --keep 27 --start 500000 \
  --area 2 --fade 0.35 0.8 --openings 0.2 --solo 0.45 --solo-mix 0.25 \
  --choose 128 --look 3 --look-from 0.1 --every 80 $MORE >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; tail -5 $L; exit 1; }
[ -f $N ] || { tail -3 $L; exit 0; }
{ echo "== final matches, instinct only, $(date +%H:%M)"
$P big/match.py $N nets/run2/final.net --helper $T --setups 200 --seed 31
$P big/match.py $N nets/big2/final.pt --helper $T --setups 300 --seed 34
$P big/match.py $N nets/big2/final.pt --helper $T --setups 300 --seed 34 --own 4
$P big/match.py $N nets/big2/final.pt --helper $T --setups 300 --seed 34 --own 1
date; } >> $L 2>&1; tail -12 $L

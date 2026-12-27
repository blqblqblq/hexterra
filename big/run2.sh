#!/bin/sh
# Trains nets/big2 and plays the final matches. Run it again after a pause.
# To pause: create the file nets/big2/pause
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
P=big/.venv/Scripts/python.exe; L=nets/big2.log; T=nets/run3/stopped.net
[ -f nets/big2/latest.pt ] && MORE="--resume nets/big2/latest.pt"
$P big/train.py --teacher $T --from nets/big1/final.pt --out nets/big2 \
  --positions D:/hexterra/positions/big2/for-training-big2 --teacher-positions D:/hexterra/positions/teacher-run3/for-training-big2 --hours 8 --rate 1e-3 --keep 27 --start 500000 \
  --area 2 --solo 0.4 --solo-mix 0.1 $MORE >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; tail -5 $L; exit 1; }
[ -f nets/big2/final.pt ] || { tail -3 $L; exit 0; }
{ echo "== final matches, instinct only, $(date +%H:%M)"
$P big/match.py nets/big2/final.pt nets/run2/final.net --helper $T --setups 300 --seed 31
$P big/match.py nets/big2/final.pt nets/big1/final.pt --helper $T --setups 300 --seed 32
$P big/match.py nets/big2/final.pt nets/big1/final.pt --helper $T --setups 60 --seed 33 --top 0
date; } >> $L 2>&1; tail -12 $L

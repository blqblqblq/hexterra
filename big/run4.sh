#!/bin/sh
# Trains nets/big4, going on from big3, and plays the final matches. Run it
# again after a pause. To pause: create the file nets/big4/pause
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
D=D:/hexterra/positions; P=big/.venv/Scripts/python.exe; L=nets/big4.log; T=nets/run3/stopped.net; N=nets/big4/final.pt; B=nets/big3/final.pt
[ -f nets/big4/latest.pt ] && MORE="--resume nets/big4/latest.pt"
[ -f $N ] || $P big/train.py --teacher $T --from $B --out nets/big4 \
  --positions $D/big4/for-training-big4 --teacher-positions $D/teacher-run3/for-training-big4 \
  --stock $D/big3/for-training-big4 --hours ${HOURS:-8} --rate 1e-3 --keep 27 --start 200000 \
  --openings 0.25 --again 0.15 --solo 0.5 --solo-mix 1 --solo-least 0.3 --pool 1000000 --solo-pool 2200000 \
  --choose 128 --look 3 --look-from 0 --every 80 $MORE >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; tail -5 $L; exit 1; }
[ -f $N ] || { tail -3 $L; exit 0; }
# A third of the size; Windows reads the files as before.
for f in big4 teacher-run3; do
  MSYS_NO_PATHCONV=1 compact.exe /c /i /q /exe:xpress16k "D:\\hexterra\\positions\\$f\\for-training-big4\\*" > /dev/null
done
{ echo "== final matches, instinct only, $(date +%H:%M)"
$P big/match.py $N $B --helper $T --setups 300 --seed 35 --own 4
$P big/match.py $N $B --helper $T --setups 300 --seed 35 --own 1
$P big/match.py $N nets/big2/final.pt --helper $T --setups 300 --seed 34 --own 4
$P big/match.py $N nets/run2/final.net --helper $T --setups 200 --seed 31
date; } >> $L 2>&1; tail -12 $L

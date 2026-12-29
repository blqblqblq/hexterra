#!/bin/sh
# Trains nets/big5, going on from big4, on small1's games alone, and plays the
# final matches. Run it again after a pause. To pause: create nets/big5/pause
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
D=D:/hexterra/positions; P=big/.venv/Scripts/python.exe; T=nets/run3/stopped.net; B=nets/big4/final.pt; E=big/big-games.exe
O=${OUT:-nets/big5}; L=$O.log; N=$O/final.pt
[ -f $O/latest.pt ] && MORE="--resume $O/latest.pt"
[ -f $N ] || $P big/train.py --exe $E --teacher $T --from $B --out $O --only-stock --order \
  --stock $D/small1/for-training-big5 --hours ${HOURS:-8} --rate 1e-3 --pool 2000000 --start 1900000 \
  --choose 128 --choose-pool 1200000 --every ${EVERY:-80} --report ${REPORT:-5} --setups ${SETUPS:-60} $MORE >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; tail -5 $L; exit 1; }
[ -f $N ] || { tail -3 $L; exit 0; }
[ -n "$TEST" ] && { tail -4 $L; exit 0; }
{ echo "== final matches, instinct only, $(date +%H:%M)"
$P big/match.py $N $B --exe $E --helper $T --setups 300 --seed 35 --own 4
$P big/match.py $N $B --exe $E --helper $T --setups 300 --seed 35 --own 1
$P big/match.py $N nets/small1/final.pt --exe $E --helper $T --setups 300 --seed 36 --own 1
$P big/match.py $N nets/run2/final.net --exe $E --helper $T --setups 200 --seed 31
date; } >> $L 2>&1; grep -v W12 $L | tail -12

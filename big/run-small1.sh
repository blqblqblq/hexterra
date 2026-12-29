# Trains small1 for 8 hours to do what big4 would, then plays the final
# matches. Goes on after a pause (a file `pause` in nets/small1).
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
P=big/.venv/Scripts/python.exe; H=nets/run3/stopped.net; L=nets/small1.log; N=nets/small1/final.pt; X="--exe big/big-copy.exe"
[ -f $N ] || $P big/small.py nets/big4/final.pt nets/small1 --dim 128 --layers 4 --heads 4 \
  --players $H,nets/run2/final.net $X --hours ${HOURS:-8} $MORE >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; tail -5 $L; exit 1; }
[ -f $N ] || { tail -3 $L; exit 0; }
{ echo "== final matches, one look, $(date +%H:%M)"
$P big/match.py $N $H --helper $H $X --setups 300 --own 1 --seed 41
$P big/match.py $N nets/run2/final.net --helper $H $X --setups 300 --own 1 --seed 42
$P big/match.py $N nets/big4/final.pt --helper $H $X --setups 300 --own 1 --seed 43
date; } 2>&1 | grep -v W12 >> $L
tail -8 $L

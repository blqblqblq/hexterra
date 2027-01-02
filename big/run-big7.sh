#!/bin/sh
# Trains nets/big7, going on from big6, on small3's games (`run-big7-games.sh`), and
# plays the final matches. New: inputs for how strong towns are and who can found one
# (`--towns`). Run it again after a pause. To pause: create nets/big7/pause
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
D=D:/hexterra/positions/small3; P=big/.venv/Scripts/python.exe; T=nets/run3/stopped.net; X="--exe big/big-towns.exe"
B=nets/big6/final.pt; M=nets/small3/final.pt; O=${OUT:-nets/big7}; L=$O.log; N=$O/final.pt; R=D:/hexterra/boards/random-1.bin
[ -f $O/latest.pt ] && MORE="$MORE --resume $O/latest.pt"
[ -f $N ] || $P big/train.py $X --teacher $T --from $B --towns --beat $M --out $O --only-stock --boards $R \
  --stock $D/for-training-big7 $D/for-training-big7-people --hours ${HOURS:-8} --rate ${RATE:-7e-4} --batch ${BATCH:-512} --pool ${POOL:-1700000} --start ${START:-1600000} \
  --choose 128 --choose-pool ${CHOICES:-900000} --remind ${REMIND:-5} --every ${EVERY:-120} --report ${REPORT:-20} --setups ${SETUPS:-60} $MORE >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; tail -5 $L; exit 1; }
[ -f $N ] || { tail -3 $L; exit 0; }
[ -n "$TEST" ] && { tail -4 $L; exit 0; }
match() { $P big/match.py $N "$@" --helper $T $X --seed 61 2>&1 | grep -v "W12\|^\[W\|^W0"; }
new="--extra-tiles --landscapes"
{ for k in 4 1; do
  echo "== own $k, $(date +%H:%M)"
  for A in $B $M; do
    echo "-- against $A, original, base game"; match $A --own $k --setups 200
    echo "-- against $A, original, tiles and landscapes"; match $A --own $k --setups 200 $new
    echo "-- against $A, new random boards, tiles and landscapes"; match $A --own $k --setups 300 $new --boards $R
  done
  for where in "" "--boards $R"; do
    echo "== one table, own $k, auction, ${where:-original}, $(date +%H:%M)"
    $P big/party.py $N,look=$k $B,look=$k $M,look=$k nets/small-maps/final.pt,look=$k $X $new --auction --setups 600 $where 2>&1 | grep -v "W12\|^W0"
  done
done; date; } >> $L
tail -45 $L

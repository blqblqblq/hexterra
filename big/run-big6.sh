#!/bin/sh
# Trains nets/big6, going on from big6-start, on small-maps' games on all maps
# (those it made for this, those it learned from itself, and those that go on
# from games of people), and plays the final matches. Stop the making of games first: a file `stop` in
# D:/hexterra/positions/small-maps/for-training-big6. Run it again after a
# pause. To pause: create nets/big6/pause
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
D=D:/hexterra/positions/small-maps; P=big/.venv/Scripts/python.exe; T=nets/run3/stopped.net; X="--exe big/big-maps.exe"
B=nets/big6-start/final.pt; M=nets/small-maps/final.pt; O=${OUT:-nets/big6}; L=$O.log; N=$O/final.pt; R=D:/hexterra/boards/random-1.bin
[ -f $O/latest.pt ] && MORE="$MORE --resume $O/latest.pt"
[ -f $N ] || $P big/train.py $X --teacher $T --from $B --beat $M --out $O --only-stock --boards $R \
  --stock $D/for-training-big6 $D/for-training-small-maps $D/for-training-big6-people --hours ${HOURS:-8} --rate 1e-3 --batch ${BATCH:-512} --pool ${POOL:-2000000} --start ${START:-1900000} \
  --choose 128 --choose-pool ${CHOICES:-1000000} --remind ${REMIND:-30} --every ${EVERY:-120} --report ${REPORT:-20} --setups ${SETUPS:-60} $MORE >> $L 2>&1 || { echo "TRAINING FAILED" >> $L; tail -5 $L; exit 1; }
[ -f $N ] || { tail -3 $L; exit 0; }
[ -n "$TEST" ] && { tail -4 $L; exit 0; }
match() { $P big/match.py $N "$@" --helper $T $X --seed 59 2>&1 | grep -v "W12\|^\[W\|^W0"; }
new="--extra-tiles --landscapes"
{ echo "== final matches, instinct only, $(date +%H:%M)"
for k in 4 1; do
  echo "-- own $k, against big5, original, base game"; match nets/big5/final.pt --own $k --setups 300
  echo "-- own $k, against small-maps, original, tiles and landscapes"; match $M --own $k --setups 200 $new
  for m in fire-ice-1 fire-ice-2 loon-lakes fjords; do echo "-- own $k, against small-maps, $m, tiles and landscapes"; match $M --own $k --setups 100 $new --map $m; done
  echo "-- own $k, against small-maps, new random boards, tiles and landscapes"; match $M --own $k --setups 300 $new --boards $R
done; date; } >> $L
tail -45 $L

#!/bin/sh
# Does another goal win more games, without any training? NET plays with its own
# 4 and judges those by the usual lead, by a lead in which the strongest
# opponents count more, or (partly) by its chance of winning; see `Taste`. All
# at the same table, with auction starts and with 20 points each.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
N=${NET:-nets/big6/final.pt}; L=${LOG:-nets/results/goals.txt}; X="--boards D:/hexterra/boards/random-1.bin --extra-tiles --landscapes --setups ${SETUPS:-600}"
for start in ${STARTS:---auction --twenty}; do
  for four in "strong=5 strong=10 strong=20" "win=0.3 win=0.6 win=1"; do
    set -- $four
    echo "== $N ${start#--}, $(date +%H:%M)"
    big/.venv/Scripts/python.exe big/party.py $N,look=4 $N,look=4,$1 $N,look=4,$2 $N,look=4,$3 $X $(echo $start | grep auction) 2>&1 | grep -v W12
  done
done >> $L

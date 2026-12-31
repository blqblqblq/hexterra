#!/bin/sh
# More games for small3, played by PLAYER (the best of its first versions) while
# big6 says what it thinks, as in `run-small3-games.sh`. In three quarters of
# them players start with the points that an auction gives by what big6 thinks
# of the seats (the user, 31 Dec: that is how games are usually played). To stop: a file
# `stop` in the folder.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
N=${PLAYER:-nets/small3-both}; D=${FOLDER:-D:/hexterra/positions/$(basename $N)/for-training-small3}; L=${LOG:-nets/small3-more-games.log}
big/.venv/Scripts/python.exe big/play.py nets/big6/final.pt $D --player $N/final.pt --lessons --helper nets/run3/stopped.net \
  --exe big/big-styles.exe --boards D:/hexterra/boards/random-1.bin --random 0.2 --mix --tries 0.3 --openings 0.2 --again 0 \
  --human D:/hexterra/human/rebuilt.txt --from-human ${HUMAN:-0.15} --look 6 --sparse ${SPARSE:-20} --keep 1 --programs ${PROGRAMS:-3} --threads 3 \
  --starts ${STARTS:-0.75} --taste "$TASTE" \
  --tables ${TABLES:-9216} --chunk ${CHUNK:-8192} --batch 1024 --positions ${POSITIONS:-5e6} --share 1 --memory ${CARD:-0.8} >> $L 2>&1
grep -v W12 $L | tail -3

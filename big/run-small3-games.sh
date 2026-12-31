#!/bin/sh
# Small-maps plays games on all maps, a fifth of them going on from games of
# people, and big6 says what it thinks of about one position in SPARSE: now, and
# after the best move from there. Small3 learns from that (`run-small3.sh`). Goes
# on where it stopped, up to POSITIONS. To stop: a file `stop` in the folder.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
D=${FOLDER:-D:/hexterra/positions/small-maps/for-training-small3}; L=${LOG:-nets/small3-games.log}
big/.venv/Scripts/python.exe big/play.py nets/big6/final.pt $D --player nets/small-maps/final.pt --lessons --helper nets/run3/stopped.net \
  --exe big/big-lessons.exe --boards D:/hexterra/boards/random-1.bin --random 0.2 --mix --tries 0.3 --openings 0.25 --again 0 \
  --human D:/hexterra/human/rebuilt.txt --from-human 0.2 --look 6 --sparse ${SPARSE:-20} --keep 1 --programs ${PROGRAMS:-3} --threads 3 \
  --tables ${TABLES:-9216} --chunk ${CHUNK:-8192} --batch 1024 --positions ${POSITIONS:-2.5e6} --share 1 --memory ${CARD:-0.8} >> $L 2>&1
grep -v W12 $L | tail -3

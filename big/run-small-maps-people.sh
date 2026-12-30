#!/bin/sh
# Small-maps goes on from moments in games of people (from terra.snellman.net,
# made by big/humans.py and then `human`), every time from another one and in
# its own way, as positions for big6. Goes on where it stopped, up to POSITIONS
# in all. To stop: a file `stop` in the folder.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
D=D:/hexterra/positions/small-maps/for-training-big6-people; L=nets/small-maps-people.log
big/.venv/Scripts/python.exe big/play.py nets/small-maps/final.pt $D --helper nets/run3/stopped.net --exe big/big-human.exe \
  --boards D:/hexterra/boards/random-1.bin --mix --trace 0.99 --openings 0 --again 0 --human ${PEOPLE:-D:/hexterra/human/rebuilt.txt} \
  --quick --look 4 --sparse 100 --keep 1 --programs 3 --threads 3 --tables 12288 --chunk 8192 \
  --positions ${POSITIONS:-8e6} --share 1 --memory ${CARD:-0.45} >> $L 2>&1
grep -v W12 $L | tail -3

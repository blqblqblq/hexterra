#!/bin/sh
# Small-maps makes games for big6 on all maps, with and without the tiles and
# landscapes; it judges about 1 move in 100 itself, as no big network knows
# those. Goes on where it stopped, up to GAMES in all. To stop: a file `stop`
# in the folder. CARD is the most of the card's memory it takes.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
D=D:/hexterra/positions/small-maps/for-training-big6; L=nets/small-maps-games.log
big/.venv/Scripts/python.exe big/play.py nets/small-maps/final.pt $D --helper nets/run3/stopped.net --exe big/big-maps.exe \
  --boards D:/hexterra/boards/random-1.bin --random 0.2 --mix --tries 0.3 --trace 0.99 --openings 0.1 --again 0 \
  --quick --look 4 --sparse 100 --keep 1 --programs 3 --threads 3 --tables 12288 --chunk 8192 \
  --positions 1e9 --games ${GAMES:-2e7} --share 1 --memory ${CARD:-0.45} >> $L 2>&1
grep -v W12 $L | tail -3

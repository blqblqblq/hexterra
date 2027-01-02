#!/bin/sh
# Small3 makes games for big7 on all maps, as `run-small-maps-games.sh` did for big6,
# but half of them with the points of an auction at the start, and with the inputs about
# towns (`towns.rs`). First whole games, then ones that go on from games of people. About
# 1 move in 60 is judged and saved. Goes on where it stopped. To stop: a file `stop` in
# the folder. CARD is the most of the card's memory it takes.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
D=${FOLDER:-D:/hexterra/positions/small3}; L=${LOG:-nets/big7-games.log}
make() {
  big/.venv/Scripts/python.exe big/play.py nets/small3/final.pt "$@" --helper nets/run3/stopped.net --exe big/big-towns.exe \
    --boards D:/hexterra/boards/random-1.bin --mix --trace 0.99 --again 0 --quick --look 4 --sparse 60 --keep 1 \
    --programs 3 --threads 3 --tables ${TABLES:-12288} --chunk 8192 --share 1 --memory ${CARD:-0.6} >> $L 2>&1
}
make $D/for-training-big7 --random 0.2 --tries 0.3 --openings 0.1 --starts 0.5 --positions ${POSITIONS:-1.2e7}
[ -n "$TEST" ] || make $D/for-training-big7-people --openings 0 --human D:/hexterra/human/rebuilt.txt --positions ${PEOPLE:-3.5e6}
grep -v W12 $L | tail -3

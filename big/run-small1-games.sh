# Small1 makes games for big5; big4 judges about 3 positions of each. Goes on
# where it stopped, up to GAMES in all. To stop: a file `stop` in the folder.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
H=nets/run3/stopped.net; D=D:/hexterra/positions/small1/for-training-big5; L=nets/small1-games.log
big/.venv/Scripts/python.exe big/play.py nets/big4/final.pt $D --helper $H --exe big/big-games.exe \
  --player nets/small1/final.pt --sparse 65 --keep 1 --again 0 --programs ${PROGRAMS:-4} --threads ${THREADS:-3} --tables ${TABLES:-28672} \
  --batch 1024 --few ${FEW:-192} --chunk 4096 --positions 1e9 --games ${GAMES:-4e6} \
  --rivals nets/big4/final.pt nets/big3/final.pt --guests $H,nets/run2/final.net --share 1 --memory 0.9 >> $L 2>&1
grep -v W12 $L | tail -3

#!/bin/sh
# After big3: small networks learn for about an hour to judge like it does.
cd "$(dirname "$0")/.." || exit 1
export PYTHONIOENCODING=utf-8 PYTHONWARNINGS=ignore PYTHONUNBUFFERED=1
L=nets/small3.log; T=nets/run3/stopped.net; D=D:/hexterra/labels-big3.dat; O=nets/small3
[ -f nets/big3/final.pt ] || exit 0
{ date
[ -f $D ] || { big/.venv/Scripts/python.exe big/label.py nets/big3/final.pt $D.part \
  --players $T,nets/run2/final.net --positions 9000000 && mv $D.part $D; } || exit 1
big/ai.exe fit $D --from $T --against $T --out $O --size 256x32 --epochs 40 --rate 0.0005
big/ai.exe fit $D --from $T --out $O --size 1024x64 --epochs 5 --rate 0.0005
for n in 256x32 1024x64; do
  big/ai.exe match $O/$n.net $T --setups 500 --seed 41
  big/ai.exe match $O/$n.net nets/run2/final.net --setups 500 --seed 42
done
date; } >> $L 2>&1
tail -20 $L

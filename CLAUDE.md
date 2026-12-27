# Hexterra: what to know before starting

Terra Mystica rules engine in Rust (no dependencies) with bots that learn by
self-play. **Goal: the strongest possible bot on instinct**, that is without
reading ahead. The user plays against the bots in the browser.

Read next: `TODO.md` (what is planned; keep it up to date), `README.md` (how to
use everything), and the log of the latest run in `nets/`. This file holds what
those don't: update it when a fact here changes, and keep it short.

## Working with the user
- On GitHub, public: github.com/blqblqblq/hexterra. Never commit or push
  unasked, and keep personal details (names, email, home folders) out of it.
- Explain results in plain language: small tables, no jargon, say how certain a
  result is. The user likes to understand how things work.
- Long training only when the user agrees. They also use this PC for games and
  video, and may ask to pause.
- "Turn off my monitors" means the screens only; the PC must keep running.

## The players
50% is even; ± is one standard error. "Instinct" is one look at each option,
`FILE@100` reads 100 positions ahead per decision.

| Name in talks | File | Strength on instinct |
|---|---|---|
| first bot | `nets/run1/final.net` | |
| hour 8 bot, the yardstick | `nets/run2/final.net` | |
| the teacher (run 3, stopped early) | `nets/run3/stopped.net` | 53.3% ±0.6 against hour 8 |
| first big network | `nets/big1/final.pt` | 61.7% ±1.0 against hour 8, 59.0% ±1.0 against the teacher |
| second big network | `nets/big2/final.pt` | 76.8% ±0.9 against hour 8, 63.1% ±0.9 against the first big network |
| third big network, the best so far | `nets/big3/final.pt` | 75.6% ±1.1 against hour 8. Against big2: 54.3% ±0.9 with its own shortlist of 4, 51.2% ±1.0 on the one look alone, 50.1% ±0.9 with the small network's shortlist |
| big3-openings, an hour from big3 for the stronghold in round 1 | `nets/big3-openings/final.pt` | 48.4% ±0.9 against big3, 48.6% ±1.2 against big2, both with its own 4. Knows the Swarmlings stronghold, but plays a bit weaker |

- **Small networks** (`.net`, `src/ai/net.rs`): 467k weights, run on the
  processor, trained with `ai train`.
- **Big networks** (`.pt`, `big/model.py`): transformer, 7M weights, runs on the
  graphics card. A token per land hex, per player and one shared. Predicts for
  all four players the points still to come and who wins; since big2 also area
  points, cult points and final area size.
- Bots play for their lead: own points minus the average of the others.
- As a bot in `board` or `ai match`, big3 makes its own shortlists:
  `nets/big3/final.pt` (8 options for the first position, 4 when reading ahead).
  Older big networks need a small one for that:
  `nets/big2/final.pt+nets/run3/stopped.net`; this works for big3 too.
- Diagram of the big network: `images/hexterra_big_network_architecture_full.png`
  (made 27 Dec, big3 and big4). Update it when `big/model.py` changes shape.

## Saved games
`games/*.json` is what the board's `/state` says. `board --game FILE` opens one,
with undo, so it can be played on from any of the person's turns.

## Training the big network
**All games of big networks are kept** (the user), sorted by who played them and
then what for: `D:/hexterra/positions/big3/for-training-big4`. The README.md in each
says how they were played and lists every training that used them; a training adds
itself. The teacher's go to `teacher-run3`. A training picks folders with `--stock`. After a
run the files are compressed with Windows' own `compact /exe:xpress16k`: 3 to 4
times smaller. Windows unpacks them on reading, so no program has to know, and
the card always gets plain positions. At every match in between (`--every`,
80 minutes) the network is also kept as `nets/big4/at-080.pt` and so on, to pick
the best of the night from.

**Next: big4**, `sh big/run4.sh` (8 hours from big3, `HOURS=6` for another
length; log `nets/big4.log`; pause with `nets/big4/pause`). Waits for the user's go.
Until then `big/play.py` makes a stock of big3's own games in
`D:/hexterra/positions/big3/for-training-big4` (log `nets/big4-stock.log`; ends when a file
`stop` appears there). Stop it before the training. The training fills its memory
with a few positions of every game in the stock, and all night takes as many new
positions from it as from its own new games (`Pool.spread`).
It learns only from the big network's games (`--solo-mix 1`), with a brake: every
5 minutes the log compares the error E (squared, in points: own and others') on
games it learns and on games kept apart, 1 in 50.
- by heart = E(apart) / E(learned), divided by the same for big3, minus 1. Dividing
  by big3's takes out that some games are harder. Big3 itself ended at 0.27.
- worse = E(apart) / big3's E(apart), minus 1.
If the mean of three is over 0.35 or 0.05, the share of its own games drops by 15
points (30% at least) and the teacher's fill in; under 0.21 and 0 it rises by 5.
`sh big/run3.sh` trained big3 (27 Dec, 00:07 to 08:29, final matches included;
log `nets/big3.log`), going on from big2. Then `sh big/small3.sh` lets small
networks copy its judgement (about an hour, log `nets/small3.log`).
- **Pause:** create the file `nets/big3/pause`; it saves and stops within a
  minute. **Go on:** run the same script again. The PC must not go to sleep.
- **New in big3: choosing in one look.** The network scores all options at once
  from the position before the move (`Chooser` in `big/model.py`, options as in
  `describe` in `src/ai/big.rs`). It learns that from its own judgement of the
  positions after about 8 options per decision, and after 10% of the run makes the
  shortlists for its own games. Boards use them too since 27 Dec.
- In 20% of the practice games one player must (3 in 5) or must not build the
  stronghold in round 1; what came before that is not learned from. Since
  big3-openings (`big/run3-openings.sh`): only in the big network's own games (50%), because the
  teacher plays it badly; rounds 1 to 3 of those games learn only from the real
  result; a stronghold is always among the options compared in round 1; and a
  position before a jump of over 3 points learns half from its best move. For
  big4: 25%, and 15% of the games begin again at or before a jump of over 5
  points (`--again`), where the first position learns only the real result.
- Two sources: the teacher plays about 330 quick games a second on the
  processor; the big network plays itself (`big solo`), about 2 games a second
  for 45% of the card's time. Positions go to `D:/hexterra/positions/big3/for-training-big3`.
- **Area nudge** (the user's idea): at first players imagine 0 to 2 extra points
  per building in their largest area. It fades out between 35% and 80% of the
  run (big2: 40% and 70%). It only sways choices; the targets are always real points.
- Columns of the log: minutes, positions learned, quick and solo positions made,
  error while learning; then on games kept apart: error, lead error of this
  network and of the one that played, area error; then matches against hour 8
  and against the network it began as; for big3 also "own 4" and "own 1": with its
  own shortlist of 4, and only the one look. Before those: decisions learned,
  error, points lost per decision by that look (first choice, best of 4).

## Turn order (changed 27 Dec 2026)
Next round's order is the order of passing (`Config::pass_order`, now the
default). Everything up to and including big4, its games and its matches used
clockwise order. All games for big5 use the new one. In records, input 58 of a
player is 0, 1 (passed, old games), or 2 to 5 (passed first to fourth); only
networks trained with `--order` see the difference. Saved games of the board
without `passOrder` open with the old order.

## What we learned
- **Variety beats everything.** big1 learned its recent games by heart: error 8.6
  on games just seen, 23.7 on unseen ones. Using 1 in 15 to 27 positions per
  game fixed that. Always compare the error on learned and on unseen games.
- Six minutes of the new recipe lowered big1's error on new games from 28.6 to
  21.8. Reading ahead in the practice games helped less than more games.
- Muon beats AdamW by far here; batches of 512 beat 1024. 16-bit (bf16) is about
  5 times faster than 32-bit, compiling with Triton another 20%.
- Speeds of the RTX 3060: learning 3,100 to 3,700 positions a second, judging
  10,700. Self-play is the bottleneck: some 10 judgements per decision, 220
  decisions per game.
- The bots' areas are about 13 buildings for the largest at the table. A nudge
  up to 1 point per building costs them nothing, 2 or more makes them weaker.
  They did not foresee the user joining two areas; big2 gets inputs for that.
- The nudge of big2 (0 to 2 points) made areas in practice games larger only
  while it was on: 12.5 for the largest at the table, 11.8 after it faded. In
  matches without a nudge big2 gets 11.1 per player, hour 8 10.3.
- An enlarged small network (1024x64) was hardly better than the small one.

## Pitfalls
- Build into a short path, or linking fails:
  `CARGO_TARGET_DIR="$LOCALAPPDATA/Temp/hexterra" cargo build --release`
- `big/big.exe` is a copy of the built `big` program and must match the format in
  `src/ai/big.rs`. Never replace it during training. Boards need it too.
- The format changed for big2 (679 input bytes, was 671). The network big1 still
  works, but `D:/hexterra/positions/teacher-run3/for-training-big1` (32 GB, old format) is of no use for
  the new training program.
- The card has 12 GB and training takes about 10. When it is full, everything
  becomes many times slower. Close boards with a big network before training.
- The network must not be asked about finished games; `Big::further` answers 0.
- Use `127.0.0.1` in scripts, not `localhost` (slow). The browser needs either.
- Python for the big network: `big/.venv/Scripts/python.exe`, run from this folder.
- Format Rust with `rustfmt --edition 2021 --config-path . FILES`.
- Matches of 360 games have an error of about ±2; do not read much into less
  than twice that.

## The PC
i5-12600 (12 threads), 16 GB memory, RTX 3060 12 GB, Windows 11. C: is small and
filling up, so large files go to D: (`D:/hexterra`).

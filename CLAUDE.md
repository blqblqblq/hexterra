# Hexterra: what to know before starting

Terra Mystica rules engine in Rust (no dependencies) with bots that learn by
self-play. **Goal: the strongest possible bot on instinct**, that is without
reading ahead. The user plays against the bots in the browser.

Read next: `TODO.md` (what is planned; keep it up to date), `README.md` (how to
use everything), and the log of the latest run in `nets/`. This file holds what
those don't: update it when a fact here changes, and keep it short.

The map of the code, formats, programs and scripts is in `CODE.md`, loaded here so
that they need not be looked up again (the user, 29 Dec). Keep it up to date too:

@CODE.md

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
| third big network | `nets/big3/final.pt` | 75.6% ±1.1 against hour 8. Against big2: 54.3% ±0.9 with its own shortlist of 4, 51.2% ±1.0 on the one look alone, 50.1% ±0.9 with the small network's shortlist |
| big3-openings, an hour from big3 for the stronghold in round 1 | `nets/big3-openings/final.pt` | 48.4% ±0.9 against big3, 48.6% ±1.2 against big2, both with its own 4. Knows the Swarmlings stronghold, but plays a bit weaker |
| big4 (28 Dec) | `nets/big4/final.pt` | Against big3: 51.3% ±0.8 with its own 4, 51.7% ±0.9 on one look. Learned its games by heart |
| small1, a small transformer that copied big4 | `nets/small1/final.pt` | On one look 78.0% ±0.9 against hour 8, 51.2% ±0.8 against big4 |
| big5 (29 Dec), from big4 on small1's 4.66M games | `nets/big5/final.pt` | Against big4: 59.9% ±1.0 with its own 4, 53.5% ±0.9 on one look |
| small2, from small1, copied big5's one look | `nets/small2/final.pt` | On one look 52.4% ±0.9 against small1, 50.7% ±0.9 against big5 |
| **small2-full**, from small1, copied how big5 judges the positions after a move; the best on one look | `nets/small2-full/final.pt` | On one look 84.4% ±0.8 against hour 8, 58.9% ±0.9 against big5, 57.2% ±0.9 against small2. With its own 4 even with big5: 48.9% ±0.9 |
| small-tiles (29 Dec), 2 hours from small2-full on its own games; the first that knows the extra tiles and landscapes | `nets/small-tiles/final.pt` | On one look against small2-full: base game 50.3% ±0.9, clockwise 51.1% ±0.9, extra tiles 72.5% ±1.0, landscapes 56.1% ±1.0, both 77.4% ±1.0 |
| small-maps-start (30 Dec), half an hour from small-tiles: sees the map as an input instead of knowing it by heart | `nets/small-maps-start/final.pt` | On one look against small-tiles: base game 49.0% ±0.8, tiles and landscapes 51.0% ±0.9 |
| **small-maps** (30 Dec), 4 hours from that on its own games on all maps; the one for any board, with everything new | `nets/small-maps/final.pt` | On one look against small-maps-start: original 50.5% ±0.8 (new things 52.7% ±0.9), other real maps 56% to 64%, unknown random boards 60.1% ±0.8. Against small-tiles on the original: 50.9% ±0.8, new things 51.9% ±0.9 |
| big6-start (30 Dec), 2 hours from big5: the same strength, but it sees the map as an input, and knows the extra tiles and landscapes from small-tiles | `nets/big6-start/final.pt` | On one look, original map: 50.3% ±1.1 against big5, 50.5% ±1.1 against small-tiles with new things. On Fjords 39.0% ±1.6 against small-maps: it has not practised on other maps. Big6 begins from it |
| **big6** (31 Dec), 8 hours from that on small-maps' games on all maps and 5M positions that go on from games of people; the best judge on any board | `nets/big6/final.pt` | With its own 4: 51.6% ±0.9 against big5 (original, base game); against small-maps with everything new 54.4% ±1.3 on the original, 61% to 65% on the other real maps, 65.6% ±1.0 on unknown random boards. On one look 51.2% ±1.0 against big5 and even with small-maps: 47.4% ±1.1 on the original, 50.1% ±1.0 on random boards |
| small3-now, -later, -both, -real (31 Dec), an hour each from small-maps: copies of how big6 judges positions now, after the best move, both, or both and the real result | `nets/small3-*/final.pt` | Against small-maps with everything new: 57% to 59% over four kinds of matches. At one table small3-real wins most when they compare their own 4. All kept as opponents for later networks |
| **small3** (1 Jan), 4 hours from small3-real on 9.5M positions; the best there is, on one look and with its own 4 | `nets/small3/final.pt` | Against small-maps with everything new: on one look 55.4% ±1.1 on the original, 62% to 65% on all other boards; with its own 4 58.3% ±1.1 and 64% to 68%. At one table with auction starts it ends before big6 on one look 61.6% and 66.0% of the time (original, random boards; ±0.9), with its own 4 52.1% ±0.9 and 53.6% ±1.0. It ends before all others of the fixed group (`sh big/run-group.sh`), also in the base game |
| style-plain, -towns, -areas, -winner, -leader (1 Jan), 66 minutes each from small3 on their own games, each with its own goal; only to play against | `nets/style-*/final.pt` | All end before small3 only 35% to 42% on one look and 26% to 29% with their own 4, style-plain with the usual goal too: that training cost it, not the goals (see "What we learned"). Against style-plain: towns (0.25 more a game), winner and leader about even, areas (2 more buildings) 46% |

- `nets/small-tiles-first` is a run stopped after 33 minutes: it forgot the base game (44.4%).
- **Small networks** (`.net`, `src/ai/net.rs`): 467k weights, run on the
  processor, trained with `ai train`. Not the same as small1 and small2: those are
  transformers like the big ones, with 1.2M weights.
- **Big networks** (`.pt`, `big/model.py`): transformer, 7M weights, runs on the
  graphics card. A token per land hex, per player and one shared. Predicts for
  all four players the points still to come and who wins; since big2 also area
  points, cult points and final area size.
- Bots play for their lead: own points minus the average of the others.
- As a bot in `board` or `ai match`, big3 makes its own shortlists:
  `nets/big3/final.pt` (8 options for the first position, 4 when reading ahead).
  Older big networks need a small one for that:
  `nets/big2/final.pt+nets/run3/stopped.net`; this works for big3 too.
- Diagram of the big network (big6), also in the README: `images/big-network.png`, drawn by
  `images/big-network.py` (how is at its top). Update it when `big/model.py` changes shape.
  `images/hexterra_big_network_architecture_full.png` is the old one, of big3 and big4.

## Names of hexes
Official since 2 Jan 2027 (the user), the same as Board Game Arena and Snellman's site: the
letter of the row and the number of the **land** hex in it, so row C of the original map ends at C5.
River hexes are counted apart: `R~B3`, only in the log and for moves there, not on the board (the user). Before that rivers counted too (G6 was what is now G2). Saved
games with `"hexNames":"land"` have the new names; older ones, and results in `nets/results`
from before, have the old ones. Programs read both (`Map::hex_name`, `old_hex_name`).

## Saved games
`games/*.json` is what the board's `/state` says (`/whole` while looking back at a game). `board --game FILE` opens one,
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

**Big4** (27 Dec, `sh big/run4.sh`, 8 hours from big3, log `nets/big4.log`) had a stock
of big3's own games. The training fills its memory with a few positions of every
game in the stock, and all night takes as many new positions from it as from its
own new games (`Pool.spread`). **Big5** (`sh big/run-big5.sh`) learned from small1's
games alone: by heart only +7%, against +85% for big4.
Big4 learned only from the big network's games (`--solo-mix 1`), with a brake: every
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

## The second spade (changed 30 Dec 2026, the user)
With two spades from one action, the second hex only gets the spade that is left: no
bought ones, no dwelling, as in the rulebook. One action also builds only one thing, a
dwelling or the landscape. The three spades of the Halflings' stronghold work the same:
the dwelling comes first, which loses no outcome that the rulebook allows. `Config::loose_spades` is the old way, for old saved games and
for games of Snellman's site, which allows it. All games and matches up to and including
big6 have the old rule (`big-maps.exe` and `big-human.exe` too). It hardly matters:
small-maps did what is now forbidden in 1% of its games, 6% with landscapes.

## Extra tiles (29 Dec 2026)
`Config::extra`, `--extra-tiles` or the box for a new game on the board: three
town tiles, a bonus card and a round tile from the small expansions, as on
Snellman's site. Off by default, but since 30 Dec on in the board program, like the
landscapes (the user). `features.rs` counts only the base game's tiles
(`BASE_BONUS`, `BASE_TOWNS`): keep it that way for the old networks. The new inputs
for them come after all others (`write_news` in `src/ai/big.rs`), only for networks
with `news`: small-tiles is the first (`sh big/run-small-tiles.sh`).
The special landscapes (`Config::landscapes`, `--landscapes`, same day) are
separate and also off. Networks without `news` see one as a dwelling; the
Mermaids' one, on a river, not at all. Snellman's site has no games with them.

## Other maps (29 Dec 2026)
A `State` and its players carry the number of their map in `MAPS`
(`src/board.rs`): original, both sides of Fire & Ice, Loon Lakes and Fjords,
copied from terra.snellman.net. `--map NAME`, or the list for a new game on the
board. Use `s.map().land` and so on; there is no constant for it any more. Maps
that start with a row of 12 leave out row 0 of the grid, so "not river" is not
the same as land.
- All training up to small-tiles is on the original map; small-maps takes the map as an
  input and practised on all of them and on random boards (`CODE.md`, "Any map").
- Networks without that know their map by heart in `place` and `near`. For another one
  `BigNet.moved` in `big/model.py` averages the first and works out the second
  from how hexes lie towards each other: no training. `serve.py` does it when a
  board asks about a new map. With the same land and river nothing changes.
- big5 against run 3 on one look, 150 games each: original 78.7% ±3.4 (moved in
  the same way 62.3% ±4.6: what knowing the map is worth), Fire & Ice side 1
  95.8% ±1.5, side 2 88.3% ±2.5, Loon Lakes 93.7% ±2.0, Fjords 97.0% ±1.4. That is
  not because big5 is better there: run 3 falls from 118 to 93-97 points.
- Its expected points are rough there: it explains some 20% of the differences
  in lead, against 50% on the original map.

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
- Halfway a training the one look is much worse than at the end, while the judgement is
  already good: big6 on Fjords against small-maps 33.9% after 2 hours, 49.6% after 6. The
  steps are smaller then. Judge a run by its own 4 as well before stepping in.
- **A strong small network gets weaker from the results of its own games** (1 Jan, `big/causes.py`):
  with the settings of `run-styles.sh` small3 fell to 43% in 7 minutes. Let a stronger one judge instead
  (`lessons.py`), or use `--remind 30` or steps of a tenth: both stayed level, neither clearly improved. Play a match after
  10 minutes before letting such a run go on.
- 5M positions from 70,000 games of people were not learned by heart (big6: a gap of 2%).

## Pitfalls
- Build into a short path, or linking fails:
  `CARGO_TARGET_DIR="$LOCALAPPDATA/Temp/hexterra" cargo build --release`
- `big/*.exe` are copies of the built `big` program, some with an older format: see
  `CODE.md`. Never replace one during training. Only boards from before 30 Dec need
  `big/big.exe`.
- The format changed for big2 (679 input bytes, was 671). The network big1 still
  works, but `D:/hexterra/positions/teacher-run3/for-training-big1` (32 GB, old format) is of no use for
  the new training program.
- The card has 12 GB and training takes about 10. When it is full, everything
  becomes many times slower. Close boards with a big network before training.
- The network must not be asked about finished games; `Big::further` answers 0.
- Use `127.0.0.1` in scripts, not `localhost` (slow). The browser needs either.
- The test `solo_games_are_saved` sometimes failed until 2 Jan 2027: it counted too few games that begin
  again (7 to 11, later 2 to 8, differing with the clock) and wants more than 2. It now plays twice as much.
- Python for the big network: `big/.venv/Scripts/python.exe`, run from this folder.
- Format Rust with `rustfmt --edition 2021 --config-path . FILES`.
- Matches of 360 games have an error of about ±2; do not read much into less
  than twice that.

## The PC
i5-12600 (12 threads), 16 GB memory, RTX 3060 12 GB, Windows 11. C: is small and
filling up, so large files go to D: (`D:/hexterra`).

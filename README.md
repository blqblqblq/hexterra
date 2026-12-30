# hexterra

A fast rules engine for the Terra Mystica base game: 14 factions, 2 to 5
players, all six rounds and final scoring. Unofficial and rules only: no
artwork and no text from the rulebook. No dependencies.

It comes with bots that taught themselves the game by self-play, for four
players, and a board in the browser to play against them. Looking for a Terra
Mystica bot? Take it and use it however you like (MIT licence). Questions, or
want help with something? [Open an issue](https://github.com/blqblqblq/hexterra/issues).

This is a hobby project in full swing, built together with Claude, so things
change often. `TODO.md` and `CLAUDE.md` are its working notes.

| Bot | File | Runs on |
|---|---|---|
| hour 8, a small network | `nets/run2/final.net` | any processor |
| big3, a transformer: the best so far | `nets/big3/final.pt` | NVIDIA graphics card, with PyTorch |

Without reading ahead, big3 wins about 76% of its games against hour 8 (50% is
even, two seats each). The author considers himself a decent Terra Mystica
player and often loses to the bots when they get 1 second of thinking time per
decision on an RTX 3060, although he still wins at times :)

    cargo run --release --bin hexterra -- play --players 3 --bots 2
    cargo run --release --bin hexterra -- play --factions witches,giants
    cargo run --release --bin hexterra -- sim --players 4
    cargo run --release --example bench
    cargo test

If linking fails with `LNK1104`, the folder's path is too long for Windows.
Add `--target-dir "$env:TEMP\hexterra"` after `run` or `test`.

## As a library

`State` is 880 bytes of plain `Copy` data. `legal_moves` fills a reusable
buffer and `apply` plays a move; neither allocates. Copy the state to search
ahead. `src/lib.rs` has a complete example.

- `board.rs`  the map as 128-bit masks; neighbours of any set in six shifts
- `data.rs`   every number in the game: factions, tiles, costs
- `moves.rs`  the 4-byte `Move` type and its text form
- `state.rs`  move generation, rules, scoring

## Play on a board in the browser

    cargo run --release --bin board -- --bot nets/run2/final.net

Then open http://localhost:7878. You play one seat against three bots. Click
an outlined hex to see what you can do there. Moves you can only afford by
converting first are offered with the conversions included. The page is served
to this computer only. `--think 3` gives the bots three seconds per decision.

Tick "Bots step by step" to make the bots wait before each of their turns until
you press "Next move" (or N). "Restart this game" starts over with the same
setup and seat.

The page lists every step since your last turn with what it cost and gained,
and shows each player's board: buildings, the income under them, tracks, faction
powers and which special actions are left. "Show evaluation" adds what the bots'
network expects, and what it would have preferred to each of your choices.
"Show best move" compares your options by reading ahead from each of them, for
a minute at most (`--hint 30` for half of that).

## Computer players

    cargo run --release --bin ai -- train --minutes 60 --out nets/mine
    cargo run --release --bin ai -- match nets/mine/final.net greedy
    cargo run --release --bin hexterra -- play --players 4 --bots 3 --bot nets/mine/final.net

Everything under `src/ai` is for four players. A bot lists every sensible way
to finish the current decision, values each resulting position and plays the
best. That is all it does in plain training. At play time a trained network also
reads ahead: `--think SECONDS` in `play` and `board`, or `FILE@200` in `match`
to look into 200 positions per decision. The search settings can follow the
name, to try others in a match: `FILE@200,explore=3,temperature=1.5,width=8`
(normally 6, 3 and 12).

Training can learn from reading ahead too. With `--search 100` one in four
decisions looks into 100 positions, and what that shows about the options
becomes a target for the network (`--every 40` makes it one in 40). Games take
far longer to play this way:

    cargo run --release --bin ai -- train --minutes 480 --out nets/run3 `
      --from nets/run2/final.net --search 100 --rate 0.0003 `
      --against nets/run2/final.net --against nets/run1/final.net

Every line of the log shows matches without search against each `--against`
bot. `hour-1.net`, `hour-2.net` and so on are kept to compare afterwards.

Networks also learn each player's chance of winning. Bots normally play for
points; `FILE,win=0.7` gives winning a weight of 0.7 against 0.3 for the lead in
points, and `--set win=0.7` trains with bots that play that way. Networks
trained before this existed, such as `nets/run2`, still work but can't use `win`.

To compare network sizes, save positions once and train new networks of each
size on the same file. Every 20th game is kept apart to judge them by:

    cargo run --release --bin ai -- collect nets/positions.dat --minutes 20 `
      --from nets/run2/final.net --search 100
    cargo run --release --bin ai -- fit nets/positions.dat --out nets/sizes `
      --size 256x32 --size 512x32 --size 1024x64

Twenty minutes on 10 threads give a file of roughly 2.5 GB, which has to fit in
memory. Networks of any of these sizes work wherever a network file is asked for.

A trained network can be enlarged. `--from nets/run2/final.net --size 1024x64`,
in `train` or `fit`, starts from a larger copy that plays exactly the same and
has room to learn more. Large networks think more slowly, so compare them with
equal time: `match nets/a.net@100ms nets/b.net@100ms`.

- `plan.rs`      actions bundled with the conversions and choices they need
- `greedy.rs`    a hand-written evaluation, used as a yardstick
- `features.rs`  a position as network inputs, seen from one seat
- `net.rs`       the network: 1792 inputs, layers of 256 and 32 (or larger), 3 outputs
                 (own points, the others' points, the chance of winning);
                 a list of plans is valued by updating only what each changes
- `search.rs`    reading ahead: a tree search in which every player plays for
                 their own lead (or to win); lines read to the end of the game are exact,
                 and all threads grow the same tree
- `train.rs`     self-play and learning (TD-lambda, search values, Adam), on
                 the processor
- `dataset.rs`   files of positions, and comparing network sizes on them
- `arena.rs`     matches: each setup is played six times, once for every way
                 to split the seats, so tiles, seats and factions even out

The network predicts how many more points a player will score and how many the
opponents will score on average. Bots play for the difference.

## The finer points of the rules

How the engine handles situations that players often ask about:

- Follow-ups resolve in a fixed order: town tile, favor tile, neighbours'
  power, then stronghold effects.
- A bridge counts as adjacency for gaining power and for the cheaper trading
  house, whoever built it. Only its owner can build across it or use it for
  towns and networks.
- Cultists gain 1 power only if at least one opponent could take power and all
  of them declined.
- The shipping card counts in the action phase only, not for cult-reward spades.
- All terraforming of an action comes before building: leftover spades cannot
  start from the new dwelling. At most one hex per action may end up as foreign
  terrain while spades are left, and there is one tunnel or carpet per action.
- With two spades from one action, the second hex only gets the spade that is
  left: no bought ones and no dwelling, as in the rulebook. (Snellman's site
  allows both.) The three spades of the Halflings' stronghold work the same way:
  start with the hex that gets the dwelling.
- Spades score when used. (Snellman's site also scores spades that are given up.)
- Terraforming always takes the short way round the colour wheel.
- Mermaids may found a town across a river hex at any time in their own turn.
- Turn order follows the order of passing, as in most competitive games: who
  passes second also goes second next round. With `--clockwise` the first to
  pass starts and the others follow clockwise.

With `--extra-tiles`, in `play` and `sim`, these join the other tiles, as in most
competitive games online. The `board` has them by default (`--no-extra-tiles`
leaves them out). Of the networks only small-tiles has learned them.

- Town tiles: 11 points (one copy); 4 points and a step of shipping, or a longer
  carpet for Fakirs and nothing more for Dwarves (two copies); 2 points, 2 keys
  and 2 steps on every cult (one copy).
- Bonus card: 3 power, and 3 points per shipping level when passing.
- Round tile: 4 points per temple, then 2 coins per priest on the cult board.

With `--landscapes`, in the same programs, every faction can place its special
landscape once, as in the small expansion Special Landscapes. The `board` has
this by default too (`--no-landscapes`). It replaces the tile when you transform a
hex into your home terrain, and counts as a building of 1 power. The engine
follows the rule sheet; where that leaves room:

- What a faction needs first must be on the map at that moment: a temple that
  became a sanctuary no longer counts.
- Leftover spades of the same action cannot start from the landscape. One action
  builds one thing: the landscape or a dwelling, not both. (The rule sheet does
  not say.)
- The Mermaids' Coral Reef scores its spade like any other. A town with the reef
  may also skip another river hex.
- The coins of a Fakirs' flight come after the whole action, so they cannot pay
  for the dwelling built with it.
- The Swarmlings' town must contain the Breeding Ground to grow. Towns that grow
  together count the tiles they had. A tile for growing counts as a new
  town: also 3 workers, and the points of the round tile.
- Dwarves tunnel once with the spades of one cult reward, for no points.
- When Nomads take the coin, Cultists count that as declined power.

With `--map fire-ice-1`, `fire-ice-2`, `loon-lakes` or `fjords` in the same three
programs, or the list for a new game on the page, you play on another map. The
bots only trained on the original one. A big network is adapted to the map
without training and still plays well; small ones play clearly worse there.

Not included: other expansions, faction auctions.

## The big network

    sh big/run2.sh

A transformer of 7 million weights that is trained on the graphics card and is
meant to play well without reading ahead. `big/model.py` is the network,
`big/train.py` trains it, and `src/ai/big.rs` with `src/bin/big.rs` play the
games. Unlike the small network it sees who owns every building, where bridges
are, what each player can reach and how far their area could grow.

<img src="images/big-network.png" width="600" alt="Diagram of the big network: 77 land hexes, 4 players and the rest become 82 tokens, which go through 8 transformer layers. One part then judges the position with 5 answers per player, the other scores all possible moves at once.">

It learns from two kinds of games: very many quick ones by a small network, the
teacher, and games in which it plays itself. Only few positions of each game are
used, or it learns them by heart. Every five minutes the state is saved in
`latest.pt`. A file called `pause` next to it makes the training save and stop;
the same script goes on from there.

`big/match.py` lets the result play against a bot or another big network: a
small network picks eight options, the big one chooses from them (`--top 0`:
from all). On the board it plays as `--bot BIG.pt+SMALL.net`.

It needs its own Python with `torch` (CUDA), `numpy` and `triton-windows`, and
the program that plays the games:

    cargo build --release --bin big
    copy target\release\big.exe big\big.exe

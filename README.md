# hexterra

A fast rules engine for Terra Mystica: the base game with 14 factions, 2 to 5
players, all six rounds and final scoring, and if you like the extra tiles of the
small expansions, the special landscapes and other maps. Unofficial and rules
only: no artwork and no text from the rulebook. No dependencies.

It comes with bots that taught themselves the game by self-play, for four
players, and a board in the browser to play against them. Looking for a Terra
Mystica bot? Take it and use it however you like (MIT licence). Questions, or
want help with something? [Open an issue](https://github.com/blqblqblq/hexterra/issues).

This is a hobby project in full swing, built together with Claude, so things
change often. `TODO.md` and `CLAUDE.md` are its working notes.

| Bot | File | Knows | Runs on |
|---|---|---|---|
| **small3**, 1.1 million weights: the strongest, and quick | `nets/small3/final.pt` | any map, extra tiles, landscapes | NVIDIA graphics card, with PyTorch |
| **big6**, 7.5 million weights: the teacher of small3 | `nets/big6/final.pt` | the same | the same |
| **small-maps**, 1.1 million weights: what small3 began as | `nets/small-maps/final.pt` | the same | the same |
| **hour 8**, a small network of an older kind | `nets/run2/final.net` | the base game on the original map | any processor |

How strong they are without reading ahead, as the share of games won with two
seats each (50% is even; give or take 1 or 2):

| Match | Won |
|---|---|
| small2-full, a forerunner of small-maps, against hour 8, base game | 84% |
| small-maps, against small-tiles, which is even with small2-full, base game | 51% |
| big6 against small-maps, original map with extra tiles and landscapes | 54% |
| the same on the other four real maps | 61% to 65% |
| the same on random maps that neither had seen | 66% |
| small3 against small-maps, original map with extra tiles and landscapes | 58% |
| the same on the other four real maps | 64% to 68% |
| the same on random maps that neither had seen | 68% |

In the first two matches both play the move that looks best at once. In the others
both judge the position after each of their four best moves. That is where big6 is
better than small-maps: at first sight the two are about even. At one table with
big6, small3 ends ahead of it 52% of the time on the original map and 54% on random
ones when both compare four moves, and 62% and 66% at first sight.

The author considers himself a decent Terra Mystica player and often loses to the
bots when they get 1 second of thinking time per decision on an RTX 3060,
although he still wins at times :)

    cargo run --release --bin hexterra -- play --players 3 --bots 2
    cargo run --release --bin hexterra -- play --factions witches,giants
    cargo run --release --bin hexterra -- sim --players 4
    cargo run --release --example bench
    cargo test

If linking fails with `LNK1104`, the folder's path is too long for Windows.
Add `--target-dir "$env:TEMP\hexterra"` after `run` or `test`.

## As a library

`State` is 960 bytes of plain `Copy` data. `legal_moves` fills a reusable
buffer and `apply` plays a move; neither allocates. Copy the state to search
ahead. `src/lib.rs` has a complete example.

- `board.rs`  the map as 128-bit masks; neighbours of any set in six shifts
- `data.rs`   every number in the game: factions, tiles, costs
- `moves.rs`  the 4-byte `Move` type and its text form
- `state.rs`  move generation, rules, scoring
- `builder.rs`  random maps that follow the rules of the real ones

`CODE.md` describes the rest of the code.

## Play on a board in the browser

    cargo run --release --bin board

Then open http://localhost:7878. It begins with a screen to choose from:

- **Import a replay**: a saved game, or the saved page of a finished game on Board Game
  Arena. A finished game opens in the analysis, others go on where they were.
- **New game against bots**: small3 or big6, and how many seconds they think per move.
- **Mirror a game** that you play elsewhere, with advice.

small3 and big6 run on the graphics card, see "The big networks" for what they need. Without
one, `--bot nets/run2/final.net` adds a small network to the list. "Starting screen" at the
top brings you back. It asks whether to save the game first, in the folder `games`.

In a game against bots you play one seat. Click
an outlined hex to see what you can do there. Moves you can only afford by
converting first are offered with the conversions included. The page is served
to this computer only. `--think 3` gives the bots three seconds per decision.
For a new game you choose the map, your seat, how the factions are divided, and
whether the extra tiles and the special landscapes are in play.

A game starts with an auction, so that a weaker faction is made up for in points.
Four factions are on offer, each with its seat in the turn order: everyone picks
one, or they are random, if you like with only one pair of neighbouring colours
(`--auction pick`, `random` or `pair`; `none` is without an auction). A bid is the
number of points you start with: 40 at most, and less than whoever has that
faction now. Whoever is outbid bids again, until everyone has a faction. The bots
bid what their network thinks each faction is worth in this setup; "Show evaluation"
shows you that too.

"Bookmark this turn" keeps the moment you are at. Later you put the board back to it with one
click, as often as you like, to try something else; the place you left is kept too. Bookmarks
last until you stop the program.

Tick "Bots mind the leader" and an opponent counts more the further ahead it is expected to
end, instead of all three equally. The bots then rather avoid what helps the strongest
player, and "Show best move" goes by it too. Only with a big network. In quick matches it
did not win more often; with reading ahead it is not tested yet.

Tick "Bots step by step" to make the bots wait before each of their turns until
you press "Next move" (or N). "Restart this game" starts over with the same
setup and seat.

The page lists every step since your last turn with what it cost and gained,
and shows each player's board: buildings, the income under them, tracks, faction
powers and which special actions are left. "Show evaluation" adds what the bots'
network expects, and what it would have preferred to each of your choices.
"Show best move" compares your options by reading ahead from each of them. It goes on
until you move, press Stop, or its memory of 2 GB is full (`--hint 30` ends it after 30 seconds).
From then on it comes by itself at each of your turns in that game; untick the box under it to stop that.

Hexes are named as on Board Game Arena and Snellman's site: the letter of the row and
the number of the land hex in it. River hexes do not count; `R~B3` is the third one of row B.

### Looking back at a finished game

Once a game is over, press "Analyse this game", click anywhere on the graph of the evaluation,
or press the left arrow. The board then shows that moment, and the graph of the whole game stays.
The left and right arrow keys go one move back or forward, with Shift to the next one of
your own; Escape closes it. Going forward keeps what was read about that line; any other step starts anew. "Play on from here" goes on with the game from that moment: you
play your own seat and the bots the others, and the finished game stays as a bookmark. "Back to analysis" returns to the move where you
went on, and keeps what you played as a bookmark. At the top are the best four moves, which it keeps thinking about while
you look, next to what was really played and how many points that cost. This works for
saved games and for games copied from elsewhere too. It needs bots with a network.

### Advice for a game that you play elsewhere

The board can also follow a game of four with the base factions that you play on a
site or at a table, if the others there are fine with a bot's advice:

1. Choose "Mirror a game" on the starting screen.
2. Copy the start: map, factions in turn order, which seat is yours, the points
   everyone starts with, the six round tiles, the seven pass tiles and the rule for the
   turn order. If that can't be, the form says why.
   The form expects that the auction for the factions is still to come and that you enter it too;
   if not, change that. With an auction the page also says what every seat is worth by the bots' estimate, and what they would bid.
3. Enter every decision of all four players, in the order of the game; above the options is
   whose it is, also when someone may take power from a neighbour. N ends a turn.
4. "Show best move" and, with a big network, the ? next to an option work for whoever is to decide, and "Show
   evaluation" for everyone. The bots never move by themselves.
5. "Undo the last entry" takes back one click at a time, of any player.

"Starting screen" saves such a game if you want, and "Import a replay" opens it again; so
does `--game FILE`. That works for games against bots too.

For a finished game on Board Game Arena (site in Dutch), save its page with Ctrl+S,
"Webpage, Complete", and import that page. Keep the folder that comes with it next to it.

## Small networks, on the processor

    cargo run --release --bin ai -- train --minutes 60 --out nets/mine
    cargo run --release --bin ai -- match nets/mine/final.net greedy
    cargo run --release --bin hexterra -- play --players 4 --bots 3 --bot nets/mine/final.net

These were the first bots. The big networks below are much stronger, but these
need no graphics card, and an hour of training already gives one that plays.

All bots are for four players. A bot lists every sensible way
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
leaves them out). Of the networks here small-tiles, small-maps, small3 and big6 have learned
them, and the landscapes.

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
programs, or the list for a new game on the page, you play on another map. Small-maps
and big6 get the map as an input, and practised on all of these and on 100,000
random ones. Big networks from before that are adapted to a map without training
and still play well; the small ones for the processor play clearly worse there.

Not included: other expansions, and bidding for factions. Matches between networks
can start with the points that an auction would give, see below.

## The big networks

Transformers that are trained on the graphics card and are meant to play well
without reading ahead. big6 has 7.5 million weights in 8 layers; small-maps has the
same design with 1.1 million in 4 layers.

<img src="images/big-network.png" width="600" alt="Diagram of the big network: up to 80 land hexes, 4 players and the rest become up to 85 tokens, which go through 8 transformer layers. The map is an input too: what is around each hex, and what every two hexes are to each other. One part then judges the position with 5 answers per player, the other scores all possible moves at once.">

There are two ways to use one:

- **One look:** it scores all possible moves at once, from the position before the
  move.
- **Judging:** it looks at the position after a move, and predicts for every player
  the points still to come, the chance of winning, and the area and cults at the end.

Together they are strongest: one look picks four moves, judging picks the best of
those. On the board the bots also read ahead with it.

Unlike the networks for the processor these see who owns every building, where
bridges are, what each player can reach and how far their area could grow. Up to
big5 they knew the original map by heart. Since then the map is an input, so that
one network plays on any map: what lies around every hex, and for every two hexes
their distance, the shipping needed and whether a bridge fits.

### What they need

Their own Python with PyTorch, run from this folder, and the program that plays the
games:

    python -m venv big\.venv
    big\.venv\Scripts\pip install torch --index-url https://download.pytorch.org/whl/cu126
    big\.venv\Scripts\pip install numpy triton-windows
    cargo build --release --bin big
    copy target\release\big.exe big\big.exe

The board and `ai match` only need the first three lines.

### Matches

Two networks, two seats each. `--own 4` lets both judge the best four of their one
look, `--own 1` is that look alone. `--map`, `--extra-tiles` and `--landscapes` work
here too:

    big\.venv\Scripts\python.exe big\match.py nets/big6/final.pt nets/small-maps/final.pt `
      --helper nets/run3/stopped.net --own 4 --setups 100

Up to four different ones at a table, each with its own goal if you like. `strong=10`
lets the strongest opponent count more, `win=1` plays only for the chance of winning,
`town=5` finds every town worth 5 extra points. With `--auction` everyone starts
with the points that an auction would give, by what the networks think of the seats:

    big\.venv\Scripts\python.exe big\party.py nets/big6/final.pt,look=4 nets/big6/final.pt,look=4,win=1 `
      nets/small-maps/final.pt --setups 100 --auction --exe big/big.exe

### Training

A network learns from games that networks played: from how those ended, or from
what a stronger network thinks of the positions in them. Only few positions of each
game are used, or it learns the games by heart.

| Program | What it does |
|---|---|
| `big/play.py` | a network plays itself and saves the positions; a stronger one can judge them |
| `big/train.py` | learns from the results of games: big1 to big6 |
| `big/live.py` | the same, while it plays those games itself: small-maps |
| `big/small.py`, `big/lessons.py` | a small network learns what a big one thinks |
| `big/anymap.py` | turns a network that knows one map by heart into one for any map |
| `big/humans.py`, `src/bin/human.rs` | work out games of people, to start practice games from |

The scripts `big/run-*.sh` hold the exact commands of every training, and the logs in
`nets/` how it went. They keep games on a `D:` drive and use copies of `big.exe`
under other names (see `CODE.md`), so change those first. The state is saved
regularly; a file called `pause` next to it makes most of them save and stop, and the
same script goes on from there.

`big/model.py` is the network, and `src/ai/big.rs` with `src/bin/big.rs` play the games.

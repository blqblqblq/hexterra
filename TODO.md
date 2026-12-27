# To do

## Today (26 December)
- [x] Test pausing and resuming in the new `big/train.py`.
- [x] 8-hour training of `nets/big2`, done at 21:46 (log `nets/big2.log`): 76.8%
      ±0.9 against the hour 8 bot, 63.1% ±0.9 against the first big network.

## Tomorrow (27 December)
- [x] Look at the result of big2. It doesn't learn games by heart: error 19.7
      on games it learned from, 19.6 on new ones, both still falling slowly.
- [x] Let big2 judge the user's digging game (`games/2026-12-26-digging.txt`): two
      digging upgrades in round 4. On instinct it dislikes them as much as hour
      8 did (lead 6.0 before, -5.2 after). In 200 replays each by big2 they cost
      only 3.1 ±0.6 points of lead against a trading house first (hour 8: 6.3),
      so its instinct still undervalues cheap spades: a test for big3.
- [ ] **Look once, then compare all options.** Built on 26 Dec and learning in
      `nets/big3` (27 Dec, 00:07 to about 08:30, see CLAUDE.md). In a trial of 10
      minutes its own shortlist of 4 already did as well as the small network's
      8 (43% and 42% against big2, ±4). Finished: 54.3% ±0.9 with its own 4,
      50.1% with the small network's 8. Used on the board and when reading ahead
      since 27 Dec (`own_choice` in `src/ai/search.rs`). Still to do: measure
      what it gains when reading ahead.
- [x] **A small copy of big3**: no use. On instinct 50.3% ±0.7 against its
      teacher (four times as wide: 50.8%). With 0.1 seconds each, reading 4,100
      positions against 28, it won 37.8% ±4.0 against big3 (120 games). The user
      dropped the small networks on 27 Dec.
- [ ] **Measure the areas in human-style setups.** Finished big2, no nudge, only
      games with one neighbouring pair on the colour wheel (the best possible
      with 4 players, and what people pick). Good players: the largest area is
      often about 15 (the user's estimate). Practice games of big2 at 3.5 hours:
      12.7 with one pair, 12.4 with two, 12.1 with three.

## Next: judgement and first look must agree (the user, 27 Dec)
- [ ] The user's idea: what big3 expects of a position should equal what it expects
      after the best move there. In its own games it nearly does: the jump per
      decision is 0.25 on average, spread 1.1, above 3.4 in 1 of 100. In the user's
      Witches game it does not: before the first town of round 6 it expects
      -13.9, while its own first look puts a move with a town on top, judged
      +0.3. So teach the judgement of a position the best of its options
      (`Chooser` data has both), next to the real results, which must stay.
  - And start more practice games from positions with such a jump.
  - It does not help against mistakes that stay the same from move to move, like
    the Swarmlings stronghold: big3 -11.6 before, -19.2 after; its first look
    puts it 29th of 75. Digging with Chaos Magicians: 25th of 54, 6.9 to 0.4.
    Big2 and big3 hardly differ in these games (`games/2026-12-27-big2-big3.html`).
    Those need unusual openings and longer play from there.

## Next: why the stronghold in round 1 stays undervalued (27 Dec)
- Test with 100 setups, Swarmlings, lead with a stronghold in round 1 minus
  without: big2 -15.0 at first glance, -3.1 ±1.4 played out; big3 -7.8 and 0.0
  ±1.5. So last night's forced openings halved the mistake.
- In big3's own practice games of the last hours, from round 1 on with that
  stronghold: expected growth of the lead -18.4, taught -15.8, really -9.0 ±0.4
  (without: -11.5, -11.7, -11.6). Only 17% of what is taught in round 1 comes
  from the real result (`LAMBDA` 0.96 per decision in `src/ai/big.rs`), and only
  1 in 2,600 positions is of this kind.
- [x] Teach positions after a forced opening the real result; keep more of them;
      always judge the stronghold as an option in round 1. Trained for an hour as
      `nets/big3-openings` (27 Dec). Stronghold minus none, at first glance / played out:
      Swarmlings -1.0 / -1.6 ±1.6 (big3 -7.8 / 0.0), chosen in 47% (6%);
      Witches -6.3 / -11.7 ±1.7 (big3 -13.4 / -7.9 ±1.8), chosen in 15% (0%);
      Halflings -27.5 / -27.5 and Darklings -52.5 / -55.5 stay bad. In the user's
      game the stronghold is now first of 75 in its first look.
  - The price: 48.4% ±0.9 against big3 and 48.6% ±1.2 against big2 (big3: 54.3%).
  - The jump before the Witches' town is still there: -18.3 against -4.5 for the
    best move. An hour with few such positions changed nothing.
- [ ] Big4, `sh big/run4.sh`: this recipe for a night, with 25% forced games and
      15% that begin again at or before a surprise. Ready; waits for the user's go.
- [ ] Later, on its own: a higher `LAMBDA` (0.98).
- [ ] **Better practice games than the teacher's** (the user, 27 Dec). It gives 70 to
      75% of what is learned, but plays much worse than big3. First measure how
      many games a second big3 plays on its one look alone (now some 6 judgements
      per decision, 3 games a second; the teacher 330). Then try trainings with
      less or none of the teacher's games. If that is too slow: copy big3 into a
      small transformer with a `Chooser`, on the graphics card; copying it into
      the old kind of small network did not work.

## Next: big5
- [ ] Games by big4 in `D:/hexterra/positions/big4/for-training-big5`, most moves
      after one look (`big/play.py --sparse 8`), with big3 and big3-openings in
      half of the games. What counts is the number of games, not of positions:
      big4 learned by heart from 43,500 games of big3 and its own.
- [ ] Train with `--order` and only games in the new turn order.
- [ ] Measure what the new turn order does to how well big4 judges positions.
- [ ] The distances (`--far`) did not help in 45 minutes: 49.9% ±0.9.

## Next: factions and auction
- [ ] If the areas are still too small there: use more setups with one
      neighbouring pair in the next training (now 15% of the games).
- [ ] **Big3**, decided by the user on 26 Dec. In the training of 27 Dec: all but
      the auction, which waits for a later one. The parts:
  - choosing moves directly ("Look once" above), not only judging positions;
  - games that start with the faction auction (below);
  - again a nudge towards large areas and many buildings at first, tapering off
    towards the end, so the network finds the switch from building to points
    itself. The nudge of big2 (0 to 2 per building in the area) worked only
    while it was on: largest area 12.5 in practice games, 11.8 once it had
    faded. Try a few strengths briefly first, and fade more slowly. Losing matches while the
    nudge is on is fine; judge at the end, against big2 without a nudge.
  - practice games that start with unusual openings, such as a stronghold in
    round 1 or 2 (added 26 Dec). The teacher never had one that early with
    Swarmlings in 2,664 games, and undervalues it: in the user's game it expected
    a lead of -17.4 where 700 replays ended at -7.7. First check whether big2
    has the same blind spot. Afterwards compare the win rate of Swarmlings,
    now the weakest faction (4% for the hour 8 bot, 25% is even).
    How (the user, 26 Dec): in part of the practice games, force a player to
    build the stronghold in round 1, or forbid it, for every faction; the rest
    of the game is played freely. Learn only from positions after the forced
    choice, and don't teach the move prediction that the forced move was good.
    Measured with big2 on 26 Dec: points of lead a stronghold in round 1 gains,
    from the first moment it is possible, at first glance and played out (150
    setups each, about ±1.3): Giants +1, +19; Alchemists +3, +12 (but see the
    flaw with points below); Swarmlings -15, -1; Auren -5, -5; Witches -23,
    -10; Nomads -14, -16; all others clearly worse, -24 to -57. With 5 points
    per stronghold in round 1 (240 new setups, ±2.2; without in brackets):
    Giants +21 (+19), Alchemists +19 (+10), Auren 0 (-7), Swarmlings -4 (-1),
    Witches -6 (-13), Nomads -9 (-16). So practise it
    most with Giants, Swarmlings, Witches and Alchemists.
  - Why the nudge may work: in 800,000 round 6 positions of big2, a player's lead is
    3.4 points higher per extra building (same faction). First in area with
    15+ ends 18.9 ahead, with 13 it is 15.4. Being ahead in points and
    having more buildings hardly go together (correlation 0.2). At an equal
    score in round 4, one more building still means 2.2 points more lead at the
    end. No proof yet: it doesn't compare different choices in one position.
  - May help too: go back to round 3 or 4 of games with a large area and play
    on from there many times. Don't just repeat those games: that teaches too
    much optimism.
- [x] Does big2 have the Swarmlings blind spot too? Yes
      (`games/2026-12-26-swarmlings.json`, the user in seat 1, won with 159). Its
      instinct puts the stronghold in round 1 (move 47) at a lead of -22 and a
      temple at -12. In 150 replays each by big2 itself the stronghold ended at
      +2.9 ±0.9 and the temple at -9.9 ±0.7. A clear test for big3.
- [x] **Alchemists can pay with points first** (`src/ai/plan.rs`, 26 Dec).
      Before, the bots could only do so when all power was gone, burning
      included, so they never saw what experts do a lot (the user).
      Big2 hardly uses it yet (2.4 points a game instead of 0.9, lead +0.4
      ±0.4): it has to learn this in training. Its Alchemists upgrade digging
      0.4 times a game, its Halflings 2 times.
  - Also test, from the user: Alchemists and Halflings should upgrade digging
    and dig a lot in the round that pays 2 points per spade.
- [x] **Power is no longer wasted** (`src/ai/plan.rs`, 26 Dec, from the user).
      Before passing, bots can convert just enough power to lose no income, or
      everything into coins, workers or a priest. With room for fewer than 4
      power, they can turn 1 or 2 into coins before an action, so power from
      neighbours still fits. In the last round, passing converts all of it.
      No gain yet with big2 on instinct (1,200 games, both changes against
      neither): 49.7% ±0.9 wins, lead -0.1 ±0.1, though it picks a new option
      twice a game. Measure again after big3.
- [x] New `big/big.exe` for big3, so its practice games have both.
- [ ] **Towns that are ready but not founded yet** (`games/2026-12-26-witches.json`,
      the user as Witches, seat 3, lost 136 to 138 against big2). The user kept two
      towns for round 6 (5 points per town, and 5 more for Witches). Big2's
      instinct missed them, even one move away: lead -14.8 at the start of round
      6, while its own 100 replays from there ended at +10.5 ±0.3.
  - In big2's own games towns are priced in well (jump of 1.4 on average), also
    by bridge or with a sanctuary, so what is special here is not known yet.
  - Ideas for big3: tell the network which players can found a town with one
    more move (like the outlook inputs for area), and start some practice games
    from positions in the user's saved games. Test on this game and the other two.
- [ ] **Faction auction**, in the engine and on the board, so a bad faction at
      the start is made up for in points. Rules, from the user (26 Dec):
  - Four factions go up for auction. Three choices in the board's drop-down:
    each player picks one (the usual way), fully random, or random with only
    one neighbouring pair.
  - A faction is worth 40 starting points instead of 20. Players take turns;
    a bid means accepting fewer points for a faction (35, then 34, ...).
  - Whoever is outbid bids again, on the same faction or on any other.
  - It ends as soon as every faction has a bid, usually when someone who was
    outbid takes the last one for 40. Everyone starts with the points they bid.
  - The seat (turn order) comes with the faction, so bids cover that too.
  - Bots can bid with the network: its predicted points per faction say how
    many points each one is worth.
  - Also in the next training. When bots choose for free (a quarter of the
    practice games) they nearly always take brown, black, gray and green or red.

## Later
- [ ] Ask whether `D:/hexterra/positions/teacher-run3/for-training-big1` (32 GB, old format) can go.
- [ ] Measure how much 1 second of thinking adds for the big network.
- [ ] Let training use several graphics cards: one learns, the others play.
- [ ] Let the bots play for the win instead of the lead.
- [ ] Add the results of run 3 and the big network to the experiments document.

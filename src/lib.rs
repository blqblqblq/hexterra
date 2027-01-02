//! Rules engine for the Terra Mystica base game: 14 factions, 2 to 5 players.
//!
//! ```
//! use hexterra::{Config, MoveList, Rng, State};
//!
//! let mut rng = Rng::new(1);
//! let mut game = State::new(&Config::new(3), &mut rng);
//! let mut moves = MoveList::new();
//! while !game.is_over() {
//!     game.legal_moves(&mut moves);
//!     let m = moves[rng.below(moves.len())];
//!     game.apply(m);
//! }
//! println!("{:?}", game.scores());
//! ```
//!
//! `State` is plain `Copy` data with no heap allocation, so a search can
//! simply copy it instead of undoing moves.

pub mod ai;
pub mod auction;
pub mod board;
pub mod builder;
pub mod data;
mod moves;
mod rng;
mod state;

pub use moves::{Conv, Move, MoveList, HEX_NAMES, PASS_FINAL};
pub use rng::Rng;
pub use state::{
    Config, Extra, FinalScore, IllegalMove, NextIncome, Pending, Phase, Player, Price, State, NONE,
    USED_BONUS, USED_FAVOR, USED_STRONGHOLD,
};

//! Computer players for four-player games.
//!
//! A bot looks one decision ahead: `plan` lists every sensible way to finish
//! the current decision, an evaluator scores the resulting positions, and the
//! best one is played. With `search`, a network bot also reads further ahead;
//! that is meant for playing, not for training.

pub mod arena;
pub mod big;
pub mod bot;
pub mod dataset;
pub mod deeper;
pub mod digs;
pub mod features;
pub mod greedy;
pub mod human;
pub mod net;
pub mod party;
pub mod plan;
pub mod search;
pub mod taste;
pub mod towns;
pub mod train;

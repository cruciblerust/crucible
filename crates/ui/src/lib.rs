//! Crucible's terminal UI, shared by its sides.
//!
//! The screen (`screen`), the two ways a frame reaches the terminal
//! (`presenter`: inline, in the scroll flow, or on the alternate screen),
//! what the terminal can do (`capabilities`) and its size (`terminal`); the
//! run as a map (`map`) and what stays on screen after it (`report`).

pub mod capabilities;
pub mod live;
pub mod map;
pub mod presenter;
pub mod report;
pub mod screen;
pub mod terminal;

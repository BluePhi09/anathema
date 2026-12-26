//! Finishes what Migration Assistant began. It copies accounts, apps and settings into a staging folder and restarts;
//! a real Mac then starts a small second macOS that puts them in place. Anathema has none, so this does it, early in
//! the next start, before any daemon runs and before macOS empties the staging folder.
//!
//! Everything is a rename on one volume that never goes over something else, so a power cut at any moment leaves each
//! file in exactly one place, and the next start goes on from there. How often it was tried is the end of the
//! request's own name: that can be changed on a disk without a free byte, where nothing could be written.
#![cfg(unix)]

mod fd;
mod jobs;
mod mover;
pub mod request;
pub mod words;

pub use mover::{run, Options, Outcome};

//! Offline analysis and processing of recordings. Nothing here runs in the
//! device callback. Functions are pure and deterministic, take stereo frames
//! with their sample rate, and poll `cancel` often enough to stop within a
//! fraction of a second.
#![allow(dead_code)]
pub mod analysis;
pub mod repair;
pub mod separate;
pub mod stretch;
pub mod tune;

pub type Frame = [f32; 2];
/// Polled by long jobs. Return true to abandon the work.
pub type Cancel<'a> = &'a dyn Fn() -> bool;

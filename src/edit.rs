//! Song edits shared by the editor and the Producer. Each function validates
//! its arguments, changes a `Project` in place and returns a short past-tense
//! label. On an error the project may be half edited: work on a clone.
#![allow(dead_code)]

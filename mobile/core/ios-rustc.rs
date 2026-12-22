// iroh and iroh-relay also request a standalone cdylib, which needs Apple's linker.
// Only its Rust library is consumed by the iPhone static archive.
use std::{
    env,
    process::{exit, Command},
};
fn main() {
    let mut args = env::args_os().skip(1);
    let mut rustc = Command::new(args.next().unwrap());
    let mut args: Vec<_> = args.collect();
    if args
        .windows(2)
        .any(|a| a[0] == "--crate-name" && (a[1] == "iroh_relay" || a[1] == "iroh"))
    {
        if let Some(i) = args
            .windows(2)
            .position(|a| a[0] == "--crate-type" && a[1] == "cdylib")
        {
            args.drain(i..i + 2);
        }
    }
    exit(rustc.args(args).status().unwrap().code().unwrap_or(1));
}

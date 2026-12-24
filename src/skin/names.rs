//! What each control is called. Screen readers say it, and guidance, tours and
//! the list of controls find a control by it.
//!
//! A name comes first, and anything that varies follows " · ": the track it
//! belongs to, its value or its keys.
use eframe::egui::*;
use std::cell::RefCell;

thread_local! {
    static OWNER: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}
/// Names what the controls drawn next belong to, until it is dropped.
#[must_use]
pub struct Owner(());
pub fn owner(name: &str) -> Owner {
    OWNER.with_borrow_mut(|all| all.push(name.to_owned()));
    Owner(())
}
impl Drop for Owner {
    fn drop(&mut self) {
        OWNER.with_borrow_mut(|all| all.pop());
    }
}
/// A name with its owner, such as "Mute · Bass".
pub fn called(name: &str) -> String {
    OWNER.with_borrow(|all| match all.last() {
        Some(owner) if !owner.is_empty() => format!("{name} · {owner}"),
        _ => name.to_owned(),
    })
}
/// The part of a label that stays the same.
pub fn name_of(label: &str) -> &str {
    label.split(" · ").next().unwrap_or_default().trim()
}

pub trait Named {
    /// Gives a control a name its text does not say.
    fn named(self, name: &str) -> Self;
    /// Gives a line of controls the name written at its start.
    fn grouped(self, name: &str) -> Self;
}
impl Named for Response {
    fn named(self, name: &str) -> Self {
        self.ctx
            .accesskit_node_builder(self.id, |node| node.set_label(called(name)));
        self
    }
    fn grouped(self, name: &str) -> Self {
        self.ctx.accesskit_node_builder(self.id, |node| {
            node.set_role(accesskit::Role::Group);
            node.set_label(called(name));
        });
        self
    }
}

#[test]
fn controls_say_what_they_belong_to() {
    assert_eq!(called("Mute"), "Mute");
    {
        let _bass = owner("Bass");
        assert_eq!(called("Mute"), "Mute · Bass");
    }
    assert_eq!(called("Mute"), "Mute");
    assert_eq!(name_of("Undo · Ctrl+Z"), "Undo");
}

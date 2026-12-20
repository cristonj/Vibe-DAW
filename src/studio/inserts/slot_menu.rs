//! Context actions for an individual insert slot.

use super::*;
impl Inserts {
    pub(crate) fn add_effect(&mut self, t: &Track) {
        self.open(t);
        self.browsing = true;
    }
}
pub(super) fn action(hit: &Response, t: &Track, i: usize) -> Option<&'static str> {
    let mut action = None;
    hit.context_menu(|ui| {
        for (name, reason) in [
            ("Bypass", None),
            (
                "Move up",
                (i == 0 || t.inserts[i - 1].instrument).then_some("No earlier effect"),
            ),
            (
                "Move down",
                (t.inserts[i].instrument || i + 1 == t.inserts.len())
                    .then_some("No later effect or fixed instrument"),
            ),
            ("Reset parameters", None),
            ("Remove", None),
        ] {
            if menu_item(ui, name, reason) {
                action = Some(name);
            }
        }
    });
    action
}

//! Finds controls where they are drawn, by the names screen readers use.
use super::*;

/// What someone would point at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Is {
    /// Words, which can be selected but do nothing, and whole windows, whose
    /// titles read like buttons.
    Text,
    /// A line of Settings, with a control at its end.
    Row,
    Control,
}
impl Is {
    pub(crate) fn of(role: egui::accesskit::Role) -> Self {
        match role {
            egui::accesskit::Role::Label | egui::accesskit::Role::Window => Self::Text,
            egui::accesskit::Role::Group => Self::Row,
            _ => Self::Control,
        }
    }
    pub(crate) fn shown(self, r: &Response) -> bool {
        match self {
            Self::Text => false,
            Self::Row => true,
            Self::Control => r.sense != Sense::hover(),
        }
    }
}
/// Every control on screen with this name, and the whole label it has.
fn named(ctx: &Context, name: &str) -> Vec<(Id, Is, String)> {
    ctx.enable_accesskit();
    ctx.viewport(|v| {
        let Some(state) = &v.this_pass.accesskit_state else {
            return vec![];
        };
        let nodes = state.nodes.iter();
        nodes
            .filter_map(|(id, node)| {
                let label = node.label().or(node.value())?;
                name_of(label)
                    .eq_ignore_ascii_case(name)
                    .then(|| (*id, Is::of(node.role()), label.to_owned()))
            })
            .collect()
    })
}
/// A control in the main window, wherever it is.
pub(super) fn control(ctx: &Context, name: &str, owner: Option<&str>) -> Option<Id> {
    best(ctx, name, owner, |_| true).map(|r| r.id)
}
/// The control that fits best: the right track, in the right place, in view.
pub(super) fn best(
    ctx: &Context,
    name: &str,
    owner: Option<&str>,
    here: impl Fn(&Response) -> bool,
) -> Option<Response> {
    named(ctx, name)
        .into_iter()
        .filter_map(|(id, is, label)| {
            let r = ctx.read_response(id)?;
            if !is.shown(&r) || !r.rect.is_positive() {
                return None;
            }
            let of = label.split_once(" · ").map_or("", |(_, of)| of);
            if !here(&r) || owner.is_some_and(|o| !of.is_empty() && !of.contains(o)) {
                return None;
            }
            let score = (
                owner.map_or(of.is_empty(), |o| of == o),
                in_view(&r),
                is,
                std::cmp::Reverse(r.rect.top() as i32),
            );
            Some((score, r))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, r)| r)
}
/// Everything small on screen that a label could hide: words and controls.
pub(super) fn around(ctx: &Context) -> Vec<Rect> {
    let ids: Vec<Id> = ctx.viewport(|v| {
        let state = v.this_pass.accesskit_state.as_ref();
        state.map_or(vec![], |s| s.nodes.keys().copied().collect())
    });
    let seen = |id| {
        let r = ctx.read_response(id)?.interact_rect;
        (r.is_positive() && r.height() < 60.).then_some(r)
    };
    ids.into_iter().filter_map(seen).collect()
}
/// Enough of it shows to point at.
pub(super) fn in_view(r: &Response) -> bool {
    r.interact_rect.is_positive()
        && r.interact_rect.area() >= 0.45 * r.rect.area().min(r.ctx.screen_rect().area())
}
/// What a control says it is set to, to notice when someone changes it.
pub(super) fn value(ctx: &Context, id: Id) -> Option<String> {
    ctx.viewport(|v| {
        let node = v.this_pass.accesskit_state.as_ref()?.nodes.get(&id)?;
        Some(format!(
            "{:?} {:?} {:?} {:?}",
            node.numeric_value(),
            node.toggled(),
            node.value(),
            node.label()
        ))
    })
}

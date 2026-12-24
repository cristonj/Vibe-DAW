//! Two versions of a channel's effects to switch between by ear.
use super::*;
use crate::model::ChannelFx;

/// The effects and how much echo and reverb a track has.
type Sound = (ChannelFx, f32, f32);
pub(super) type Wet<'a> = Option<(&'a mut f32, &'a mut f32)>;

/// Side A and side B. Both live as long as the song stays open.
#[derive(Default)]
pub(crate) struct Compare {
    sides: Option<[Sound; 2]>,
    active: usize,
}
fn read(fx: &ChannelFx, wet: &Wet) -> Sound {
    let (echo, space) = wet.as_ref().map_or((0., 0.), |(a, b)| (**a, **b));
    (fx.clone(), echo, space)
}
fn write(sound: &Sound, fx: &mut ChannelFx, wet: &mut Wet) {
    *fx = sound.0.clone();
    if let Some((echo, space)) = wet {
        (**echo, **space) = (sound.1, sound.2);
    }
}
impl Compare {
    /// Undo or Producer may have changed the effects since the last look.
    fn follow(&mut self, now: Sound) {
        let Some(sides) = &mut self.sides else { return };
        if now == sides[self.active] {
            return;
        }
        if now == sides[1 - self.active] {
            self.active = 1 - self.active;
        } else {
            sides[self.active] = now;
        }
    }
    fn choose(&mut self, side: usize, fx: &mut ChannelFx, wet: &mut Wet) {
        // The other side starts as a copy of this one.
        let sides = self.sides.get_or_insert_with(|| {
            let now = read(fx, wet);
            [now.clone(), now]
        });
        sides[self.active] = read(fx, wet);
        self.active = side;
        write(&sides[side], fx, wet);
    }
    pub(super) fn keys(&mut self, ui: &mut Ui, fx: &mut ChannelFx, wet: &mut Wet) {
        self.follow(read(fx, wet));
        for (side, name) in ["A", "B"].into_iter().enumerate() {
            let hit = choice_key(ui, name, self.active == side);
            let hit = hit.on_hover_text(match (&self.sides, side) {
                (None, 1) => "Start a second version from a copy of this one",
                _ => "Switch between two versions of these effects",
            });
            if hit.clicked() && side != self.active {
                self.choose(side, fx, wet);
            }
        }
        let other = ["B", "A"][self.active];
        let differs = self
            .sides
            .as_ref()
            .is_some_and(|s| s[0] != s[1] || read(fx, wet) != s[self.active]);
        let copy = InkButton::new(format!("Copy to {other}"));
        if ui
            .add_enabled(differs, copy)
            .on_hover_text(format!("Make {other} the same as this version"))
            .clicked()
            && let Some(sides) = &mut self.sides
        {
            sides[1 - self.active] = read(fx, wet);
        }
    }
    /// Edits made in the panel belong to the side that is on.
    pub(super) fn keep(&mut self, fx: &ChannelFx, wet: &Wet) {
        if let Some(sides) = &mut self.sides {
            sides[self.active] = read(fx, wet);
        }
    }
}

#[test]
fn each_side_keeps_its_own_edits_and_undo_finds_the_right_one() {
    let mut c = Compare::default();
    let mut fx = preset("Vocal");
    let first = fx.clone();
    c.choose(1, &mut fx, &mut None);
    assert!(fx == first);
    fx.width = 0.5;
    c.keep(&fx, &None);
    let second = fx.clone();
    c.choose(0, &mut fx, &mut None);
    assert!(fx == first && c.active == 0);
    c.choose(1, &mut fx, &mut None);
    assert!(fx == second);
    // Undoing the switch puts the first version's sound back.
    c.follow((first, 0., 0.));
    assert_eq!(c.active, 0);
    assert!(c.sides.as_ref().unwrap()[1].0 == second);
}

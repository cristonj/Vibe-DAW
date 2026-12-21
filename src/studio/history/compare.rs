use super::*;
const GREEN: Color32 = Color32::from_rgb(138, 218, 178);
fn outline(p: &Painter, r: Rect, col: Color32) {
    p.rect_stroke(r, 3., Stroke::new(1.5_f32, col), StrokeKind::Inside);
}
impl Studio {
    pub(crate) fn compared_song(&self) -> &Project {
        let h = &self.history.versions;
        if h.listening
            && let Some((song, _)) = &h.compare
        {
            song
        } else {
            &self.project
        }
    }
    pub(crate) fn compare_strip(&mut self, ctx: &Context) {
        let h = &self.history.versions;
        let Some((_, changes)) = &h.compare else {
            return;
        };
        let mut jump = None;
        let mut swap = false;
        let mut close = false;
        TopBottomPanel::top("compare-strip")
            .exact_height(34.)
            .frame(frame(PANEL, 10, 2))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    swap = ui
                        .add(InkButton::new(if h.listening {
                            "B · Checkpoint"
                        } else {
                            "A · Current"
                        }))
                        .on_hover_text("Switch between current song and checkpoint")
                        .clicked();
                    close = ui.add(InkButton::new("Done")).clicked();
                    ScrollArea::horizontal().show(ui, |ui| {
                        let mut seen = std::collections::BTreeSet::new();
                        for c in &changes.0 {
                            if !seen.insert(c.track) {
                                continue;
                            }
                            let lines = changes
                                .0
                                .iter()
                                .filter(|x| x.track == c.track)
                                .map(|x| x.label.as_str())
                                .collect::<Vec<_>>();
                            if ui
                                .add(InkButton::new(&c.label))
                                .on_hover_text(lines.join("\n"))
                                .clicked()
                            {
                                jump = c.track;
                            }
                        }
                        if changes.is_empty() {
                            label(ui, "No changes");
                        }
                    });
                });
            });
        if let Some(i) = jump.and_then(|id| self.project.tracks.iter().position(|t| t.id.0 == id)) {
            self.select(i, None);
        }
        if swap || close {
            let h = &mut self.history.versions;
            h.listening = !h.listening && !close;
            if close {
                h.compare = None;
            }
            if self.playing
                && let Some(player) = &self.player
            {
                player.refresh(self.compared_song(), self.beat, false);
            }
        }
    }
    pub(crate) fn compare_clips(
        &mut self,
        ui: &mut Ui,
        p: &Painter,
        origin: Pos2,
        ppb: f32,
        row: f32,
    ) {
        let rect = |i: usize, c: &Clip| {
            Rect::from_min_size(
                origin + vec2(c.start * ppb + 1., row * i as f32 + 3.),
                vec2((c.length * ppb - 2.).max(4.), row - 6.),
            )
        };
        if let Some((old, _)) = &self.history.versions.compare {
            for (i, t) in self.project.tracks.iter().enumerate() {
                let past = old.tracks.iter().find(|x| x.same_identity(t));
                for c in &t.clips {
                    let prev = past.and_then(|x| x.clips.iter().find(|v| v.id.0 == c.id.0));
                    if prev != Some(c) {
                        let now = rect(i, c);
                        outline(p, now, GREEN);
                        if let Some(o) = prev
                            && o.start != c.start
                        {
                            let before = rect(i, o);
                            outline(p, before, DIM);
                            line(p, before.center(), now.center(), GREEN.gamma_multiply(0.6));
                        }
                    }
                }
                if let Some(past) = past {
                    for c in &past.clips {
                        if !t.clips.iter().any(|v| v.id.0 == c.id.0) {
                            outline(p, rect(i, c), DIM);
                        }
                    }
                }
            }
        }
        let mut action = None;
        for (i, t) in self
            .project
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.name.ends_with(" · alternates"))
        {
            for (j, c) in t.clips.iter().enumerate() {
                let Some(group) = c.group else { continue };
                let Some((a, b)) = self.project.tracks.iter().enumerate().find_map(|(a, t)| {
                    t.clips
                        .iter()
                        .position(|x| x.id.0 == group.0)
                        .map(|b| (a, b))
                }) else {
                    continue;
                };
                let r = rect(i, c);
                let badge = Rect::from_min_size(r.min + vec2(3., 2.), vec2(82., 20.))
                    .intersect(p.clip_rect());
                if !badge.is_positive() {
                    continue;
                }
                p.rect_filled(badge, 3., PANEL);
                text(
                    p,
                    badge.center(),
                    Align2::CENTER_CENTER,
                    "Alternate",
                    12.,
                    GREEN,
                );
                let hit = ui.interact(badge, ui.id().with(("alternate", i, j)), Sense::click());
                if hit.clicked() {
                    action = Some((i, j, a, b, 0));
                }
                hit.context_menu(|ui| {
                    for (n, name) in ["Keep original", "Keep alternate", "Keep both"]
                        .iter()
                        .enumerate()
                    {
                        if ui.button(*name).clicked() {
                            action = Some((i, j, a, b, n + 1));
                            ui.close();
                        }
                    }
                });
            }
        }
        if let Some((i, j, a, b, op)) = action {
            let mut alt = self.project.tracks[i].clips[j].clone();
            let original = &mut self.project.tracks[a].clips[b];
            match op {
                0 => {
                    original.muted = !original.muted;
                    self.project.tracks[i].clips[j].muted = !original.muted;
                }
                1 | 2 => {
                    if op == 2 {
                        alt.id = original.id;
                        alt.group = original.group;
                        *original = alt;
                    }
                    original.muted = false;
                    self.project.tracks[i].clips.remove(j);
                }
                _ => {
                    original.muted = false;
                    alt.group = None;
                    alt.muted = false;
                    self.project.tracks[i].clips[j] = alt;
                }
            }
        }
    }
    pub(crate) fn compare_notes(
        &self,
        p: &Painter,
        origin: Pos2,
        ppb: f32,
        row: f32,
        lanes: Option<&[i32; 128]>,
    ) {
        let Some((old, _)) = &self.history.versions.compare else {
            return;
        };
        let Some(c) = self.selected() else { return };
        let past = old
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .find(|v| v.id.0 == c.id.0);
        let rect = |n: &Note| {
            let lane = lanes.map_or(127 - n.pitch as i32, |x| x[n.pitch as usize]);
            Rect::from_min_size(
                origin + vec2(n.start * ppb, row * lane as f32 + 1.),
                vec2((n.duration * ppb).max(3.), row - 2.),
            )
        };
        let mut prior = std::collections::HashMap::<_, Vec<&Note>>::new();
        let key = |n: &Note| (n.pitch, n.start.to_bits());
        if let Some(prev) = past {
            for n in &prev.notes {
                prior.entry(key(n)).or_default().push(n);
            }
        }
        let mut added = std::collections::HashMap::new();
        for n in &c.notes {
            if let Some(group) = prior.get_mut(&key(n))
                && let Some(i) = group.iter().position(|x| *x == n)
            {
                group.swap_remove(i);
            } else {
                outline(p, rect(n), GREEN);
                added.entry(n.pitch).or_insert(n);
            }
        }
        for n in prior.into_values().flatten() {
            outline(p, rect(n), DIM);
            if let Some(next) = added.remove(&n.pitch) {
                line(
                    p,
                    rect(n).center(),
                    rect(next).center(),
                    GREEN.gamma_multiply(0.5),
                );
            }
        }
    }
}

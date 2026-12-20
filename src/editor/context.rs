//! Arrangement menus queue edits until the track and clip drawing pass ends.

use super::*;
use std::sync::Arc;

type Edit = Box<dyn FnOnce(&mut Studio)>;
#[derive(Default)]
pub(super) struct Menus(Option<Edit>);
#[derive(Clone)]
struct Clipboard(Vec<CopiedClip>);
#[derive(Clone)]
struct CopiedClip(usize, Clip, Option<Arc<crate::files::Sample>>);
pub(super) fn tint(value: Option<[u8; 3]>, fallback: Color32) -> Color32 {
    value.map_or(fallback, |[r, g, b]| Color32::from_rgb(r, g, b))
}

pub(crate) fn item(ui: &mut Ui, name: &str, key: &str, disabled: Option<&str>) -> bool {
    let mut button = InkButton::new(name).min_size(vec2(202., 24.));
    if !key.is_empty() {
        button = button.right_text(key)
    }
    let hit = ui.add_enabled(disabled.is_none(), button);
    if let Some(reason) = disabled {
        hit.on_disabled_hover_text(reason);
        false
    } else if hit.clicked() {
        ui.close();
        true
    } else {
        false
    }
}

fn clicked(ui: &mut Ui, name: &str) -> bool {
    item(ui, name, "", None)
}

fn position(hit: &Response, x: f32, scale: f32, m: &MeterMap, snap: f32) -> f32 {
    let clicked = hit.secondary_clicked();
    let pointer = hit.interact_pointer_pos();
    hit.ctx.data_mut(|d| {
        let v = d.get_temp_mut_or_default::<f32>(hit.id.with("menu-time"));
        if clicked && let Some(p) = pointer {
            *v = snap_at(m, 0., (p.x - x) / scale, snap).clamp(0., MAX_BEATS)
        }
        *v
    })
}

fn split(c: &mut Clip, at: f32, offset: Option<f32>) -> Clip {
    let mut right = c.clone();
    right.id = crate::model::ObjectId::new();
    let cut = at - c.start;
    right.length = c.end() - at;
    right.start = at;
    c.length = cut;
    if let Some(offset) = offset {
        right.offset = offset;
        right.fade_in = 0.;
        c.fade_out = 0.;
        return right;
    }
    right.notes.retain(|n| n.start + n.duration > cut);
    for n in right.notes.iter_mut() {
        n.duration = (n.duration - (cut - n.start).max(0.)).max(MIN_NOTE_BEATS);
        n.start = (n.start - cut).max(0.)
    }
    c.notes.retain(|n| n.start < cut);
    for n in c.notes.iter_mut() {
        n.duration = n.duration.min(cut - n.start).max(MIN_NOTE_BEATS)
    }
    right
}

fn slice(p: &mut Project, at: f32) {
    for t in &mut p.tracks {
        for j in 0..t.clips.len() {
            let c = &t.clips[j];
            if at - c.start < 0.01 || c.end() - at < 0.01 {
                continue;
            }
            let offset = c.sample.map(|k| {
                let pos = c.offset + (at - c.start) * 60. / p.bpm * 2f32.powf(c.semitones / 12.);
                if c.repeat {
                    pos % p.samples[k].seconds()
                } else {
                    pos
                }
            });
            if offset.is_some_and(|v| v > 8192.) {
                continue;
            }
            let right = split(&mut t.clips[j], at, offset);
            t.clips.push(right);
        }
    }
}

fn group(t: &Track, j: usize) -> Result<Vec<usize>, &'static str> {
    let c = &t.clips[j];
    if c.sample.is_some() {
        return Err("Audio consolidation requires a bounce");
    }
    let mut indices: Vec<_> = (0..t.clips.len()).collect();
    indices.sort_by(|&a, &b| t.clips[a].start.total_cmp(&t.clips[b].start));
    let mut run = Vec::new();
    let mut end = -1.;
    for i in indices {
        let other = &t.clips[i];
        if other.start > end {
            if run.contains(&j) {
                break;
            }
            run.clear();
        }
        run.push(i);
        end = other.end().max(end);
    }
    if run.len() < 2 {
        return Err("Select adjacent or overlapping MIDI clips");
    }
    if run.iter().any(|&i| t.clips[i].muted != c.muted) {
        return Err("Match clip mute settings first");
    }
    Ok(run)
}

fn consolidate(t: &mut Track, run: Vec<usize>) -> usize {
    let mut merged = t.clips[run[0]].clone();
    merged.notes.clear();
    for &i in &run {
        let c = &t.clips[i];
        merged.length = merged.length.max(c.end() - merged.start);
        for mut n in c.notes.iter().copied() {
            n.start += c.start - merged.start;
            merged.notes.push(n)
        }
    }
    let mut k = 0;
    t.clips.retain(|_| {
        k += 1;
        !run.contains(&(k - 1))
    });
    t.clips.push(merged);
    t.clips.len() - 1
}

pub(crate) fn actions(ui: &mut Ui, s: &mut Studio) {
    if clicked(ui, "Slice all at playhead") {
        slice(&mut s.project, s.beat)
    }
    let run = s
        .clip
        .and_then(|j| {
            s.project
                .tracks
                .get(s.track)
                .filter(|t| j < t.clips.len())
                .map(|t| group(t, j))
        })
        .unwrap_or(Err("Select a MIDI clip"));
    if item(ui, "Consolidate", "", run.as_ref().err().copied())
        && let Ok(run) = run
    {
        let j = consolidate(&mut s.project.tracks[s.track], run);
        open(s, s.track, j)
    }
}

impl Menus {
    pub(super) fn apply(self, s: &mut Studio) {
        if let Some(f) = self.0 {
            f(s)
        }
    }

    fn edit(&mut self, f: impl FnOnce(&mut Studio) + 'static) {
        self.0 = Some(Box::new(f))
    }

    fn properties(&mut self, ui: &mut Ui, t: &Track, i: usize, j: Option<usize>) {
        ui.ink_menu_button("Rename…", |ui| {
            let mut name = j.map_or(&t.name, |k| &t.clips[k].name).clone();
            let r = field(ui, &mut name, 180., 60);
            if r.changed() {
                self.edit(move |s| {
                    let t = &mut s.project.tracks[i];
                    if let Some(k) = j {
                        for (a, b) in s.clip_ids(i, k) {
                            s.project.tracks[a].clips[b].name = name.clone();
                        }
                    } else {
                        t.name = name
                    }
                })
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                ui.close()
            }
        });
        ui.ink_menu_button("Color", |ui| {
            for (name, value) in [
                ("Default", None),
                ("Mint", Some(MINT)),
                ("Amber", Some(AMBER)),
                ("Sky", Some(Color32::from_rgb(96, 184, 243))),
                ("Coral", Some(Color32::from_rgb(255, 128, 111))),
            ] {
                if ui
                    .ink_button(RichText::new(name).color(value.unwrap_or(FG)))
                    .clicked()
                {
                    self.edit(move |s| {
                        let t = &mut s.project.tracks[i];
                        let rgb = value.map(|c| [c.r(), c.g(), c.b()]);
                        if let Some(k) = j {
                            for (a, b) in s.clip_ids(i, k) {
                                s.project.tracks[a].clips[b].tint = rgb;
                            }
                        } else {
                            t.tint = rgb
                        }
                    });
                    ui.close()
                }
            }
        });
    }

    fn paste(&mut self, ui: &mut Ui, t: &Track, i: usize, at: f32, name: &str) {
        let data = ui
            .ctx()
            .data(|d| d.get_temp::<Clipboard>(Id::new("clip-copy")));
        let reason = match &data {
            None => Some("Copy or cut a clip first"),
            Some(Clipboard(items))
                if items.iter().any(|CopiedClip(row, c, _)| {
                    *row == 0
                        && (c.sample.is_some() != (t.sound == Sound::Audio)
                            || !t.fits(at + c.start, c.length, None))
                }) =>
            {
                Some("Choose a compatible empty range")
            }
            _ => None,
        };
        if item(ui, name, "", reason)
            && let Some(Clipboard(items)) = data
        {
            self.edit(move |s| {
                if items.iter().any(|CopiedClip(row, c, _)| {
                    s.project.tracks.get(i + row).is_none_or(|t| {
                        c.sample.is_some() != (t.sound == Sound::Audio)
                            || !t.fits(at + c.start, c.length, None)
                    })
                }) {
                    s.status = "Choose compatible empty tracks for all clips".into();
                    return;
                }
                let mut ids = std::collections::BTreeSet::new();
                for CopiedClip(row, mut c, sample) in items {
                    let i = i + row;
                    c.start += at;
                    if let Some(a) = sample {
                        let samples = &mut s.project.samples;
                        c.sample = Some(
                            samples
                                .iter()
                                .position(|x| Arc::ptr_eq(x, &a))
                                .unwrap_or_else(|| {
                                    samples.push(a);
                                    samples.len() - 1
                                }),
                        )
                    }
                    let t = &mut s.project.tracks[i];
                    ids.insert((i, t.clips.len()));
                    c.id = crate::model::ObjectId::new();
                    t.clips.push(c);
                }
                s.set_clips(ids, None);
                s.panes.collapsed = false;
            })
        }
    }

    pub(super) fn clip(&mut self, hit: &Response, s: &Studio, i: usize, j: usize) {
        hit.context_menu(|ui| {
            let t = &s.project.tracks[i];
            let c = &t.clips[j];
            let cut = clicked(ui, "Cut");
            if cut || clicked(ui, "Copy") {
                let ids = s.clip_ids(i, j);
                let top = ids.first().unwrap().0;
                let left = ids
                    .iter()
                    .map(|&(a, b)| s.project.tracks[a].clips[b].start)
                    .fold(f32::INFINITY, f32::min);
                let data = Clipboard(
                    ids.into_iter()
                        .map(|(a, b)| {
                            let mut c = s.project.tracks[a].clips[b].clone();
                            c.start -= left;
                            let sample = c.sample.map(|k| s.project.samples[k].clone());
                            CopiedClip(a - top, c, sample)
                        })
                        .collect(),
                );
                ui.ctx()
                    .data_mut(|d| d.insert_temp(Id::new("clip-copy"), data))
            }
            self.paste(ui, t, i, s.beat, "Paste");
            if item(
                ui,
                "Duplicate",
                shortcut!("", "D"),
                (s.clip_ids(i, j).len() == 1 && !t.fits(c.end(), c.length, None))
                    .then_some("No room immediately after this clip"),
            ) {
                self.edit(move |s| {
                    s.set_clips(s.clip_ids(i, j), Some((i, j)));
                    s.duplicate()
                })
            }
            if cut || item(ui, "Delete", "Del", None) {
                self.edit(move |s| {
                    s.set_clips(s.clip_ids(i, j), Some((i, j)));
                    s.delete_selection()
                })
            }
            ui.separator();
            if clicked(ui, "Slice all at playhead") {
                self.edit(|s| slice(&mut s.project, s.beat))
            }
            let run = group(t, j);
            if item(ui, "Consolidate", "", run.as_ref().err().copied())
                && let Ok(run) = run
            {
                self.edit(move |s| {
                    let k = consolidate(&mut s.project.tracks[i], run);
                    open(s, i, k)
                })
            }
            let at = s.beat;
            let mut cuts = Vec::new();
            let mut reason = None;
            for (a, b) in s.clip_ids(i, j) {
                let clip = &s.project.tracks[a].clips[b];
                if at - clip.start < 0.01 || clip.end() - at < 0.01 {
                    continue;
                }
                let offset = clip.sample.map(|k| {
                    let seconds = (at - clip.start) * 60. / s.project.bpm;
                    let pos = clip.offset + seconds * 2f32.powf(clip.semitones / 12.);
                    if clip.repeat {
                        pos % s.project.samples[k].seconds()
                    } else {
                        pos
                    }
                });
                if offset.is_some_and(|pos| pos > 8192.) {
                    reason = Some("Source offset exceeds the supported range");
                }
                cuts.push((a, b, offset));
            }
            if cuts.is_empty() {
                reason = Some("Place the playhead inside a selected clip");
            }
            if item(ui, "Split at playhead", "", reason) {
                self.edit(move |s| {
                    let mut ids = std::collections::BTreeSet::new();
                    for (a, b, offset) in cuts {
                        let t = &mut s.project.tracks[a];
                        let right = split(&mut t.clips[b], at, offset);
                        ids.insert((a, t.clips.len()));
                        t.clips.push(right);
                    }
                    s.set_clips(ids, None);
                    s.panes.collapsed = false;
                })
            }
            let start = snap_at(&s.project.meter, 0., c.start, s.snap);
            if item(
                ui,
                "Quantize start to grid",
                "",
                (!t.fits(start, c.length, Some(j)))
                    .then_some("Snapping would overlap another clip or exceed the timeline"),
            ) {
                self.edit(move |s| {
                    let mut project = s.project.clone();
                    for (a, b) in s.clip_ids(i, j) {
                        let t = &mut project.tracks[a];
                        let clip = &t.clips[b];
                        let pos = snap_at(&project.meter, 0., clip.start, s.snap);
                        if !t.fits(pos, clip.length, Some(b)) {
                            s.status = "Snapping would overlap another clip".into();
                            return;
                        }
                        t.clips[b].start = pos;
                    }
                    s.project = project;
                })
            }
            self.properties(ui, t, i, Some(j));
            if clicked(ui, if c.muted { "Unmute clip" } else { "Mute clip" }) {
                self.edit(move |s| {
                    let muted = !s.project.tracks[i].clips[j].muted;
                    for (a, b) in s.clip_ids(i, j) {
                        s.project.tracks[a].clips[b].muted = muted;
                    }
                })
            }
            if clicked(
                ui,
                if c.sample.is_some() {
                    "Open in editor"
                } else {
                    "Open in piano roll"
                },
            ) {
                self.edit(move |s| open(s, i, j))
            }
        });
    }

    pub(super) fn grid(
        &mut self,
        hit: &Response,
        p: &Project,
        i: usize,
        x: f32,
        scale: f32,
        snap: f32,
    ) {
        hit.context_menu(|ui| {
            let at = position(hit, x, scale, &p.meter, snap);
            let t = &p.tracks[i];
            if clicked(ui, "Slice all at playhead") {
                self.edit(|s| slice(&mut s.project, s.beat))
            }
            self.paste(ui, t, i, at, "Paste here");
            let mut c = pattern(&p.meter, at);
            let bar = c.start;
            let end = c.end().min(MAX_BEATS);
            c.start = at;
            let reason = if t.sound == Sound::Audio {
                Some("Choose an instrument track")
            } else {
                (!t.fits(at, c.length, None)).then_some("Choose an empty range for a full bar")
            };
            if item(ui, "Add MIDI clip here", "", reason) {
                self.edit(move |s| insert(s, i, c))
            }
            if clicked(ui, "Set loop to this bar") {
                self.edit(move |s| {
                    s.project.loop_start = bar;
                    s.project.loop_end = end;
                    s.project.repeat = true
                })
            }
            if clicked(ui, "Move playhead here") {
                self.edit(move |s| s.seek(at))
            }
        });
    }

    pub(super) fn track(&mut self, hit: &Response, s: &Studio, i: usize) {
        hit.context_menu(|ui| {
            let tracks = &s.project.tracks;
            let t = &tracks[i];
            self.properties(ui, t, i, None);
            if t.sound != Sound::Audio {
                ui.ink_menu_button("Change instrument", |ui| {
                    for sound in Sound::SYNTHS {
                        if ui.ink_selectable(t.sound == sound, sound.name()).clicked() {
                            self.edit(move |s| s.project.tracks[i].sound = sound);
                            ui.close()
                        }
                    }
                })
            }
            if clicked(ui, if t.mute { "Unmute" } else { "Mute" }) {
                self.edit(move |s| {
                    let t = &mut s.project.tracks[i];
                    t.mute = !t.mute
                })
            }
            if clicked(ui, if t.solo { "Unsolo" } else { "Solo" }) {
                self.edit(move |s| {
                    let t = &mut s.project.tracks[i];
                    t.solo = !t.solo
                })
            }
            ui.separator();
            for (name, dest) in [("Move up", i.wrapping_sub(1)), ("Move down", i + 1)] {
                if item(
                    ui,
                    name,
                    "",
                    (dest >= tracks.len()).then_some("Already at the edge"),
                ) {
                    self.edit(move |s| {
                        s.project.tracks.swap(i, dest);
                        s.project.remap(|k| {
                            if k == i {
                                Some(dest)
                            } else if k == dest {
                                Some(i)
                            } else {
                                Some(k)
                            }
                        });
                        s.select(dest, None)
                    })
                }
            }
            for (name, dest, copy) in [
                ("Insert track above", i, false),
                ("Insert track below", i + 1, false),
                ("Duplicate track", i + 1, true),
            ] {
                if item(
                    ui,
                    name,
                    "",
                    (tracks.len() >= MAX_TRACKS).then_some("Track limit reached"),
                ) {
                    self.edit(move |s| {
                        let t = &s.project.tracks[i];
                        let new = if copy {
                            t.duplicate_channel()
                        } else {
                            Track::new(t.sound.name(), t.sound)
                        };
                        s.project.tracks.insert(dest, new);
                        s.project.remap(|k| Some(k + usize::from(k >= dest)));
                        s.select(dest, None)
                    })
                }
            }
            if clicked(ui, "Delete track") {
                self.edit(move |s| {
                    s.project.tracks.remove(i);
                    s.project
                        .remap(|k| (k != i).then(|| k - usize::from(k > i)));
                    s.select(i, None)
                })
            }
        });
    }

    pub(super) fn ruler(
        &mut self,
        hit: &Response,
        s: &Studio,
        x: f32,
        scale: f32,
        cue: Option<usize>,
    ) {
        hit.context_menu(|ui| {
            let p = &s.project;
            let at = position(hit, x, scale, &p.meter, s.snap);
            if clicked(ui, "Move playhead here") {
                self.edit(move |s| s.seek(at))
            }
            if item(
                ui,
                "Set loop start here",
                "",
                (at + 0.25 > p.loop_end).then_some("Choose a position before loop end"),
            ) {
                self.edit(move |s| s.project.loop_start = at)
            }
            if item(
                ui,
                "Set loop end here",
                "",
                (at < p.loop_start + 0.25).then_some("Choose a position after loop start"),
            ) {
                self.edit(move |s| s.project.loop_end = at)
            }
            if item(
                ui,
                "Add cue here",
                "",
                (p.cues.len() >= 4096).then_some("Cue limit reached"),
            ) {
                self.edit(move |s| {
                    s.selected_cue = s.project.cues.len();
                    s.project.cues.push(Cue {
                        id: crate::model::ObjectId::new(),
                        start: at,
                        text: "Marker".into(),
                        lyric: false,
                    });
                    s.dock = Dock::Cues;
                    s.panes.collapsed = false
                })
            }
            if let Some(k) = cue {
                if clicked(ui, "Rename cue…") {
                    self.edit(move |s| {
                        s.selected_cue = k;
                        s.dock = Dock::Cues;
                        s.panes.collapsed = false
                    })
                }
                if clicked(ui, "Delete cue") {
                    self.edit(move |s| {
                        s.project.cues.remove(k);
                        s.selected_cue = k.min(s.project.cues.len().saturating_sub(1))
                    })
                }
            }
        });
    }
}

fn open(s: &mut Studio, i: usize, j: usize) {
    s.select(i, Some(j));
    s.dock = Dock::Editor;
    s.panes.collapsed = false
}

fn insert(s: &mut Studio, i: usize, c: Clip) {
    let t = &mut s.project.tracks[i];
    let j = t.clips.len();
    t.clips.push(c);
    open(s, i, j)
}

#[test]
fn arrangement_edits() {
    let mut p = Project::default();
    let mut t = Track::new("Keys", Sound::Keys);
    let mut c = Clip::new("A", 1., 4.);
    c.notes.push(crate::model::Note::new(60, 3., 0.5, 1.));
    t.clips.push(c);
    p.tracks = vec![t.clone(), t];
    slice(&mut p, 3.);
    for t in &mut p.tracks {
        assert_eq!(t.clips.len(), 2);
        let run = group(t, 1).unwrap();
        let i = consolidate(t, run);
        assert_eq!(t.clips[i].notes[0].start, 3.);
        assert_eq!(t.clips[i].length, 4.);
    }
}

#[test]
fn split_preserves_note_tails_and_outer_audio_fades() {
    let mut midi = Clip::new("test", 4., 4.);
    midi.notes.push(Note::new(60, 1., 2., 1.));
    midi.notes.push(Note::new(62, 3., 1., 1.));
    let original = midi.id.0;
    let right = split(&mut midi, 6., None);
    assert_eq!(midi.id.0, original);
    assert_ne!(right.id.0, original);
    assert_eq!(midi.notes.len(), 1);
    assert_eq!(midi.notes[0].duration, 1.);
    assert_eq!(right.notes[0], Note::new(60, 0., 1., 1.));
    assert_eq!(right.notes[1].start, 1.);
    let mut audio = Clip::new("test", 0., 4.);
    audio.sample = Some(0);
    audio.fade_in = 0.1;
    audio.fade_out = 0.2;
    let right = split(&mut audio, 2., Some(1.));
    assert_eq!((audio.fade_in, audio.fade_out), (0.1, 0.));
    assert_eq!((right.offset, right.fade_in, right.fade_out), (1., 0., 0.2));
}

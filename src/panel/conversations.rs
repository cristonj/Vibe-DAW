//! Stores conversations and renders turns, work logs, and revert controls.

use super::*;
use anyhow::ensure;
use rfd::FileDialog;
use std::{
    io::{Read, Write},
    sync::mpsc,
};

#[derive(Default, Clone, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Work {
    pub rows: Vec<crate::providers::work::Row>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub boundaries: Vec<usize>,
    pub steps: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<String>,
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<u64>,
}
impl Work {
    pub(super) fn applied(&mut self, old: &Project, new: &Project, turn: u64) {
        self.checkpoint = Some(turn);
        let mut tracks = 0;
        let mut clips = 0;
        let mut notes = 0;
        // Proposals retain track and clip order. Match notes by value so
        // inserting one at the beginning doesn't count every later note.
        for i in 0..old.tracks.len().max(new.tracks.len()) {
            let a = old.tracks.get(i);
            let b = new.tracks.get(i);
            if a == b {
                continue;
            }
            tracks += 1;
            let left = a.map_or(&[][..], |t| &t.clips[..]);
            let right = b.map_or(&[][..], |t| &t.clips[..]);
            for j in 0..left.len().max(right.len()) {
                let a = left.get(j);
                let b = right.get(j);
                if a == b {
                    continue;
                }
                clips += 1;
                let before = a.map_or(&[][..], |c| &c.notes[..]);
                let after = b.map_or(&[][..], |c| &c.notes[..]);
                let key = |n: &crate::model::Note| {
                    (
                        n.pitch,
                        n.start.to_bits(),
                        n.duration.to_bits(),
                        n.velocity.to_bits(),
                    )
                };
                let mut counts = std::collections::HashMap::new();
                for n in before {
                    *counts.entry(key(n)).or_insert(0usize) += 1;
                }
                notes += before.len().max(after.len());
                for n in after {
                    if let Some(c) = counts.get_mut(&key(n))
                        && *c > 0
                    {
                        *c -= 1;
                        notes -= 1;
                    }
                }
            }
        }
        let mut summary = format!("Tracks {tracks} · Clips {clips} · Notes {notes}");
        if old.bpm != new.bpm {
            summary.push_str(&format!(" · Tempo {} → {} BPM", old.bpm, new.bpm));
        }
        if old.cues != new.cues {
            if old.cues.len() == new.cues.len() {
                summary.push_str(" · Cues updated");
            } else {
                summary.push_str(&format!(" · Cues {} → {}", old.cues.len(), new.cues.len()));
            }
        }
        self.summary = Some(summary);
    }
    fn show(&self, ui: &mut Ui, history: &crate::model::History, revert: &mut Option<u64>) {
        if (self.steps.is_empty() || !self.rows.is_empty())
            && self.summary.is_none()
            && self.checks.is_empty()
        {
            return;
        }
        ui.collapsing(
            if self.rows.is_empty() {
                "Work log"
            } else {
                "Changes"
            },
            |ui| {
                for step in self.steps.iter().filter(|_| self.rows.is_empty()) {
                    ui.label(step);
                }
                for check in &self.checks {
                    ui.add(Label::new(RichText::new(check).size(12.).color(DIM)).wrap());
                }
                if let Some(summary) = &self.summary {
                    ui.label(summary);
                    let available = self
                        .checkpoint
                        .and_then(|id| history.versions.turn(id))
                        .is_some();
                    if ui
                        .add_enabled(available, InkButton::new("Revert to here"))
                        .clicked()
                    {
                        *revert = self.checkpoint
                    }
                    if !available {
                        ui.label("Checkpoint unavailable in this song.");
                    }
                }
            },
        );
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Turn {
    #[serde(default)]
    pub work: Work,
    pub question: String,
    pub answer: String,
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worked_secs: Option<u64>,
    pub mode: Mode,
    pub google: bool,
    pub shared: bool,
}
#[derive(Default, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Conversation {
    pub(super) title: String,
    pub(super) draft: String,
    pub(super) history: Vec<Turn>,
    #[serde(default)]
    pub(super) queue: Vec<String>,
}
pub(super) fn caption<'a>(title: &'a str, history: &'a [Turn], draft: &'a str) -> &'a str {
    if !title.trim().is_empty() {
        title
    } else if let Some(first) = history.first() {
        &first.question
    } else if !draft.trim().is_empty() {
        draft
    } else {
        "New conversation"
    }
}
const MAX_BYTES: u64 = 2_097_152;
fn parse(mut input: impl Read) -> anyhow::Result<Conversation> {
    let mut bytes = vec![];
    input.by_ref().take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "Chat files must be smaller than 2 MB."
    );
    let mut chat: Conversation = serde_json::from_slice(&bytes)?;
    validate_chat(&chat)?;
    for t in &mut chat.history {
        // A file may have been edited or written by somebody else. Reconfirm before sharing it.
        t.shared = true;
    }
    Ok(chat)
}
pub(super) fn validate_chat(chat: &Conversation) -> anyhow::Result<()> {
    ensure!(
        chat.title.chars().count() <= 100
            && chat.draft.chars().count() <= MAX_PROMPT_CHARS
            && chat.queue.len() <= MAX_DRAFTS
            && chat
                .queue
                .iter()
                .all(|q| q.chars().count() <= MAX_PROMPT_CHARS),
        "Invalid title or draft."
    );
    for t in &chat.history {
        ensure!(
            t.work.rows.len() <= 200
                && serde_json::to_vec(&t.work.rows)?.len() <= 256 * 1024
                && t.answer.len() <= 20000
                && t.origin.len() <= 256
                && t.work.boundaries.len() <= 64
                && {
                    let mut from = 0;
                    t.work
                        .boundaries
                        .iter()
                        .copied()
                        .chain([t.question.len()])
                        .all(|end| {
                            let part = t.question.get(from..end);
                            from = end.saturating_add(2);
                            part.is_some_and(|s| s.chars().count() <= MAX_PROMPT_CHARS)
                                && (end == t.question.len()
                                    || t.question.get(end..from) == Some("\n\n"))
                        })
                },
            "Invalid chat message."
        );
    }
    Ok(())
}
type Transfer = anyhow::Result<Option<Conversation>>;
#[derive(Default)]
pub(super) struct Library {
    older: usize,
    deletion: bool,
    transfer: Option<mpsc::Receiver<Transfer>>,
}
impl Library {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    fn transfer(&mut self, save: Option<Conversation>, ctx: Context) {
        let (tx, rx) = mpsc::sync_channel(1);
        self.transfer = Some(rx);
        std::thread::spawn(move || {
            let result = (|| -> Transfer {
                let picker = FileDialog::new().add_filter("Vibe chat", &["vibechat"]);
                if let Some(chat) = save {
                    validate_chat(&chat)?;
                    if let Some(path) = picker.set_file_name("Producer.vibechat").save_file() {
                        let data = serde_json::to_vec(&chat)?;
                        ensure!(data.len() as u64 <= MAX_BYTES, "Chat exceeds 2 MB.");
                        let mut file = tempfile::NamedTempFile::new_in(
                            path.parent()
                                .ok_or_else(|| anyhow::anyhow!("No destination"))?,
                        )?;
                        file.write_all(&data)?;
                        file.persist(path)?;
                    }
                } else if let Some(path) = picker.pick_file() {
                    return parse(std::fs::File::open(path)?).map(Some);
                }
                Ok(None)
            })();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
}

fn message_text(message: &str) -> Label {
    Label::new(
        RichText::new(message)
            .size(14.)
            .line_height(Some(21.))
            .color(FG),
    )
    .halign(Align::Min)
    .wrap()
    .selectable(true)
}

pub(super) fn extract_title(answer: &mut String) -> Option<String> {
    let (body, title) = answer.rsplit_once("\nThread title: ")?;
    if body.trim().is_empty() || title.contains('\n') || title.trim().is_empty() {
        return None;
    }
    let name = title.trim().chars().take(60).collect();
    answer.truncate(body.trim_end().len());
    Some(name)
}
pub(super) fn short_title(prompt: &str) -> String {
    let mut name = prompt
        .split_whitespace()
        .filter(|word| {
            !matches!(
                word.to_lowercase().as_str(),
                "can"
                    | "could"
                    | "you"
                    | "please"
                    | "just"
                    | "i"
                    | "want"
                    | "to"
                    | "me"
                    | "a"
                    | "the"
                    | "some"
                    | "something"
                    | "like"
                    | "make"
                    | "this"
            )
        })
        .take(6)
        .collect::<Vec<_>>()
        .join(" ");
    if name.is_empty() {
        return "Studio session".into();
    }
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase()
    }
    name.trim_end_matches(['.', ',', '?', '!'])
        .chars()
        .take(60)
        .collect()
}
pub(super) fn steer_message(ui: &mut Ui, text: &str, status: &str) {
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        ui.label(RichText::new(status).size(11.).color(DIM));
    });
    user_message(ui, text);
}
pub(super) fn user_message(ui: &mut Ui, message: &str) {
    ui.add_space(6.);
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        ui.set_max_width(ui.available_width() * 0.9);
        frame(Color32::from_rgb(65, 54, 96), 12, 8)
            .corner_radius(12.)
            .show(ui, |ui| {
                ui.add(message_text(message)).context_menu(|ui| {
                    if ui.ink_button("Copy message").clicked() {
                        ui.ctx().copy_text(message.to_owned());
                        ui.close();
                    }
                });
            });
    });
}

fn branch_button(ui: &mut Ui) -> Response {
    let (r, hit) = ui.allocate_exact_size(vec2(30., 30.), Sense::click());
    let p = ui.painter();
    let mid = quiet_face(p, r, &hit, false).center();
    let stroke = Stroke::new(1.4_f32, if hit.hovered() { FG } else { DIM });
    let root = mid + vec2(-3.8, 4.7);
    let left = mid + vec2(-3.8, -4.7);
    let right = mid + vec2(3.8, -4.7);
    p.line_segment([left + vec2(0., 2.), root - vec2(0., 2.)], stroke);
    p.add(epaint::CubicBezierShape::from_points_stroke(
        [
            root - vec2(0., 2.),
            mid + vec2(-3.8, -2.),
            mid + vec2(3.8, 2.),
            right + vec2(0., 2.),
        ],
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
    for at in [root, left, right] {
        p.circle_stroke(at, 1.85, stroke);
    }
    hit.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            ui.is_enabled(),
            "Branch from this reply",
        )
    });
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Branch from this reply")
}

fn byline(mode: Mode, origin: &str) -> String {
    let (model, effort) = origin.split_once(" · ").unwrap_or((origin, ""));
    let mut line = mode.name().to_owned();
    if !model.is_empty() {
        line.push_str("  ·  ");
        line.push_str(&picker::model_name(model));
    }
    if !effort.is_empty() {
        line.push_str("  ·  ");
        line.push_str(&picker::effort_name(effort));
    }
    line
}

fn worked_for(seconds: u64) -> String {
    let (m, s) = (seconds / 60, seconds % 60);
    match (m, s) {
        (0, 0) => "Worked for <1s".into(),
        (0, s) => format!("Worked for {s}s"),
        (m, 0) => format!("Worked for {m}m"),
        (m, s) => format!("Worked for {m}m {s}s"),
    }
}

pub(super) fn assistant_message(
    ui: &mut Ui,
    mode: Mode,
    origin: &str,
    message: &str,
    worked_secs: Option<u64>,
) {
    ui.add_space(8.);
    let caption = byline(mode, origin);
    if !message.is_empty() {
        let response = ui.add(markdown::reply(message));
        let detail = worked_secs.map_or(caption.clone(), |s| {
            format!("{caption}  ·  {}", worked_for(s))
        });
        response.on_hover_text(detail);
    }
}

impl Producer {
    pub(super) fn snapshot(&self) -> Conversation {
        Conversation {
            title: self.chat_name.clone(),
            draft: self.prompt.clone(),
            history: self.history.clone(),
            queue: self.queue.clone(),
        }
    }
    fn swap_thread(&mut self, next: Conversation) {
        let mut thread = self.fresh();
        thread.chat_name = next.title;
        if thread.chat_name.is_empty()
            && let Some(first) = next.history.first()
        {
            thread.chat_name = short_title(&first.question);
        }
        thread.prompt = next.draft;
        thread.history = next.history;
        thread.queue = next.queue;
        self.push_thread(thread);
    }
    pub(crate) fn new_chat(&mut self) {
        self.swap_thread(Conversation::default());
    }
    pub(super) fn library_idle(&self) -> bool {
        self.library.transfer.is_none()
    }
    pub(super) fn poll_library(&mut self) {
        if self.pinned() {
            return;
        }
        let Some(task) = &self.library.transfer else {
            return;
        };
        match task.try_recv() {
            Ok(Ok(Some(chat))) => self.swap_thread(chat),
            Ok(Err(e)) => self.error = Some(format!("Chat file · {e}")),
            Err(mpsc::TryRecvError::Empty) => return,
            _ => {}
        }
        self.library.transfer = None;
    }
    pub(super) fn thread_picker(&mut self, ui: &mut Ui) {
        ui.set_width(260.);
        ui.label(title("Thread name", 14.));
        let hint = self.caption().chars().take(40).collect::<String>();
        ui.add(input_box(
            TextEdit::singleline(&mut self.chat_name)
                .hint_text(hint)
                .desired_width(f32::INFINITY)
                .char_limit(100),
            false,
        ));
        ui.horizontal(|ui| {
            if ui
                .ink_button(if self.starred { "Unpin" } else { "Pin thread" })
                .clicked()
            {
                self.starred = !self.starred;
                ui.close();
            }
            if ui
                .add_enabled(!self.busy(), InkButton::new("Export chat…"))
                .on_hover_text("Messages and drafts as plain JSON. No credentials or audio.")
                .clicked()
            {
                self.library
                    .transfer(Some(self.snapshot()), ui.ctx().clone());
                ui.close();
            }
        });
        if ui
            .add_enabled(!self.pinned(), InkButton::new("Import chat…"))
            .clicked()
        {
            self.library.transfer(None, ui.ctx().clone());
            ui.close();
        }
        ui.separator();
        if self.library.deletion {
            label(ui, "Remove all remembered threads for this project?");
            if ui.ink_button("Clear this project’s threads").clicked() {
                self.clear_project();
                ui.close();
            }
        } else {
            if ui
                .add_enabled(!self.pinned(), InkButton::new("Delete thread"))
                .on_disabled_hover_text("Stop this thread or finish review first.")
                .clicked()
            {
                self.reset_thread();
                if let Some(last) = self.chats.last() {
                    self.choose_thread(last.chat_id);
                }
                ui.close();
            }
            if ui
                .add_enabled(!self.has_work(), InkButton::new("Clear project threads…"))
                .on_disabled_hover_text("Finish running threads and reviews first.")
                .clicked()
            {
                self.library.deletion = true;
            }
        }
    }
    pub(super) fn transcript(
        &mut self,
        ui: &mut Ui,
        history: &crate::model::History,
        revert: &mut Option<u64>,
    ) -> bool {
        let mut action = None;
        let blocked = self.pinned();
        let first = self.history.len().saturating_sub(8 + self.library.older);
        if first > 0
            && ui
                .add(
                    InkButton::new(
                        RichText::new(format!("Show earlier replies ({first})")).color(DIM),
                    )
                    .frame_when_inactive(false),
                )
                .clicked()
        {
            self.library.older += 8;
        }
        for (i, t) in self.history.iter().enumerate().skip(first) {
            let mut from = 0;
            for end in t.work.boundaries.iter().copied().chain([t.question.len()]) {
                if let Some(part) = t.question.get(from..end) {
                    if from == 0 {
                        user_message(ui, part)
                    } else {
                        steer_message(ui, part.trim_start(), "Steered")
                    }
                    from = end;
                }
            }
            ui.push_id((self.chat_id, i), |ui| {
                work::show(
                    ui,
                    &t.work.rows,
                    &mut self.commands,
                    None,
                    self.prefs.studio.expand_work,
                    |ui| t.work.show(ui, history, revert),
                );
            });
            assistant_message(ui, t.mode, &t.origin, &t.answer, t.worked_secs);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                if tool(ui, Icon::Copy, "Copy reply").clicked() {
                    ui.ctx().copy_text(t.answer.clone());
                }
                ui.add_enabled_ui(!blocked, |ui| {
                    if tool(ui, Icon::Pen, "Edit & retry in a new conversation").clicked() {
                        action = Some((i, false, false));
                    }
                    if branch_button(ui).clicked() {
                        action = Some((i, true, false));
                    }
                    if t.mode == Mode::Plan
                        && ui
                            .ink_button("Use plan")
                            .on_hover_text(
                                "Draft an edit request from this plan in a new conversation",
                            )
                            .clicked()
                    {
                        action = Some((i, true, true));
                    }
                });
            });
        }
        if let Some((i, include, use_plan)) = action {
            let turn = &self.history[i];
            let next = Conversation {
                title: format!(
                    "Branch · {}",
                    turn.question.chars().take(36).collect::<String>()
                ),
                history: self.history[..i + usize::from(include)].to_vec(),
                draft: if use_plan {
                    "Apply the production plan in the previous reply. Preserve the rest of the song.".into()
                } else if include {
                    String::new()
                } else {
                    turn.question.clone()
                },
                queue: vec![],
            };
            let mode = if use_plan { Mode::Edit } else { turn.mode };
            self.swap_thread(next);
            self.mode = if self.permission == Permission::ReadOnly && mode == Mode::Edit {
                Mode::Ask
            } else {
                mode
            };
            return true;
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn response_duration_is_compact_and_reads_older_chats() {
        assert_eq!(worked_for(0), "Worked for <1s");
        assert_eq!(worked_for(9), "Worked for 9s");
        assert_eq!(worked_for(151), "Worked for 2m 31s");
        assert_eq!(worked_for(600), "Worked for 10m");
        let old = br#"{"title":"","draft":"","history":[{"question":"q","answer":"a","origin":"model","mode":"Edit","google":false,"shared":false}]}"#;
        let mut chat = parse(&old[..]).unwrap();
        assert_eq!(chat.history[0].worked_secs, None);
        chat.history[0].worked_secs = Some(151);
        let copy = parse(serde_json::to_vec(&chat).unwrap().as_slice()).unwrap();
        assert_eq!(copy.history[0].worked_secs, Some(151));
        assert_eq!(copy.history[0].answer, "a");
    }
    #[test]
    fn chat_switch_preserves_draft_and_resets_sharing() {
        let mut a = Producer {
            prompt: "chords".into(),
            audio: true,
            queue: vec!["later".into()],
            ..Default::default()
        };
        a.new_chat();
        assert!(a.prompt.is_empty() && !a.audio);
        a.prompt = "drums".into();
        let id = a.chats[0].chat_id;
        a.choose_thread(id);
        assert_eq!(a.prompt, "chords");
        assert_eq!(a.chats[0].prompt, "drums");
        assert_eq!(a.queue, ["later"]);
    }
    #[test]
    fn saved_draft_limits_match_import() {
        let mut chat = Conversation {
            queue: vec!["A♭".into(); MAX_DRAFTS],
            ..Default::default()
        };
        for expected in [true, false] {
            assert_eq!(validate_chat(&chat).is_ok(), expected);
            assert_eq!(
                parse(serde_json::to_vec(&chat).unwrap().as_slice()).is_ok(),
                expected
            );
            chat.queue.push("one more".into());
        }
    }
    #[test]
    fn imported_text_requires_renewed_consent() {
        let c = Conversation {
            history: vec![Turn {
                work: Default::default(),
                question: "q".into(),
                answer: "a".into(),
                origin: "model".into(),
                worked_secs: None,
                mode: Mode::Edit,
                google: false,
                shared: false,
            }],
            ..Default::default()
        };
        let b = serde_json::to_vec(&c).unwrap();
        assert!(parse(&b[..]).unwrap().history[0].shared);
        assert!(parse(std::io::repeat(b' ')).is_err());
    }
}

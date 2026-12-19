use super::*;
use anyhow::ensure;
use rfd::FileDialog;
use std::{
    io::{Read, Write},
    sync::mpsc,
};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Turn {
    pub question: String,
    pub answer: String,
    pub origin: String,
    pub mode: Mode,
    pub google: bool,
    pub shared: bool,
}
#[derive(Default, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Conversation {
    title: String,
    draft: String,
    history: Vec<Turn>,
    #[serde(default)]
    queue: Vec<String>,
}
fn caption<'a>(title: &'a str, history: &'a [Turn], draft: &'a str) -> &'a str {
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
fn validate_chat(chat: &Conversation) -> anyhow::Result<()> {
    ensure!(
        chat.title.chars().count() <= 100
            && chat.draft.chars().count() <= 4000
            && chat.queue.len() <= MAX_DRAFTS
            && chat.queue.iter().all(|q| q.chars().count() <= 4000),
        "Invalid title or draft."
    );
    for t in &chat.history {
        ensure!(
            t.answer.len() <= 20000 && t.origin.len() <= 256 && t.question.chars().count() <= 4000,
            "Invalid chat message."
        );
    }
    Ok(())
}
type Transfer = anyhow::Result<Option<Conversation>>;
#[derive(Default)]
pub(super) struct Library {
    filter: String,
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

pub(super) fn user_message(ui: &mut Ui, message: &str) {
    ui.add_space(6.);
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        ui.set_max_width(ui.available_width() * 0.9);
        frame(PANEL.lerp_to_gamma(VIOLET, 0.17), 12, 8)
            .corner_radius(12.)
            .show(ui, |ui| {
                ui.add(message_text(message));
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
    // Stored routes include an optional effort and the number of specialists.
    let (route, team) = origin.rsplit_once(" + ").unwrap_or((origin, ""));
    let (model, effort) = route.split_once(" · ").unwrap_or((route, ""));
    let mut line = mode.name().to_owned();
    if !model.is_empty() {
        line.push_str("  ·  ");
        line.push_str(&picker::model_name(model));
    }
    if !effort.is_empty() {
        line.push_str("  ·  ");
        line.push_str(&picker::effort_name(effort));
    }
    if !team.is_empty() {
        line.push_str(" + ");
        line.push_str(team);
    }
    line
}

pub(super) fn assistant_message(ui: &mut Ui, mode: Mode, origin: &str, message: &str) {
    ui.add_space(8.);
    let caption = RichText::new(byline(mode, origin)).size(12.).color(DIM);
    ui.add(
        Label::new(caption)
            .truncate()
            .show_tooltip_when_elided(false),
    )
    .on_hover_text(origin);
    if !message.is_empty() {
        ui.add(message_text(message));
    }
}

impl Producer {
    fn snapshot(&self) -> Conversation {
        Conversation {
            title: self.chat_name.clone(),
            draft: self.prompt.clone(),
            history: self.history.clone(),
            queue: self.queue.clone(),
        }
    }
    fn swap_thread(&mut self, next: Conversation) {
        if !self.history.is_empty()
            || !self.prompt.is_empty()
            || !self.queue.is_empty()
            || !self.chat_name.is_empty()
        {
            self.chats.push(Conversation {
                title: std::mem::take(&mut self.chat_name),
                draft: std::mem::take(&mut self.prompt),
                history: std::mem::take(&mut self.history),
                queue: std::mem::take(&mut self.queue),
            });
        }
        self.reset_thread();
        self.chat_name = next.title;
        self.prompt = next.draft;
        self.history = next.history;
        self.queue = next.queue;
    }
    pub(super) fn new_chat(&mut self) {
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
        ui.set_width(266.);
        ui.label(title("Conversations", 16.));
        label(
            ui,
            "Kept for this project session. Save a chat to reopen it later.",
        );
        let current = caption(&self.chat_name, &self.history, &self.prompt)
            .chars()
            .take(36)
            .collect::<String>();
        ui.add(
            TextEdit::singleline(&mut self.chat_name)
                .hint_text(current)
                .desired_width(f32::INFINITY)
                .char_limit(100),
        );
        ui.horizontal(|ui| {
            if ui.ink_button("New chat").clicked() {
                self.new_chat();
                ui.close();
            }
            if ui.ink_button("Open…").clicked() {
                self.library.transfer(None, ui.ctx().clone());
                ui.close();
            }
            if ui
                .ink_button("Save…")
                .on_hover_text(
                    "Save messages and drafts as plain text JSON, without credentials or audio.",
                )
                .clicked()
            {
                self.library
                    .transfer(Some(self.snapshot()), ui.ctx().clone());
                ui.close();
            }
        });
        if !self.chats.is_empty() {
            ui.separator();
            if self.chats.len() > 4 {
                ui.add(
                    TextEdit::singleline(&mut self.library.filter)
                        .hint_text("Search conversations"),
                );
            }
            let filter = self.library.filter.to_lowercase();
            let mut open = None;
            let mut remove = None;
            ScrollArea::vertical()
                .id_salt("saved_threads")
                .max_height(208.)
                .show(ui, |ui| {
                    for (i, c) in self.chats.iter().enumerate().rev() {
                        let name = caption(&c.title, &c.history, &c.draft);
                        if !filter.is_empty()
                            && !name.to_lowercase().contains(&filter)
                            && !c.history.iter().any(|t| {
                                t.question.to_lowercase().contains(&filter)
                                    || t.answer.to_lowercase().contains(&filter)
                            })
                        {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            if ui
                                .add_sized([217., 27.], InkButton::new(name).truncate())
                                .on_hover_text(name)
                                .clicked()
                            {
                                open = Some(i);
                            }
                            if tool(ui, Icon::Trash, "Remove conversation from this session")
                                .clicked()
                            {
                                remove = Some(i);
                            }
                        });
                    }
                });
            if let Some(i) = open {
                let next = self.chats.remove(i);
                self.swap_thread(next);
                ui.close();
            }
            if let Some(i) = remove {
                self.chats.remove(i);
            }
        }
        ui.separator();
        if self.library.deletion {
            if ui.ink_button("Confirm clear all local chats").clicked() {
                self.clear();
                ui.close();
            }
        } else if ui.ink_button("Clear all session chats…").clicked() {
            self.library.deletion = true
        }
    }
    pub(super) fn transcript(&mut self, ui: &mut Ui) -> bool {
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
            user_message(ui, &t.question);
            assistant_message(ui, t.mode, &t.origin, &t.answer);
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
            self.mode = if use_plan { Mode::Edit } else { turn.mode };
            self.swap_thread(next);
            return true;
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
        let c = a.chats.remove(0);
        a.swap_thread(c);
        assert_eq!(a.prompt, "chords");
        assert_eq!(a.chats[0].draft, "drums");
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
                question: "q".into(),
                answer: "a".into(),
                origin: "model".into(),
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

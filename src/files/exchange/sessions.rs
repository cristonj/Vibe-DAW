//! Static arrangements only. Read the host's note and sample references, never device state.
use super::*;

pub(super) fn live(imp: &mut Import, root: Node<'_, '_>) -> Result<()> {
    let set = root.child("LiveSet").context("Missing LiveSet")?;
    if let Some(tempo) = set
        .child("MainTrack")
        .or_else(|| set.child("MasterTrack"))
        .and_then(|t| t.find("Mixer"))
        .and_then(|m| m.child("Tempo"))
    {
        imp.song.bpm = tempo.val("Manual").parse().unwrap_or(120.);
    }
    for src in set
        .child("Tracks")
        .context("No Live tracks")?
        .children()
        .filter(|n| n.has_tag_name("MidiTrack") || n.has_tag_name("AudioTrack"))
    {
        let audio = src.has_tag_name("AudioTrack");
        let name = src.child("Name").map_or("", |n| n.val("EffectiveName"));
        let mut t = Track::new(&short(name), if audio { Sound::Audio } else { Sound::Keys });
        if let Some(m) = src.find("Mixer") {
            if let Some(vol) = m.child("Volume") {
                t.volume_db = gain(vol.val("Manual").parse().unwrap_or(1.));
            }
            t.mute = m.child("On").is_some_and(|n| n.val("Manual") == "false");
            t.pan = m
                .child("Pan")
                .and_then(|n| n.val("Manual").parse().ok())
                .unwrap_or(0.);
        }
        let Some(seq) = src.find("MainSequencer") else {
            continue;
        };
        for clip in seq.descendants().filter(|n| {
            n.has_tag_name(if audio { "AudioClip" } else { "MidiClip" })
                && n.parent().is_some_and(|p| p.has_tag_name("Events"))
        }) {
            let start = clip
                .val("CurrentStart")
                .parse()
                .unwrap_or(clip.num("Time", 0.));
            let end: f32 = clip.val("CurrentEnd").parse()?;
            let mut c = Clip::new(&short(clip.val("Name")), start, end - start);
            if c.name.is_empty() {
                c.name = t.name.clone();
            }
            c.muted = clip.val("Disabled") == "true";
            let offset = clip.child("Loop").map_or(0., |l| {
                l.val("LoopStart").parse::<f32>().unwrap_or(0.)
                    + l.val("StartRelative").parse::<f32>().unwrap_or(0.)
            });
            if audio {
                let file = clip.find("FileRef").map_or("", |n| n.val("RelativePath"));
                c.offset = if clip.val("IsWarped") == "true" {
                    offset * 60. / imp.song.bpm
                } else {
                    offset
                };
                imp.add(&mut t, c, Some(file))?;
            } else {
                for k in clip.descendants().filter(|n| n.has_tag_name("KeyTrack")) {
                    let key = k.val("MidiKey").parse()?;
                    for n in k.descendants().filter(|n| {
                        n.has_tag_name("MidiNoteEvent") && n.attr("IsEnabled") != "false"
                    }) {
                        note(
                            &mut c,
                            key,
                            n.num("Time", 0.) - offset,
                            n.num("Duration", 0.),
                            n.num("Velocity", 100.) / 127.,
                        );
                    }
                }
                imp.add(&mut t, c, None)?;
            }
        }
        if !t.clips.is_empty() {
            imp.track(t)?;
        }
    }
    Ok(())
}

pub(super) fn lmms(imp: &mut Import, root: Node<'_, '_>) -> Result<()> {
    if let Some(head) = root.child("head") {
        imp.song.bpm = head.num("bpm", 120.);
        imp.song.meter = MeterMap::from_starts([(
            0.,
            Signature::new(
                head.num("timesig_numerator", 4.) as u8,
                head.num("timesig_denominator", 4.) as u8,
            ),
        )])?;
    }
    let tracks = root
        .child("song")
        .and_then(|s| s.child("trackcontainer"))
        .context("Missing LMMS song")?;
    for src in tracks.children().filter(|n| n.has_tag_name("track")) {
        let mut t = Track::new(
            &short(src.attr("name")),
            if src.child("sampletrack").is_some() {
                Sound::Audio
            } else {
                Sound::Keys
            },
        );
        t.mute = src.attr("muted") == "1";
        for part in src.children().filter(|n| {
            matches!(
                n.tag_name().name(),
                "pattern" | "midiclip" | "sampletco" | "sampleclip"
            )
        }) {
            let mut c = Clip::new(
                &short(part.attribute("name").unwrap_or(&t.name)),
                part.num("pos", 0.) / 48.,
                part.num("len", 0.) / 48.,
            );
            c.muted = part.attr("muted") == "1";
            if t.sound == Sound::Audio {
                imp.add(&mut t, c, Some(part.attr("src")))?;
            } else {
                for n in part.children().filter(|n| n.has_tag_name("note")) {
                    let at = n.num("pos", 0.) / 48.;
                    let len = if n.num("len", 0.) < 0. {
                        0.25
                    } else {
                        n.num("len", 0.) / 48.
                    };
                    if len < MIN_NOTE_BEATS {
                        continue;
                    }
                    c.length = c.length.max(at + len);
                    note(
                        &mut c,
                        n.attr("key").parse::<u8>()?.saturating_add(12),
                        at,
                        len,
                        n.num("vol", 100.) / 127.,
                    );
                }
                if c.length > 0. {
                    imp.add(&mut t, c, None)?;
                }
            }
        }
        if !t.clips.is_empty() {
            imp.track(t)?;
        }
    }
    Ok(())
}

fn string(value: &str) -> &str {
    let value = value.trim();
    if let Some(q @ ('"' | '\'' | '`')) = value.chars().next() {
        value[1..].split(q).next().unwrap_or_default()
    } else {
        value
    }
}
pub(super) fn reaper(imp: &mut Import, input: &str) -> Result<()> {
    ensure!(
        input.trim_start().starts_with("<REAPER_PROJECT"),
        "Missing REAPER header"
    );
    let mut stack = Vec::new();
    let mut t = Track::new("", Sound::Keys);
    let mut c = Clip::new("", 0., 0.);
    let mut source = "";
    let mut file = None;
    let mut held = HashMap::new();
    let mut tick = 0u64;
    let mut ppq = 960.;
    for line in input.lines().map(str::trim) {
        let (key, args) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let mut fields = args.split_whitespace();
        let first = fields.next().unwrap_or_default();
        if let Some(tag) = key.strip_prefix('<') {
            ensure!(stack.len() < 128, "Too many nested chunks");
            match (stack.as_slice(), tag) {
                (["REAPER_PROJECT"], "TRACK") => t = Track::new("", Sound::Keys),
                (["REAPER_PROJECT", "TRACK"], "ITEM") => {
                    c = Clip::new("", 0., 0.);
                    source = "";
                    file = None;
                    held.clear();
                    tick = 0;
                    ppq = 960.;
                }
                (["REAPER_PROJECT", "TRACK", "ITEM"], "SOURCE") if source.is_empty() => {
                    source = first
                }
                _ => (),
            }
            stack.push(tag);
            continue;
        }
        if key == ">" {
            match stack.as_slice() {
                ["REAPER_PROJECT", "TRACK", "ITEM"] if source == "MIDI" || file.is_some() => {
                    if c.name.is_empty() {
                        c.name = t.name.clone();
                    }
                    if t.clips.is_empty() {
                        t.sound = if file.is_some() {
                            Sound::Audio
                        } else {
                            Sound::Keys
                        };
                    }
                    imp.add(
                        &mut t,
                        std::mem::replace(&mut c, Clip::new("", 0., 0.)),
                        file,
                    )?;
                }
                ["REAPER_PROJECT", "TRACK"] if !t.clips.is_empty() => {
                    imp.track(std::mem::replace(&mut t, Track::new("", Sound::Keys)))?
                }
                _ => (),
            }
            stack.pop().context("Unexpected end of REAPER chunk")?;
            continue;
        }
        let rate = imp.song.bpm / 60.;
        match (stack.as_slice(), key) {
            (["REAPER_PROJECT"], "TEMPO") => {
                imp.song.bpm = first.parse()?;
                if let (Some(n), Some(d)) = (fields.next(), fields.next()) {
                    imp.song.meter =
                        MeterMap::from_starts([(0., Signature::new(n.parse()?, d.parse()?))])?;
                }
            }
            (["REAPER_PROJECT", "TRACK"], "NAME") => t.name = short(string(args)),
            (["REAPER_PROJECT", "TRACK"], "MUTESOLO") => {
                t.mute = first == "1";
                t.solo = fields.next().is_some_and(|v| v != "0");
            }
            (["REAPER_PROJECT", "TRACK"], "VOLPAN") => {
                t.volume_db = gain(first.parse()?);
                t.pan = fields.next().unwrap_or("0").parse()?;
            }
            (["REAPER_PROJECT", "TRACK", "ITEM"], "POSITION") => {
                c.start = first.parse::<f32>()? * rate
            }
            (["REAPER_PROJECT", "TRACK", "ITEM"], "LENGTH") => {
                c.length = first.parse::<f32>()? * rate
            }
            (["REAPER_PROJECT", "TRACK", "ITEM"], "SOFFS") => {
                c.offset = first.parse::<f32>()?.max(0.)
            }
            (["REAPER_PROJECT", "TRACK", "ITEM"], "NAME") => c.name = short(string(args)),
            (["REAPER_PROJECT", "TRACK", "ITEM"], "MUTE") => c.muted = first == "1",
            (["REAPER_PROJECT", "TRACK", "ITEM", "SOURCE"], "FILE") => file = Some(string(args)),
            (["REAPER_PROJECT", "TRACK", "ITEM", "SOURCE"], "HASDATA") => {
                ppq = fields.next().unwrap_or("960").parse::<f32>()?;
                ensure!(ppq >= 1., "Invalid MIDI resolution");
            }
            (["REAPER_PROJECT", "TRACK", "ITEM", "SOURCE"], "E" | "e") if source == "MIDI" => {
                tick = tick
                    .checked_add(first.parse()?)
                    .context("Invalid MIDI time")?;
                let status = u8::from_str_radix(fields.next().context("Missing MIDI status")?, 16)?;
                if !matches!(status >> 4, 8 | 9) {
                    continue;
                }
                let pitch = u8::from_str_radix(fields.next().context("Missing MIDI note")?, 16)?;
                let velocity = u8::from_str_radix(fields.next().unwrap_or("0"), 16)?;
                let id = (status & 15, pitch);
                let at = tick as f32 / ppq - c.offset * rate;
                if status >> 4 == 9 && velocity > 0 {
                    held.insert(id, (at, velocity));
                } else if let Some((start, v)) = held.remove(&id) {
                    note(&mut c, pitch, start, at - start, v as f32 / 127.);
                }
            }
            _ => (),
        }
    }
    ensure!(stack.is_empty(), "Truncated REAPER project");
    Ok(())
}

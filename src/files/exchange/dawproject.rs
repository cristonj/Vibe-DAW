//! DAWproject 1.0 arrangement subset. The project archive stays in memory or on disk as a ZIP.
use super::*;
use std::fmt::Write as _;
use zip::{ZipWriter, write::SimpleFileOptions};

pub(super) fn read(imp: &mut Import, root: Node<'_, '_>) -> Result<()> {
    ensure!(root.has_tag_name("Project"), "Invalid DAWproject root");
    if let Some(tr) = root.child("Transport") {
        if let Some(bpm) = tr.child("Tempo") {
            imp.song.bpm = bpm.num("value", 120.);
        }
        if let Some(sig) = tr.child("TimeSignature") {
            imp.song.meter = MeterMap::from_starts([(
                0.,
                Signature::new(
                    sig.num("numerator", 4.) as u8,
                    sig.num("denominator", 4.) as u8,
                ),
            )])?;
        }
    }
    let arrangement = root
        .child("Arrangement")
        .context("No arrangement in this DAWproject")?;
    let mut lanes = HashMap::new();
    for n in arrangement.descendants().filter(|n| n.has_tag_name("Clip")) {
        let parent = n
            .ancestors()
            .skip(1)
            .find(|n| n.has_tag_name("Clip") || n.attribute("track").is_some());
        if let Some(id) = parent.and_then(|n| n.attribute("track")) {
            lanes.entry(id).or_insert_with(Vec::new).push(n);
        }
    }
    for track in root
        .child("Structure")
        .context("Missing track structure")?
        .descendants()
        .filter(|n| n.has_tag_name("Track"))
    {
        let Some(clips) = lanes.remove(track.attr("id")) else {
            continue;
        };
        let mut t = Track::new(
            &short(track.attr("name")),
            if track.attr("contentType") == "audio" || clips[0].find("Audio").is_some() {
                Sound::Audio
            } else {
                Sound::Keys
            },
        );
        if let Some(ch) = track.child("Channel") {
            t.solo = ch.attr("solo") == "true";
            t.mute = ch.child("Mute").is_some_and(|n| n.attr("value") == "true");
            if let Some(v) = ch.child("Volume") {
                t.volume_db = gain(v.num("value", 1.));
            }
            if let Some(v) = ch.child("Pan") {
                t.pan = v.num("value", 0.5) * 2. - 1.;
            }
        }
        if let Some(hex) = track
            .attr("color")
            .strip_prefix('#')
            .filter(|s| s.len() == 6)
            && let Ok(rgb) = u32::from_str_radix(hex, 16)
        {
            t.tint = Some([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]);
        }
        for outer in clips {
            let unit = outer.ancestors().find_map(|n| n.attribute("timeUnit"));
            let scale = if unit == Some("seconds") {
                imp.song.bpm / 60.
            } else {
                1.
            };
            let start = outer.num("time", 0.) * scale;
            let len = outer.num("duration", 0.) * scale;
            let name = short(outer.attribute("name").unwrap_or(&t.name));
            if t.sound == Sound::Audio {
                for audio in outer.descendants().filter(|n| n.has_tag_name("Audio")) {
                    let Some(file) = audio.child("File") else {
                        continue;
                    };
                    let inner = audio
                        .ancestors()
                        .find(|n| n.has_tag_name("Clip"))
                        .unwrap_or(outer);
                    let nested = inner != outer;
                    let pos = if nested {
                        start + inner.num("time", 0.) * scale
                    } else {
                        start
                    };
                    let mut c = Clip::new(&name, pos, inner.num("duration", len / scale) * scale);
                    c.offset = inner.num("playStart", 0.)
                        * if inner.attr("contentTimeUnit") == "seconds" {
                            1.
                        } else {
                            60. / imp.song.bpm
                        };
                    c.muted = outer.attr("enable") == "false";
                    imp.add(&mut t, c, Some(file.attr("path")))?;
                }
            } else if let Some(notes) = outer.find("Notes") {
                let mut c = Clip::new(&name, start, len);
                c.muted = outer.attr("enable") == "false";
                let shift = outer.num("playStart", 0.);
                let factor = if notes.attr("timeUnit") == "seconds"
                    || outer.attr("contentTimeUnit") == "seconds"
                {
                    imp.song.bpm / 60.
                } else {
                    1.
                };
                for n in notes.children().filter(|n| n.has_tag_name("Note")) {
                    note(
                        &mut c,
                        n.attr("key").parse()?,
                        (n.num("time", 0.) - shift) * factor,
                        n.num("duration", 0.) * factor,
                        n.num("vel", 1.),
                    );
                }
                imp.add(&mut t, c, None)?;
            }
        }
        imp.track(t)?;
    }
    Ok(())
}
fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
pub(crate) fn write(song: &Project, path: &Path, progress: &crate::work::Progress) -> Result<()> {
    song.validate()?;
    let sig = song.meter.signature_at(0.);
    let mut xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Project version="1.0"><Application name="Vibe" version="{}"/><Transport><Tempo unit="bpm" value="{}" id="tempo"/><TimeSignature numerator="{}" denominator="{}" id="meter"/></Transport><Structure>"#,
        env!("CARGO_PKG_VERSION"),
        song.bpm,
        sig.numerator,
        sig.denominator
    );
    let mut lanes = String::from(r#"<Arrangement id="arr"><Lanes timeUnit="beats" id="timeline">"#);
    let mut samples = std::collections::BTreeSet::new();
    for (i, t) in song.tracks.iter().enumerate() {
        let kind = if t.sound == Sound::Audio {
            "audio"
        } else {
            "notes"
        };
        let color = t.tint.map_or(String::new(), |[r, g, b]| {
            format!(" color=\"#{r:02x}{g:02x}{b:02x}\"")
        });
        write!(
            xml,
            r#"<Track id="t{i}" name="{}" contentType="{kind}"{color}><Channel id="ch{i}" audioChannels="2" role="regular" destination="master" solo="{}"><Mute id="m{i}" value="{}"/><Pan id="p{i}" value="{}" unit="normalized"/><Volume id="v{i}" value="{}" unit="linear"/></Channel></Track>"#,
            escape(&t.name),
            t.solo,
            t.mute || t.disabled,
            (t.pan + 1.) / 2.,
            10f32.powf(t.volume_db / 20.)
        )?;
        write!(
            lanes,
            r#"<Lanes id="lane{i}" track="t{i}"><Clips id="clips{i}">"#
        )?;
        for (j, c) in t.clips.iter().enumerate() {
            write!(
                lanes,
                r#"<Clip name="{}" time="{}" duration="{}" enable="{}" "#,
                escape(&c.name),
                c.start,
                c.length,
                !c.muted
            )?;
            if let Some(k) = c.sample {
                samples.insert(k);
                let s = &song.samples[k];
                write!(
                    lanes,
                    r#"contentTimeUnit="seconds" playStart="{}"><Audio id="a{i}_{j}" channels="2" sampleRate="{}" duration="{}"><File path="audio/{k}.wav"/></Audio>"#,
                    c.offset,
                    s.rate,
                    s.seconds()
                )?;
            } else {
                write!(lanes, r#"playStart="0"><Notes id="n{i}_{j}">"#)?;
                for n in &c.notes {
                    write!(
                        lanes,
                        r#"<Note time="{}" duration="{}" key="{}" vel="{}" channel="0"/>"#,
                        n.start, n.duration, n.pitch, n.velocity
                    )?;
                }
                lanes.push_str("</Notes>");
            }
            lanes.push_str("</Clip>");
        }
        lanes.push_str("</Clips></Lanes>");
    }
    xml.push_str(r#"<Track id="out" name="Master" contentType="audio"><Channel id="master" audioChannels="2" role="master"/></Track></Structure>"#);
    xml.push_str(&lanes);
    xml.push_str("</Lanes></Arrangement></Project>");
    atomic(path, |out| {
        let mut zip = ZipWriter::new(out);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("project.xml", opts)?;
        zip.write_all(xml.as_bytes())?;
        zip.start_file("metadata.xml", opts)?;
        write!(
            zip,
            "<MetaData><Title>{}</Title></MetaData>",
            escape(&song.name)
        )?;
        let total = samples.len();
        for (n, k) in samples.into_iter().enumerate() {
            progress.whole().step(n as f64 / total as f64)?;
            let s = &song.samples[k];
            zip.start_file(format!("audio/{k}.wav"), opts)?;
            let mut bytes = Cursor::new(Vec::new());
            let mut wav = hound::WavWriter::new(
                &mut bytes,
                hound::WavSpec {
                    channels: 2,
                    sample_rate: s.rate,
                    bits_per_sample: 24,
                    sample_format: hound::SampleFormat::Int,
                },
            )?;
            for v in s.frames.iter().flatten() {
                wav.write_sample((v.clamp(-1., 1.) * 8388607.).round() as i32)?;
            }
            wav.finalize()?;
            zip.write_all(bytes.get_ref())?;
        }
        zip.finish()?;
        Ok(())
    })
}

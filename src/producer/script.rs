//! Scripts let Producer loop, measure, edit and process audio in one tool call.
//!
//! The script runs in QuickJS on its own thread with no files, network, clock or
//! modules. It asks the draft for everything else over a channel, so the draft
//! keeps one owner and a stuck script can always be stopped. `prelude.js` is the
//! interface a script sees.
use crate::{
    dsp::{analysis, signal, stretch},
    files::Sample,
    model::StretchMode,
};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use rquickjs::{
    CatchResultExt, Context, Ctx, Exception, Function, Object, Runtime, TypedArray,
    context::EvalOptions,
};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// What errors call the script.
const FILE: &str = "script.js";
const PRELUDE: &str = include_str!("script/prelude.js");
/// Room for ten minutes of stereo audio and working copies.
const MEMORY: usize = 1024 * 1024 * 1024;
const TIME: Duration = Duration::from_secs(90);
/// How long past that one native call may take before its answer is given up on.
const GRACE: Duration = Duration::from_secs(5);
/// Samples in ten minutes, the most one sound may have.
const LONGEST: usize = RATE as usize * 600;

/// Audio always crosses at this rate, so a script never has to convert.
const RATE: u32 = crate::audio::EXPORT_RATE;

/// What a script needs from the draft.
pub(super) enum Ask {
    /// A named question or change, with JSON arguments and answer.
    Json(String, Value),
    /// Audio to hear or process.
    Audio(Value),
    /// A finished recording to keep in the song.
    Store(Vec<[f32; 2]>),
}
pub(super) enum Reply {
    Json(Value),
    Audio(Arc<Sample>),
}
pub(super) struct Call {
    ask: Ask,
    reply: SyncSender<Result<Reply>>,
}

/// When a script has to end. The engine looks only every few thousand steps of
/// JavaScript, so each native call looks too.
#[derive(Clone)]
struct Limit {
    stop: Arc<AtomicBool>,
    end: Instant,
    time: Duration,
}
impl Limit {
    fn late(&self) -> bool {
        Instant::now() > self.end
    }
    fn over(&self) -> bool {
        self.stop.load(Relaxed) || self.late()
    }
    fn error(&self) -> anyhow::Error {
        anyhow!(
            "The script took over {} seconds. Work on shorter audio or fewer passes",
            self.time.as_secs()
        )
    }
}

/// A script in progress. Dropping it stops the script.
pub(super) struct Running {
    calls: Receiver<Call>,
    limit: Limit,
    thread: Option<JoinHandle<Result<Value>>>,
}
impl Drop for Running {
    fn drop(&mut self) {
        self.limit.stop.store(true, Relaxed)
    }
}
impl Running {
    pub fn start(code: String) -> Self {
        Self::within(code, TIME)
    }
    fn within(code: String, time: Duration) -> Self {
        let (asks, calls) = channel();
        let limit = Limit {
            stop: Arc::new(AtomicBool::new(false)),
            end: Instant::now() + time,
            time,
        };
        let inside = limit.clone();
        let thread = std::thread::Builder::new()
            .name("vibe-script".into())
            .stack_size(4 * 1024 * 1024)
            .spawn(move || run(&code, asks, inside));
        Self {
            calls,
            limit,
            thread: thread.ok(),
        }
    }
    /// Answers the script until it ends, then returns its value.
    pub fn serve(
        mut self,
        cancel: &dyn Fn() -> bool,
        mut answer: impl FnMut(Ask) -> Result<Reply>,
    ) -> Result<Value> {
        loop {
            match self.calls.recv_timeout(Duration::from_millis(50)) {
                Ok(call) => {
                    let _ = call.reply.send(answer(call.ask));
                }
                Err(RecvTimeoutError::Timeout) => {
                    ensure!(!cancel(), "Cancelled");
                    let waited = Instant::now() < self.limit.end + GRACE;
                    ensure!(waited, "{}", self.limit.error());
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let thread = self.thread.take().context("The script could not start")?;
        thread
            .join()
            .map_err(|_| anyhow!("The script stopped unexpectedly"))?
    }
}

type Samples<'js> = TypedArray<'js, f32>;

/// Runs one script and returns what it returned, with anything it printed.
fn run(code: &str, asks: Sender<Call>, limit: Limit) -> Result<Value> {
    let runtime = Runtime::new()?;
    runtime.set_memory_limit(MEMORY);
    runtime.set_max_stack_size(2 * 1024 * 1024);
    let inside = limit.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || inside.over())));
    let context = Context::full(&runtime)?;
    context.with(|ctx| {
        connect(&ctx, asks, &limit)?;
        let _: () = ctx.eval(PRELUDE).catch(&ctx).map_err(explain)?;
        let main: Function = ctx.globals().get("__run")?;
        let mut options = EvalOptions::default();
        options.filename = Some(FILE.into());
        // The opening stays on the script's first line, so errors name the line it wrote.
        let script: Function = ctx
            .eval_with_options(format!("(() => {{{code}\n}})"), options)
            .catch(&ctx)
            .map_err(explain)?;
        let result = main.call::<_, String>((script,)).catch(&ctx);
        ensure!(!limit.late(), "{}", limit.error());
        Ok(serde_json::from_str(&result.map_err(explain)?)?)
    })
}
fn explain(e: rquickjs::CaughtError<'_>) -> anyhow::Error {
    let text = match &e {
        rquickjs::CaughtError::Exception(e) => {
            let message = e.message().unwrap_or_default();
            // The first frame inside the script says where; the prelude's own frames do not help.
            let stack = e.stack().unwrap_or_default();
            let line = stack.lines().find(|l| l.contains(FILE));
            format!("{message} {}", line.unwrap_or_default().trim())
        }
        other => other.to_string(),
    };
    anyhow!("{}", text.trim())
}

/// Gives the prelude its four native functions. Errors become ordinary exceptions.
fn connect<'js>(ctx: &Ctx<'js>, asks: Sender<Call>, limit: &Limit) -> rquickjs::Result<()> {
    let host = Object::new(ctx.clone())?;
    let on_time = |limit: &Limit| match limit.over() {
        true => Err(limit.error()),
        false => Ok(()),
    };
    let inside = limit.clone();
    let ask = move |ctx: &Ctx<'js>, ask: Ask| {
        on_time(&inside).map_err(|e| throw(ctx, e))?;
        let (reply, answer) = sync_channel(1);
        let sent = asks.send(Call { ask, reply });
        sent.ok()
            .and_then(|_| answer.recv().ok())
            .unwrap_or_else(|| bail!("Cancelled"))
            .map_err(|e| throw(ctx, e))
    };
    let json = |ctx: &Ctx<'js>, s: &str| -> rquickjs::Result<Value> {
        serde_json::from_str(s).map_err(|e| throw(ctx, e.into()))
    };

    let draft = ask.clone();
    host.set(
        "draft",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, name: String, args: String| match draft(
                &ctx,
                Ask::Json(name, json(&ctx, &args)?),
            )? {
                Reply::Json(v) => Ok(v.to_string()),
                Reply::Audio(_) => Err(throw(&ctx, anyhow!("Expected a reading"))),
            },
        )?,
    )?;
    let listen = ask.clone();
    host.set(
        "listen",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, args: String| {
            let Reply::Audio(sample) = listen(&ctx, Ask::Audio(json(&ctx, &args)?))? else {
                return Err(throw(&ctx, anyhow!("Expected audio")));
            };
            [0, 1]
                .into_iter()
                .map(|side| {
                    let x: Vec<f32> = sample.frames.iter().map(|f| f[side]).collect();
                    let x = match sample.rate {
                        RATE => x,
                        rate => signal::resample(&x, rate as f64 / RATE as f64),
                    };
                    TypedArray::new(ctx.clone(), x)
                })
                .collect::<rquickjs::Result<Vec<_>>>()
        })?,
    )?;
    host.set(
        "store",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, left: Samples<'js>, right: Samples<'js>| match ask(
                &ctx,
                Ask::Store(stereo(&samples(&left), &samples(&right))),
            )? {
                Reply::Json(v) => Ok(v.as_str().unwrap_or_default().to_string()),
                Reply::Audio(_) => Err(throw(&ctx, anyhow!("Expected an ID"))),
            },
        )?,
    )?;
    let inside = limit.clone();
    host.set(
        "process",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, name: String, options: String, inputs: Vec<Samples<'js>>| {
                let options = json(&ctx, &options)?;
                let inputs: Vec<Vec<f32>> = inputs.iter().map(samples).collect();
                let done = on_time(&inside)
                    .and_then(|_| process(&name, &options, inputs, &|| inside.over()))
                    .map_err(|e| throw(&ctx, e))?;
                let list = rquickjs::Array::new(ctx.clone())?;
                match done {
                    Processed::Audio(outputs) => {
                        for (i, x) in outputs.into_iter().enumerate() {
                            list.set(i, TypedArray::new(ctx.clone(), x)?)?
                        }
                    }
                    Processed::Reading(v) => list.set(0, v.to_string())?,
                }
                Ok::<_, rquickjs::Error>(list)
            },
        )?,
    )?;
    ctx.globals().set("__host", host)
}
fn throw(ctx: &Ctx<'_>, e: anyhow::Error) -> rquickjs::Error {
    Exception::throw_message(ctx, &format!("{e:#}"))
}
fn samples(x: &Samples<'_>) -> Vec<f32> {
    // SAFETY: nothing runs in the engine while this borrows the array's bytes.
    let bytes = x.as_raw().map_or(&[][..], |p| unsafe { p.as_ref() });
    let (values, _) = bytes.as_chunks::<4>();
    values.iter().map(|b| f32::from_ne_bytes(*b)).collect()
}
fn stereo(left: &[f32], right: &[f32]) -> Vec<[f32; 2]> {
    let clean = |v: f32| if v.is_finite() { v } else { 0. };
    left.iter()
        .zip(right)
        .map(|(&l, &r)| [clean(l), clean(r)])
        .collect()
}

enum Processed {
    Audio(Vec<Vec<f32>>),
    Reading(Value),
}
/// Native signal processing by name. `prelude.js` documents each one.
fn process(
    name: &str,
    options: &Value,
    mut inputs: Vec<Vec<f32>>,
    cancel: &dyn Fn() -> bool,
) -> Result<Processed> {
    use Processed::*;
    let number = |key: &str, default: f64| options[key].as_f64().unwrap_or(default);
    let text = |key: &str| options[key].as_str().unwrap_or_default();
    let length = || {
        let n = number("length", 0.);
        ensure!(
            n >= 1. && n <= LONGEST as f64,
            "Give a length in samples, up to ten minutes"
        );
        Ok(n as usize)
    };
    let mut take = || {
        ensure!(!inputs.is_empty(), "{name} needs more audio");
        Ok(inputs.remove(0))
    };
    Ok(match name {
        "fft" => {
            let (mut re, mut im) = (take()?, take()?);
            ensure!(re.len() == im.len(), "Both parts need the same length");
            signal::fft(&mut re, &mut im, options["inverse"] == true);
            Audio(vec![re, im])
        }
        "convolve" => Audio(vec![signal::convolve(&take()?, &take()?)]),
        "resample" => {
            let (x, speed) = (take()?, number("speed", 1.));
            let length = x.len() as f64 / speed;
            ensure!(
                speed > 0. && length <= LONGEST as f64,
                "Resample at a speed above 0 that keeps the sound under ten minutes"
            );
            Audio(vec![signal::resample(&x, speed)])
        }
        "filter" => {
            let kind = signal::Filter::named(text("kind"))
                .context("Kinds: low_pass, high_pass, band_pass, notch, peak, low_shelf, high_shelf, all_pass")?;
            let (mut x, hz) = (take()?, take()?);
            let q = number("q", std::f64::consts::FRAC_1_SQRT_2) as f32;
            kind.run(&mut x, &hz, q, number("gain_db", 0.) as f32, RATE);
            Audio(vec![x])
        }
        "wave" => {
            let shape = signal::Wave::named(text("shape"))
                .context("Shapes: sine, triangle, saw, square")?;
            Audio(vec![shape.run(length()?, &take()?, RATE)])
        }
        "noise" => {
            let tilt = match text("color") {
                "" | "white" => 0,
                "pink" => 1,
                "brown" => 2,
                _ => bail!("Colors: white, pink, brown"),
            };
            Audio(vec![signal::noise(
                length()?,
                number("seed", 1.) as u64,
                tilt,
            )])
        }
        "stretch" => {
            let frames = stereo(&take()?, &take()?);
            let by = number("by", 1.);
            ensure!((0.05..=20.).contains(&by), "Stretch by 0.05 to 20");
            let seconds = frames.len() as f64 / RATE as f64 * by;
            let map = [(0., 0.), (seconds, seconds / by)];
            let formant = options["formant"].as_f64().map(|v| v as f32);
            let mode = match options["mode"].clone() {
                Value::Null => StretchMode::Music,
                v => serde_json::from_value(v)?,
            };
            let pitch = number("pitch", 0.) as f32;
            let done = stretch::render(&frames, RATE, &map, seconds, pitch, formant, mode, cancel)
                .context("Too long to stretch")?;
            Audio(vec![
                done.iter().map(|f| f[0]).collect(),
                done.iter().map(|f| f[1]).collect(),
            ])
        }
        "analyze" => {
            let frames = stereo(&take()?, &take()?);
            let bpm = options["bpm"].as_f64().map(|v| v as f32);
            Reading(match text("what") {
                "levels" => json!(analysis::levels(&frames, RATE)),
                "spectrum" => json!(analysis::spectrum(&frames, RATE)),
                "transients" => json!(analysis::transients(
                    &frames,
                    RATE,
                    number("sensitivity", 0.5) as f32
                )),
                "tempo" => json!(analysis::tempo(&frames, RATE, bpm)),
                "key" => json!(analysis::key(&frames, RATE)),
                "pitch" => json!(analysis::pitch(&frames, RATE)),
                _ => bail!("Readings: levels, spectrum, transients, tempo, key, pitch"),
            })
        }
        _ => bail!("Vibe cannot {name}"),
    })
}

#[cfg(test)]
mod tests;

//! What each provider says about the musician's own plan: its limits, when
//! they start over and what the account used. Asking costs nothing and sends
//! nothing about the song.
use super::*;
use time::Date;

/// A provider that takes longer than this gets asked again later.
const WAIT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub name: String,
    /// From 0 to 1.
    pub used: f32,
    /// Unix seconds.
    pub resets: Option<i64>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub plan: Option<String>,
    pub limits: Vec<Limit>,
    /// Tokens per day across everything on this account, where it is told.
    pub days: Vec<(Date, u64)>,
    pub lifetime: Option<u64>,
}

/// Asks the provider's own client.
pub fn report(provider: Provider) -> Result<Report> {
    match provider {
        Provider::OpenAI => codex(),
        Provider::Google => google(),
        Provider::Claude => claude(),
    }
}

fn plan(id: &Value) -> Option<String> {
    let id = id.as_str().filter(|s| !s.is_empty() && *s != "unknown")?;
    let words = id.split(['_', '-', ' ']).map(|w| {
        let mut c = w.chars();
        c.next()
            .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
    });
    Some(words.collect::<Vec<String>>().join(" "))
}
fn window(minutes: u64) -> String {
    match minutes {
        10080 => "Week".into(),
        1440 => "Day".into(),
        40320..=44640 => "Month".into(),
        m if m % 1440 == 0 => format!("{} days", m / 1440),
        m if m % 60 == 0 => format!("{} hours", m / 60),
        m => format!("{m} minutes"),
    }
}
fn stamp(v: &Value) -> Option<i64> {
    use time::{OffsetDateTime, format_description::well_known::Rfc3339};
    v.as_i64().or_else(|| {
        Some(
            OffsetDateTime::parse(v.as_str()?, &Rfc3339)
                .ok()?
                .unix_timestamp(),
        )
    })
}

fn codex() -> Result<Report> {
    let mut rpc = Rpc::configured(Provider::OpenAI, Arc::default(), false)?;
    rpc.deadline = Instant::now() + WAIT;
    initialize_codex(&mut rpc)?;
    chatgpt(&mut rpc, false, |_| Ok(()))?;
    let limits = rpc.call("account/rateLimits/read", Value::Null)?;
    // Older clients cannot tell what the account used.
    let usage = rpc
        .call("account/usage/read", json!({}))
        .unwrap_or_default();
    Ok(read_codex(&limits, &usage))
}
fn read_codex(limits: &Value, usage: &Value) -> Report {
    let mut out = Report {
        plan: plan(&limits["rateLimits"]["planType"]),
        lifetime: usage["summary"]["lifetimeTokens"].as_u64(),
        ..Default::default()
    };
    let mut add = |bucket: &Value, name: Option<&str>| {
        for part in ["primary", "secondary"] {
            let w = &bucket[part];
            let Some(used) = w["usedPercent"].as_f64() else {
                continue;
            };
            let time = w["windowDurationMins"]
                .as_u64()
                .map_or_else(|| "Limit".into(), window);
            out.limits.push(Limit {
                name: name.map_or(time.clone(), |n| format!("{n} · {time}")),
                used: (used as f32 / 100.).clamp(0., 1.),
                resets: stamp(&w["resetsAt"]),
            });
        }
    };
    add(&limits["rateLimits"], None);
    let main = &limits["rateLimits"]["limitId"];
    for (id, bucket) in limits["rateLimitsByLimitId"]
        .as_object()
        .into_iter()
        .flatten()
    {
        if main != id.as_str() && !main.is_null() {
            add(bucket, Some(bucket["limitName"].as_str().unwrap_or(id)));
        }
    }
    let format = time::format_description::well_known::Iso8601::DATE;
    for day in usage["dailyUsageBuckets"].as_array().into_iter().flatten() {
        if let Some(text) = day["startDate"].as_str().and_then(|s| s.get(..10))
            && let Ok(date) = Date::parse(text, &format)
        {
            out.days
                .push((date, day["tokens"].as_u64().unwrap_or_default()));
        }
    }
    out.days.sort();
    out
}

fn claude() -> Result<Report> {
    let mut rpc = super::claude::hello(WAIT)?;
    rpc.send(json!({"type":"control_request","request_id":"vibe-usage","request":{"subtype":"get_usage"}}))?;
    loop {
        let msg = rpc.receive()?;
        if msg["type"] == "control_response" && msg["response"]["request_id"] == "vibe-usage" {
            ensure!(
                msg["response"]["subtype"] == "success",
                "Update Claude Code to see your limits here"
            );
            return Ok(read_claude(&msg["response"]["response"]));
        }
    }
}
fn read_claude(v: &Value) -> Report {
    let rates = &v["rate_limits"];
    let mut limits: Vec<_> = rates["limits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| {
            let name = match l["kind"].as_str()? {
                "session" => "5 hours".to_owned(),
                "weekly_all" => "Week".into(),
                kind => {
                    let scope = l["scope"]["model"]["display_name"]
                        .as_str()
                        .or(l["scope"].as_str());
                    scope.map_or_else(
                        || kind.replace("weekly_", "Week · ").replace('_', " "),
                        |s| format!("Week · {s}"),
                    )
                }
            };
            let used = l["percent_precise"].as_f64().or(l["percent"].as_f64())?;
            Some(Limit {
                name,
                used: (used as f32 / 100.).clamp(0., 1.),
                resets: stamp(&l["resets_at"]),
            })
        })
        .collect();
    if limits.is_empty() {
        for (key, name) in [("five_hour", "5 hours"), ("seven_day", "Week")] {
            if let Some(used) = rates[key]["utilization"].as_f64() {
                limits.push(Limit {
                    name: name.into(),
                    used: (used as f32 / 100.).clamp(0., 1.),
                    resets: stamp(&rates[key]["resets_at"]),
                });
            }
        }
    }
    Report {
        plan: plan(&v["subscription_type"]),
        limits,
        ..Default::default()
    }
}

fn google() -> Result<Report> {
    let exe = Provider::Google
        .executable()
        .ok_or(SignInRequired("Install Antigravity first"))?;
    let dir = tempfile::tempdir()?;
    let mut cmd = command::bare(&exe, dir.path())?;
    cmd.args(["usage", "--json"]).stdin(Stdio::null());
    let v: Value = serde_json::from_slice(&finish(cmd, WAIT)?)
        .context("Update Antigravity to see your limits here")?;
    let out = read_google(&v);
    ensure!(
        !out.limits.is_empty(),
        "Antigravity did not report any limits"
    );
    Ok(out)
}
fn read_google(v: &Value) -> Report {
    let mut limits = vec![];
    let groups = v["command"]["data"]["groups"].as_array();
    for group in groups.into_iter().flatten() {
        let name = group["name"].as_str().unwrap_or_default();
        // Vibe offers Gemini. The rest of the plan is spent elsewhere.
        if !name.to_lowercase().contains("gemini") {
            continue;
        }
        for b in group["buckets"].as_array().into_iter().flatten() {
            let Some(left) = b["remaining_fraction"].as_f64() else {
                continue;
            };
            limits.push(Limit {
                name: match b["window"].as_str() {
                    Some("5h") => "5 hours".into(),
                    Some("weekly") => "Week".into(),
                    _ => b["name"].as_str().unwrap_or("Limit").into(),
                },
                used: (1. - left as f32).clamp(0., 1.),
                resets: stamp(&b["reset_time"]),
            });
        }
    }
    // The shorter window first, as everywhere else.
    limits.sort_by_key(|l| l.name == "Week");
    Report {
        limits,
        ..Default::default()
    }
}
/// What a short command printed. One that hangs is ended.
fn finish(mut cmd: Command, wait: Duration) -> Result<Vec<u8>> {
    let mut child = cmd.spawn().context("Could not start provider CLI")?;
    let mut out = child.stdout.take().context("No output")?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = vec![];
        let read = out.by_ref().take(4 * 1024 * 1024).read_to_end(&mut bytes);
        let _ = tx.send(read.map(|_| bytes));
    });
    let result = rx.recv_timeout(wait);
    let _ = child.kill();
    let _ = child.wait();
    Ok(result.context("The provider took too long to answer")??)
}

#[test]
fn every_provider_reports_limits_the_same_way() {
    let c = read_codex(
        &json!({"rateLimits":{"limitId":"codex","planType":"pro_lite",
            "primary":{"usedPercent":42,"windowDurationMins":300,"resetsAt":1766400000},
            "secondary":{"usedPercent":7,"windowDurationMins":10080,"resetsAt":1766900000}},
            "rateLimitsByLimitId":{"codex":{"primary":{"usedPercent":42}},
                "spark":{"limitName":"Spark","primary":{"usedPercent":100,"windowDurationMins":300}}}}),
        &json!({"summary":{"lifetimeTokens":9000},"dailyUsageBuckets":[
            {"startDate":"2026-12-21","tokens":50},{"startDate":"2026-12-20","tokens":20}]}),
    );
    assert_eq!(c.plan.as_deref(), Some("Pro Lite"));
    let names: Vec<_> = c.limits.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["5 hours", "Week", "Spark · 5 hours"]);
    assert_eq!(c.limits[0].resets, Some(1766400000));
    assert_eq!((c.lifetime, c.days[0].1, c.days[1].1), (Some(9000), 20, 50));

    let a = read_claude(&json!({"subscription_type":"max","rate_limits":{"limits":[
        {"kind":"session","percent":68,"resets_at":"2026-12-22T12:00:00+00:00"},
        {"kind":"weekly_all","percent":61,"percent_precise":60.4,"resets_at":null},
        {"kind":"weekly_opus","percent":3}]}}));
    assert_eq!(a.plan.as_deref(), Some("Max"));
    let names: Vec<_> = a.limits.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["5 hours", "Week", "Week · opus"]);
    assert!((a.limits[1].used - 0.604).abs() < 1e-4 && a.limits[0].resets.is_some());
    // Clients before the list only name the two windows.
    let old = read_claude(&json!({"rate_limits":{"five_hour":{"utilization":5}}}));
    assert_eq!(old.limits.len(), 1);

    let g = read_google(&json!({"command":{"data":{"groups":[
        {"name":"Gemini Models","buckets":[
            {"window":"weekly","remaining_fraction":0.25,"reset_time":"2026-12-22T19:50:12Z"},
            {"window":"5h","remaining_fraction":1}]},
        {"name":"Claude and GPT models","buckets":[{"window":"weekly","remaining_fraction":0.5}]}]}}}));
    assert_eq!(g.limits.len(), 2);
    assert_eq!(
        (g.limits[0].name.as_str(), g.limits[0].used),
        ("5 hours", 0.)
    );
    assert_eq!(
        (g.limits[1].name.as_str(), g.limits[1].used),
        ("Week", 0.75)
    );
    // Nothing to read is no limits, never a full bar.
    assert_eq!(read_codex(&Value::Null, &Value::Null), Report::default());
}
#[test]
#[ignore = "asks the installed clients, without sending a message"]
fn live_reports() {
    for p in Provider::ALL {
        match report(p) {
            Ok(r) => println!(
                "{p:?} plan {:?} {:?} days {} lifetime {:?}",
                r.plan,
                r.limits,
                r.days.len(),
                r.lifetime
            ),
            Err(e) => println!("{p:?} {e:#}"),
        }
    }
}

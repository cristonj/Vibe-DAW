use super::*;
use crate::{files, model::Project};

#[tokio::test]
async fn pair_once_restart_transfer_and_reject_unpaired_and_stale_writes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("device");
    let device = Device {
        key: random()?,
        host: None,
        trusted: vec![],
    };
    let ep = Endpoint::builder(presets::Minimal)
        .secret_key(device.secret())
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await?;
    let guest = Endpoint::bind(presets::Minimal).await?;
    let stranger = Endpoint::bind(presets::Minimal).await?;
    let host = Arc::new(Mutex::new(Host {
        device,
        path: path.clone(),
        invite: None,
        remote: mpsc::sync_channel(1).0,
        previews: Default::default(),
        jobs: Default::default(),
        library: library::Library::at(dir.path().into()),
    }));
    let (id, ticket) = parse(&host.lock().unwrap().invite()?)?;
    assert_eq!(id, ep.id());
    let (tx, _rx) = mpsc::sync_channel(4);
    let server = ep.clone();
    tokio::spawn(async move {
        while let Some(incoming) = server.accept().await {
            let (host, tx) = (host.clone(), tx.clone());
            tokio::spawn(async move {
                if let Ok(conn) = incoming.await {
                    let _ = serve(conn, host, tx).await;
                }
            });
        }
    });
    let address = ep
        .addr()
        .with_ip_addr(([127, 0, 0, 1], ep.bound_sockets()[0].port()).into());
    let ask = |client: Endpoint, request: Value| {
        let addr = address.clone();
        async move {
            timeout(
                Duration::from_secs(5),
                call(&client, addr, &encode(request)?),
            )
            .await?
        }
    };
    let pair = json!({"type":"pair","ticket":ticket});
    assert_eq!(ask(guest.clone(), pair.clone()).await?["type"], "result");
    assert_eq!(ask(stranger.clone(), pair).await?["type"], "error");
    let saved: Device = serde_json::from_slice(&pairing::read_secret(&path)?)?;
    assert_eq!(saved.trusted, vec![guest.id()]);
    let list = json!({"type":"list"});
    assert_eq!(ask(stranger.clone(), list.clone()).await?["type"], "error");
    let p = Project::demo();
    let file = files::cloud_file(&p)?;
    let saved = ask(guest.clone(), json!({"type":"save","file":file})).await?;
    let item = &saved["item"];
    assert_eq!(item["name"], p.name, "{saved}");
    let song = json!({"type":"song","id":item["id"]});
    assert_eq!(ask(stranger, song.clone()).await?["type"], "error");
    let summary = ask(guest.clone(), song).await?;
    assert_eq!(summary["song"]["revision"], item["revision"]);
    assert!(summary["song"]["tracks"][0]["clips"][0]["notes"][0]["pitch"].is_number());
    let score = ask(
        guest.clone(),
        json!({
            "type":"score", "id":item["id"], "tracks":[0,0], "from":0, "to":1
        }),
    )
    .await?;
    assert!(
        score["musicxml"]
            .as_str()
            .unwrap()
            .contains("<score-partwise")
    );
    let clip = json!({
        "type":"snippet", "id":item["id"], "revision":item["revision"],
        "track":0,"from":0,"to":0.1,"version":"current"
    });
    let audio = ask(guest.clone(), clip.clone()).await?;
    assert_eq!(audio["revision"], item["revision"]);
    assert!(audio["audio"].as_str().unwrap().starts_with("UklG"));
    let key = guest.secret_key().clone();
    guest.close().await;
    let reconnected = Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .bind()
        .await?;
    assert_eq!(ask(reconnected.clone(), list).await?["items"][0], *item);
    let open = json!({"type":"open","id":item["id"],"revision":item["revision"]});
    let mut received = ask(reconnected.clone(), open).await?;
    let (restored, legacy) = files::from_cloud(received["file"].take())?;
    assert!(!legacy && restored == p);
    let mut newer = p.clone();
    newer.name = "A new mix".into();
    let edit = json!({"type":"save","id":item["id"],"revision":item["revision"],"file":files::cloud_file(&newer)?});
    assert_eq!(
        ask(reconnected.clone(), edit.clone()).await?["item"]["name"],
        newer.name
    );
    assert_eq!(ask(reconnected.clone(), edit).await?["type"], "error");
    assert_eq!(ask(reconnected.clone(), clip).await?["type"], "error");
    assert_eq!(
        ask(reconnected.clone(), json!({"type":"open","id":"../other"})).await?["type"],
        "error"
    );
    // One connection answers several requests, and a slow one holds up nobody.
    let conn = reconnected.connect(address.clone(), ALPN).await?;
    let mut waiting = vec![];
    for _ in 0..6 {
        let (mut tx, rx) = conn.open_bi().await?;
        tx.write_all(b"{\"type\":").await?;
        waiting.push((tx, rx));
    }
    for (mut tx, mut rx) in waiting.into_iter().rev() {
        tx.write_all(b"\"list\"}").await?;
        tx.finish()?;
        let reply = timeout(Duration::from_secs(5), rx.read_to_end(MAX_BODY)).await??;
        let reply: Value = serde_json::from_slice(&reply)?;
        assert_eq!(reply["multiplex"], true);
        assert_eq!(reply["capabilities"], json!(tools::FEATURES));
        assert_eq!(reply["items"][0]["name"], newer.name);
    }
    ep.close().await;
    reconnected.close().await;
    Ok(())
}

/// Uses fresh identities and an empty temporary library, never the user’s files.
#[tokio::test]
#[ignore = "requires iroh internet discovery"]
async fn public_discovery_by_device_id() -> Result<()> {
    let ep = Endpoint::builder(presets::N0)
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await?;
    timeout(Duration::from_secs(18), ep.online()).await?;
    let guest = Endpoint::bind(presets::N0).await?;
    let id = ep.id();
    let expected = guest.id();
    let remote = tokio::spawn(async move {
        let conn = ep.accept().await.context("Listener closed")?.await?;
        ensure!(conn.remote_id() == expected);
        let (mut tx, mut rx) = conn.accept_bi().await?;
        ensure!(rx.read_to_end(16).await? == b"ping");
        tx.write_all(b"true").await?;
        tx.finish()?;
        let _ = conn.closed().await;
        Ok::<_, anyhow::Error>(())
    });
    tokio::time::sleep(Duration::from_secs(2)).await;
    ensure!(timeout_call(&guest, id, b"ping").await? == true);
    timeout(Duration::from_secs(5), remote).await???;
    guest.close().await;
    Ok(())
}

#[test]
fn phone_edits_round_trip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let lib = library::Library::at(dir.path().into());
    let created: Value = serde_json::from_slice(&lib.execute(&mut json!({
        "type":"song.new","name":"Demo","bpm":120
    }))?)?;
    let song = &created["song"];
    let id = song["id"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut cmd = json!({"revision":song["revision"],"edit":{
        "kind":"midi","track":null,"clip":null,"sound":"strings","name":"Part",
        "startBeat":4,"beats":4,"notes":[{"pitch":60,"start":1,"duration":2,"velocity":0.5}]
    }});
    let stale = lib.prepare_edit(id, &cmd, None)?;
    assert!(lib.commit(id, &stale, Instant::now()).is_err());
    let (_, mut p) = lib.edit(id, &cmd, deadline)?;
    assert!(lib.commit(id, &stale, deadline).is_err());
    assert!(lib.edit(id, &cmd, deadline).is_err());
    p.tracks[0].clips[0].notes[0].expression.pressure = 0.75;
    p.cues.push(crate::model::Cue::new(0., "Intro", false));
    files::save(&p, &lib.path(id)?)?;
    cmd["revision"] = lib.read(id)?.0["revision"].clone();
    cmd["edit"]["track"] = json!(0);
    cmd["edit"]["clip"] = json!(0);
    cmd["edit"]["notes"][0]["index"] = json!(0);
    cmd["edit"]["notes"][0]["pitch"] = json!(62);
    let (head, p) = lib.edit(id, &cmd, deadline)?;
    assert_eq!(head, lib.read(id)?.0);
    assert_eq!(p.tracks[0].clips[0].notes[0].expression.pressure, 0.75);
    cmd = json!({"revision":head["revision"],"edit":{"kind":"mix","track":0,
        "volumeDb":-3,"pan":0.5,"muted":true,"solo":false}});
    let (head, _) = lib.edit(id, &cmd, deadline)?;
    cmd = json!({"revision":head["revision"],"edit":{"kind":"lyrics","lines":[
        {"text":"Hey","start":1,"end":3,"singer":"A","words":[
            {"text":"Hey","start":1.5,"end":2,"say":"hay","stress":true,"pitch":62}]}]}});
    let (head, _) = lib.edit(id, &cmd, deadline)?;
    let result: Value = serde_json::from_slice(&lib.song(id)?)?;
    let s = &result["song"];
    assert_eq!(s["revision"], head["revision"]);
    assert_eq!(s["sections"][0]["text"], "Intro");
    assert_eq!(s["lyrics"][0]["words"][0]["start"], 1.5);
    assert_eq!(s["lyrics"][0]["words"][0]["pitch"], 62);
    assert_eq!(s["tracks"][0]["muted"], true);
    let c = &s["tracks"][0]["clips"][0];
    assert_eq!(c["startBeat"], 4.);
    assert_eq!(c["notes"][0]["beat"], 1.);
    assert_eq!(c["notes"][0]["duration"], 2.);
    Ok(())
}

#[test]
fn phone_changes_undo_and_redo() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let lib = library::Library::at(dir.path().into());
    let read = |bytes: Vec<u8>| -> Result<Value> {
        Ok(serde_json::from_slice::<Value>(&bytes)?["song"].take())
    };
    let created = read(lib.execute(&mut json!({
        "type":"song.new","name":"Demo","bpm":120
    }))?)?;
    let id = created["id"].as_str().unwrap();
    assert_eq!(created["undo"], Value::Null);
    let deadline = Instant::now() + Duration::from_secs(20);
    let edit = |edit: Value| -> Result<Value> {
        let revision = lib.read(id)?.0["revision"].clone();
        lib.edit(id, &json!({"revision":revision,"edit":edit}), deadline)?;
        read(lib.song(id)?)
    };
    let part = json!({"kind":"midi","track":null,"clip":null,"sound":"keys","name":"Part",
        "startBeat":0,"beats":4,"notes":[{"pitch":60,"start":0,"duration":1,"velocity":0.5}]});
    let song = edit(part)?;
    assert_eq!(
        (&song["undo"], &song["redo"]),
        (&json!("Add clip"), &Value::Null)
    );
    // A fader ride is one step, however many saves it took.
    let mix =
        |db: f32| json!({"kind":"mix","track":0,"volumeDb":db,"pan":0,"muted":false,"solo":false});
    for db in [-1., -2., -3.] {
        edit(mix(db))?;
    }
    let song = edit(json!({"kind":"undo"}))?;
    assert_eq!(song["tracks"][0]["volumeDb"], -6.);
    assert_eq!(song["redo"], "Mix Part");
    let song = edit(json!({"kind":"redo"}))?;
    assert_eq!(song["tracks"][0]["volumeDb"], -3.);
    assert_eq!(song["redo"], Value::Null);
    // Several changes save together or not at all.
    let both = json!([mix(-9.), {"kind":"master","volumeDb":-1.5}]);
    let song = edit(json!({"kind":"all","edits":both}))?;
    assert_eq!(
        (&song["masterDb"], &song["tracks"][0]["volumeDb"]),
        (&json!(-1.5), &json!(-9.))
    );
    let bad = json!([mix(-20.), {"kind":"master","volumeDb":50}]);
    assert!(edit(json!({"kind":"all","edits":bad})).is_err());
    let song = edit(json!({"kind":"undo"}))?;
    assert_eq!(
        (&song["masterDb"], &song["tracks"][0]["volumeDb"]),
        (&json!(0.), &json!(-3.))
    );
    // Producer or someone at the computer changed it. That undoes too.
    let (_, mut p) = lib.load(id)?;
    p.bpm = 90.;
    files::save(&p, &lib.path(id)?)?;
    let song = read(lib.song(id)?)?;
    assert_eq!(
        (&song["undo"], &song["bpm"]),
        (&json!("Changes on the computer"), &json!(90.))
    );
    let song = edit(json!({"kind":"undo"}))?;
    assert_eq!(
        (&song["undo"], &song["bpm"]),
        (&json!("Mix Part"), &json!(120.))
    );
    edit(json!({"kind":"undo"}))?;
    let song = edit(json!({"kind":"undo"}))?;
    assert_eq!(song["tracks"], json!([]));
    let error = edit(json!({"kind":"undo"})).unwrap_err().to_string();
    assert!(error.starts_with("Nothing left to undo"), "{error}");
    Ok(())
}

#[test]
fn phones_rename_copy_and_delete_songs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let lib = library::Library::at(dir.path().into());
    let run =
        |mut cmd: Value| -> Result<Value> { Ok(serde_json::from_slice(&lib.execute(&mut cmd)?)?) };
    let song = run(json!({"type":"song.new","name":"First: idea?","bpm":120}))?["song"].take();
    let id = song["id"].as_str().unwrap();
    let names = || -> Result<Vec<String>> {
        let mut names: Vec<_> = lib
            .list()?
            .iter()
            .map(|s| s.0["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        Ok(names)
    };
    assert!(run(json!({"type":"song.copy","id":id,"name":"First: idea?"})).is_err());
    let copy = run(json!({"type":"song.copy","id":id,"name":"Second"}))?["song"].take();
    assert_ne!(copy["id"], song["id"]);
    assert_eq!(names()?, ["First: idea?", "Second"]);
    let deadline = Instant::now() + Duration::from_secs(20);
    let rename = json!({"revision":copy["revision"],"edit":{"kind":"rename","name":" Third "}});
    let (head, _) = lib.edit(copy["id"].as_str().unwrap(), &rename, deadline)?;
    assert_eq!(head["name"], "Third");
    // Deleting needs the song as the phone saw it, and keeps the file.
    assert!(lib.delete(id, &json!("old"), deadline).is_err());
    lib.delete(id, &song["revision"], deadline)?;
    assert_eq!(names()?, ["Third"]);
    assert!(lib.song(id).is_err());
    let kept = dir.path().join("Deleted songs/First_ idea_.vibe");
    assert_eq!(files::load(&kept)?.0.name, "First: idea?");
    Ok(())
}

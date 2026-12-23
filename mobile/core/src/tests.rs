use super::*;

#[test]
fn codes() {
    let host = SecretKey::from_bytes(&[7; 32]).public();
    let raw = [host.as_bytes().as_slice(), &[8; 16]].concat();
    assert_eq!(
        parse(&format!(" vibe1-{} ", B64.encode(raw))).unwrap(),
        (host, B64.encode([8; 16]))
    );
    for bad in [
        "",
        "vibe1-xxx",
        &format!("vibe2-{}", "a".repeat(64)),
        &format!("vibe1-{}", "!".repeat(64)),
    ] {
        assert!(parse(bad).is_err())
    }
}

#[test]
fn previews() {
    let tmp = tempfile::tempdir().unwrap();
    let render = |id: &str, rev: &str| {
        preview(
            tmp.path(),
            &json!({"id":id}),
            json!({"revision":rev,"audio":"UklGRg=="}),
        )
    };
    let old = render("aa", "01").unwrap();
    let other = render("ab", "01").unwrap();
    let new = render("aa", "02").unwrap();
    assert!(new.get("audio").is_none());
    assert_eq!(fs::read(new["path"].as_str().unwrap()).unwrap(), b"RIFF");
    assert!(!Path::new(old["path"].as_str().unwrap()).exists());
    assert!(Path::new(other["path"].as_str().unwrap()).exists());
    assert!(render("../", "03").is_err());
    let snippet = || {
        preview(
            tmp.path(),
            &json!({"id":"aa","type":"snippet"}),
            json!({"revision":"02","audio":"QQ=="}),
        )
        .unwrap()
    };
    // Real 48 kHz stereo FLAC decodes to a local WAV for reliable iOS AVPlayer + tap metering.
    let flac_b64 = "ZkxhQ4AAACISABIAAAAAAEpYC7gC8AAAAAAAAAAAAAAAAAAAAAAAAAAA//hqiAAXSUwAAACmAUwB8gKVAzYD1eYpC6UqjJMwmRXu2OCtwGWFxiYmxqbnJwdHZ2cnpyenIAAAAJWC";
    let flac = preview(
        tmp.path(),
        &json!({"id":"ab"}),
        json!({"revision":"02","format":"flac","audio":flac_b64}),
    )
    .unwrap();
    assert_eq!(flac["format"], "wav");
    let wav_path = flac["path"].as_str().unwrap();
    assert!(wav_path.ends_with(".wav"));
    let wav = fs::read(wav_path).unwrap();
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(&wav[36..40], b"data");
    assert!(wav.len() > 44);
    assert!(!Path::new(other["path"].as_str().unwrap()).exists());
    let a = snippet();
    let b = snippet();
    assert_ne!(a["path"], b["path"]);
    assert_eq!(fs::read(a["path"].as_str().unwrap()).unwrap(), b"A");
    assert_eq!(fs::read(new["path"].as_str().unwrap()).unwrap(), b"RIFF");
}

#[test]
fn local_ffi() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = CString::new(tmp.path().to_str().unwrap()).unwrap();
    let call = |req: Value| -> Value {
        let body = CString::new(req.to_string()).unwrap();
        unsafe {
            let ptr = vibe_call(dir.as_ptr(), body.as_ptr());
            let reply = serde_json::from_slice(CStr::from_ptr(ptr).to_bytes()).unwrap();
            vibe_free(ptr);
            reply
        }
    };
    let rt = Runtime::new().unwrap();
    let host = rt.block_on(async {
        Endpoint::builder(presets::N0)
            .relay_mode(iroh::RelayMode::Disabled)
            .clear_address_lookup()
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .unwrap()
    });
    DIRECT.set(host.addr()).unwrap();
    let id = host.id();
    let code = format!(
        "vibe1-{}",
        B64.encode([id.as_bytes().as_slice(), &[9; 16]].concat())
    );
    let server = rt.spawn(async move {
        let mut peer = None;
        for (request, reply) in [
            (
                json!({"type":"pair","ticket":B64.encode([9;16])}),
                json!({"type":"result"}),
            ),
            (
                json!({"type":"list"}),
                json!({"type":"result","items":[],"multiplex":true}),
            ),
        ] {
            let conn = host.accept().await.unwrap().await.unwrap();
            assert_eq!(*peer.get_or_insert(conn.remote_id()), conn.remote_id());
            let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&rx.read_to_end(512).await.unwrap()).unwrap(),
                request
            );
            tx.write_all(reply.to_string().as_bytes()).await.unwrap();
            tx.finish().unwrap();
            if request["type"] == "list" {
                for _ in 0..2 {
                    let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
                    let req: Value =
                        serde_json::from_slice(&rx.read_to_end(512).await.unwrap()).unwrap();
                    assert_eq!(req["type"], "song");
                    tx.write_all(br#"{"type":"result","song":{"id":"ab","revision":"12"}}"#)
                        .await
                        .unwrap();
                    tx.finish().unwrap();
                }
            }
            conn.closed().await;
        }
    });
    assert_eq!(
        call(json!({"type":"core.pair","code":code})),
        json!({"type":"result"})
    );
    assert_eq!(call(json!({"type":"core.status"}))["host"], id.to_string());
    assert_eq!(
        call(json!({"type":"list"})),
        json!({"type":"result","items":[],"multiplex":true})
    );
    let song = call(json!({"type":"song","id":"ab"}));
    assert_eq!(song["song"]["revision"], "12");
    assert_eq!(call(json!({"type":"core.cachedSong","id":"ab"})), song);
    assert_eq!(
        call(json!({"type":"song","id":"ab","knownRevision":"12"}))["unchanged"],
        true
    );
    assert!(call(json!({"type":"core.cachedSong","id":"../ab"}))["message"].is_string());
    assert_eq!(call(json!({"type":"core.unlink"}))["type"], "result");
    rt.block_on(server).unwrap();
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
    assert_eq!(
        call(json!({"type":"list"}))["message"],
        "Pair with a computer first."
    );
}

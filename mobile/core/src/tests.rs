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
            (json!({"type":"list"}), json!({"type":"result","items":[]})),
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
        json!({"type":"result","items":[]})
    );
    rt.block_on(server).unwrap();
    assert_eq!(call(json!({"type":"core.unlink"}))["type"], "result");
    assert_eq!(
        call(json!({"type":"list"}))["message"],
        "Pair with a computer first."
    );
}

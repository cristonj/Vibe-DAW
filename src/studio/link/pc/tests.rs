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
        library: library::Library(dir.path().into()),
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
    assert_eq!(ask(stranger, list.clone()).await?["type"], "error");
    let p = Project::demo();
    let file = files::cloud_file(&p)?;
    let saved = ask(guest.clone(), json!({"type":"save","file":file})).await?;
    let item = &saved["item"];
    assert_eq!(item["name"], p.name, "{saved}");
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
    assert_eq!(
        ask(reconnected.clone(), json!({"type":"open","id":"../other"})).await?["type"],
        "error"
    );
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

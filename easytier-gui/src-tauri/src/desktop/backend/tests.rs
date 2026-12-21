use super::*;
use crate::desktop::config::new_network;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tcp_management_keeps_saved_profiles_separate() -> Result<()> {
    easytier::utils::init_crypto_provider();
    let dir = tempfile::tempdir()?;
    let port = std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port();
    let settings = Settings {
        listen_port: std::num::NonZeroU16::new(port),
        ..Default::default()
    };
    let mut local = Session::connect(dir.path(), &settings).await?;
    let config = new_network();
    local
        .execute(Command::Save(Box::new(config), false))
        .await?;
    let mut remote = Session::connect(
        dir.path(),
        &Settings {
            mode: Mode::Remote,
            rpc: format!("127.0.0.1:{port}"),
            ..Default::default()
        },
    )
    .await?;
    assert!(remote.snapshot().await?.networks.is_empty());
    assert_eq!(local.snapshot().await?.networks.len(), 1);
    remote.shutdown().await?;
    local.shutdown().await
}

#[test]
fn wildcard_service_binds_are_dialed_through_loopback() {
    let mut settings = Settings {
        mode: Mode::Service,
        rpc: "127.0.0.1:15888".into(),
        ..Default::default()
    };
    assert_eq!(settings.address().unwrap().port(), Some(15888));
    settings.rpc = "0.0.0.0:15888".into();
    assert_eq!(
        settings.service_bind().unwrap().to_string(),
        "0.0.0.0:15888"
    );
    assert_eq!(settings.address().unwrap().host_str(), Some("127.0.0.1"));
    settings.rpc = "[::]:15888".into();
    assert_eq!(settings.address().unwrap().host_str(), Some("[::1]"));
    settings.rpc = "tcp://127.0.0.1".into();
    assert!(settings.address().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manage_and_restore_a_local_network_over_ring_rpc() -> Result<()> {
    easytier::utils::init_crypto_provider();
    let dir = tempfile::tempdir()?;
    let settings = Settings::default();
    let mut session = Session::connect(dir.path(), &settings).await?;
    let mut config = new_network();
    config.listener_urls.clear();
    config.no_tun = Some(true);
    config.disable_upnp = Some(true);
    config.disable_p2p = Some(true);
    config.dhcp = Some(false);
    let id: Uuid = config.instance_id().parse()?;
    session
        .execute(Command::Save(Box::new(config), false))
        .await?;
    let saved = session.snapshot().await?;
    assert_eq!(saved.networks.len(), 1);
    assert!(!saved.networks[0].running);
    session.execute(Command::Start(id)).await?;
    assert!(session.snapshot().await?.networks[0].running);
    assert!(
        matches!(session.execute(Command::Portal(id, None)).await?, Some(Event::Portal(portal_id, _)) if portal_id == id)
    );
    session.shutdown().await?;

    let mut session = Session::connect(dir.path(), &settings).await?;
    let enabled = session.repo.snapshot()?.desired_enabled;
    assert_eq!(enabled, [id.to_string()]);
    session
        .client
        .load_configs(Desktop, vec![], enabled)
        .await?;
    let restored = session.snapshot().await?;
    assert_eq!(restored.networks[0].id, id);
    assert!(restored.networks[0].info.is_some());
    session.execute(Command::Stop(id, false)).await?;
    assert!(!session.snapshot().await?.networks[0].running);
    assert!(session.repo.snapshot()?.desired_enabled.is_empty());
    session.execute(Command::Stop(id, true)).await?;
    assert!(session.snapshot().await?.networks.is_empty());
    assert!(session.repo.snapshot()?.configs.is_empty());
    session.shutdown().await
}

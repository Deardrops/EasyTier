use anyhow::{Context, Result, ensure};
use easytier::{
    common::config::{ConfigLoader, NetworkConfig, NetworkConfigExt, TomlConfigLoader},
    proto::api::manage::{NetworkPeerConfig, NetworkingMethod},
};
use easytier_core::management::application_snapshot::{
    ApplicationSnapshot, SnapshotBackend, SnapshotRepository,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub struct FileStore(pub PathBuf);
pub type Repository = SnapshotRepository<FileStore>;

impl SnapshotBackend for FileStore {
    fn read(&self) -> Result<Option<String>> {
        match fs::read_to_string(&self.0) {
            Ok(value) => Ok(Some(value)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn write(&self, payload: &str) -> Result<()> {
        // Keep credentials private and rename on the same filesystem.
        let mut tmp =
            tempfile::NamedTempFile::new_in(self.0.parent().context("Invalid profile path")?)?;
        tmp.write_all(payload.as_bytes())?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.0)?;
        Ok(())
    }
}

pub fn open_repository(dir: &Path) -> Result<Repository> {
    Repository::open(
        FileStore(dir.join("networks.json")),
        ApplicationSnapshot {
            schema_version: 1,
            configs: Vec::new(),
            desired_enabled: Vec::new(),
            profile: serde_json::json!({"mode":"normal"}),
            selected_network: None,
        },
    )
}

pub fn new_network() -> NetworkConfig {
    NetworkConfig {
        instance_id: Some(Uuid::new_v4().to_string()),
        network_name: Some("easytier".into()),
        network_secret: Some(String::new()),
        dhcp: Some(true),
        networking_method: Some(NetworkingMethod::Manual as i32),
        listener_urls: [
            "tcp://0.0.0.0:11010",
            "udp://0.0.0.0:11010",
            "wg://0.0.0.0:11011",
        ]
        .map(String::from)
        .into(),
        ..Default::default()
    }
}

pub fn from_toml(text: &str, id: &str) -> Result<NetworkConfig> {
    ensure!(
        !text.trim().is_empty(),
        "{}",
        super::tr("请填写 TOML 配置", "Enter a TOML configuration")
    );
    let loader = TomlConfigLoader::new_from_str(text)?;
    let mut config = NetworkConfig::new_from_config(&loader)?;
    // Pasting another network's TOML must never overwrite that network.
    config.instance_id = Some(id.to_owned());
    Ok(config)
}

pub fn to_toml(config: &NetworkConfig) -> Result<String> {
    Ok(config.gen_config()?.dump())
}

pub fn peer_urls(config: &NetworkConfig) -> Vec<String> {
    if !config.peers.is_empty() {
        config.peers.iter().map(|p| p.uri.clone()).collect()
    } else if config.networking_method() == NetworkingMethod::PublicServer {
        config.public_server_url.iter().cloned().collect()
    } else {
        config.peer_urls.clone()
    }
}

pub fn split_list(text: &str) -> Vec<String> {
    text.split([',', '\n', '，'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn set_peers(config: &mut NetworkConfig, urls: Vec<String>) {
    if urls == peer_urls(config) {
        return;
    }
    // A peer's pinned key belongs to its URI, not its position in the editor.
    config.peers = urls
        .iter()
        .map(|uri| {
            config
                .peers
                .iter()
                .find(|p| &p.uri == uri)
                .cloned()
                .unwrap_or_else(|| NetworkPeerConfig {
                    uri: uri.clone(),
                    peer_public_key: None,
                })
        })
        .collect();
    config.networking_method = Some(NetworkingMethod::Manual as i32);
    config.public_server_url = None;
    config.peer_urls = urls;
}

#[cfg(test)]
mod tests {
    use super::*;
    use easytier_core::management::application_client::{ConfigRepository, StoredConfig};

    #[test]
    fn editing_peers_preserves_pins_by_uri() {
        let mut config = new_network();
        set_peers(&mut config, split_list("tcp://a:1, tcp://b:2"));
        config.peers[1].peer_public_key = Some("pin".into());
        set_peers(&mut config, split_list("tcp://b:2\ntcp://c:3"));
        assert_eq!(config.peers[0].peer_public_key.as_deref(), Some("pin"));
        assert!(config.peers[1].peer_public_key.is_none());
    }

    #[test]
    fn importing_toml_keeps_the_target_identity() {
        let mut config = new_network();
        config.no_tun = Some(true);
        let id = Uuid::new_v4().to_string();
        let imported = from_toml(&to_toml(&config).unwrap(), &id).unwrap();
        assert_eq!(imported.instance_id(), id);
        assert_eq!(imported.network_name(), "easytier");
        assert!(imported.no_tun());
        assert!(from_toml("[", &id).is_err());
    }

    #[test]
    fn snapshot_survives_restart_and_rejects_corruption() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = open_repository(dir.path())?;
        let config = new_network();
        let id = config.instance_id().to_owned();
        repo.save_configs(&[StoredConfig {
            config,
            source: Default::default(),
        }])?;
        repo.save_enabled(std::slice::from_ref(&id))?;
        let saved = open_repository(dir.path())?.snapshot()?;
        assert_eq!(saved.desired_enabled, vec![id]);
        let path = dir.path().join("networks.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o077, 0);
        }
        fs::write(&path, "invalid")?;
        assert!(open_repository(dir.path()).is_err());
        assert_eq!(fs::read_to_string(path)?, "invalid");
        Ok(())
    }
}

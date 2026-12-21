#[cfg(test)]
mod tests;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, ensure};
use async_trait::async_trait;
use easytier::proto::{
    api::{
        config::VpnPortalClientPatch,
        instance::{
            GetVpnPortalInfoRequest, InstanceIdentifier, VpnPortalInfo, VpnPortalRpc,
            VpnPortalRpcClientFactory, instance_identifier,
        },
    },
    rpc_types::controller::BaseController,
};
use easytier::{
    common::{
        MachineIdOptions,
        config::{ConfigFilePermission, ConfigLoader, NetworkConfig, TomlConfigLoader},
    },
    instance::factory::{NativeInstanceManager, native_instance_manager},
    proto::{
        api::manage::{NetworkInstanceRunningInfo, NetworkMeta},
        rpc::standalone::runtime_rpc_dialer,
    },
    rpc_service::ApiRpcServer,
    web_client::{WebClient, WebClientHooks, run_web_client},
};
use easytier_core::{
    connectivity::protocol::raw::TunnelDialer as _,
    management::{
        application_client::{ApplicationClient, ManagementHost, PersistedConfigSource},
        remote_client::RemoteClientManager,
    },
    socket::SocketListener,
    tunnel::Tunnel,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
    time::timeout,
};
use uuid::Uuid;

use super::config::{FileStore, Repository, open_repository};
use super::tr;
use crate::service;
use easytier_core::management::application_snapshot::SnapshotBackend;

// ApplicationClient writes through SnapshotRepository. GPUI reads typed snapshots
// after each operation, so the mobile event bridge and shared TUN are unnecessary.
#[derive(Clone, Copy)]
struct Desktop;

#[async_trait]
impl ManagementHost for Desktop {
    fn emit<S: Serialize + Clone>(&self, _: &str, _: S) -> Result<()> {
        Ok(())
    }
    fn shared_tun(&self) -> bool {
        false
    }
    async fn observe_instance(&self, _: Uuid) {}
}

type Client = ApplicationClient<Desktop>;
struct Hooks(Arc<Client>);

#[async_trait]
impl WebClientHooks for Hooks {
    async fn pre_run_network_instance(&self, cfg: &TomlConfigLoader) -> Result<(), String> {
        self.0
            .pre_run_network_instance_hook(
                &Desktop,
                cfg,
                PersistedConfigSource::from_runtime_source(cfg.get_network_config_source()),
            )
            .await
    }
    async fn post_run_network_instance(&self, id: &Uuid) -> Result<(), String> {
        self.0
            .post_run_network_instance_hook(&Desktop, id)
            .await
            .map(|_| ())
    }
    async fn post_remove_network_instances(&self, ids: &[Uuid]) -> Result<(), String> {
        self.0
            .post_remote_remove_network_instances_hook(&Desktop, ids)
            .await
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Normal,
    Remote,
    Service,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => tr("本机", "Local"),
            Self::Remote => tr("远程", "Remote"),
            Self::Service => tr("系统服务", "Service"),
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    pub rpc: String,
    pub config_server: String,
    pub listen_port: Option<std::num::NonZeroU16>,
    pub listen_ip: Option<std::net::IpAddr>,
    pub service_dir: PathBuf,
    pub log_dir: PathBuf,
    pub service_level: String,
}
impl Settings {
    pub fn bind(&self) -> Option<std::net::SocketAddr> {
        self.listen_port.map(|p| {
            std::net::SocketAddr::new(
                self.listen_ip
                    .unwrap_or_else(|| std::net::Ipv4Addr::LOCALHOST.into()),
                p.get(),
            )
        })
    }
    pub fn service_bind(&self) -> Result<std::net::SocketAddr> {
        let addr = self
            .rpc
            .trim()
            .trim_start_matches("tcp://")
            .parse::<std::net::SocketAddr>()?;
        ensure!(
            addr.port() != 0,
            "{}",
            tr("端口不能为 0", "Port must be nonzero")
        );
        Ok(addr)
    }
    pub fn address(&self) -> Result<url::Url> {
        if self.mode == Mode::Service {
            let mut bind = self.service_bind()?;
            if bind.ip().is_unspecified() {
                bind.set_ip(if bind.is_ipv4() {
                    std::net::Ipv4Addr::LOCALHOST.into()
                } else {
                    std::net::Ipv6Addr::LOCALHOST.into()
                });
            }
            return Ok(format!("tcp://{bind}").parse()?);
        }
        let address = self.rpc.trim();
        let url: url::Url = if address.contains("://") {
            address.parse()?
        } else {
            format!("tcp://{address}").parse()?
        };
        ensure!(
            url.scheme() == "tcp" && url.host_str().is_some() && url.port().is_some_and(|p| p > 0),
            "{}",
            tr("请填写 TCP RPC 主机和端口", "Enter a TCP RPC host and port")
        );
        Ok(url)
    }
    pub fn paths(&self, dir: &Path) -> (PathBuf, PathBuf) {
        let path = |p: &PathBuf, default: &str| {
            if p.as_os_str().is_empty() {
                dir.join(default)
            } else {
                p.clone()
            }
        };
        (
            path(&self.service_dir, "service"),
            path(&self.log_dir, "logs"),
        )
    }
}

pub struct Network {
    pub id: Uuid,
    pub meta: NetworkMeta,
    pub running: bool,
    pub info: Option<NetworkInstanceRunningInfo>,
}

impl Network {
    pub fn editable(&self) -> bool {
        !ConfigFilePermission::from(self.meta.config_permission)
            .has_flag(ConfigFilePermission::READ_ONLY)
    }
    pub fn removable(&self) -> bool {
        !ConfigFilePermission::from(self.meta.config_permission)
            .has_flag(ConfigFilePermission::NO_DELETE)
    }
}

pub struct Snapshot {
    pub networks: Vec<Network>,
    pub warning: Option<String>,
    pub web_connected: Option<bool>,
}

pub enum Command {
    Refresh,
    Select(Uuid),
    Edit(Uuid),
    Export(Uuid),
    RefreshPortal(Uuid),
    Save(Box<NetworkConfig>, bool),
    Start(Uuid),
    Stop(Uuid, bool),
    Connect(Settings),
    Install(Settings),
    Service(ServiceAction),
    Portal(Uuid, Option<VpnPortalClientPatch>),
    LogLevel(String),
    Quit,
}

#[derive(Clone, Copy)]
pub enum ServiceAction {
    Start,
    Stop,
    Uninstall,
    Status,
}

pub enum Event {
    Connected(Settings, Option<Uuid>),
    Snapshot(Snapshot),
    Editor(Box<NetworkConfig>),
    Export(String),
    LogLevel(String),
    Feedback(&'static str),
    Portal(Uuid, Box<PortalData>),
    Saved(Uuid),
    Service(&'static str),
    Done,
    Failure(String),
    Disconnected(String),
    Show,
    Toggle,
    Quit,
}

pub struct PortalData {
    pub info: VpnPortalInfo,
    pub client_cidr: Option<String>,
    pub groups: Vec<String>,
    pub added: Option<String>,
    pub background: bool,
}

struct Local {
    manager: Arc<NativeInstanceManager>,
    _server: ApiRpcServer<Box<dyn SocketListener<Accepted = Box<dyn Tunnel>>>>,
    web: Option<WebClient>,
    tcp: Option<(
        std::net::SocketAddr,
        ApiRpcServer<easytier::proto::rpc::standalone::RuntimeRpcListener>,
    )>,
}

impl Local {
    async fn configure(
        &mut self,
        dir: &Path,
        settings: &Settings,
        client: &Arc<Client>,
    ) -> Result<()> {
        let changed = settings.bind() != self.tcp.as_ref().map(|(addr, _)| *addr);
        let next = if changed && let Some(port) = settings.bind() {
            let server = ApiRpcServer::new(Some(port.to_string()), None, self.manager.clone())?
                .with_rx_timeout(None)
                .serve()
                .await?;
            Some((port, server))
        } else {
            None
        };
        self.web = if settings.config_server.trim().is_empty() {
            None
        } else {
            Some(
                run_web_client(
                    &settings.config_server,
                    MachineIdOptions {
                        explicit_machine_id: None,
                        state_dir: Some(dir.to_owned()),
                    },
                    None,
                    false,
                    self.manager.clone(),
                    Some(Arc::new(Hooks(client.clone()))),
                )
                .await?,
            )
        };
        if changed {
            self.tcp = next;
        }
        Ok(())
    }
}

struct Session {
    client: Arc<Client>,
    repo: Arc<Repository>,
    local: Option<Local>,
}

impl Session {
    async fn connect(dir: &Path, settings: &Settings) -> Result<Self> {
        if settings.mode != Mode::Normal {
            let url = settings.address()?;
            // Never pass a local profile (or its secrets) to another endpoint.
            let scope = dir.join(format!("rpc-{:x}", Sha256::digest(url.as_str())));
            std::fs::create_dir_all(&scope)?;
            let repo = Arc::new(open_repository(&scope)?);
            let tunnel =
                timeout(Duration::from_secs(4), runtime_rpc_dialer(url).connect()).await??;
            let client = Arc::new(Client::new(tunnel, Some(repo.clone()))?);
            timeout(
                Duration::from_secs(5),
                client.handle_list_network_instance_ids(Desktop),
            )
            .await?
            .map_err(|e| anyhow!(e.to_string()))?;
            return Ok(Self {
                client,
                repo,
                local: None,
            });
        }
        let repo = Arc::new(open_repository(dir)?);
        let manager = Arc::new(native_instance_manager());
        let runtime = manager.process_runtime();
        let id = Uuid::new_v4();
        let listener = runtime.bind_ring_tunnel(id)?;
        let server = ApiRpcServer::from_tunnel(listener, manager.clone())
            .with_rx_timeout(None)
            .serve()
            .await?;
        let client = Arc::new(Client::new(
            runtime.connect_ring_tunnel(id)?,
            Some(repo.clone()),
        )?);
        let mut local = Local {
            manager,
            _server: server,
            web: None,
            tcp: None,
        };
        local.configure(dir, settings, &client).await?;
        Ok(Self {
            client,
            repo,
            local: Some(local),
        })
    }

    async fn shutdown(self) -> Result<()> {
        if let Some(Local {
            manager,
            _server,
            web,
            tcp,
        }) = self.local
        {
            drop(tcp);
            drop(web);
            drop(_server);
            let _guard = manager.mutation_lock().lock_owned().await;
            manager.retain_network_instances(&[]).await?;
            manager.wait().await;
        }
        Ok(())
    }

    async fn snapshot(&mut self) -> Result<Snapshot> {
        let ids = self
            .client
            .handle_list_network_instance_ids(Desktop)
            .await
            .map_err(|e| anyhow!(e.to_string()))?;
        let running: Vec<Uuid> = ids.running_inst_ids.into_iter().map(Into::into).collect();
        let all: Vec<Uuid> = running
            .iter()
            .copied()
            .chain(ids.disabled_inst_ids.into_iter().map(Uuid::from))
            .collect();
        let mut metas = self
            .client
            .handle_get_network_metas(Desktop, all.clone())
            .await
            .map_err(|e| anyhow!(e.to_string()))?
            .metas;
        let mut info = if running.is_empty() {
            Default::default()
        } else {
            self.client
                .handle_collect_network_info(Desktop, Some(running.clone()))
                .await
                .map_err(|e| anyhow!(e.to_string()))?
                .info
                .unwrap_or_default()
                .map
        };
        let mut networks = Vec::new();
        for id in all {
            networks.push(Network {
                id,
                meta: metas
                    .remove(&id)
                    .context(tr("缺少网络信息", "Missing network metadata"))?,
                running: running.contains(&id),
                info: info.remove(&id.to_string()),
            });
        }
        networks.sort_by(|a, b| {
            a.meta
                .network_name
                .cmp(&b.meta.network_name)
                .then(a.id.cmp(&b.id))
        });
        let outcome = self.client.management_status().last_outcome;
        Ok(Snapshot {
            networks,
            warning: outcome
                .persistence_warning
                .or(outcome.reconciliation_warning),
            web_connected: self
                .local
                .as_ref()
                .and_then(|l| l.web.as_ref().map(WebClient::is_connected)),
        })
    }

    async fn execute(&mut self, cmd: Command) -> Result<Option<Event>> {
        let exporting = matches!(cmd, Command::Export(_));
        let background = matches!(cmd, Command::RefreshPortal(_));
        let result = match cmd {
            Command::Select(id) => {
                self.repo
                    .save_preferences(self.repo.snapshot()?.profile, Some(id.to_string()))?;
                None
            }
            Command::Edit(id) | Command::Export(id) => {
                let config = self
                    .client
                    .handle_get_network_config(Desktop, id)
                    .await
                    .map_err(|e| anyhow!(e.to_string()))?;
                if exporting {
                    Some(Event::Export(super::config::to_toml(&config)?))
                } else {
                    Some(Event::Editor(Box::new(config)))
                }
            }
            Command::Save(config, start) => {
                let id: Uuid = config.instance_id().parse()?;
                self.client
                    .handle_validate_config(Desktop, (*config).clone())
                    .await
                    .map_err(|e| anyhow!(e.to_string()))?;
                if start {
                    self.client
                        .run_network(&Desktop, *config, PersistedConfigSource::User)
                        .await
                        .map_err(anyhow::Error::msg)?;
                } else {
                    self.client.save_configuration(&Desktop, *config).await?;
                }
                self.repo
                    .save_preferences(self.repo.snapshot()?.profile, Some(id.to_string()))?;
                Some(Event::Saved(id))
            }
            Command::Start(id) => {
                self.client
                    .enable_network(&Desktop, id)
                    .await
                    .map_err(anyhow::Error::msg)?;
                Some(Event::Feedback(tr("网络已启动", "Network started")))
            }
            Command::Stop(id, remove) => {
                self.client
                    .stop_network(&Desktop, id, remove)
                    .await
                    .map_err(anyhow::Error::msg)?;
                Some(Event::Feedback(if remove {
                    tr("网络已删除", "Network deleted")
                } else {
                    tr("网络已停止", "Network stopped")
                }))
            }
            Command::Portal(id, _) | Command::RefreshPortal(id) => {
                let mut added = None;
                if let Command::Portal(_, Some(patch)) = cmd {
                    if patch.action() == easytier::proto::api::config::ConfigPatchAction::Add {
                        added = patch.client.as_ref().map(|c| c.name.clone());
                    }
                    self.client
                        .patch_vpn_portal_clients(Desktop, id, vec![patch])
                        .await?;
                }
                let client = self
                    .client
                    .rpc_manager
                    .rpc_client()
                    .scoped_client::<VpnPortalRpcClientFactory<BaseController>>(
                        1,
                        1,
                        String::new(),
                    );
                let response = client
                    .get_vpn_portal_info(
                        BaseController::default(),
                        GetVpnPortalInfoRequest {
                            instance: Some(InstanceIdentifier {
                                selector: Some(instance_identifier::Selector::Id(id.into())),
                            }),
                        },
                    )
                    .await?;
                let config = self
                    .client
                    .handle_get_network_config(Desktop, id)
                    .await
                    .ok();
                // Status reports bare client IPs. The saved configuration retains the subnet prefix.
                let client_cidr = config
                    .as_ref()
                    .and_then(|c| c.vpn_portal_config.as_ref())
                    .and_then(|p| p.clients.first())
                    .map(|c| c.virtual_ip.clone());
                let groups = config
                    .and_then(|c| c.acl)
                    .and_then(|a| a.acl_v1)
                    .and_then(|a| a.group)
                    .map(|g| g.declares.into_iter().map(|d| d.group_name).collect())
                    .unwrap_or_default();
                Some(Event::Portal(
                    id,
                    Box::new(PortalData {
                        info: response.vpn_portal_info.unwrap_or_default(),
                        client_cidr,
                        groups,
                        added,
                        background,
                    }),
                ))
            }
            Command::LogLevel(level) => {
                self.client.set_logging_level(level.clone()).await?;
                Some(Event::LogLevel(level))
            }
            _ => unreachable!("connection commands handled by worker"),
        };
        Ok(result)
    }
}

fn manage_service(dir: &Path, command: Command) -> Result<Event> {
    match command {
        Command::Install(settings) => {
            ensure!(
                settings.mode == Mode::Service,
                "{}",
                tr("请选择系统服务", "Select service mode")
            );
            let address = settings.service_bind()?;
            let (config, logs) = settings.paths(dir);
            ensure!(
                config.is_absolute() && logs.is_absolute(),
                "{}",
                tr(
                    "服务目录必须是绝对路径",
                    "Use absolute paths for service directories"
                )
            );
            std::fs::create_dir_all(&config)?;
            std::fs::create_dir_all(&logs)?;
            service::install(service::ServiceOptions {
                config_dir: config.to_string_lossy().into_owned(),
                file_log_dir: logs.to_string_lossy().into_owned(),
                rpc_portal: address.to_string(),
                file_log_level: if settings.service_level.is_empty() {
                    "info".into()
                } else {
                    settings.service_level
                },
                config_server: (!settings.config_server.is_empty())
                    .then_some(settings.config_server),
            })?;
            service::set_status(true)?;
        }
        Command::Service(action) => match action {
            ServiceAction::Start => service::set_status(true)?,
            ServiceAction::Stop => service::set_status(false)?,
            ServiceAction::Uninstall => service::uninstall()?,
            ServiceAction::Status => (),
        },
        _ => unreachable!(),
    }
    use easytier::service_manager::ServiceStatus;
    Ok(Event::Service(match service::status()? {
        ServiceStatus::NotInstalled => tr("未安装", "Not installed"),
        ServiceStatus::Stopped(_) => tr("已停止", "Stopped"),
        ServiceStatus::Running => tr("运行中", "Running"),
    }))
}

// All commands and refreshes are serialized on Tokio. No GPUI context crosses threads.
pub async fn worker(
    dir: PathBuf,
    mut commands: UnboundedReceiver<Command>,
    events: UnboundedSender<Event>,
) {
    let send = |event| {
        let _ = events.send(event);
    };
    let mut session: Option<Session> = None;
    let mut refresh = tokio::time::interval(Duration::from_secs(2));
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let cmd = tokio::select! {
            message = commands.recv() => message.unwrap_or(Command::Quit),
            _ = refresh.tick(), if session.is_some() => Command::Refresh,
            _ = events.closed() => Command::Quit,
        };
        if matches!(cmd, Command::Quit) {
            break;
        }
        if matches!(cmd, Command::RefreshPortal(_)) {
            if let Some(session) = &mut session {
                match timeout(Duration::from_secs(5), session.execute(cmd)).await {
                    Ok(Ok(Some(data))) => send(data),
                    Ok(Err(e)) => send(Event::Failure(e.to_string())),
                    Err(_) => send(Event::Failure(
                        tr("VPN 门户刷新超时", "VPN portal refresh timed out").into(),
                    )),
                    _ => (),
                }
            }
            continue;
        }
        let manual = !matches!(cmd, Command::Refresh);
        let result: Result<()> = async {
            let cmd = if let Command::Install(settings) = cmd {
                let path = dir.clone();
                let opts = settings.clone();
                send(
                    tokio::task::spawn_blocking(move || {
                        manage_service(&path, Command::Install(opts))
                    })
                    .await??,
                );
                send(Event::Feedback(tr(
                    "服务已安装并启动",
                    "Service installed and started",
                )));
                Command::Connect(settings)
            } else {
                cmd
            };
            match cmd {
                Command::Connect(settings) => {
                    // Reconfigure in place so local listener changes preserve live networks.
                    let mut restore = false;
                    if settings.mode == Mode::Normal
                        && let Some(current) = &mut session
                        && let Some(local) = &mut current.local
                    {
                        local.configure(&dir, &settings, &current.client).await?;
                    } else {
                        let mut next = Session::connect(&dir, &settings).await;
                        if settings.mode == Mode::Service {
                            // A started service may still be opening its RPC listener.
                            for _ in 0..4 {
                                if next.is_ok() {
                                    break;
                                }
                                tokio::time::sleep(Duration::from_millis(600)).await;
                                next = Session::connect(&dir, &settings).await;
                            }
                        }
                        let next = next?;
                        restore = next.local.is_some();
                        if let Some(old) = session.replace(next) {
                            old.shutdown().await?;
                        }
                    }
                    let current = session
                        .as_mut()
                        .context(tr("缺少管理连接", "Missing management connection"))?;
                    let snapshot = current.repo.snapshot()?;
                    let selected = snapshot.selected_network.and_then(|id| id.parse().ok());
                    send(Event::Connected(settings.clone(), selected));
                    if restore && !snapshot.desired_enabled.is_empty() {
                        current
                            .client
                            .load_configs(Desktop, vec![], snapshot.desired_enabled)
                            .await?;
                    }
                    FileStore(dir.join("connection.json"))
                        .write(&serde_json::to_string(&settings)?)?;
                }
                Command::Service(_) => {
                    let path = dir.clone();
                    send(tokio::task::spawn_blocking(move || manage_service(&path, cmd)).await??);
                }
                Command::Refresh => (),
                other => {
                    let current = session.as_mut().ok_or_else(|| {
                        anyhow!("{}", tr("请先连接 EasyTier", "Connect to EasyTier first"))
                    })?;
                    if let Some(event) = current.execute(other).await? {
                        send(event);
                    }
                }
            }
            Ok(())
        }
        .await;
        if let Err(e) = result {
            send(Event::Failure(format!("{e:#}")));
        }
        if let Some(current) = &mut session {
            match timeout(Duration::from_secs(8), current.snapshot()).await {
                Ok(Ok(state)) => send(Event::Snapshot(state)),
                Ok(Err(e)) => send(Event::Disconnected(format!("{e:#}"))),
                Err(_) => send(Event::Disconnected(
                    tr("RPC 请求超时", "RPC request timed out").into(),
                )),
            }
        }
        if manual {
            send(Event::Done);
        }
    }
    if let Some(current) = session
        && let Err(error) = current.shutdown().await
    {
        eprintln!("Failed to stop local networks: {error:#}");
    }
    send(Event::Quit);
}

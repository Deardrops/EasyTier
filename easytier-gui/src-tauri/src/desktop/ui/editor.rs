mod acl;
mod addresses;
mod advanced;
mod forward;

use super::*;
use acl::Access;
use addresses::{Address, List};
use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use easytier::{
    common::config::NetworkConfig,
    proto::{api::manage::VpnPortalConfig, common::SecureModeConfig},
};
use easytier_core::management::application_snapshot::SnapshotBackend;
use forward::Forward;
use rand::{RngCore, rngs::OsRng};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Basic,
    Addresses,
    Advanced,
    Forward,
    Acl,
    Toml,
}

pub(super) struct Editor {
    config: NetworkConfig,
    new: bool,
    section: Section,
    credential: bool,
    secure: bool,
    vpn: bool,
    name: Text,
    secret: Text,
    token: Text,
    hostname: Text,
    address: Text,
    proxies: Text,
    device: Text,
    mtu: Text,
    limit: Text,
    exits: Text,
    routes: Text,
    allow: Text,
    socks: Text,
    wg: Text,
    peers: Vec<Address>,
    listeners: Vec<Address>,
    mapped: Vec<Address>,
    forwards: Vec<Forward>,
    access: Access,
    toml: Text,
    _suggestions: Vec<Subscription>,
}
fn cidr_suggestions(field: &Text, cx: &Context<Dashboard>) -> Div {
    let raw = field.read(cx).value();
    let last = raw
        .rsplit([',', '，'])
        .next()
        .unwrap_or_default()
        .trim_start();
    let mut row = flow().gap_1();
    if let Ok(ip) = last.parse::<std::net::Ipv4Addr>() {
        let prefix = raw[..raw.len() - last.len()].to_string();
        let bits = u32::from(ip).trailing_zeros();
        for length in [8u32, 12, 16, 20, 24, 28, 30, 32]
            .into_iter()
            .filter(|l| 32 - *l <= bits)
        {
            let target = field.clone();
            let next = format!("{prefix}{ip}/{length}");
            row = row.child(
                action(
                    ("cidr", length as usize),
                    format!("/{length}"),
                    cx,
                    move |_, w, cx| {
                        target.update(cx, |s, cx| {
                            s.set_value(next.clone(), w, cx);
                            s.focus(w, cx);
                        });
                    },
                )
                .small()
                .ghost(),
            );
        }
    }
    row
}
fn port(field: &Text, cx: &App) -> Result<u16> {
    Ok(value(field, cx)
        .parse::<std::num::NonZeroU16>()
        .context(tr("端口范围为 1–65535", "Port must be 1–65535"))?
        .get())
}
fn is_credential(c: &NetworkConfig) -> bool {
    c.network_secret.is_none()
        && c.secure_mode
            .as_ref()
            .and_then(|m| m.local_private_key.as_deref())
            .is_some_and(|k| !k.is_empty())
}
fn identity(
    c: &mut NetworkConfig,
    secure: bool,
    credential: bool,
    secret: &str,
    token: &str,
) -> Result<()> {
    if credential {
        ensure!(
            !token.is_empty(),
            "{}",
            tr(
                "请输入管理员签发的凭证",
                "Enter the credential issued by your administrator"
            )
        );
        c.network_secret = None;
        c.secure_mode = Some(SecureModeConfig {
            enabled: true,
            local_private_key: Some(token.to_string()),
            local_public_key: None,
        });
    } else {
        if is_credential(c) || (!secure && c.secure_mode.as_ref().is_some_and(|s| s.enabled)) {
            c.secure_mode = None;
        }
        if secure {
            c.secure_mode.get_or_insert_default().enabled = true;
        }
        if c.network_secret.is_some() || !secret.is_empty() || c.secure_mode.is_none() || secure {
            c.network_secret = Some(secret.to_string());
        }
    }
    // Persist the generated key pair so validation, export and restart use the same identity.
    if let Some(mode) = c.secure_mode.take() {
        c.secure_mode = Some(
            easytier_core::config::normalize_secure_mode_config(mode).map_err(|_| {
                anyhow::anyhow!(
                    "{}",
                    tr(
                        "临时凭证或安全模式密钥无效",
                        "Invalid credential or secure mode key"
                    )
                )
            })?,
        );
    }
    Ok(())
}
fn enable_vpn(config: &mut NetworkConfig, enabled: bool) {
    if enabled {
        let portal = config
            .vpn_portal_config
            .get_or_insert_with(|| VpnPortalConfig {
                wireguard_listen: "0.0.0.0:22022".into(),
                ..Default::default()
            });
        if portal
            .wireguard_private_key
            .as_deref()
            .is_none_or(str::is_empty)
        {
            let mut key = [0u8; 32];
            OsRng.fill_bytes(&mut key);
            key[0] &= 248;
            key[31] = (key[31] & 127) | 64;
            portal.wireguard_private_key = Some(BASE64_STANDARD.encode(key));
        }
    }
    if let Some(portal) = &mut config.vpn_portal_config {
        portal.enabled = Some(enabled);
    }
}
impl Editor {
    fn new(
        config: NetworkConfig,
        new: bool,
        window: &mut Window,
        cx: &mut Context<Dashboard>,
    ) -> Self {
        let addr = if config.virtual_ipv4().is_empty() {
            String::new()
        } else {
            format!(
                "{}/{}",
                config.virtual_ipv4(),
                config.network_length.unwrap_or(24)
            )
        };
        let credential = is_credential(&config);
        let token = if credential {
            config
                .secure_mode
                .as_ref()
                .and_then(|s| s.local_private_key.as_deref())
                .unwrap_or_default()
        } else {
            ""
        };
        let masked = |v: &str, hint: &'static str, w: &mut Window, cx: &mut App| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder(hint)
                    .default_value(v.to_string())
            })
        };
        let vpn = config.vpn_portal_config.as_ref();
        let proxies = input(&config.proxy_cidrs.join(", "), "192.168.1.0/24", window, cx);
        let routes = input(&config.routes.join(", "), "192.168.0.0/16", window, cx);
        let suggestions = [&proxies, &routes]
            .into_iter()
            .map(|f| {
                cx.subscribe(f, |_, _, event: &gpui_component::input::InputEvent, cx| {
                    if matches!(event, gpui_component::input::InputEvent::Change) {
                        cx.notify();
                    }
                })
            })
            .collect();
        Self {
            new,
            section: Section::Basic,
            credential,
            secure: !credential && config.secure_mode.as_ref().is_some_and(|s| s.enabled),
            vpn: vpn.is_some_and(|v| v.enabled != Some(false)),
            wg: input(
                vpn.map(|v| v.wireguard_listen.as_str())
                    .unwrap_or("0.0.0.0:22022"),
                "0.0.0.0:22022",
                window,
                cx,
            ),
            name: input(
                config.network_name(),
                tr("网络名称", "Network name"),
                window,
                cx,
            ),
            secret: masked(
                config.network_secret(),
                tr("网络成员共用的密钥", "Shared network secret"),
                window,
                cx,
            ),
            token: masked(
                token,
                tr(
                    "粘贴管理员签发的凭证",
                    "Paste an administrator-issued credential",
                ),
                window,
                cx,
            ),
            hostname: input(
                config.hostname(),
                tr("使用系统主机名", "Use system hostname"),
                window,
                cx,
            ),
            address: input(&addr, "10.126.126.1/24", window, cx),
            peers: Address::list(&config::peer_urls(&config), List::Peer, window, cx),
            listeners: Address::list(&config.listener_urls, List::Listen, window, cx),
            mapped: Address::list(&config.mapped_listeners, List::Mapped, window, cx),
            proxies,
            _suggestions: suggestions,
            device: input(config.dev_name(), tr("自动", "Automatic"), window, cx),
            mtu: input(
                &config.mtu.map(|n| n.to_string()).unwrap_or_default(),
                "1380",
                window,
                cx,
            ),
            limit: input(
                &config
                    .instance_recv_bps_limit
                    .map(|n| n.to_string())
                    .unwrap_or_default(),
                tr("0 或留空不限速", "0 or empty for unlimited"),
                window,
                cx,
            ),
            exits: input(&config.exit_nodes.join(", "), "10.126.126.1", window, cx),
            routes,
            allow: input(
                &config.relay_network_whitelist.join(", "),
                "net1, net2*",
                window,
                cx,
            ),
            socks: input(
                &config.socks5_port.unwrap_or(1080).to_string(),
                "1080",
                window,
                cx,
            ),
            forwards: config
                .port_forwards
                .iter()
                .map(|f| Forward::new(f, window, cx))
                .collect(),
            access: Access::new(config.acl.as_ref(), window, cx),
            toml: cx.new(|cx| {
                InputState::new(window, cx)
                    .multi_line(true)
                    .rows(16)
                    .placeholder(tr("粘贴 TOML 配置", "Paste TOML here"))
            }),
            config,
        }
    }
    fn set_vpn(&mut self, on: bool) {
        self.vpn = on;
        enable_vpn(&mut self.config, on);
    }
    fn collect(&self, cx: &App) -> Result<NetworkConfig> {
        if self.section == Section::Toml {
            let config = config::from_toml(&self.toml.read(cx).value(), self.config.instance_id())?;
            acl::validate(&config)?;
            return Ok(config);
        }
        let mut c = self.config.clone();
        let name = value(&self.name, cx);
        ensure!(
            !name.is_empty(),
            "{}",
            tr("请输入网络名称", "Enter a network name")
        );
        c.network_name = Some(name);
        identity(
            &mut c,
            self.secure,
            self.credential,
            &self.secret.read(cx).value(),
            &value(&self.token, cx),
        )?;
        let text = |f: &Text| Some(value(f, cx)).filter(|s| !s.is_empty());
        c.hostname = text(&self.hostname);
        if !c.dhcp() {
            c.dhcp_ipv4_cidr = None;
            c.virtual_ipv4 = None;
            if let Some(ip) = text(&self.address) {
                let (ip, len) = ip.split_once('/').unwrap_or((&ip, "24"));
                let len = len.parse::<u8>()?;
                ensure!(
                    len <= 32,
                    "{}",
                    tr("IPv4 前缀长度应在 0–32 之间", "Invalid IPv4 prefix length")
                );
                c.virtual_ipv4 = Some(ip.parse::<std::net::Ipv4Addr>()?.to_string());
                c.network_length = Some(len.into());
            }
        }
        config::set_peers(&mut c, Address::read(&self.peers, List::Peer, cx)?);
        c.listener_urls = Address::read(&self.listeners, List::Listen, cx)?;
        c.mapped_listeners = Address::read(&self.mapped, List::Mapped, cx)?;
        c.proxy_cidrs = config::split_list(&value(&self.proxies, cx));
        c.dev_name = text(&self.device);
        let mtu = text(&self.mtu)
            .map(|s| s.parse::<i32>())
            .transpose()
            .context("MTU")?;
        ensure!(
            mtu == c.mtu || mtu.is_none_or(|n| (400..=1380).contains(&n)),
            "MTU 400–1380"
        );
        c.mtu = mtu;
        c.instance_recv_bps_limit = text(&self.limit)
            .map(|s| s.parse::<u64>())
            .transpose()
            .context(tr("接收限速", "Receive limit"))?
            .filter(|v| *v != 0);
        c.exit_nodes = config::split_list(&value(&self.exits, cx));
        c.routes = config::split_list(&value(&self.routes, cx));
        c.relay_network_whitelist = config::split_list(&value(&self.allow, cx))
            .into_iter()
            .flat_map(|s| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
            .collect();
        if c.enable_socks5() {
            c.socks5_port = Some(port(&self.socks, cx)?.into());
        }
        if self.vpn {
            enable_vpn(&mut c, true);
            let listen = value(&self.wg, cx)
                .parse::<std::net::SocketAddr>()
                .context(tr("WireGuard 监听地址无效", "Invalid WireGuard listener"))?;
            ensure!(
                listen.port() > 0,
                "{}",
                tr("请指定 WireGuard 端口", "Specify a WireGuard port")
            );
            c.vpn_portal_config.as_mut().unwrap().wireguard_listen = listen.to_string();
        }
        c.port_forwards = self
            .forwards
            .iter()
            .enumerate()
            .map(|(i, f)| {
                f.collect(cx)
                    .with_context(|| format!("{} #{}", tr("端口转发", "Port forward"), i + 1))
            })
            .collect::<Result<_>>()?;
        self.access.apply(&mut c, cx)?;
        acl::validate(&c)?;
        Ok(c)
    }
    fn basic(&self, cx: &Context<Dashboard>) -> Div {
        panel(cx)
            .child(
                flow()
                    .child(field(
                        tr("网络名称", "Network name"),
                        Input::new(&self.name),
                    ))
                    .child(field(tr("主机名", "Hostname"), Input::new(&self.hostname))),
            )
            .child(
                flow()
                    .child(toggle(
                        "credential",
                        tr("使用临时凭证", "Use credential"),
                        self.credential,
                        cx,
                        |t, v| t.ed().credential = v,
                    ))
                    .when(!self.credential, |el| {
                        el.child(toggle(
                            "secure",
                            tr("安全模式", "Secure mode"),
                            self.secure,
                            cx,
                            |t, v| t.ed().secure = v,
                        ))
                    }),
            )
            .child(if self.credential {
                field(
                    tr("临时凭证", "Temporary credential"),
                    Input::new(&self.token).mask_toggle(),
                )
            } else {
                field(
                    tr("网络密钥", "Network secret"),
                    Input::new(&self.secret).mask_toggle(),
                )
            })
            .when(self.credential || self.secure, |el| {
                el.child(caption(tr(
                    "使用 Noise 握手进行身份认证。临时凭证到期后自动失效。",
                    "Noise authenticates peers. Temporary credentials expire automatically.",
                )))
            })
            .child(
                flow()
                    .child(toggle(
                        "dhcp",
                        tr("DHCP 自动分配", "DHCP"),
                        self.config.dhcp(),
                        cx,
                        |t, v| t.ed().config.dhcp = Some(v),
                    ))
                    .child(toggle(
                        "no-tun",
                        tr("不创建 TUN 设备", "No TUN"),
                        self.config.no_tun(),
                        cx,
                        |t, v| t.ed().config.no_tun = Some(v),
                    )),
            )
            .when(self.config.no_tun(), |el| {
                el.child(caption(tr(
                    "无 TUN 模式下可通过 SOCKS5 访问其他节点。",
                    "Use SOCKS5 to reach peers without a TUN adapter.",
                )))
            })
            .child(
                flow()
                    .child(field(
                        tr("虚拟 IPv4 地址", "Virtual IPv4"),
                        Input::new(&self.address).disabled(self.config.dhcp()),
                    ))
                    .child(field(
                        tr("子网代理，逗号分隔", "Subnet proxies, comma separated"),
                        Input::new(&self.proxies),
                    )),
            )
            .child(cidr_suggestions(&self.proxies, cx))
            .child(Address::render(&self.peers, List::Peer, cx))
    }
}

impl Dashboard {
    fn ed(&mut self) -> &mut Editor {
        self.editor.as_mut().expect("editing network")
    }
    pub(super) fn edit(
        &mut self,
        config: NetworkConfig,
        new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor = Some(Editor::new(config, new, window, cx));
        self.page = Page::Editor;
        self.error = None;
        self.confirm_delete = None;
    }
    fn section(
        &mut self,
        next: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let e = self.ed();
        if e.section == next {
            return Ok(());
        }
        if e.section == Section::Toml {
            *e = Editor::new(e.collect(cx)?, e.new, window, cx);
        } else if next == Section::Toml {
            let raw = config::to_toml(&e.collect(cx)?)?;
            e.toml.update(cx, |s, cx| s.set_value(raw, window, cx));
        }
        e.section = next;
        Ok(())
    }
    fn import_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr("选择 TOML 配置", "Choose a TOML file").into()),
        });
        self.busy = true;
        cx.spawn_in(window, async move |this, cx| {
            let result: Result<Option<String>> = async {
                let Some(mut paths) = paths.await?? else {
                    return Ok(None);
                };
                let Some(path) = paths.pop() else {
                    return Ok(None);
                };
                let text = cx
                    .background_executor()
                    .spawn(async move { std::fs::read_to_string(path) })
                    .await?;
                Ok(Some(text))
            }
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(Some(text)) => {
                        if let Some(editor) = &this.editor {
                            editor
                                .toml
                                .update(cx, |field, cx| field.set_value(text, window, cx));
                            this.error = None;
                            success(
                                window,
                                cx,
                                tr(
                                    "文件已载入，返回表单或保存时校验",
                                    "File loaded. Return to the form or save to validate.",
                                ),
                            );
                        }
                    }
                    Ok(None) => (),
                    Err(error) => {
                        this.error =
                            Some(format!("{} · {error:#}", tr("导入失败", "Import failed")))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn export_text(
        &mut self,
        text: String,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = dirs::document_dir().unwrap_or_else(|| self.dir.clone());
        let path = cx.prompt_for_new_path(&dir, Some(name));
        self.busy = true;
        cx.spawn_in(window, async move |this, cx| {
            let result: Result<bool> = async {
                let Some(path) = path.await?? else {
                    return Ok(false);
                };
                cx.background_executor()
                    .spawn(async move { config::FileStore(path).write(&text) })
                    .await?;
                Ok(true)
            }
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(true) => {
                        success(window, cx, tr("已导出", "Exported"));
                    }
                    Err(e) => this.error = Some(e.to_string()),
                    _ => (),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn save(&mut self, start: bool, cx: &mut Context<Self>) {
        match self.ed().collect(cx) {
            Ok(cfg)
                if cfg
                    .vpn_portal_config
                    .as_ref()
                    .is_some_and(|p| p.enabled != Some(false))
                    && cfg.network_secret().is_empty() =>
            {
                self.error = Some(
                    tr(
                        "WireGuard 门户需要管理员节点。请切换到网络密钥并填写非空密钥。",
                        "WireGuard requires an admin node. Use a non-empty network secret.",
                    )
                    .into(),
                );
            }
            Ok(cfg) => self.send(Command::Save(Box::new(cfg), start)),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }
    pub(super) fn render_editor(&self, cx: &Context<Self>) -> Div {
        let e = self.editor.as_ref().unwrap();
        let running = self.state.as_ref().is_some_and(|s| {
            s.networks
                .iter()
                .any(|n| n.running && n.id.to_string() == e.config.instance_id())
        });
        let sections = [
            (Section::Basic, tr("基本", "Basic")),
            (Section::Addresses, tr("监听与映射", "Listeners")),
            (Section::Advanced, tr("高级", "Advanced")),
            (Section::Forward, tr("端口转发", "Forwarding")),
            (Section::Acl, "ACL"),
            (Section::Toml, "TOML"),
        ];
        let tabs = flow()
            .gap_1()
            .children(sections.into_iter().map(|(section, label)| {
                action(label, label, cx, move |this, w, cx| {
                    this.error = this.section(section, w, cx).err().map(|e| format!("{e:#}"));
                })
                .small()
                .disabled(self.busy)
                .when(e.section == section, |b| b.primary())
                .when(e.section != section, |b| b.ghost())
            }));
        let body = match e.section {
            Section::Basic => e.basic(cx),
            Section::Advanced => e.advanced(cx),
            Section::Forward => e.forwards(cx),
            Section::Acl => e.access.render(cx),
            Section::Addresses => panel(cx)
                .child(caption(tr(
                    "清空监听列表将关闭监听。映射监听地址用于公布外部端口。",
                    "Remove all listeners to stop listening. Mapped listeners advertise external ports.",
                )))
                .child(Address::render(&e.listeners, List::Listen, cx))
                .child(Address::render(&e.mapped, List::Mapped, cx)),
            Section::Toml => panel(cx)
                .child(caption(tr(
                    "配置包含密钥。切换页面或保存时保留当前实例 ID。",
                    "Contains secrets. Switching tabs or saving keeps the current instance ID.",
                )))
                .child(Input::new(&e.toml).h(px(290.)))
                .child(
                    flow()
                        .child(action("import", tr("从文件导入", "Import"), cx, Self::import_file).disabled(self.busy))
                        .child(
                            action("export", tr("导出文件", "Export"), cx, |this, w, cx| {
                                let text = this.ed().toml.read(cx).value().to_string();
                                this.export_text(text, "easytier.toml", w, cx);
                            })
                            .disabled(self.busy),
                        )
                        .child(action("copy", tr("复制配置", "Copy"), cx, |this, w, cx| {
                            copy(this.ed().toml.read(cx).value().to_string(), w, cx)
                        })),
                ),
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(heading(if e.new {
                tr("新建网络", "New network")
            } else {
                tr("编辑网络", "Edit network")
            }))
            .child(tabs)
            .child(
                div()
                    .id(("section", e.section as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                flow()
                    .justify_end()
                    .child(
                        action("cancel", tr("取消", "Cancel"), cx, |this, _, _| {
                            this.editor = None;
                            this.page = Page::Overview;
                            this.error = None;
                        })
                        .ghost()
                        .disabled(self.busy),
                    )
                    .when(!running, |el| {
                        el.child(
                            action("save", tr("仅保存", "Save"), cx, |this, _, cx| {
                                this.save(false, cx)
                            })
                            .disabled(self.busy),
                        )
                    })
                    .child(
                        action(
                            "start",
                            if running {
                                tr("保存并重启", "Save and restart")
                            } else {
                                tr("保存并启动", "Save and start")
                            },
                            cx,
                            |this, _, cx| this.save(true, cx),
                        )
                        .primary()
                        .disabled(self.busy),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{BASE64_STANDARD, config, enable_vpn, identity, is_credential};
    use base64::Engine;

    #[test]
    fn credential_and_secret_modes_do_not_share_keys() -> anyhow::Result<()> {
        let mut cfg = config::new_network();
        assert!(identity(&mut cfg, false, true, "", "").is_err());
        let bad = "invalid-test-token";
        let error = identity(&mut cfg, false, true, "", bad).unwrap_err();
        assert!(!format!("{error:#}").contains(bad));
        let token = BASE64_STANDARD.encode([42u8; 32]);
        identity(&mut cfg, false, true, "ignored", &token)?;
        assert!(is_credential(&cfg));
        let mut saved = config::from_toml(&config::to_toml(&cfg)?, cfg.instance_id())?;
        assert!(is_credential(&saved));
        assert!(
            saved
                .secure_mode
                .as_ref()
                .unwrap()
                .local_private_key
                .as_ref()
                == Some(&token)
        );
        identity(&mut saved, true, false, "new secret", "")?;
        assert!(!is_credential(&saved));
        let key = saved
            .secure_mode
            .as_ref()
            .unwrap()
            .local_private_key
            .clone()
            .unwrap();
        assert!(key != token);
        identity(&mut saved, true, false, "new secret", "")?;
        assert!(
            saved
                .secure_mode
                .as_ref()
                .unwrap()
                .local_private_key
                .as_ref()
                == Some(&key)
        );
        identity(&mut saved, false, false, "new secret", "")?;
        assert!(saved.secure_mode.is_none());
        Ok(())
    }

    #[test]
    fn portal_and_advanced_options_round_trip() -> anyhow::Result<()> {
        let mut cfg = config::new_network();
        cfg.network_secret = Some("test".into());
        cfg.enable_manual_routes = Some(true);
        cfg.routes = vec!["10.40.0.0/16".into()];
        cfg.latency_first = Some(true);
        cfg.disable_encryption = Some(true);
        cfg.mtu = Some(1320);
        cfg.instance_recv_bps_limit = Some(250000);
        cfg.enable_socks5 = Some(true);
        cfg.socks5_port = Some(1081);
        enable_vpn(&mut cfg, true);
        let key = cfg
            .vpn_portal_config
            .as_ref()
            .unwrap()
            .wireguard_private_key
            .clone()
            .unwrap();
        assert_eq!(BASE64_STANDARD.decode(&key)?.len(), 32);
        enable_vpn(&mut cfg, false);
        enable_vpn(&mut cfg, true);
        let restored = config::from_toml(&config::to_toml(&cfg)?, cfg.instance_id())?;
        assert!(
            restored
                .vpn_portal_config
                .unwrap()
                .wireguard_private_key
                .as_ref()
                == Some(&key)
        );
        assert_eq!(restored.routes, cfg.routes);
        assert_eq!(restored.latency_first, cfg.latency_first);
        assert_eq!(restored.disable_encryption, cfg.disable_encryption);
        assert_eq!(restored.mtu, cfg.mtu);
        assert_eq!(
            restored.instance_recv_bps_limit,
            cfg.instance_recv_bps_limit
        );
        assert_eq!(restored.socks5_port, cfg.socks5_port);
        Ok(())
    }
}

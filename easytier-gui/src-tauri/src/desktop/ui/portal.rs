use super::super::backend::PortalData;
use super::*;
use anyhow::{Result, ensure};
use easytier::proto::api::{
    config::{ConfigPatchAction, VpnPortalClientPatch},
    instance::VpnPortalClientState,
    manage::{MyNodeInfo, VpnPortalClientConfig},
};
use gpui_component::{checkbox::Checkbox, input::InputEvent};
use std::{
    cell::RefCell,
    collections::HashSet,
    net::{Ipv4Addr, Ipv6Addr},
    time::{Duration, Instant},
};

pub(super) struct Portal {
    data: PortalData,
    last_refresh: Instant,
    name: Text,
    address: Text,
    prefix: Text,
    groups: Vec<String>,
    endpoint: Text,
    adding: bool,
    removing: Option<String>,
    selected: Option<String>,
    preview: bool,
    qr: RefCell<Option<(String, Arc<Image>)>>,
    _changes: Vec<Subscription>,
}
fn listener(value: &str) -> Option<url::Url> {
    if value.contains("://") {
        value.parse().ok()
    } else {
        format!("wg://{value}").parse().ok()
    }
}
fn endpoint(listen: &str, override_host: &str, node: Option<&MyNodeInfo>) -> Option<String> {
    let url = listener(listen)?;
    let mut port = url.port();
    let mut host = url.host_str()?.to_owned();
    if !override_host.is_empty() {
        if override_host.contains(['/', '#', '?', '@'])
            || override_host.contains(char::is_whitespace)
        {
            return None;
        }
        if let Ok(ip) = override_host.parse::<Ipv6Addr>() {
            host = format!("[{ip}]");
        } else {
            let manual = listener(override_host)?;
            host = manual.host_str()?.to_owned();
            port = manual.port().or(port);
        }
    } else if matches!(host.as_str(), "0.0.0.0" | "[::]") {
        let ips = node?.ips.as_ref()?;
        host = ips
            .public_ipv4
            .as_ref()
            .filter(|ip| ip.addr != 0)
            .map(ToString::to_string)
            .or_else(|| {
                ips.public_ipv6
                    .as_ref()
                    .filter(|ip| ip.to_string() != "::")
                    .map(|ip| format!("[{ip}]"))
            })?;
    }
    if matches!(host.as_str(), "0.0.0.0" | "[::]" | "") {
        return None;
    }
    Some(format!("{host}:{}", port.filter(|p| *p > 0)?))
}
fn client_config(raw: &str, endpoint: &str) -> String {
    raw.lines()
        .map(|l| {
            if l.split_once('=')
                .is_some_and(|(key, _)| key.trim() == "Endpoint")
            {
                format!("Endpoint = {endpoint}\n")
            } else {
                format!("{l}\n")
            }
        })
        .collect()
}
fn range(ip: Ipv4Addr, len: u8) -> Option<(u32, u32)> {
    if len > 30 {
        return None;
    }
    let mask = u32::MAX.checked_shl(32 - len as u32).unwrap_or(0);
    let base = u32::from(ip) & mask;
    Some((base, base | !mask))
}
fn used(net: &Network, data: &PortalData) -> HashSet<Ipv4Addr> {
    let mut ips: HashSet<_> = data
        .info
        .clients
        .iter()
        .filter_map(|c| c.virtual_ip.split('/').next()?.parse().ok())
        .collect();
    if let Some(info) = &net.info {
        let local = info
            .my_node_info
            .iter()
            .filter_map(|n| n.virtual_ipv4.as_ref());
        let routes = info.routes.iter().filter_map(|r| r.ipv4_addr.as_ref());
        ips.extend(
            local
                .chain(routes)
                .filter_map(|ip| ip.address.as_ref())
                .map(|ip| Ipv4Addr::from(ip.addr)),
        );
    }
    ips
}
fn suggest(net: &Network, data: &PortalData) -> Option<(Ipv4Addr, u8)> {
    let base = data
        .client_cidr
        .clone()
        .filter(|s| s.contains('/'))
        .or_else(|| {
            Some(
                net.info
                    .as_ref()?
                    .my_node_info
                    .as_ref()?
                    .virtual_ipv4
                    .as_ref()?
                    .to_string(),
            )
        })?;
    let (ip, len) = base.split_once('/')?;
    let len = len.parse().ok()?;
    let (first, last) = range(ip.parse().ok()?, len)?;
    let used = used(net, data);
    (first + 1..last)
        .map(Ipv4Addr::from)
        .find(|ip| !used.contains(ip))
        .map(|ip| (ip, len))
}
fn valid_name(name: &str) -> bool {
    (1..=63).contains(&name.len())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
// Generate locally. The WireGuard configuration contains the device's private key.
fn qr_png(text: &str) -> Option<Arc<Image>> {
    let code = qrcode::QrCode::new(text).ok()?;
    let width = code.width() as u32;
    let scale = (310 / (width + 8)).max(1);
    let size = (width + 8) * scale;
    let pixels = ::image::GrayImage::from_fn(size, size, |x, y| {
        let (x, y) = (x / scale, y / scale);
        let black = (4..width + 4).contains(&x)
            && (4..width + 4).contains(&y)
            && code[((x - 4) as usize, (y - 4) as usize)] == qrcode::Color::Dark;
        ::image::Luma([if black { 0 } else { 255 }])
    });
    let mut png = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut png, ::image::ImageFormat::Png).ok()?;
    Some(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        png.into_inner(),
    )))
}
impl Portal {
    pub(super) fn new(data: PortalData, w: &mut Window, cx: &mut Context<Dashboard>) -> Self {
        let name = input("", tr("设备名", "Device name"), w, cx);
        let address = input("", "10.126.126.10", w, cx);
        let prefix = input("24", "24", w, cx);
        let endpoint = input("", "vpn.example.com:22022", w, cx);
        let changes = [&name, &address, &prefix, &endpoint]
            .into_iter()
            .map(|f| {
                cx.subscribe(f, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
            })
            .collect();
        Self {
            data,
            name,
            address,
            prefix,
            groups: vec![],
            endpoint,
            adding: false,
            removing: None,
            selected: None,
            preview: false,
            qr: Default::default(),
            last_refresh: Instant::now(),
            _changes: changes,
        }
    }
    pub(super) fn refresh_due(&mut self) -> bool {
        if self.last_refresh.elapsed() < Duration::from_secs(3) {
            return false;
        }
        self.last_refresh = Instant::now();
        true
    }
    pub(super) fn update(&mut self, data: PortalData, w: &mut Window, cx: &mut App) {
        if data.added.is_some() {
            self.adding = false;
            self.selected = data.added.clone();
            success(w, cx, tr("设备已添加", "Device added"));
        }
        let exists = |name: &String| data.info.clients.iter().any(|c| c.name == *name);
        if self.selected.as_ref().is_some_and(|name| !exists(name)) {
            self.selected = None;
            self.qr.take();
        }
        if self.removing.as_ref().is_some_and(|name| !exists(name)) {
            self.removing = None;
            success(w, cx, tr("设备已移除", "Device removed"));
        }
        self.data = data;
        self.last_refresh = Instant::now();
    }
    fn device(&self, net: &Network, cx: &App) -> Result<VpnPortalClientConfig> {
        let name = value(&self.name, cx);
        ensure!(
            valid_name(&name) && !self.data.info.clients.iter().any(|c| c.name == name),
            "{}",
            tr(
                "名称须唯一，使用 1–63 个字母、数字或中间连字符。",
                "Use a unique name of 1–63 letters, digits or internal hyphens."
            )
        );
        let ip = value(&self.address, cx).parse::<Ipv4Addr>().map_err(|_| {
            anyhow::anyhow!(
                "{}",
                tr("请填写有效的 IPv4 地址", "Enter a valid IPv4 address")
            )
        })?;
        let prefix = value(&self.prefix, cx).parse::<u8>().map_err(|_| {
            anyhow::anyhow!("{}", tr("前缀范围为 0–30", "Use a prefix from 0 to 30"))
        })?;
        ensure!(
            range(ip, prefix).is_some_and(|(a, b)| a < u32::from(ip) && u32::from(ip) < b)
                && !used(net, &self.data).contains(&ip),
            "{}",
            tr(
                "IP 已占用或不是可用主机地址，前缀范围 0–30。",
                "IP taken or invalid host address. Use a prefix from 0 to 30."
            )
        );
        ensure!(
            self.data.info.clients.len() < 64,
            "{}",
            tr("最多 64 台设备", "Limit of 64 devices")
        );
        Ok(VpnPortalClientConfig {
            name,
            virtual_ip: format!("{ip}/{prefix}"),
            groups: self.groups.clone(),
        })
    }
    fn connect_view(
        &self,
        name: &str,
        raw: &str,
        listen: &str,
        node: Option<&MyNodeInfo>,
        cx: &Context<Dashboard>,
    ) -> Div {
        let host = endpoint(listen, &value(&self.endpoint, cx), node);
        let mut body = v_flex()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.to_owned()),
            )
            .child(field(
                tr(
                    "服务器 Endpoint（留空自动推断）",
                    "Server endpoint (empty for automatic)",
                ),
                Input::new(&self.endpoint),
            ));
        let Some(host) = host else {
            return body.child(
                caption(tr(
                    "请填写可从外网访问的地址和端口。",
                    "Enter a reachable server address and port.",
                ))
                .text_color(cx.theme().warning),
            );
        };
        body = body.child(caption(format!("Endpoint   {host}")));
        if raw.is_empty() {
            return body.child(caption(tr(
                "设备配置暂不可用",
                "Device configuration unavailable",
            )));
        }
        let text = client_config(raw, &host);
        let mut cache = self.qr.borrow_mut();
        if cache.as_ref().is_none_or(|(s, _)| s != &text) {
            *cache = qr_png(&text).map(|img| (text.clone(), img));
        }
        let file = if valid_name(name) {
            format!("{name}.conf")
        } else {
            "client.conf".to_owned()
        };
        let download = text.clone();
        let clipboard = text.clone();
        body.child(caption(tr(
            "用 WireGuard 扫码连接。二维码和配置包含私钥，请勿分享。",
            "Scan in WireGuard. The code and configuration contain a private key. Keep them private.",
        )))
        .when_some(cache.as_ref(), |el, (_, png)| el.child(img(png.clone()).size(px(288.))))
        .when(cache.is_none(), |el| {
            el.child(caption(tr("二维码生成失败，请下载配置", "QR unavailable. Download the configuration.")))
        })
        .child(
            flow()
                .child(
                    action("download", tr("下载 .conf", "Download .conf"), cx, move |t, w, cx| {
                        t.export_text(download.clone(), &file, w, cx)
                    })
                    .small(),
                )
                .child(action("copy-wg", tr("复制配置", "Copy"), cx, move |_, w, cx| copy(clipboard.clone(), w, cx)).small())
                .child(
                    action(
                        "preview",
                        if self.preview {
                            tr("隐藏配置", "Hide config")
                        } else {
                            tr("显示配置", "Show config")
                        },
                        cx,
                        |t, _, _| {
                            let p = t.portal.as_mut().unwrap();
                            p.preview = !p.preview;
                        },
                    )
                    .small(),
                ),
        )
        .when(self.preview, |el| el.child(div().text_size(px(12.)).child(text)))
    }
}
impl Dashboard {
    fn patch_portal(&mut self, id: Uuid, action: ConfigPatchAction, client: VpnPortalClientConfig) {
        self.send(Command::Portal(
            id,
            Some(VpnPortalClientPatch {
                action: action as i32,
                client: Some(client),
            }),
        ));
    }
    pub(super) fn portal_view(&self, net: &Network, cx: &Context<Dashboard>) -> Div {
        let Some(p) = &self.portal else {
            return caption(tr("正在读取 VPN 门户…", "Loading VPN portal…"));
        };
        let Some(listen) = &p.data.info.listener else {
            return caption(tr(
                "请先在网络的高级设置中启用 WireGuard 门户。",
                "Enable WireGuard in the advanced network settings first.",
            ));
        };
        let id = net.id;
        let disabled = self.busy || self.offline.is_some();
        let clients = &p.data.info.clients;
        let suggestion = suggest(net, &p.data);
        let mut body = v_flex().gap_3().child(
            flow()
                .child(caption(format!("WireGuard   {listen}")))
                .child(div().flex_1())
                .child(
                    action(
                        "refresh-portal",
                        tr("刷新", "Refresh"),
                        cx,
                        move |t, _, _| t.send(Command::Portal(id, None)),
                    )
                    .small()
                    .disabled(disabled),
                )
                .when(net.editable(), |el| {
                    el.child(
                        action(
                            "new-device",
                            tr("添加设备", "Add device"),
                            cx,
                            move |t, w, cx| {
                                let p = t.portal.as_mut().unwrap();
                                p.adding = true;
                                p.selected = None;
                                p.removing = None;
                                p.preview = false;
                                p.groups.clear();
                                p.qr.take();
                                let (ip, len) = suggestion
                                    .map(|(ip, len)| (ip.to_string(), len))
                                    .unwrap_or((String::new(), 24));
                                p.name.update(cx, |s, cx| {
                                    s.set_value(
                                        format!(
                                            "device-{}",
                                            &Uuid::new_v4().simple().to_string()[..8]
                                        ),
                                        w,
                                        cx,
                                    )
                                });
                                p.address.update(cx, |s, cx| s.set_value(ip, w, cx));
                                p.prefix
                                    .update(cx, |s, cx| s.set_value(len.to_string(), w, cx));
                            },
                        )
                        .small()
                        .primary()
                        .disabled(disabled || p.adding || clients.len() >= 64),
                    )
                }),
        );
        if p.adding && net.editable() {
            let device = p.device(net, cx);
            let valid = device.is_ok();
            body = body
                .child(
                    flow()
                        .child(field(tr("设备名", "Name"), Input::new(&p.name)))
                        .child(field(
                            tr("虚拟地址", "Virtual IPv4"),
                            Input::new(&p.address),
                        ))
                        .child(field(tr("前缀", "Prefix"), Input::new(&p.prefix))),
                )
                .child(
                    flow().children(p.data.groups.iter().enumerate().map(|(i, g)| {
                        let key = g.clone();
                        Checkbox::new(("vpn-group", i))
                            .label(key.clone())
                            .checked(p.groups.contains(g))
                            .on_click(cx.listener(move |t, v: &bool, _, cx| {
                                let groups = &mut t.portal.as_mut().unwrap().groups;
                                groups.retain(|g| *g != key);
                                if *v {
                                    groups.push(key.clone());
                                }
                                cx.notify();
                            }))
                    })),
                )
                .when_some(device.as_ref().err(), |el, e| {
                    el.child(caption(e.to_string()).text_color(cx.theme().danger))
                })
                .child(
                    flow()
                        .child(
                            action(
                                "generate",
                                tr("生成配置", "Generate config"),
                                cx,
                                move |t, _, _| {
                                    if let Ok(c) = &device {
                                        t.patch_portal(id, ConfigPatchAction::Add, c.clone());
                                    }
                                },
                            )
                            .small()
                            .primary()
                            .disabled(disabled || !valid),
                        )
                        .child(
                            action("cancel-add", tr("取消", "Cancel"), cx, |t, _, _| {
                                t.portal.as_mut().unwrap().adding = false
                            })
                            .small(),
                        ),
                );
        }
        if let Some(c) = clients
            .iter()
            .find(|c| p.selected.as_ref() == Some(&c.name))
        {
            body = body.child(p.connect_view(
                &c.name,
                &c.client_config,
                listen,
                net.info.as_ref().and_then(|n| n.my_node_info.as_ref()),
                cx,
            ));
        }
        body.when(clients.is_empty() && !p.adding, |el| {
            el.child(caption(tr("暂无设备", "No devices")))
        })
        .children(clients.iter().enumerate().map(|(i, c)| {
            let status = match c.state() {
                VpnPortalClientState::Online => tr("在线", "Online"),
                VpnPortalClientState::Offline => tr("离线", "Offline"),
                VpnPortalClientState::Connecting => tr("连接中", "Connecting"),
                VpnPortalClientState::Error => tr("异常", "Error"),
                _ => tr("未知", "Unknown"),
            };
            let name = c.name.clone();
            let remove = name.clone();
            let confirm = p.removing.as_ref() == Some(&name);
            v_flex()
                .gap_1()
                .pt_2()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    flow()
                        .child(name.clone())
                        .child(caption(c.virtual_ip.clone()))
                        .child(caption(status))
                        .child(div().flex_1())
                        .child(
                            action(
                                ("vpn", i),
                                tr("连接设备", "Connect"),
                                cx,
                                move |t, _, _| {
                                    let p = t.portal.as_mut().unwrap();
                                    p.selected = Some(name.clone());
                                    p.preview = false;
                                    p.adding = false;
                                },
                            )
                            .small()
                            .disabled(disabled),
                        )
                        .when(net.editable(), |el| {
                            el.child(
                                action(
                                    ("remove-vpn", i),
                                    if confirm {
                                        tr("确认移除", "Confirm")
                                    } else {
                                        tr("移除", "Remove")
                                    },
                                    cx,
                                    move |t, _, _| {
                                        if confirm {
                                            t.patch_portal(
                                                id,
                                                ConfigPatchAction::Remove,
                                                VpnPortalClientConfig {
                                                    name: remove.clone(),
                                                    ..Default::default()
                                                },
                                            );
                                        } else {
                                            t.portal.as_mut().unwrap().removing =
                                                Some(remove.clone());
                                        }
                                    },
                                )
                                .small()
                                .when(confirm, |b| b.danger())
                                .disabled(disabled),
                            )
                        })
                        .when(confirm, |el| {
                            el.child(
                                action("keep-vpn", tr("取消", "Cancel"), cx, |t, _, _| {
                                    t.portal.as_mut().unwrap().removing = None
                                })
                                .small(),
                            )
                        }),
                )
                .when_some(c.error.clone(), |el, e| {
                    el.child(caption(e).text_color(cx.theme().danger))
                })
        }))
    }
}
#[cfg(test)]
mod tests {
    use super::{Ipv4Addr, client_config, endpoint, qr_png, range, valid_name};
    #[test]
    fn suggestions_use_configured_subnet_and_skip_active_addresses() {
        use super::{Network, PortalData, suggest};
        use easytier::proto::api::{
            instance::VpnPortalClientInfo,
            manage::{MyNodeInfo, NetworkInstanceRunningInfo},
        };
        let net = Network {
            id: uuid::Uuid::nil(),
            meta: Default::default(),
            running: true,
            info: Some(NetworkInstanceRunningInfo {
                my_node_info: Some(MyNodeInfo {
                    virtual_ipv4: Some("10.1.0.1/24".parse().unwrap()),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        };
        let mut data = PortalData {
            info: Default::default(),
            client_cidr: None,
            groups: vec![],
            added: None,
            background: false,
        };
        for addr in ["10.1.0.2", "10.2.0.1"] {
            data.info.clients.push(VpnPortalClientInfo {
                virtual_ip: addr.into(),
                ..Default::default()
            });
        }
        assert_eq!(suggest(&net, &data), Some((Ipv4Addr::new(10, 1, 0, 3), 24)));
        data.client_cidr = Some("10.2.0.1/28".into());
        assert_eq!(suggest(&net, &data), Some((Ipv4Addr::new(10, 2, 0, 2), 28)));
    }
    #[test]
    fn endpoints_and_ranges() {
        assert_eq!(
            endpoint("0.0.0.0:22022", "vpn.example.org", None).as_deref(),
            Some("vpn.example.org:22022")
        );
        assert_eq!(
            endpoint("[::]:22022", "[2001:db8::2]:555", None).as_deref(),
            Some("[2001:db8::2]:555")
        );
        assert!(endpoint("0.0.0.0:1", "", None).is_none());
        assert!(endpoint("0.0.0.0:1", "a/b", None).is_none());
        assert!(range(Ipv4Addr::LOCALHOST, 31).is_none());
        assert!(valid_name("foo-2"));
        assert!(!valid_name("../bad"));
        let text = client_config("[Peer]\nEndpoint = 0.0.0.0:1 # test\n", "server:123");
        assert_eq!(text, "[Peer]\nEndpoint = server:123\n");
        assert!(qr_png(&text).is_some());
    }
}

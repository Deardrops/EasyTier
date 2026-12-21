use super::*;
use easytier::proto::api::manage::NetworkInstanceRunningInfo;

fn metric(title: &'static str, value: String) -> Div {
    v_flex()
        .gap_2()
        .flex_1()
        .min_w_0()
        .child(caption(title))
        .child(
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(value),
        )
}

pub(super) fn bytes(total: u64) -> String {
    let mut amount = total as f64;
    let mut unit = "B";
    for suffix in ["KiB", "MiB", "GiB", "TiB"] {
        if amount < 1024. {
            break;
        }
        amount /= 1024.;
        unit = suffix;
    }
    format!("{amount:.1} {unit}")
}

fn format_event(raw: &str) -> Option<(String, String)> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let time = value.get("time")?.as_str()?;
    let (kind, payload) = value.get("event")?.as_object()?.iter().next()?;
    let title = match kind.as_str() {
        "TunDeviceReady" => tr("TUN 设备就绪", "TUN ready"),
        "TunDeviceError" => tr("TUN 设备错误", "TUN error"),
        "PeerAdded" => tr("对端已加入", "Peer added"),
        "PeerRemoved" => tr("对端已离开", "Peer removed"),
        "PeerConnAdded" => tr("已建立对端连接", "Peer connected"),
        "PeerConnRemoved" => tr("对端连接已断开", "Peer disconnected"),
        "ListenerAdded" => tr("已添加监听器", "Listener added"),
        "ListenerAddFailed" => tr("添加监听器失败", "Listener failed"),
        "ListenerAcceptFailed" => tr("监听器接受连接失败", "Accept failed"),
        "ConnectionAccepted" => tr("已接受连接", "Connection accepted"),
        "ConnectionError" | "ConnectError" => tr("连接错误", "Connection error"),
        "Connecting" => tr("正在连接", "Connecting"),
        "VpnPortalStarted" => tr("VPN 门户已启动", "VPN portal started"),
        "VpnPortalClientConnected" => tr("VPN 门户客户端已连接", "VPN client connected"),
        "VpnPortalClientDisconnected" => tr("VPN 门户客户端已断开", "VPN client disconnected"),
        "DhcpIpv4Changed" => tr("DHCP IPv4 地址变更", "DHCP IPv4 changed"),
        "DhcpIpv6Changed" => tr("DHCP IPv6 地址变更", "DHCP IPv6 changed"),
        "DhcpIpv4Conflicted" => tr("DHCP IPv4 地址冲突", "DHCP IPv4 conflict"),
        "DhcpIpv6Conflicted" => tr("DHCP IPv6 地址冲突", "DHCP IPv6 conflict"),
        "PortForwardAdded" => tr("已添加端口转发", "Port forward added"),
        "ProxyCidrsUpdated" => tr("子网代理已更新", "Subnet proxies updated"),
        "UdpBroadcastRelayStartResult" => tr("UDP 广播中继启动结果", "UDP broadcast relay"),
        other => other,
    };
    let detail = if matches!(kind.as_str(), "DhcpIpv4Changed" | "DhcpIpv6Changed")
        && let Some([before, after]) = payload.as_array().map(Vec::as_slice)
    {
        format!(
            "{} → {}",
            before.as_str().unwrap_or("—"),
            after.as_str().unwrap_or("—")
        )
    } else {
        payload
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| payload.to_string())
    };
    let ago = chrono::DateTime::parse_from_rfc3339(time)
        .ok()
        .map(|dt| {
            let seconds = (chrono::Utc::now().timestamp() - dt.timestamp()).max(0);
            match seconds {
                0..=59 => format!("{seconds}{}", tr(" 秒前", "s ago")),
                60..=3599 => format!("{}{}", seconds / 60, tr(" 分钟前", "m ago")),
                3600..=86399 => format!("{}{}", seconds / 3600, tr(" 小时前", "h ago")),
                _ => format!("{}{}", seconds / 86400, tr(" 天前", "d ago")),
            }
        })
        .unwrap_or_default();
    Some((format!("{title}   {ago}   {time}"), detail))
}

use easytier::proto::{
    api::{
        instance::{PeerInfo, Route},
        manage::MyNodeInfo,
    },
    common::StunInfo,
};

fn nat(info: Option<&StunInfo>) -> String {
    info.map(|s| s.udp_nat_type().as_str_name().to_owned())
        .unwrap_or_else(|| "—".into())
}
fn display<T: ToString>(v: Option<&T>) -> String {
    v.map(ToString::to_string).unwrap_or_else(|| "—".into())
}
fn node_details(node: &MyNodeInfo) -> Div {
    let mut rows = vec![
        format!("Peer ID   {}", node.peer_id),
        format!("UDP NAT   {}", nat(node.stun_info.as_ref())),
        format!("EasyTier   {}", node.version),
    ];
    if let Some(ips) = &node.ips {
        for ip in &ips.interface_ipv4s {
            rows.push(format!("{} IPv4   {ip}", tr("本地", "Local")));
        }
        for ip in &ips.interface_ipv6s {
            rows.push(format!("{} IPv6   {ip}", tr("本地", "Local")));
        }
        if let Some(ip) = &ips.public_ipv4 {
            rows.push(format!("{} IPv4   {ip}", tr("公网", "Public")));
        }
        if let Some(ip) = &ips.public_ipv6 {
            rows.push(format!("{} IPv6   {ip}", tr("公网", "Public")));
        }
    }
    rows.extend(
        node.listeners
            .iter()
            .map(|u| format!("{}   {}", tr("监听", "Listening"), u.url)),
    );
    flow().children(rows.into_iter().map(caption))
}
fn path(route: &Route) -> String {
    match route.cost {
        0 => tr("本机", "Local").into(),
        1 => "P2P".into(),
        n => format!("{} ({n})", tr("中继", "Relay")),
    }
}
fn peer_row(id: u32, p: Option<&PeerInfo>, r: Option<&Route>, cx: &App) -> Div {
    let title = r.map(|r| r.hostname.as_str()).unwrap_or_default();
    let mut header = flow().child(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .child(format!("{title}   #{id}")),
    );
    if let Some(r) = r {
        header = header
            .child(display(r.ipv4_addr.as_ref()))
            .child(path(r))
            .child(caption(format!("UDP NAT   {}", nat(r.stun_info.as_ref()))))
            .child(caption(r.version.clone()));
        if let Some(flags) = r.feature_flag {
            if flags.is_public_server {
                header = header.child(
                    caption(tr("公共服务器", "Public server")).text_color(cx.theme().primary),
                );
            }
            if flags.avoid_relay_data {
                header = header
                    .child(caption(tr("避免中继", "Avoid relay")).text_color(cx.theme().warning));
            }
        }
    }
    let mut row = v_flex()
        .gap_1()
        .py_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(header);
    if let Some(peer) = p {
        let default_id = peer.default_conn_id.as_ref().map(ToString::to_string);
        let default = peer
            .conns
            .iter()
            .find(|c| Some(&c.conn_id) == default_id.as_ref());
        let loss = default
            .or_else(|| peer.conns.first())
            .map(|c| format!("{:.1}%", c.loss_rate * 100.))
            .unwrap_or_else(|| "—".into());
        let stats = peer.conns.iter().filter_map(|c| c.stats.as_ref());
        let latency = default
            .and_then(|c| c.stats.as_ref())
            .or_else(|| stats.clone().min_by_key(|s| s.latency_us))
            .map(|s| format!("{:.1} ms", s.latency_us as f64 / 1000.))
            .unwrap_or_else(|| "—".into());
        let (rx, tx) = stats.fold((0u64, 0u64), |(a, b), s| {
            (a.saturating_add(s.rx_bytes), b.saturating_add(s.tx_bytes))
        });
        let protocols = peer
            .conns
            .iter()
            .filter_map(|c| c.tunnel.as_ref().map(|t| t.display_tunnel_type()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
            .join(", ");
        row = row.child(
            flow()
                .child(caption(protocols))
                .child(caption(latency))
                .child(caption(format!("{}  {loss}", tr("丢包", "Loss"))))
                .child(caption(format!("↓ {}   ↑ {}", bytes(rx), bytes(tx)))),
        );
    }
    row
}
impl Dashboard {
    fn details(&self, net: &Network, info: &NetworkInstanceRunningInfo, cx: &Context<Self>) -> Div {
        let id = net.id;
        let tabs = flow().gap_1().children(
            [
                (Tab::Peers, tr("节点", "Peers")),
                (Tab::Routes, tr("路由", "Routes")),
                (Tab::Events, tr("事件", "Events")),
                (Tab::Portal, tr("VPN 门户", "VPN portal")),
            ]
            .into_iter()
            .map(|(tab, label)| {
                action(label, label, cx, move |this, _, _| {
                    if tab == Tab::Portal {
                        this.send(Command::Portal(id, None));
                    } else {
                        this.tab = tab;
                        this.portal = None;
                    }
                })
                .small()
                .when(self.tab == tab, |b| b.primary())
                .when(self.tab != tab, |b| b.ghost())
                .disabled(self.busy)
            }),
        );
        let mut list = v_flex().gap_1();
        match self.tab {
            Tab::Peers => {
                let mut peers = std::collections::BTreeMap::new();
                for p in &info.peers {
                    peers.insert(p.peer_id, (Some(p), None));
                }
                for r in &info.routes {
                    peers.entry(r.peer_id).or_default().1 = Some(r);
                }
                list = list
                    .child(caption(format!(
                        "{}   {}",
                        tr("对等节点", "Peers"),
                        peers.len()
                    )))
                    .children(
                        peers
                            .into_iter()
                            .map(|(id, (peer, route))| peer_row(id, peer, route, cx)),
                    );
            }
            Tab::Routes => {
                list = list
                    .child(caption(format!(
                        "{}   {}",
                        tr("路由", "Routes"),
                        info.routes.len()
                    )))
                    .children(info.routes.iter().map(|r| {
                        let ip = r
                            .ipv4_addr
                            .as_ref()
                            .map(ToString::to_string)
                            .unwrap_or_else(|| display(r.ipv6_addr.as_ref()));
                        flow()
                            .py_2()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(r.hostname.clone())
                            .child(ip)
                            .child(path(r))
                            .child(caption(format!(
                                "{}   {}",
                                tr("下一跳", "Next hop"),
                                r.next_hop_peer_id
                            )))
                            .child(caption(r.proxy_cidrs.join(", ")))
                    }));
            }
            Tab::Events => {
                list = list
                    .child(caption(format!(
                        "{}   {}",
                        tr("事件", "Events"),
                        info.events.len()
                    )))
                    .children(info.events.iter().rev().map(|e| {
                        let (title, detail) = format_event(e)
                            .unwrap_or_else(|| (tr("事件", "Event").into(), e.clone()));
                        h_flex()
                            .items_start()
                            .gap_3()
                            .child(
                                v_flex()
                                    .items_center()
                                    .h_full()
                                    .child(dot(cx.theme().primary))
                                    .child(div().w_px().flex_1().bg(cx.theme().border)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .pb_3()
                                    .child(caption(title))
                                    .child(detail),
                            )
                    }));
            }
            Tab::Portal => list = self.portal_view(net, cx),
        }
        panel(cx).child(tabs).child(list)
    }
    pub(super) fn overview(&self, net: &Network, cx: &Context<Self>) -> Div {
        let id = net.id;
        let disabled = self.busy || self.offline.is_some();
        let info = net.info.as_ref();
        let node = info.and_then(|i| i.my_node_info.as_ref());
        let failed = info
            .and_then(|i| i.error_msg.clone())
            .filter(|s| !s.is_empty());
        let (color, status) = if self.offline.is_some() {
            (cx.theme().muted_foreground, tr("状态未知", "Unknown"))
        } else if failed.is_some() {
            (cx.theme().danger, tr("运行异常", "Error"))
        } else if net.running {
            (cx.theme().success, tr("运行中", "Running"))
        } else {
            (cx.theme().muted_foreground, tr("已停止", "Stopped"))
        };
        let title = h_flex()
            .gap_2()
            .child(heading(net.meta.network_name.clone()).min_w_0().truncate())
            .child(dot(color))
            .child(caption(status))
            .child(div().flex_1())
            .child(
                action("edit", tr("编辑", "Edit"), cx, move |this, _, _| {
                    this.send(Command::Edit(id))
                })
                .small()
                .disabled(disabled || !net.editable()),
            )
            .child(if net.running {
                action("stop", tr("停止", "Stop"), cx, move |this, _, _| {
                    this.send(Command::Stop(id, false))
                })
                .disabled(disabled || !net.removable())
                .small()
            } else {
                action(
                    "start",
                    tr("启动网络", "Start"),
                    cx,
                    move |this, _, _| this.send(Command::Start(id)),
                )
                .primary()
                .disabled(disabled)
                .small()
            });
        let summary = panel(cx)
            .child(
                h_flex()
                    .gap_3()
                    .child(metric(
                        tr("虚拟 IPv4", "Virtual IPv4"),
                        display(node.and_then(|n| n.virtual_ipv4.as_ref())),
                    ))
                    .child(metric(
                        tr("主机名", "Hostname"),
                        node.map(|n| n.hostname.clone())
                            .unwrap_or_else(|| "—".into()),
                    ))
                    .child(metric(
                        tr("网络设备", "Device"),
                        info.map(|i| i.dev_name.clone())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "—".into()),
                    )),
            )
            .when_some(node.and_then(|n| n.virtual_ipv6.as_ref()), |el, address| {
                el.child(caption(format!("IPv6   {address}")))
            })
            .when(net.running, |el| el.child(self.traffic.chart(cx)))
            .child(
                flow()
                    .gap_1()
                    .child(caption(id.to_string()))
                    .child(
                        action("copy-id", "", cx, move |_, w, cx| {
                            copy(id.to_string(), w, cx)
                        })
                        .icon(IconName::Copy)
                        .ghost()
                        .small()
                        .tooltip(tr("复制实例 ID", "Copy instance ID")),
                    )
                    .child(div().flex_1())
                    .when(node.is_some(), |el| {
                        el.child(
                            action(
                                "details",
                                if self.expanded {
                                    tr("收起", "Less")
                                } else {
                                    tr("本机详情", "Node details")
                                },
                                cx,
                                |this, _, _| this.expanded = !this.expanded,
                            )
                            .small()
                            .ghost(),
                        )
                    }),
            )
            .when_some(node.filter(|_| self.expanded), |el, n| {
                el.child(node_details(n))
            });
        let body = v_flex()
            .id(("network-body", self.tab as usize))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .gap_3()
            .child(summary)
            .when_some(failed, |el, e| {
                el.child(caption(e).text_color(cx.theme().danger))
            })
            .child(if let Some(info) = info {
                self.details(net, info, cx)
            } else {
                panel(cx).child(caption(if net.running {
                    tr("正在获取网络信息", "Loading network status")
                } else {
                    tr(
                        "启动网络后可查看节点、路由和事件。",
                        "Start this network to see peers, routes and events.",
                    )
                }))
            });
        let footer = if self.confirm_delete == Some(id) {
            flow()
                .child(
                    caption(tr("删除后无法撤销。", "Deletion cannot be undone."))
                        .text_color(cx.theme().danger),
                )
                .child(action(
                    "cancel",
                    tr("取消", "Cancel"),
                    cx,
                    |this, _, _| this.confirm_delete = None,
                ))
                .child(
                    action(
                        "confirm",
                        tr("确认删除", "Delete"),
                        cx,
                        move |this, _, _| this.send(Command::Stop(id, true)),
                    )
                    .danger()
                    .disabled(disabled || !net.removable()),
                )
        } else {
            flow()
                .child(caption(if self.busy {
                    tr("正在处理…", "Working…")
                } else {
                    tr("自动刷新", "Auto refresh")
                }))
                .child(div().flex_1())
                .child(
                    action(
                        "export",
                        tr("导出配置", "Export TOML"),
                        cx,
                        move |this, _, _| this.send(Command::Export(id)),
                    )
                    .small()
                    .disabled(disabled),
                )
                .child(
                    action(
                        "delete",
                        tr("删除网络", "Delete"),
                        cx,
                        move |this, _, _| this.confirm_delete = Some(id),
                    )
                    .ghost()
                    .small()
                    .disabled(disabled || !net.removable()),
                )
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(title)
            .child(body)
            .child(footer)
    }
}
#[cfg(test)]
mod tests {
    use super::format_event;

    #[test]
    fn dhcp_events_show_address_changes_and_keep_unknown_payloads() {
        let (_, detail) =
            format_event(r#"{"time":"12:30","event":{"DhcpIpv4Changed":[null,"10.0.0.2/24"]}}"#)
                .unwrap();
        assert_eq!(detail, "— → 10.0.0.2/24");
        let (title, detail) = format_event(r#"{"time":"12:31","event":{"Updated":"ok"}}"#).unwrap();
        assert!(title.contains("Updated"));
        assert_eq!(detail, "ok");
        assert!(format_event("plain text").is_none());
    }
}

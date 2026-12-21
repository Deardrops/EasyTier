use super::*;
use easytier::proto::common::Flags;

impl Editor {
    pub(super) fn advanced(&self, cx: &Context<Dashboard>) -> Div {
        let defaults = Flags::defaults();
        let cfg = &self.config;
        // Only write a flag after a click. Absent flags continue to inherit the core's defaults.
        macro_rules! flag {
            ($key:ident, $default:expr, $zh:literal,$en:literal,$hint:literal,$help:literal) => {
                v_flex()
                    .w(px(218.))
                    .gap_1()
                    .child(toggle(
                        stringify!($key),
                        tr($zh, $en),
                        cfg.$key.unwrap_or($default),
                        cx,
                        |this, on| this.ed().config.$key = Some(on),
                    ))
                    .child(caption(tr($hint, $help)))
            };
            ($key:ident,$zh:literal,$en:literal,$hint:literal,$help:literal) => {
                flag!($key, defaults.$key, $zh, $en, $hint, $help)
            };
        }
        let flags = flow()
            .items_start()
            .child(flag!(
                latency_first,
                "延迟优先",
                "Latency first",
                "优先选择总延迟最低的路径",
                "Prefer lower latency over fewer hops"
            ))
            .child(flag!(
                disable_p2p,
                "禁用 P2P",
                "Disable P2P",
                "关闭常规自动直连",
                "Skip ordinary automatic peer connections"
            ))
            .child(flag!(
                p2p_only,
                "仅 P2P",
                "P2P only",
                "不通过中继节点通信",
                "Disallow relayed connections"
            ))
            .child(flag!(
                lazy_p2p,
                "延迟 P2P",
                "Lazy P2P",
                "有流量时才尝试直连",
                "Connect on demand"
            ))
            .child(flag!(
                need_p2p,
                "需要 P2P",
                "Require P2P",
                "要求对端主动连接本机",
                "Ask peers to connect proactively"
            ))
            .child(flag!(
                prefer_peer_relay,
                "优先凭证节点转发",
                "Prefer peer relay",
                "复用现有凭证节点中继",
                "Prefer existing credential relays"
            ))
            .child(flag!(
                disable_tcp_hole_punching,
                "禁用 TCP 打洞",
                "Disable TCP punching",
                "跳过 TCP NAT 穿透",
                "Skip TCP NAT traversal"
            ))
            .child(flag!(
                disable_udp_hole_punching,
                "禁用 UDP 打洞",
                "Disable UDP punching",
                "跳过 UDP NAT 穿透",
                "Skip UDP NAT traversal"
            ))
            .child(flag!(
                disable_sym_hole_punching,
                "禁用对称 NAT 打洞",
                "Skip symmetric NAT",
                "按锥形 NAT 处理",
                "Treat symmetric NAT as cone NAT"
            ))
            .child(flag!(
                disable_upnp,
                "禁用 UPnP",
                "Disable UPnP",
                "关闭 UPnP 和 NAT-PMP 端口映射",
                "Skip UPnP and NAT-PMP mappings"
            ))
            .child(flag!(
                disable_ipv6,
                !defaults.enable_ipv6,
                "禁用 IPv6",
                "Disable IPv6",
                "仅通过 IPv4 通信",
                "Use only IPv4"
            ))
            .child(flag!(
                ipv6_public_addr_auto,
                false,
                "自动获取公网 IPv6",
                "Auto public IPv6",
                "从共享子网的节点获取地址",
                "Request an address from a shared subnet"
            ))
            .child(flag!(
                enable_magic_dns,
                defaults.accept_dns,
                "魔法 DNS",
                "Magic DNS",
                "通过节点名解析虚拟地址",
                "Resolve virtual IPs by peer name"
            ))
            .child(flag!(
                enable_private_mode,
                defaults.private_mode,
                "私有模式",
                "Private mode",
                "拒绝其他网络的握手和中继",
                "Reject other networks' handshakes and relays"
            ))
            .child(flag!(
                disable_encryption,
                !defaults.enable_encryption,
                "禁用加密",
                "Disable encryption",
                "流量将失去加密保护，需与对端一致",
                "Removes encryption. Must match peers"
            ))
            .child(flag!(
                bind_device,
                "仅使用物理网卡",
                "Bind device",
                "避免通过虚拟网建立连接",
                "Avoid connections over virtual networks"
            ))
            .child(flag!(
                multi_thread,
                "多线程",
                "Multithreading",
                "使用多线程运行时",
                "Use multiple worker threads"
            ))
            .child(flag!(
                use_smoltcp,
                "用户态协议栈",
                "User-space TCP/IP",
                "使用 smoltcp 处理代理流量",
                "Use smoltcp for proxied traffic"
            ))
            .child(flag!(
                proxy_forward_by_system,
                "系统转发",
                "System forwarding",
                "使用内核转发，关闭内置 NAT",
                "Use kernel forwarding instead of built-in NAT"
            ))
            .child(flag!(
                enable_exit_node,
                "允许作为出口节点",
                "Act as exit node",
                "允许其他节点经本机访问外网",
                "Allow peers to route external traffic here"
            ))
            .child(flag!(
                relay_all_peer_rpc,
                "转发所有 RPC",
                "Relay all peer RPCs",
                "允许白名单外的对端协商直连",
                "Allow peer setup outside the allowlist"
            ))
            .child(flag!(
                disable_relay_data,
                "不转发数据",
                "Disable data relay",
                "拒绝中继其他节点的数据流量",
                "Do not relay peer data traffic"
            ))
            .child(flag!(
                enable_udp_broadcast_relay,
                "UDP 广播中继",
                "UDP broadcast relay",
                "Windows 管理员权限，支持局域网发现",
                "LAN discovery on Windows as administrator"
            ))
            .child(flag!(
                enable_kcp_proxy,
                "KCP 代理",
                "KCP proxy",
                "将 TCP 流量封装为 KCP",
                "Carry TCP traffic over KCP"
            ))
            .child(flag!(
                disable_kcp_input,
                "禁用 KCP 输入",
                "Disable KCP input",
                "对端将使用 TCP 连接",
                "Reject incoming KCP connections"
            ))
            .child(flag!(
                enable_quic_proxy,
                "QUIC 代理",
                "QUIC proxy",
                "将 TCP 流量封装为 QUIC",
                "Carry TCP traffic over QUIC"
            ))
            .child(flag!(
                disable_quic_input,
                "禁用 QUIC 输入",
                "Disable QUIC input",
                "对端将使用 TCP 连接",
                "Reject incoming QUIC connections"
            ))
            .child(flag!(
                enable_udp_fec,
                "UDP 纠错",
                "UDP FEC",
                "启用 UDP 前向纠错",
                "Enable UDP forward error correction"
            ))
            .child(flag!(
                enable_udp_fec_kcp,
                "KCP 纠错",
                "KCP FEC",
                "对 KCP 流量使用纠错",
                "Apply FEC to KCP traffic"
            ))
            .child(flag!(
                enable_udp_fec_quic,
                "QUIC 纠错",
                "QUIC FEC",
                "对 QUIC 流量使用纠错",
                "Apply FEC to QUIC traffic"
            ));
        panel(cx)
            .child(
                flow()
                    .child(field(
                        tr("网卡名称", "Device name"),
                        Input::new(&self.device),
                    ))
                    .child(field("MTU (400–1380)", Input::new(&self.mtu)))
                    .child(field(
                        tr("接收限速 (bps)", "Receive limit (bps)"),
                        Input::new(&self.limit),
                    )),
            )
            .child(field(
                tr("出口节点 IP，逗号分隔", "Exit IPs, comma separated"),
                Input::new(&self.exits),
            ))
            .child(toggle(
                "manual",
                tr("手动路由", "Manual routes"),
                cfg.enable_manual_routes(),
                cx,
                |this, on| this.ed().config.enable_manual_routes = Some(on),
            ))
            .when(cfg.enable_manual_routes(), |el| {
                el.child(Input::new(&self.routes))
                    .child(cidr_suggestions(&self.routes, cx))
                    .child(caption(tr(
                        "手动路由会覆盖自动学习的子网路由。",
                        "Manual routes replace learned subnet routes.",
                    )))
            })
            .child(toggle(
                "relay-allow",
                tr("中继网络白名单", "Relay allowlist"),
                cfg.enable_relay_network_whitelist(),
                cx,
                |this, on| this.ed().config.enable_relay_network_whitelist = Some(on),
            ))
            .when(cfg.enable_relay_network_whitelist(), |el| {
                el.child(Input::new(&self.allow)).child(caption(tr(
                    "支持 * 通配符，留空将禁用转发。",
                    "Use * for wildcards. An empty list disables relay.",
                )))
            })
            .child(toggle(
                "socks",
                tr("SOCKS5 服务", "SOCKS5 server"),
                cfg.enable_socks5(),
                cx,
                |this, on| this.ed().config.enable_socks5 = Some(on),
            ))
            .when(cfg.enable_socks5(), |el| {
                el.child(field(
                    tr("监听端口", "Listening port"),
                    Input::new(&self.socks),
                ))
                .child(caption(tr(
                    "SOCKS5 将监听所有 IPv4 接口。",
                    "SOCKS5 listens on all IPv4 interfaces.",
                )))
            })
            .child(toggle(
                "wireguard",
                tr("启用 WireGuard 门户", "Enable WireGuard portal"),
                self.vpn,
                cx,
                |this, on| this.ed().set_vpn(on),
            ))
            .when(self.vpn, |el| {
                el.child(field(
                    tr("WireGuard 监听地址", "WireGuard listener"),
                    Input::new(&self.wg),
                ))
                .child(caption(tr(
                    "保存并启动后，在 VPN 门户添加设备。",
                    "Start this network and add devices in VPN portal.",
                )))
            })
            .child(div().h_px().bg(cx.theme().border))
            .child(flags)
    }
}

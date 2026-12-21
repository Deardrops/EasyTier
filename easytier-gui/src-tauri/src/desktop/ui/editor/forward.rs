use super::*;
use easytier::proto::api::manage::PortForwardConfig;

pub(super) struct Forward {
    proto: Choice,
    bind: Text,
    local_port: Text,
    dst: Text,
    remote_port: Text,
    comment: Text,
}
impl Forward {
    pub(super) fn new(p: &PortForwardConfig, w: &mut Window, cx: &mut App) -> Self {
        let port = |p: u32| if p == 0 { String::new() } else { p.to_string() };
        Self {
            proto: choice(vec!["tcp".into(), "udp".into()], &p.proto, w, cx),
            bind: input(&p.bind_ip, "0.0.0.0", w, cx),
            local_port: input(&port(p.bind_port), "8080", w, cx),
            dst: input(&p.dst_ip, "10.126.126.2", w, cx),
            remote_port: input(&port(p.dst_port), "80", w, cx),
            comment: input(
                p.comment.as_deref().unwrap_or_default(),
                tr("备注（可选）", "Comment (optional)"),
                w,
                cx,
            ),
        }
    }
    pub(super) fn collect(&self, cx: &App) -> Result<PortForwardConfig> {
        let comment = value(&self.comment, cx);
        let config = PortForwardConfig {
            proto: chosen(&self.proto, cx),
            bind_ip: value(&self.bind, cx),
            bind_port: port(&self.local_port, cx)? as u32,
            dst_ip: value(&self.dst, cx),
            dst_port: port(&self.remote_port, cx)? as u32,
            comment: (!comment.is_empty()).then_some(comment),
        };
        ensure!(
            config.socket_addrs().is_some(),
            "{}",
            tr(
                "请填写有效的绑定和目标 IP",
                "Enter valid bind and destination IPs"
            )
        );
        Ok(config)
    }
}
impl Editor {
    pub(super) fn forwards(&self, cx: &Context<Dashboard>) -> Div {
        panel(cx)
            .child(caption(tr(
                "转发到虚拟网络中的目标地址。0.0.0.0 会在所有 IPv4 接口上监听。",
                "Forward to a virtual IP. Binding 0.0.0.0 listens on every IPv4 interface.",
            )))
            .children(self.forwards.iter().enumerate().map(|(i, p)| {
                v_flex()
                    .gap_2()
                    .pb_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .gap_2()
                            .child(format!("#{}", i + 1))
                            .child(dropdown(&p.proto))
                            .child(div().min_w_0().flex_1().child(Input::new(&p.comment)))
                            .child(
                                action(
                                    ("remove-forward", i),
                                    tr("删除", "Delete"),
                                    cx,
                                    move |this, _, _| {
                                        this.ed().forwards.remove(i);
                                    },
                                )
                                .small()
                                .ghost(),
                            ),
                    )
                    .child(
                        flow()
                            .child(field(tr("绑定 IP", "Bind IP"), Input::new(&p.bind)))
                            .child(field(
                                tr("绑定端口", "Bind port"),
                                Input::new(&p.local_port),
                            ))
                            .child(field(tr("目标 IP", "Destination IP"), Input::new(&p.dst)))
                            .child(field(
                                tr("目标端口", "Destination port"),
                                Input::new(&p.remote_port),
                            )),
                    )
            }))
            .child(
                action(
                    "new-forward",
                    tr("添加转发规则", "Add port forward"),
                    cx,
                    |this, w, cx| {
                        this.ed().forwards.push(Forward::new(
                            &PortForwardConfig {
                                proto: "tcp".into(),
                                bind_ip: "127.0.0.1".into(),
                                ..Default::default()
                            },
                            w,
                            cx,
                        ));
                    },
                )
                .icon(IconName::Plus),
            )
    }
}

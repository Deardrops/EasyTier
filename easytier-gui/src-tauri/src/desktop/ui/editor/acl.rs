use super::*;
use easytier::proto::acl::{
    Acl, AclV1, Action, Chain, ChainType, GroupIdentity, GroupInfo, Protocol, Rule,
};
use gpui_component::checkbox::Checkbox;
use std::collections::HashMap;

struct Group {
    // Keep references stable while renaming, including swaps of two names.
    key: String,
    name: Text,
    secret: Text,
}
struct ChainForm {
    chain: Chain,
    name: Text,
    description: Text,
    rules: Vec<RuleForm>,
}
struct RuleForm {
    rule: Rule,
    name: Text,
    description: Text,
    protocol: Choice,
    from: Text,
    to: Text,
    sport: Text,
    dport: Text,
    rate: Text,
    burst: Text,
    open: bool,
}
#[derive(Default)]
pub(super) struct Access {
    groups: Vec<Group>,
    members: Vec<String>,
    chains: Vec<ChainForm>,
    selected: Option<usize>,
    confirm: bool,
}
struct DragRule {
    chain: usize,
    index: usize,
}
struct Preview(String);
impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        panel(cx).child(self.0.clone())
    }
}
impl Dashboard {
    fn acl(&mut self) -> &mut Access {
        &mut self.ed().access
    }
    fn rule(&mut self, i: usize, j: usize) -> &mut RuleForm {
        &mut self.acl().chains[i].rules[j]
    }
}
fn group_toggle(names: &mut Vec<String>, key: &str, checked: bool) {
    names.retain(|n| n != key);
    if checked {
        names.push(key.to_owned());
    }
}
fn rename(names: &mut [String], map: &HashMap<String, String>) {
    for s in names {
        if let Some(n) = map.get(s) {
            s.clone_from(n);
        }
    }
}
fn policy(deny: bool) -> i32 {
    if deny {
        Action::Drop as i32
    } else {
        Action::Allow as i32
    }
}
// The core skips unparseable ranges. Reject them on both input paths so that a typo
// cannot silently turn a restricted rule into a wildcard.
pub(super) fn validate(config: &NetworkConfig) -> Result<()> {
    if let Some(acl) = config.acl.as_ref().and_then(|a| a.acl_v1.as_ref()) {
        for chain in &acl.chains {
            for (index, rule) in chain.rules.iter().enumerate() {
                validate_rule(rule)
                    .with_context(|| format!("ACL {} #{}", chain.name, index + 1))?;
            }
        }
    }
    Ok(())
}
fn validate_rule(rule: &Rule) -> Result<()> {
    for ip in rule.source_ips.iter().chain(&rule.destination_ips) {
        ip.parse::<cidr::IpCidr>()
            .with_context(|| format!("{} {ip}", tr("无效的 ACL 地址", "Invalid ACL address")))?;
    }
    for p in rule.source_ports.iter().chain(&rule.ports) {
        let (a, b) = p.split_once('-').unwrap_or((p, p));
        ensure!(
            matches!((a.trim().parse::<u16>(),b.trim().parse::<u16>()),(Ok(a),Ok(b)) if a<=b),
            "{} {p}",
            tr("无效的端口范围", "Invalid port range")
        );
    }
    Ok(())
}
const PROTOCOLS: [(&str, Protocol); 5] = [
    ("Any", Protocol::Any),
    ("TCP", Protocol::Tcp),
    ("UDP", Protocol::Udp),
    ("ICMP", Protocol::Icmp),
    ("ICMPv6", Protocol::IcmPv6),
];
impl RuleForm {
    fn new(rule: Rule, open: bool, w: &mut Window, cx: &mut App) -> Self {
        let proto = PROTOCOLS
            .iter()
            .find(|(_, p)| *p == rule.protocol())
            .map_or("Any", |p| p.0);
        Self {
            name: input(&rule.name, tr("规则名", "Rule name"), w, cx),
            description: input(&rule.description, tr("描述", "Description"), w, cx),
            protocol: choice(
                PROTOCOLS.iter().map(|(s, _)| s.to_string()).collect(),
                proto,
                w,
                cx,
            ),
            from: input(&rule.source_ips.join(", "), "10.0.0.0/8", w, cx),
            to: input(&rule.destination_ips.join(", "), "10.0.0.1/32", w, cx),
            sport: input(&rule.source_ports.join(", "), "1024-65535", w, cx),
            dport: input(&rule.ports.join(", "), "80, 443", w, cx),
            rate: input(&rule.rate_limit.to_string(), "0", w, cx),
            burst: input(&rule.burst_limit.to_string(), "0", w, cx),
            rule,
            open,
        }
    }
    fn collect(&self, names: &HashMap<String, String>, cx: &App) -> Result<Rule> {
        let mut r = self.rule.clone();
        r.name = value(&self.name, cx);
        r.description = value(&self.description, cx);
        let proto = chosen(&self.protocol, cx);
        r.protocol = PROTOCOLS
            .iter()
            .find(|(s, _)| *s == proto)
            .context("ACL protocol")?
            .1 as i32;
        r.source_ips = config::split_list(&value(&self.from, cx));
        r.destination_ips = config::split_list(&value(&self.to, cx));
        r.source_ports = config::split_list(&value(&self.sport, cx));
        r.ports = config::split_list(&value(&self.dport, cx));
        r.rate_limit = value(&self.rate, cx).parse()?;
        r.burst_limit = value(&self.burst, cx).parse()?;
        rename(&mut r.source_groups, names);
        rename(&mut r.destination_groups, names);
        Ok(r)
    }
}
impl ChainForm {
    fn new(mut chain: Chain, w: &mut Window, cx: &mut App) -> Self {
        let mut rules = std::mem::take(&mut chain.rules);
        rules.sort_by_key(|r| std::cmp::Reverse(r.priority));
        Self {
            name: input(&chain.name, tr("链名称", "Chain name"), w, cx),
            description: input(&chain.description, tr("描述", "Description"), w, cx),
            rules: rules
                .into_iter()
                .map(|r| RuleForm::new(r, false, w, cx))
                .collect(),
            chain,
        }
    }
    fn order(&mut self) {
        let n = self.rules.len();
        for (i, r) in self.rules.iter_mut().enumerate() {
            r.rule.priority = (n - i - 1) as u32;
        }
    }
    fn move_rule(&mut self, from: usize, to: usize) {
        if from != to && from < self.rules.len() && to < self.rules.len() {
            let r = self.rules.remove(from);
            self.rules.insert(to, r);
            self.order();
        }
    }
}
impl Access {
    pub(super) fn new(acl: Option<&Acl>, w: &mut Window, cx: &mut App) -> Self {
        let Some(a) = acl.and_then(|a| a.acl_v1.as_ref()) else {
            return Self::default();
        };
        let mut form = Self {
            selected: (!a.chains.is_empty()).then_some(0),
            chains: a
                .chains
                .iter()
                .cloned()
                .map(|c| ChainForm::new(c, w, cx))
                .collect(),
            ..Default::default()
        };
        if let Some(g) = &a.group {
            form.members = g.members.clone();
            for group in &g.declares {
                form.add_group(group, w, cx);
            }
        }
        form
    }
    fn add_group(&mut self, g: &GroupIdentity, w: &mut Window, cx: &mut App) {
        self.groups.push(Group {
            key: if g.group_name.is_empty() {
                Uuid::new_v4().to_string()
            } else {
                g.group_name.clone()
            },
            name: input(&g.group_name, tr("分组名", "Group name"), w, cx),
            secret: cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder(tr("分组密钥", "Group secret"))
                    .default_value(g.group_secret.clone())
            }),
        });
    }
    pub(super) fn apply(&self, cfg: &mut NetworkConfig, cx: &App) -> Result<()> {
        let mut group = GroupInfo {
            members: self.members.clone(),
            ..Default::default()
        };
        let mut names = HashMap::new();
        for g in &self.groups {
            let name = value(&g.name, cx);
            ensure!(
                !name.is_empty() && !names.values().any(|v| *v == name),
                "{}",
                tr(
                    "ACL 分组名称不能为空或重复",
                    "ACL group names must be unique and nonempty"
                )
            );
            names.insert(g.key.clone(), name.clone());
            group.declares.push(GroupIdentity {
                group_name: name,
                group_secret: g.secret.read(cx).value().to_string(),
            });
        }
        rename(&mut group.members, &names);
        if let Some(p) = &mut cfg.vpn_portal_config {
            for c in &mut p.clients {
                rename(&mut c.groups, &names);
            }
        }
        for c in &mut cfg.managed_credentials {
            rename(&mut c.groups, &names);
        }
        let mut acl = AclV1 {
            group: (!group.is_empty()).then_some(group),
            chains: vec![],
        };
        for c in &self.chains {
            let mut chain = c.chain.clone();
            chain.name = value(&c.name, cx);
            chain.description = value(&c.description, cx);
            for (i, f) in c.rules.iter().enumerate() {
                chain.rules.push(
                    f.collect(&names, cx)
                        .with_context(|| format!("ACL {} #{}", chain.name, i + 1))?,
                );
            }
            acl.chains.push(chain);
        }
        cfg.acl = (!acl.is_empty()).then_some(Acl { acl_v1: Some(acl) });
        Ok(())
    }
    fn group_view(&self, cx: &Context<Dashboard>) -> Div {
        let rows = self.groups.iter().enumerate().map(|(i, group)| {
            let key = group.key.clone();
            let member = Checkbox::new(("member", i))
                .label(tr("本机加入", "Member"))
                .checked(self.members.contains(&key))
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    group_toggle(&mut this.acl().members, &key, *checked);
                    cx.notify();
                }));
            let delete = action(
                ("del-group", i),
                tr("删除", "Delete"),
                cx,
                move |this, _, _| {
                    let editor = this.ed();
                    let acl = &mut editor.access;
                    let key = &acl.groups[i].key;
                    let in_rule = acl.chains.iter().flat_map(|c| &c.rules).any(|f| {
                        f.rule.source_groups.contains(key)
                            || f.rule.destination_groups.contains(key)
                    });
                    let in_device = editor
                        .config
                        .vpn_portal_config
                        .iter()
                        .flat_map(|p| &p.clients)
                        .any(|c| c.groups.contains(key));
                    let in_credential = editor
                        .config
                        .managed_credentials
                        .iter()
                        .any(|c| c.groups.contains(key));
                    if in_rule || in_device || in_credential {
                        this.error = Some(
                            tr(
                                "请先移除规则、设备或凭证对分组的引用",
                                "Remove references from rules, devices or credentials first",
                            )
                            .into(),
                        );
                        return;
                    }
                    acl.members.retain(|s| s != key);
                    acl.groups.remove(i);
                },
            );
            flow()
                .child(
                    div()
                        .min_w(px(120.))
                        .flex_1()
                        .child(Input::new(&group.name)),
                )
                .child(
                    div()
                        .min_w(px(146.))
                        .flex_1()
                        .child(Input::new(&group.secret).mask_toggle()),
                )
                .child(member)
                .child(delete.ghost().small())
        });
        v_flex()
            .gap_3()
            .child(caption(tr(
                "声明分组并勾选本机所属分组。重命名会同步更新引用。",
                "Declare groups and select memberships. Renaming updates references.",
            )))
            .children(rows)
            .child(
                action(
                    "group-add",
                    tr("添加分组", "Add group"),
                    cx,
                    |this, w, cx| this.acl().add_group(&GroupIdentity::default(), w, cx),
                )
                .small(),
            )
    }
    fn groups_for_rule(&self, i: usize, j: usize, source: bool, cx: &Context<Dashboard>) -> Div {
        let r = &self.chains[i].rules[j].rule;
        let selected = if source {
            &r.source_groups
        } else {
            &r.destination_groups
        };
        flow()
            .child(caption(if source {
                tr("源分组", "Source groups")
            } else {
                tr("目标分组", "Destination groups")
            }))
            .children(self.groups.iter().enumerate().map(|(k, g)| {
                let key = g.key.clone();
                Checkbox::new(SharedString::from(format!("group-{i}-{j}-{source}-{k}")))
                    .label(value(&g.name, cx))
                    .checked(selected.contains(&key))
                    .on_click(cx.listener(move |this, v: &bool, _, cx| {
                        let rule = &mut this.rule(i, j).rule;
                        group_toggle(
                            if source {
                                &mut rule.source_groups
                            } else {
                                &mut rule.destination_groups
                            },
                            &key,
                            *v,
                        );
                        cx.notify();
                    }))
            }))
    }
    fn rule_view(&self, i: usize, j: usize, f: &RuleForm, cx: &Context<Dashboard>) -> Div {
        let n = self.chains[i].rules.len();
        let name = value(&f.name, cx);
        let title = format!("≡  #{}   {}", j + 1, name);
        let header = h_flex()
            .gap_1()
            .child(
                div()
                    .id(("drag-rule", j))
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .cursor_pointer()
                    .child(title.clone())
                    .on_drag(DragRule { chain: i, index: j }, move |_, _, _, cx| {
                        cx.new(|_| Preview(title.clone()))
                    }),
            )
            .child(caption(if f.rule.action() == Action::Drop {
                tr("丢弃", "Drop")
            } else {
                tr("允许", "Allow")
            }))
            .child(
                action(("up", j), "↑", cx, move |t, _, _| {
                    t.acl().chains[i].move_rule(j, j.saturating_sub(1))
                })
                .small()
                .ghost()
                .disabled(j == 0),
            )
            .child(
                action(("down", j), "↓", cx, move |t, _, _| {
                    t.acl().chains[i].move_rule(j, j + 1)
                })
                .small()
                .ghost()
                .disabled(j + 1 >= n),
            )
            .child(
                action(
                    ("edit", j),
                    if f.open {
                        tr("收起", "Close")
                    } else {
                        tr("编辑", "Edit")
                    },
                    cx,
                    move |t, _, _| {
                        let r = t.rule(i, j);
                        r.open = !r.open;
                    },
                )
                .small(),
            )
            .child(
                action(("remove", j), tr("删除", "Delete"), cx, move |t, _, _| {
                    t.acl().chains[i].rules.remove(j);
                })
                .small()
                .ghost(),
            );
        v_flex()
            .gap_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_2()
            .child(
                div()
                    .id(("rule-target", j))
                    .on_drop(cx.listener(move |t, d: &DragRule, _, cx| {
                        if i == d.chain {
                            t.acl().chains[i].move_rule(d.index, j);
                            cx.notify();
                        }
                    }))
                    .child(header),
            )
            .when(f.open, |el| {
                el.child(
                    flow()
                        .child(field(tr("规则名称", "Rule name"), Input::new(&f.name)))
                        .child(field(tr("描述", "Description"), Input::new(&f.description))),
                )
                .child(
                    flow()
                        .child(dropdown(&f.protocol))
                        .child(toggle(
                            ("enabled", j),
                            tr("启用", "Enabled"),
                            f.rule.enabled,
                            cx,
                            move |t, v| t.rule(i, j).rule.enabled = v,
                        ))
                        .child(toggle(
                            ("drop", j),
                            tr("丢弃", "Drop"),
                            f.rule.action() == Action::Drop,
                            cx,
                            move |t, v| t.rule(i, j).rule.action = policy(v),
                        ))
                        .child(toggle(
                            ("stateful", j),
                            tr("状态跟踪", "Stateful"),
                            f.rule.stateful,
                            cx,
                            move |t, v| t.rule(i, j).rule.stateful = v,
                        )),
                )
                .child(caption(tr(
                    "多个地址或端口用逗号分隔，留空匹配全部。",
                    "Comma-separated IPs and ports. Empty matches all.",
                )))
                .child(
                    flow()
                        .child(field(tr("源地址", "Source IPs"), Input::new(&f.from)))
                        .child(field(tr("目标地址", "Destination IPs"), Input::new(&f.to))),
                )
                .child(
                    flow()
                        .child(field(tr("源端口", "Source ports"), Input::new(&f.sport)))
                        .child(field(
                            tr("目标端口", "Destination ports"),
                            Input::new(&f.dport),
                        )),
                )
                .child(
                    flow()
                        .child(field(
                            tr("速率 (包/秒)", "Rate (packets/s)"),
                            Input::new(&f.rate),
                        ))
                        .child(field(tr("突发上限", "Burst limit"), Input::new(&f.burst))),
                )
                .when(!self.groups.is_empty(), |el| {
                    el.child(self.groups_for_rule(i, j, true, cx))
                        .child(self.groups_for_rule(i, j, false, cx))
                })
            })
    }
    pub(super) fn render(&self, cx: &Context<Dashboard>) -> Div {
        let body = panel(cx)
            .child(caption(tr(
                "按方向添加规则链，拖动规则标题调整优先级。排在前面的规则优先匹配。",
                "Add a chain by direction. Drag rule titles to change priority. First match wins.",
            )))
            .child(
                flow().children(
                    [
                        (ChainType::Inbound, tr("+ 入站", "+ Inbound")),
                        (ChainType::Outbound, tr("+ 出站", "+ Outbound")),
                        (ChainType::Forward, tr("+ 转发", "+ Forward")),
                    ]
                    .into_iter()
                    .map(|(kind, label)| {
                        action(label, label, cx, move |t, w, cx| {
                            let a = t.acl();
                            a.selected = Some(a.chains.len());
                            a.confirm = false;
                            a.chains.push(ChainForm::new(
                                Chain {
                                    name: kind.as_str_name().into(),
                                    chain_type: kind as i32,
                                    enabled: true,
                                    default_action: Action::Allow as i32,
                                    ..Default::default()
                                },
                                w,
                                cx,
                            ));
                        })
                        .small()
                    }),
                ),
            )
            .child(
                flow()
                    .child(
                        action("groups", tr("分组", "Groups"), cx, |t, _, _| {
                            t.acl().selected = None;
                            t.acl().confirm = false;
                        })
                        .small()
                        .when(self.selected.is_none(), |b| b.primary()),
                    )
                    .children(self.chains.iter().enumerate().map(|(i, c)| {
                        action(
                            ("chain", i),
                            format!("{} · {}", i + 1, value(&c.name, cx)),
                            cx,
                            move |t, _, _| {
                                t.acl().selected = Some(i);
                                t.acl().confirm = false;
                            },
                        )
                        .small()
                        .when(self.selected == Some(i), |b| b.primary())
                    })),
            );
        let Some(i) = self.selected else {
            return body.child(self.group_view(cx));
        };
        let c = &self.chains[i];
        body.child(
            flow()
                .child(field(
                    c.chain.chain_type().as_str_name(),
                    Input::new(&c.name),
                ))
                .child(field(tr("描述", "Description"), Input::new(&c.description))),
        )
        .child(
            flow()
                .child(toggle(
                    "chain-enabled",
                    tr("启用链", "Enabled"),
                    c.chain.enabled,
                    cx,
                    move |t, v| t.acl().chains[i].chain.enabled = v,
                ))
                .child(toggle(
                    "default-deny",
                    tr("默认丢弃", "Default drop"),
                    c.chain.default_action() == Action::Drop,
                    cx,
                    move |t, v| t.acl().chains[i].chain.default_action = policy(v),
                ))
                .child(
                    action(
                        "delete-chain",
                        if self.confirm {
                            tr("确认删除", "Confirm delete")
                        } else {
                            tr("删除链", "Delete chain")
                        },
                        cx,
                        move |t, _, _| {
                            let a = t.acl();
                            if a.confirm {
                                a.chains.remove(i);
                                a.selected = None;
                            }
                            a.confirm = !a.confirm;
                        },
                    )
                    .small()
                    .when(self.confirm, |b| b.danger()),
                )
                .when(self.confirm, |el| {
                    el.child(
                        action("keep", tr("取消", "Cancel"), cx, |t, _, _| {
                            t.acl().confirm = false
                        })
                        .small(),
                    )
                }),
        )
        .child(
            action(
                "add-rule",
                tr("添加规则", "Add rule"),
                cx,
                move |t, w, cx| {
                    let c = &mut t.acl().chains[i];
                    c.rules.insert(
                        0,
                        RuleForm::new(
                            Rule {
                                enabled: true,
                                protocol: Protocol::Any as i32,
                                action: Action::Allow as i32,
                                ..Default::default()
                            },
                            true,
                            w,
                            cx,
                        ),
                    );
                    c.order();
                },
            )
            .small(),
        )
        .children(
            c.rules
                .iter()
                .enumerate()
                .map(|(j, f)| self.rule_view(i, j, f, cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{HashMap, Rule, group_toggle, rename, validate_rule};

    #[test]
    fn simultaneous_group_renames_preserve_membership() {
        let mut members = vec!["a".to_owned(), "b".to_owned()];
        let names = HashMap::from([("a".into(), "b".into()), ("b".into(), "a".into())]);
        rename(&mut members, &names);
        assert_eq!(members, ["b", "a"]);
        group_toggle(&mut members, "a", true);
        group_toggle(&mut members, "b", false);
        assert_eq!(members, ["a"]);
    }

    #[test]
    fn invalid_ranges_must_not_become_wildcards() {
        let mut rule = Rule {
            source_ips: vec!["10.0.0.0/8".into()],
            destination_ips: vec!["2001:db8::/32".into()],
            ports: vec!["443".into()],
            source_ports: vec!["1024-65535".into()],
            ..Default::default()
        };
        assert!(validate_rule(&rule).is_ok());
        rule.source_ips.push("10.0.0.1/8".into());
        assert!(validate_rule(&rule).is_err());
        rule.source_ips.clear();
        rule.destination_ips = vec!["10.0.0.256".into()];
        assert!(validate_rule(&rule).is_err());
        rule.destination_ips.clear();
        for bad in ["443-80", "90-", "65536", "1-2-3"] {
            rule.ports = vec![bad.into()];
            assert!(validate_rule(&rule).is_err());
        }
    }
}

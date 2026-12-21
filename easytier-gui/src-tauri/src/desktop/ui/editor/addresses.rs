use super::*;
use gpui_component::select::SelectEvent;

const PROTOCOLS: &[(&str, u16)] = &[
    ("tcp", 11010),
    ("udp", 11010),
    ("wg", 11011),
    ("ws", 11011),
    ("wss", 11012),
    ("quic", 11012),
    ("faketcp", 11013),
    ("http", 80),
    ("https", 443),
    ("txt", 0),
    ("srv", 0),
];

fn default_port(scheme: &str) -> Option<u16> {
    PROTOCOLS
        .iter()
        .find(|(p, _)| *p == scheme)
        .map(|(_, port)| *port)
}
// Keep explicitly chosen ports and omitted standard ports when switching transports.
fn switched_port(previous: Option<u16>, next: u16, value: &str) -> Option<String> {
    match (previous, next) {
        (_, 0) => Some(String::new()),
        (Some(0), _) if value.is_empty() => Some(next.to_string()),
        (Some(old), _) if value.parse::<u16>() == Ok(old) => Some(next.to_string()),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum List {
    Peer,
    Listen,
    Mapped,
}
impl List {
    fn title(self) -> &'static str {
        match self {
            Self::Peer => tr("对端地址", "Initial peers"),
            Self::Listen => tr("监听地址", "Listeners"),
            Self::Mapped => tr("映射监听地址", "Mapped listeners"),
        }
    }
    fn rows(self, e: &mut Editor) -> &mut Vec<Address> {
        match self {
            Self::Peer => &mut e.peers,
            Self::Listen => &mut e.listeners,
            Self::Mapped => &mut e.mapped,
        }
    }
}

pub(super) struct Address {
    protocol: Choice,
    host: Text,
    port: Text,
    path: Text,
    _change: Subscription,
    _paste: Subscription,
}

// Split the authority without URL normalization. A pinned peer's original URI, including
// omitted ports, escaping and query parameters, must survive an unrelated form edit.
fn parts(raw: &str) -> (&str, &str, &str, &str) {
    let (scheme, rest) = raw.split_once("://").unwrap_or(("tcp", raw));
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains([']', '@']) => (scheme, host, port, path),
        _ => (scheme, authority, "", path),
    }
}
fn compose(protocol: &str, host: &str, port: &str, path: &str, kind: List) -> Result<String> {
    let raw = if host.contains("://") {
        host.to_owned()
    } else {
        ensure!(
            !host.is_empty() && !host.contains(['/', '?', '#']),
            "{}",
            tr("请填写主机地址", "Enter a host")
        );
        let host = if host.parse::<std::net::Ipv6Addr>().is_ok() {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        let port = if port.is_empty() {
            String::new()
        } else {
            format!(":{port}")
        };
        let slash = if path.is_empty() || path.starts_with(['/', '?', '#']) {
            ""
        } else {
            "/"
        };
        format!("{protocol}://{host}{port}{slash}{path}")
    };
    let (scheme, _, port, _) = parts(&raw);
    let url = url::Url::parse(&raw)?;
    ensure!(
        url.host().is_some() && !raw.contains(char::is_whitespace),
        "{}",
        tr("地址无效", "Invalid address")
    );
    if !port.is_empty() {
        let p = port.parse::<u16>()?;
        ensure!(
            p != 0 || kind == List::Listen,
            "{}",
            tr("端口必须大于 0", "Port must be positive")
        );
    }
    if matches!(scheme, "txt" | "srv") {
        ensure!(
            port.is_empty(),
            "{}",
            tr("DNS 记录不接受端口", "DNS records do not take a port")
        );
    }
    if kind == List::Listen {
        ensure!(
            !matches!(scheme, "http" | "https" | "txt" | "srv"),
            "{}",
            tr("不能监听该协议", "Unsupported listener protocol")
        );
    }
    Ok(raw)
}
impl Address {
    fn new(raw: &str, kind: List, window: &mut Window, cx: &mut App) -> Self {
        let (proto, host, port, path) = parts(raw);
        let options = PROTOCOLS
            .iter()
            .filter(|(name, _)| {
                kind != List::Listen || !matches!(*name, "http" | "https" | "txt" | "srv")
            })
            .map(|(n, _)| n.to_string())
            .collect();
        let protocol = choice(options, proto, window, cx);
        let port = input(port, tr("默认", "Default"), window, cx);
        let target = port.clone();
        let previous = std::rc::Rc::new(std::cell::Cell::new(default_port(proto)));
        let last = previous.clone();
        let change = window.subscribe(
            &protocol,
            cx,
            move |_, event: &SelectEvent<SearchableVec<String>>, window, cx| {
                let SelectEvent::Confirm(Some(name)) = event else {
                    return;
                };
                let next = default_port(name);
                let old = last.replace(next);
                if let Some(updated) =
                    next.and_then(|port| switched_port(old, port, &value(&target, cx)))
                {
                    target.update(cx, |s, cx| s.set_value(updated, window, cx));
                }
            },
        );
        let host = input(host, tr("主机或完整 URL", "Host or URL"), window, cx);
        let path = input(path, tr("路径 / 参数", "Path / query"), window, cx);
        let (scheme, port_field, path_field) = (protocol.clone(), port.clone(), path.clone());
        let paste = window.subscribe(
            &host,
            cx,
            move |input, event: &gpui_component::input::InputEvent, w, cx| {
                if !matches!(event, gpui_component::input::InputEvent::Blur) {
                    return;
                }
                let raw = value(&input, cx);
                if !raw.contains("://") || compose("", &raw, "", "", kind).is_err() {
                    return;
                }
                let (proto, domain, number, suffix) = parts(&raw);
                let Some(default) = default_port(proto) else {
                    return;
                };
                previous.set(Some(default));
                scheme.update(cx, |s, cx| s.set_selected_value(&proto.to_owned(), w, cx));
                for (f, text) in [
                    (&input, domain),
                    (&port_field, number),
                    (&path_field, suffix),
                ] {
                    f.update(cx, |s, cx| s.set_value(text.to_owned(), w, cx));
                }
            },
        );
        Self {
            protocol,
            host,
            port,
            path,
            _change: change,
            _paste: paste,
        }
    }
    pub(super) fn list(urls: &[String], kind: List, w: &mut Window, cx: &mut App) -> Vec<Self> {
        urls.iter().map(|s| Self::new(s, kind, w, cx)).collect()
    }
    pub(super) fn read(rows: &[Self], kind: List, cx: &App) -> Result<Vec<String>> {
        rows.iter()
            .enumerate()
            .map(|(i, r)| {
                compose(
                    &chosen(&r.protocol, cx),
                    &value(&r.host, cx),
                    &value(&r.port, cx),
                    &value(&r.path, cx),
                    kind,
                )
                .with_context(|| format!("{} #{}", kind.title(), i + 1))
            })
            .collect()
    }
    pub(super) fn render(rows: &[Self], kind: List, cx: &Context<Dashboard>) -> Div {
        let key = kind.title();
        v_flex()
            .gap_2()
            .child(
                h_flex().justify_between().child(key).child(
                    action(key, tr("+ 添加", "+ Add"), cx, move |this, w, cx| {
                        let initial = if kind == List::Listen {
                            "tcp://0.0.0.0:11010"
                        } else {
                            "tcp://:11010"
                        };
                        kind.rows(this.ed())
                            .push(Address::new(initial, kind, w, cx));
                    })
                    .small(),
                ),
            )
            .when(!rows.is_empty(), |el| {
                el.child(
                    h_flex()
                        .gap_2()
                        .child(caption(tr("协议", "Protocol")).w(px(108.)))
                        .child(
                            caption(tr("主机或 URL", "Host or URL"))
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .child(caption(tr("端口", "Port")).w(px(78.)))
                        .child(caption(tr("路径 / 参数", "Path / query")).w(px(142.))),
                )
            })
            .children(rows.iter().enumerate().map(|(i, row)| {
                h_flex()
                    .gap_2()
                    .child(dropdown(&row.protocol))
                    .child(div().flex_1().min_w_0().child(Input::new(&row.host)))
                    .child(div().w(px(78.)).child(Input::new(&row.port)))
                    .child(div().w(px(112.)).child(Input::new(&row.path)))
                    .child(
                        action((key, i), "×", cx, move |this, _, _| {
                            kind.rows(this.ed()).remove(i);
                        })
                        .ghost()
                        .small()
                        .tooltip(tr("移除地址", "Remove address")),
                    )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{List, compose, parts, switched_port};
    #[test]
    fn switching_protocol_only_replaces_default_ports() {
        assert_eq!(
            switched_port(Some(11010), 11011, "11010").as_deref(),
            Some("11011")
        );
        assert_eq!(switched_port(Some(11010), 11011, "23456"), None);
        assert_eq!(switched_port(Some(11012), 11011, ""), None);
        assert_eq!(switched_port(Some(11012), 0, "23456").as_deref(), Some(""));
        assert_eq!(switched_port(Some(0), 11010, "").as_deref(), Some("11010"));
    }
    #[test]
    fn preserves_urls_and_checks_ports() {
        for raw in [
            "wss://example.org/path?a=1,2",
            "ws://[::1]:8080/p",
            "udp://[::]",
            "srv://_service._tcp.example.org",
            "tcp://10.0.0.2:11010",
        ] {
            let (scheme, host, port, path) = parts(raw);
            assert_eq!(compose(scheme, host, port, path, List::Peer).unwrap(), raw);
        }
        assert!(compose("tcp", "localhost", "65536", "", List::Peer).is_err());
        assert!(compose("srv", "example.org", "1", "", List::Listen).is_err());
    }
}

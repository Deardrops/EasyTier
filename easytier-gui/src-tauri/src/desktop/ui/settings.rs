use super::*;
use crate::desktop::{backend::ServiceAction, set_language};
use std::{
    net::{IpAddr, Ipv4Addr},
    path::Path,
};

const LEVELS: [&str; 5] = ["off", "warn", "info", "debug", "trace"];
pub(super) struct Preferences {
    mode: Mode,
    rpc: Text,
    service_rpc: Text,
    server: Text,
    bind: Text,
    listen: Text,
    config: Text,
    logs: Text,
    level: Choice,
    pub status: Option<&'static str>,
    uninstall: bool,
    autostart: bool,
    language: String,
    confirm: Option<(Settings, bool)>,
}
impl Preferences {
    pub fn new(settings: &Settings, dir: &Path, w: &mut Window, cx: &mut App) -> Self {
        let (config, logs) = settings.paths(dir);
        let default_rpc = "127.0.0.1:15999";
        let rpc = if settings.rpc.is_empty() {
            default_rpc
        } else {
            &settings.rpc
        };
        let level = if settings.service_level.is_empty() {
            "info"
        } else {
            &settings.service_level
        };
        Self {
            mode: settings.mode,
            rpc: input(rpc, "tcp://127.0.0.1:15999", w, cx),
            service_rpc: input(
                if settings.mode == Mode::Remote {
                    default_rpc
                } else {
                    rpc
                },
                default_rpc,
                w,
                cx,
            ),
            server: cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder(tr(
                        "可选，配置服务器 URL 或令牌",
                        "Optional server URL or token",
                    ))
                    .default_value(settings.config_server.clone())
            }),
            bind: input(
                &settings
                    .listen_ip
                    .unwrap_or_else(|| Ipv4Addr::LOCALHOST.into())
                    .to_string(),
                "127.0.0.1",
                w,
                cx,
            ),
            listen: input(
                &settings
                    .listen_port
                    .map(|p| p.to_string())
                    .unwrap_or_default(),
                tr("留空关闭 TCP 监听", "Leave empty to disable TCP"),
                w,
                cx,
            ),
            config: input(&config.to_string_lossy(), "config.d", w, cx),
            logs: input(&logs.to_string_lossy(), "logs", w, cx),
            level: choice(LEVELS.iter().map(|s| s.to_string()).collect(), level, w, cx),
            status: None,
            uninstall: false,
            autostart: false,
            confirm: None,
            language: std::fs::read_to_string(dir.join("language")).unwrap_or_default(),
        }
    }
    fn collect(&self, current: &Settings, cx: &App) -> anyhow::Result<Settings> {
        let mut settings = current.clone();
        settings.mode = self.mode;
        match self.mode {
            Mode::Normal => {
                settings.listen_port = match value(&self.listen, cx).as_str() {
                    "" => None,
                    p => Some(p.parse().map_err(|_| {
                        anyhow::anyhow!(
                            "{}",
                            tr("RPC 端口范围为 1–65535", "RPC port must be 1–65535")
                        )
                    })?),
                };
                let ip = value(&self.bind, cx);
                settings.listen_ip = if ip.is_empty() {
                    None
                } else {
                    Some(ip.parse::<IpAddr>()?)
                };
            }
            Mode::Service => {
                settings.rpc = value(&self.service_rpc, cx);
                settings.service_bind()?;
                settings.service_dir = value(&self.config, cx).into();
                settings.log_dir = value(&self.logs, cx).into();
                settings.service_level = chosen(&self.level, cx);
            }
            Mode::Remote => {
                settings.rpc = value(&self.rpc, cx);
                settings.address()?;
            }
        }
        if self.mode != Mode::Remote {
            settings.config_server = value(&self.server, cx);
        }
        Ok(settings)
    }
}
impl Dashboard {
    fn apply_settings(&mut self, install: bool, cx: &App) {
        let next = match self.preferences.collect(&self.settings, cx) {
            Ok(n) => n,
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };
        let public =
            next.mode == Mode::Normal && next.bind().is_some_and(|a| !a.ip().is_loopback());
        if install || public {
            if self.preferences.confirm.as_ref() != Some(&(next.clone(), install)) {
                self.preferences.confirm = Some((next, install));
                return;
            }
            self.preferences.confirm = None;
        }
        self.send(if install {
            Command::Install(next)
        } else {
            Command::Connect(next)
        });
    }
    fn mode(&mut self, mode: Mode, autostart: bool) {
        let p = &mut self.preferences;
        p.mode = mode;
        p.autostart = autostart;
        p.uninstall = false;
        p.confirm = None;
        if mode == Mode::Service {
            self.send(Command::Service(ServiceAction::Status));
        }
    }
    fn service_form(&self, cx: &Context<Self>) -> Div {
        let p = &self.preferences;
        v_flex()
            .gap_3()
            .child(field(
                tr("服务配置目录", "Service config directory"),
                Input::new(&p.config),
            ))
            .child(field(
                tr("服务日志目录", "Service log directory"),
                Input::new(&p.logs),
            ))
            .child(
                flow()
                    .child(field(
                        tr("RPC 监听地址", "RPC bind address"),
                        Input::new(&p.service_rpc),
                    ))
                    .child(field(
                        tr("服务启动日志级别", "Startup log level"),
                        dropdown(&p.level),
                    )),
            )
            .child(caption(format!(
                "{} · {}",
                tr("服务状态", "Service"),
                p.status.unwrap_or(tr("待查询", "Unknown"))
            )))
            .child(
                flow()
                    .gap_2()
                    .children(
                        [
                            (ServiceAction::Status, tr("查询状态", "Refresh")),
                            (ServiceAction::Start, tr("启动", "Start")),
                            (ServiceAction::Stop, tr("停止", "Stop")),
                        ]
                        .into_iter()
                        .map(|(op, label)| {
                            action(label, label, cx, move |t, _, _| {
                                t.send(Command::Service(op))
                            })
                            .disabled(self.busy)
                            .small()
                        }),
                    )
                    .child(
                        action(
                            "uninstall",
                            if p.uninstall {
                                tr("确认卸载", "Confirm uninstall")
                            } else {
                                tr("卸载", "Uninstall")
                            },
                            cx,
                            |t, _, _| {
                                if t.preferences.uninstall {
                                    t.send(Command::Service(ServiceAction::Uninstall));
                                }
                                t.preferences.uninstall = !t.preferences.uninstall;
                            },
                        )
                        .danger()
                        .disabled(self.busy)
                        .small(),
                    )
                    .when(p.uninstall, |el| {
                        el.child(
                            action("cancel-uninstall", tr("取消", "Cancel"), cx, |t, _, _| {
                                t.preferences.uninstall = false
                            })
                            .small(),
                        )
                    }),
            )
    }
    fn settings_tools(&self, cx: &Context<Self>) -> Div {
        let p = &self.preferences;
        let local_level = easytier::common::log::file_level();
        let active_level = if self.settings.mode == Mode::Normal {
            Some(local_level.as_str())
        } else {
            self.log_level.as_deref()
        };
        let logs = if self.settings.mode == Mode::Service {
            self.settings.paths(&self.dir).1
        } else {
            self.dir.join("logs")
        };
        let path = logs.display().to_string();
        panel(cx)
            .child(flow().child(caption(tr("日志级别", "Log level"))).children(
                LEVELS.into_iter().map(|level| {
                    action(level, level, cx, move |t, _, _| {
                        t.send(Command::LogLevel(level.into()))
                    })
                    .small()
                    .when(active_level == Some(level), |b| b.primary())
                    .disabled(self.busy || self.state.is_none() || self.offline.is_some())
                }),
            ))
            .child(caption(path.clone()))
            .child(
                flow()
                    .child(
                        action(
                            "logs",
                            tr("打开日志目录", "Open logs"),
                            cx,
                            move |_, _, cx| cx.reveal_path(&logs),
                        )
                        .small()
                        .icon(IconName::Folder),
                    )
                    .child(
                        action(
                            "copy-logs",
                            tr("复制路径", "Copy path"),
                            cx,
                            move |_, w, cx| copy(path.clone(), w, cx),
                        )
                        .small()
                        .icon(IconName::Copy),
                    ),
            )
            .child(
                flow().child(caption(tr("界面语言", "Language"))).children(
                    [
                        ("", tr("跟随系统", "System")),
                        ("zh-CN", "简体中文"),
                        ("en", "English"),
                    ]
                    .into_iter()
                    .map(|(locale, label)| {
                        action(label, label, cx, move |t, w, cx| {
                            if let Err(e) = std::fs::write(t.dir.join("language"), locale) {
                                t.error = Some(e.to_string());
                                return;
                            }
                            set_language(locale);
                            t.preferences.language = locale.to_string();
                            t.preferences.status = None;
                            t.preferences.server.update(cx, |s, cx| {
                                s.set_placeholder(
                                    tr(
                                        "可选，配置服务器 URL 或令牌",
                                        "Optional server URL or token",
                                    ),
                                    w,
                                    cx,
                                )
                            });
                            t.preferences.listen.update(cx, |s, cx| {
                                s.set_placeholder(
                                    tr("留空关闭 TCP 监听", "Leave empty to disable TCP"),
                                    w,
                                    cx,
                                )
                            });
                            if let Some(h) = &t.tray {
                                h.localize();
                            }
                            t.portal = None;
                            t.tab = Tab::Peers;
                            t.error = None;
                            cx.refresh_windows();
                        })
                        .small()
                        .when(p.language == locale, |b| b.primary())
                    }),
                ),
            )
            .child(
                flow()
                    .child(
                        action(
                            "about",
                            tr("关于 EasyTier", "About EasyTier"),
                            cx,
                            |t, window, cx| {
                                let logo = t.logo.clone();
                                window.open_dialog(cx, move |dialog, _, _| {
                                    let info = v_flex()
                                        .min_w_0()
                                        .flex_1()
                                        .gap_2()
                                        .child(format!("EasyTier {}", easytier::VERSION))
                                        .child(caption(tr(
                                            "开源的去中心化异地组网工具。",
                                            "Open-source decentralized virtual networking.",
                                        )))
                                        .child(caption("Rust · GPUI   /   LGPL-3.0"));
                                    dialog
                                        .title(tr("关于 EasyTier", "About EasyTier"))
                                        .w(px(410.))
                                        .child(
                                            h_flex()
                                                .gap_3()
                                                .child(img(logo.clone()).size(px(56.)))
                                                .child(info),
                                        )
                                });
                            },
                        )
                        .small(),
                    )
                    .child(
                        action(
                            "docs",
                            tr("使用文档", "Documentation"),
                            cx,
                            |_, _, cx| cx.open_url("https://easytier.cn/"),
                        )
                        .small()
                        .icon(IconName::ExternalLink),
                    )
                    .child(div().flex_1())
                    .child(
                        action(
                            "exit",
                            tr("退出 EasyTier", "Quit EasyTier"),
                            cx,
                            |t, _, _| t.send(Command::Quit),
                        )
                        .small()
                        .disabled(self.busy),
                    ),
            )
            .child(caption(format!("EasyTier {}", easytier::VERSION)))
    }
    pub(super) fn render_settings(&self, cx: &Context<Self>) -> Div {
        let p = &self.preferences;
        let service = p.mode == Mode::Service;
        let local_active = p.mode != Mode::Normal
            && self.settings.mode == Mode::Normal
            && self
                .state
                .as_ref()
                .is_some_and(|s| s.networks.iter().any(|n| n.running));
        let form = panel(cx)
            .child(
                flow()
                    .gap_2()
                    .children([Mode::Normal, Mode::Service, Mode::Remote].into_iter().map(|mode| {
                        action(mode.label(), mode.label(), cx, move |t, _, _| t.mode(mode, false))
                            .when(mode == p.mode, |b| b.primary())
                            .small()
                            .disabled(self.busy)
                    }))
                    .child(div().flex_1())
                    .child(
                        action("auto", tr("开机自启", "Autostart"), cx, |t, _, _| t.mode(Mode::Service, true))
                            .small()
                            .disabled(self.busy),
                    ),
            )
            .child(caption(match p.mode {
                Mode::Normal => tr(
                    "退出时断开本机网络，下次启动自动恢复。",
                    "Local networks stop on exit and resume on next launch.",
                ),
                Mode::Remote => tr(
                    "仅连接可信的 RPC 服务。本机和远程配置分开保存。",
                    "Connect only to a trusted RPC server. Remote profiles are kept separate.",
                ),
                Mode::Service if p.autostart => tr(
                    "安装并启动系统服务即可开机自启。退出界面后仍会运行。卸载服务可取消自启。",
                    "Install and start the service to run at boot. It stays active after exit. Uninstall to disable autostart.",
                ),
                Mode::Service => tr(
                    "修改服务参数后请更新服务。只连接不会修改服务。",
                    "Update the service to apply changes. Connect only leaves the service unchanged.",
                ),
            }))
            .child(match p.mode {
                Mode::Normal => flow()
                    .child(field(tr("RPC 监听 IP", "RPC bind IP"), Input::new(&p.bind)))
                    .child(field(tr("RPC 端口", "RPC port"), Input::new(&p.listen))),
                Mode::Service => self.service_form(cx),
                Mode::Remote => field(tr("远程 RPC 地址", "Remote RPC address"), Input::new(&p.rpc)),
            })
            .when(p.mode != Mode::Remote, |el| {
                el.child(field(tr("配置服务器", "Configuration server"), Input::new(&p.server).mask_toggle()))
                    .child(caption(tr(
                        "RPC 默认仅本机可访问。监听外部地址会允许其他主机管理网络，请限制防火墙来源。",
                        "RPC defaults to localhost. External listeners allow other hosts to manage networks. Restrict firewall access.",
                    )))
            })
            .when_some(self.state.as_ref().and_then(|s| s.web_connected), |el, online| {
                el.child(caption(if online {
                    tr("配置服务器已连接", "Configuration server connected")
                } else {
                    tr("配置服务器连接中", "Connecting to configuration server")
                }))
            })
            .when(local_active, |el| {
                el.child(caption(tr("连接将断开正在运行的本机网络。", "Connecting stops active local networks.")).text_color(cx.theme().warning))
            })
            .when_some(p.confirm.as_ref(), |el, (settings, install)| {
                let listen = if *install {
                    settings.rpc.clone()
                } else {
                    settings.bind().unwrap().to_string()
                };
                el.child(
                    caption(format!(
                        "{}   {listen}",
                        if *install {
                            tr(
                                "确认安装或更新并重启服务？将应用上面的配置服务器和 RPC 地址。",
                                "Install or update and restart the service with this configuration server and RPC address?",
                            )
                        } else {
                            tr("确认在外部地址开放管理端口？", "Expose the management port on this address?")
                        }
                    ))
                    .text_color(cx.theme().warning),
                )
            })
            .child(
                flow()
                    .justify_end()
                    .when(p.confirm.is_some(), |el| {
                        el.child(action("cancel", tr("取消", "Cancel"), cx, |t, _, _| t.preferences.confirm = None).small())
                    })
                    .when(service, |el| {
                        el.child(
                            action(
                                "install",
                                if p.confirm.is_some() {
                                    tr("确认并启动", "Confirm and start")
                                } else {
                                    tr("安装或更新并启动", "Install / update and start")
                                },
                                cx,
                                |t, _, cx| t.apply_settings(true, cx),
                            )
                            .primary()
                            .disabled(self.busy),
                        )
                    })
                    .child(
                        action(
                            "connect",
                            if service {
                                tr("仅连接", "Connect only")
                            } else if p.confirm.is_some() {
                                tr("确认并连接", "Confirm and connect")
                            } else {
                                tr("保存并连接", "Save and connect")
                            },
                            cx,
                            |t, _, cx| t.apply_settings(false, cx),
                        )
                        .when(!service, |b| b.primary())
                        .disabled(self.busy),
                    ),
            );
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .child(heading(tr("连接与设置", "Settings")))
                    .child(
                        action("back", tr("返回", "Back"), cx, |t, _, _| {
                            t.page = Page::Overview;
                            t.error = None;
                        })
                        .icon(IconName::ArrowLeft)
                        .disabled(self.busy),
                    ),
            )
            .child(
                v_flex()
                    .id("settings-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_3()
                    .child(form)
                    .child(self.settings_tools(cx)),
            )
    }
}

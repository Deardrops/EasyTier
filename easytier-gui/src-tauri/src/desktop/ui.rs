mod editor;
mod overview;
mod portal;
mod settings;
mod traffic;

use super::{
    backend::{Command, Event, Mode, Network, Settings, Snapshot},
    config, tr, tray,
};
use editor::Editor;
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputState},
    notification::Notification,
    select::{SearchableVec, Select, SelectState},
    switch::Switch,
    v_flex,
};
use portal::Portal;
use settings::Preferences;
use std::{path::PathBuf, sync::Arc};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use uuid::Uuid;

type Text = Entity<InputState>;
type Choice = Entity<SelectState<SearchableVec<String>>>;

fn choice(mut options: Vec<String>, selected: &str, window: &mut Window, cx: &mut App) -> Choice {
    let value = selected.to_owned();
    if !options.contains(&value) {
        options.push(value.clone());
    }
    cx.new(|cx| {
        let mut state =
            SelectState::new(SearchableVec::new(options), None, window, cx).searchable(true);
        state.set_selected_value(&value, window, cx);
        state
    })
}
// Select's focus wrapper fills its parent, so give it a bounded slot in wrapping rows.
fn dropdown(state: &Choice) -> Div {
    div()
        .flex_none()
        .w(px(108.))
        .h(px(32.))
        .child(Select::new(state))
}
fn value(input: &Text, cx: &App) -> String {
    input.read(cx).value().trim().to_owned()
}
fn chosen(input: &Choice, cx: &App) -> String {
    input.read(cx).selected_value().cloned().unwrap_or_default()
}
fn flow() -> Div {
    h_flex().flex_wrap().gap_3()
}
fn caption(text: impl Into<SharedString>) -> Div {
    div().opacity(0.76).text_size(px(13.)).child(text.into())
}
fn success(window: &mut Window, cx: &mut App, message: impl Into<SharedString>) {
    window.push_notification(Notification::success(message), cx);
}
fn copy(text: String, window: &mut Window, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    success(window, cx, tr("已复制", "Copied"));
}
fn toggle(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    cx: &Context<Dashboard>,
    f: impl Fn(&mut Dashboard, bool) + 'static,
) -> Switch {
    Switch::new(id)
        .label(label.into())
        .checked(checked)
        .on_click(cx.listener(move |this, v: &bool, _, cx| {
            f(this, *v);
            cx.notify()
        }))
}
fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(23.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}
fn dot(color: Hsla) -> Div {
    div().size(px(8.)).rounded_full().flex_none().bg(color)
}
fn panel(cx: &App) -> Div {
    v_flex()
        .gap_3()
        .p_4()
        .flex_none()
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .rounded_lg()
}
fn field(label: impl Into<SharedString>, input: impl IntoElement) -> Div {
    v_flex()
        .gap_1()
        .flex_1()
        .min_w(px(154.))
        .child(div().font_weight(FontWeight::MEDIUM).child(label.into()))
        .child(input)
}
fn input(value: &str, hint: &'static str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(hint)
            .default_value(value.to_owned())
    })
}
fn action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    cx: &Context<Dashboard>,
    handler: impl Fn(&mut Dashboard, &mut Window, &mut Context<Dashboard>) + 'static,
) -> Button {
    Button::new(id)
        .label(label)
        .on_click(cx.listener(move |this, _, window, cx| {
            handler(this, window, cx);
            cx.notify();
        }))
}

#[derive(PartialEq, Eq)]
enum Page {
    Overview,
    Editor,
    Settings,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Peers,
    Routes,
    Events,
    Portal,
}

pub(super) struct Dashboard {
    commands: UnboundedSender<Command>,
    settings: Settings,
    dir: PathBuf,
    logo: Arc<Image>,
    page: Page,
    tab: Tab,
    state: Option<Snapshot>,
    selected: Option<Uuid>,
    editor: Option<Editor>,
    preferences: Preferences,
    portal: Option<Portal>,
    busy: bool,
    error: Option<String>,
    offline: Option<String>,
    confirm_delete: Option<Uuid>,
    traffic: traffic::Traffic,
    expanded: bool,
    compact: bool,
    tray: Option<tray::Handle>,
    hidden: bool,
    log_level: Option<String>,
}

impl Dashboard {
    pub(super) fn new(
        commands: UnboundedSender<Command>,
        mut updates: UnboundedReceiver<Event>,
        settings: Settings,
        dir: PathBuf,
        tray: Option<tray::Handle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = updates.recv().await {
                if this
                    .update_in(cx, |this, window, cx| this.receive(event, window, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        let preferences = Preferences::new(&settings, &dir, window, cx);
        Self {
            commands,
            settings,
            dir,
            preferences,
            portal: None,
            logo: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../icons/128x128.png").to_vec(),
            )),
            page: Page::Overview,
            tab: Tab::Peers,
            state: None,
            selected: None,
            editor: None,
            busy: true,
            error: None,
            offline: None,
            confirm_delete: None,
            traffic: Default::default(),
            expanded: false,
            compact: false,
            tray,
            hidden: false,
            log_level: None,
        }
    }

    fn send(&mut self, command: Command) {
        if self.busy {
            return;
        }
        self.error = None;
        self.confirm_delete = None;
        if self.commands.send(command).is_ok() {
            self.busy = true;
        } else {
            self.error = Some(
                tr(
                    "管理任务已退出，请重启 EasyTier",
                    "Management task stopped. Restart EasyTier.",
                )
                .into(),
            );
        }
    }

    fn receive(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Connected(settings, selected) => {
                if self.page == Page::Settings {
                    success(window, cx, tr("已连接", "Connected"));
                }
                self.settings = settings;
                self.page = Page::Overview;
                self.state = None;
                self.tab = Tab::Peers;
                self.portal = None;
                self.traffic = Default::default();
                self.log_level = None;
                self.selected = selected;
                self.offline = None;
            }
            Event::Snapshot(state) => {
                self.offline = None;
                if !state.networks.iter().any(|n| Some(n.id) == self.selected) {
                    self.tab = Tab::Peers;
                    self.selected = state.networks.first().map(|n| n.id);
                    self.confirm_delete = None;
                }
                if !state
                    .networks
                    .iter()
                    .any(|n| Some(n.id) == self.selected && n.running)
                {
                    self.portal = None;
                    self.tab = Tab::Peers;
                }
                let current = state.networks.iter().find(|n| Some(n.id) == self.selected);
                self.traffic.sample(current);
                if self.tab == Tab::Portal
                    && self.page == Page::Overview
                    && !self.busy
                    && let Some(id) = self.selected
                    && let Some(p) = &mut self.portal
                    && p.refresh_due()
                {
                    let _ = self.commands.send(Command::RefreshPortal(id));
                }
                self.state = Some(state);
            }
            Event::Editor(config) => self.edit(*config, false, window, cx),
            Event::Export(text) => self.export_text(text, "easytier.toml", window, cx),
            Event::Feedback(msg) => success(window, cx, msg),
            Event::LogLevel(level) => {
                self.log_level = Some(level);
                success(window, cx, tr("日志级别已更新", "Log level updated"));
            }
            Event::Saved(id) => {
                success(window, cx, tr("配置已保存", "Configuration saved"));
                self.portal = None;
                self.selected = Some(id);
                self.editor = None;
                self.page = Page::Overview;
                self.tab = Tab::Peers;
            }
            Event::Portal(id, data) => {
                if self.selected == Some(id) && (self.tab == Tab::Portal || !data.background) {
                    if let Some(p) = &mut self.portal {
                        p.update(*data, window, cx);
                    } else {
                        self.portal = Some(Portal::new(*data, window, cx));
                    }
                    self.tab = Tab::Portal;
                }
            }
            Event::Service(status) => self.preferences.status = Some(status),
            Event::Done => self.busy = false,
            Event::Disconnected(message) => self.offline = Some(message),
            Event::Failure(message) => {
                self.error = Some(message);
                if self.state.is_none() {
                    self.page = Page::Settings;
                }
            }
            Event::Show => self.show(window, cx),
            Event::Toggle => {
                if self.hidden {
                    self.show(window, cx);
                } else {
                    self.hide(window, cx);
                }
            }
            Event::Quit => {
                cx.quit();
                return;
            }
        }
        cx.notify();
    }

    pub(super) fn hide(&mut self, window: &mut Window, cx: &mut App) {
        if self.tray.as_ref().is_some_and(tray::Handle::available) {
            tray::set_visible(false, window, cx);
            self.hidden = true;
        } else {
            let _ = self.commands.send(Command::Quit);
        }
    }
    fn show(&mut self, window: &mut Window, cx: &mut App) {
        tray::set_visible(true, window, cx);
        self.hidden = false;
    }
    fn select(&mut self, id: Uuid) {
        self.portal = None;
        self.expanded = false;
        if self.busy || self.page == Page::Editor {
            return;
        }
        self.page = Page::Overview;
        self.selected = Some(id);
        self.tab = Tab::Peers;
        self.portal = None;
        self.send(Command::Select(id));
    }

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let networks = self
            .state
            .as_ref()
            .map(|s| s.networks.as_slice())
            .unwrap_or_default();
        let disabled = self.busy || self.page == Page::Editor;
        let online = self.state.is_some() && self.offline.is_none();
        v_flex()
            .w(px(if self.compact { 162. } else { 212. }))
            .h_full()
            .flex_none()
            .bg(cx.theme().background)
            .border_r_1()
            .border_color(cx.theme().border)
            .p_3()
            .gap_4()
            .child(
                h_flex()
                    .gap_2()
                    .py_2()
                    .child(img(self.logo.clone()).size(px(28.)))
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::BOLD)
                            .child("EasyTier"),
                    ),
            )
            .child(
                action(
                    "new",
                    tr("新建网络", "New network"),
                    cx,
                    |this, window, cx| this.edit(config::new_network(), true, window, cx),
                )
                .icon(IconName::Plus)
                .primary()
                .w_full()
                .disabled(disabled || !online),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(caption(tr("我的网络", "Networks")))
                    .child(caption(networks.len().to_string())),
            )
            .child(
                v_flex()
                    .id("networks")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .gap_1()
                    .children(networks.iter().map(|net| {
                        let id = net.id;
                        let active = self.selected == Some(id) && self.page == Page::Overview;
                        let ip = net
                            .info
                            .as_ref()
                            .and_then(|i| i.my_node_info.as_ref())
                            .and_then(|n| n.virtual_ipv4.as_ref());
                        let detail = match ip {
                            Some(ip) => ip.to_string(),
                            None if net.running => tr("运行中", "Running").into(),
                            _ => tr("已停止", "Stopped").into(),
                        };
                        h_flex()
                            .id(SharedString::from(id.to_string()))
                            .rounded_md()
                            .px_3()
                            .py_2()
                            .gap_3()
                            .flex_none()
                            .when(active, |el| {
                                el.bg(cx.theme().accent).text_color(cx.theme().primary)
                            })
                            .when(!disabled, |el| {
                                el.cursor_pointer()
                                    .hover(|el| el.bg(cx.theme().accent))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select(id);
                                        cx.notify();
                                    }))
                            })
                            .child(dot(if net.running {
                                cx.theme().success
                            } else {
                                cx.theme().muted_foreground
                            }))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(net.meta.network_name.clone()),
                                    )
                                    .child(caption(detail).truncate()),
                            )
                    })),
            )
            .child(
                v_flex()
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .pt_3()
                    .child(
                        action(
                            "settings",
                            tr("连接与设置", "Settings"),
                            cx,
                            |this, window, cx| {
                                this.preferences =
                                    Preferences::new(&this.settings, &this.dir, window, cx);
                                this.page = Page::Settings;
                                this.confirm_delete = None;
                            },
                        )
                        .icon(IconName::Settings)
                        .ghost()
                        .disabled(disabled),
                    )
                    .child(
                        h_flex()
                            .px_1()
                            .gap_2()
                            .child(dot(if online {
                                cx.theme().success
                            } else {
                                cx.theme().warning
                            }))
                            .child(
                                caption(format!(
                                    "{} · {}",
                                    self.settings.mode.label(),
                                    if online {
                                        tr("已连接", "Connected")
                                    } else if self.busy {
                                        tr("连接中", "Connecting")
                                    } else {
                                        tr("未连接", "Offline")
                                    }
                                ))
                                .min_w_0()
                                .truncate(),
                            )
                            .when(!self.compact, |el| {
                                el.child(div().flex_1())
                                    .child(caption(env!("CARGO_PKG_VERSION")))
                            }),
                    ),
            )
    }

    fn empty(&self, cx: &Context<Self>) -> Div {
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_4()
            .child(img(self.logo.clone()).size(px(72.)))
            .child(heading(if self.busy {
                tr("正在连接 EasyTier", "Connecting to EasyTier")
            } else {
                tr("连接你的第一张网络", "Join your first network")
            }))
            .when(!self.busy, |el| {
                el.child(caption(tr(
                    "填写网络名称与密钥，或粘贴已有的 TOML 配置。",
                    "Enter a network name and secret or paste an existing TOML file.",
                )))
                .child(
                    action(
                        "first",
                        tr("新建网络", "New network"),
                        cx,
                        |this, window, cx| this.edit(config::new_network(), true, window, cx),
                    )
                    .primary()
                    .icon(IconName::Plus)
                    .disabled(self.state.is_none()),
                )
            })
    }
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.compact = window.viewport_size().width < px(920.);
        let current = self
            .state
            .as_ref()
            .and_then(|s| s.networks.iter().find(|n| Some(n.id) == self.selected));
        let warning = self.state.as_ref().and_then(|s| s.warning.as_ref());
        let content = match self.page {
            Page::Editor => self.render_editor(cx),
            Page::Settings => self.render_settings(cx),
            Page::Overview => match current {
                Some(net) => self.overview(net, cx),
                None => self.empty(cx),
            },
        };
        div()
            .flex()
            .size_full()
            .bg(cx.theme().muted)
            .text_color(cx.theme().foreground)
            .text_size(px(14.))
            .child(self.sidebar(cx))
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .p(if self.compact { px(12.) } else { px(20.) })
                    .gap_3()
                    .when_some(
                        self.error.as_ref().or(self.offline.as_ref()).or(warning),
                        |el, message| {
                            el.child(
                                h_flex()
                                    .gap_3()
                                    .rounded_md()
                                    .p_3()
                                    .bg(cx.theme().danger.opacity(0.10))
                                    .text_color(cx.theme().danger)
                                    .child(Icon::new(IconName::TriangleAlert))
                                    .child(
                                        div()
                                            .id("error")
                                            .flex_1()
                                            .min_w_0()
                                            .max_h(px(82.))
                                            .overflow_y_scroll()
                                            .child(message.clone()),
                                    )
                                    .when(
                                        self.offline.is_some()
                                            && self.settings.mode != Mode::Normal,
                                        |el| {
                                            el.child(
                                                action(
                                                    "reconnect",
                                                    tr("重新连接", "Reconnect"),
                                                    cx,
                                                    |this, _, _| {
                                                        this.send(Command::Connect(
                                                            this.settings.clone(),
                                                        ));
                                                    },
                                                )
                                                .small()
                                                .disabled(self.busy || self.page == Page::Editor),
                                            )
                                        },
                                    )
                                    .when(self.error.is_some(), |el| {
                                        el.child(
                                            action("dismiss", "", cx, |this, _, _| {
                                                this.error = None
                                            })
                                            .icon(IconName::Close)
                                            .ghost()
                                            .small(),
                                        )
                                    }),
                            )
                        },
                    )
                    .child(content),
            )
            .children(gpui_component::Root::render_dialog_layer(window, cx))
            .children(gpui_component::Root::render_notification_layer(window, cx))
    }
}

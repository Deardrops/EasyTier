use super::{
    backend::{Command, Event},
    tr,
};
use gpui::{App, Window};
use tokio::sync::mpsc::UnboundedSender;

pub struct Tray {
    pub commands: UnboundedSender<Command>,
    pub events: UnboundedSender<Event>,
}

impl Tray {
    fn toggle(&self) {
        let _ = self.events.send(Event::Toggle);
    }
    fn quit(&self) {
        let _ = self.commands.send(Command::Quit);
    }
}

fn icon() -> Vec<u8> {
    image::load_from_memory(include_bytes!("../../icons/32x32.png"))
        .expect("bundled tray icon")
        .into_rgba8()
        .into_raw()
}

#[cfg(target_os = "linux")]
impl ksni::Tray for Tray {
    fn id(&self) -> String {
        env!("CARGO_PKG_NAME").into()
    }
    fn title(&self) -> String {
        "EasyTier".into()
    }
    fn activate(&mut self, _: i32, _: i32) {
        self.toggle();
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let mut data = icon();
        for pixel in data.chunks_exact_mut(4) {
            pixel.rotate_right(1);
        }
        vec![ksni::Icon {
            width: 32,
            height: 32,
            data,
        }]
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: tr("显示 / 隐藏", "Show / Hide").into(),
                activate: Box::new(|this: &mut Self| this.toggle()),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: tr("退出", "Exit").into(),
                activate: Box::new(|this: &mut Self| this.quit()),
                ..Default::default()
            }
            .into(),
        ]
    }
}

#[cfg(target_os = "linux")]
pub struct Handle(ksni::Handle<Tray>);
#[cfg(target_os = "linux")]
impl Handle {
    pub fn available(&self) -> bool {
        !self.0.is_closed()
    }
    pub fn localize(&self) {
        tokio::runtime::Handle::current().block_on(self.0.update(|_| ()));
    }
}
#[cfg(target_os = "linux")]
pub fn install(tray: Tray) -> anyhow::Result<Handle> {
    use ksni::TrayMethods;
    Ok(Handle(
        tokio::runtime::Handle::current().block_on(tray.spawn())?,
    ))
}
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub struct Handle {
    _icon: tray_icon::TrayIcon,
    toggle: tray_icon::menu::MenuItem,
    exit: tray_icon::menu::MenuItem,
}
#[cfg(any(target_os = "windows", target_os = "macos"))]
impl Handle {
    pub fn available(&self) -> bool {
        true
    }
    pub fn localize(&self) {
        self.toggle.set_text(tr("显示 / 隐藏", "Show / Hide"));
        self.exit.set_text(tr("退出", "Exit"));
    }
}
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn install(tray: Tray) -> anyhow::Result<Handle> {
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem},
    };
    let menu = Menu::new();
    let toggle = MenuItem::with_id("toggle", tr("显示 / 隐藏", "Show / Hide"), true, None);
    let exit = MenuItem::with_id("quit", tr("退出", "Exit"), true, None);
    menu.append_items(&[&toggle, &exit])?;
    let builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_icon(Icon::from_rgba(icon(), 32, 32)?);
    #[cfg(target_os = "windows")]
    let builder = builder.with_tooltip(concat!("EasyTier ", env!("CARGO_PKG_VERSION")));
    let icon = builder.build()?;
    let events = tray.events.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = events.send(Event::Toggle);
        }
    }));
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| match event.id.0.as_str() {
        "toggle" => tray.toggle(),
        "quit" => tray.quit(),
        _ => (),
    }));
    Ok(Handle {
        _icon: icon,
        toggle,
        exit,
    })
}

// GPUI 0.2.2 leaves X11Window::window_handle unimplemented. Locate our one top-level
// window by PID and WM_CLASS, including withdrawn windows absent from the WM client list.
#[cfg(target_os = "linux")]
fn x11_visibility(show: bool) -> anyhow::Result<()> {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt},
    };
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let pid = conn.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
    let clients = conn.intern_atom(false, b"_NET_CLIENT_LIST")?.reply()?.atom;
    let managed = conn
        .get_property(false, root, clients, AtomEnum::WINDOW, 0, u32::MAX)?
        .reply()?;
    let children = conn.query_tree(root)?.reply()?.children;
    for id in managed.value32().into_iter().flatten().chain(children) {
        let Ok(owner) = conn
            .get_property(false, id, pid, AtomEnum::CARDINAL, 0, 1)?
            .reply()
        else {
            continue;
        };
        if owner.value32().and_then(|mut p| p.next()) != Some(std::process::id()) {
            continue;
        }
        let class = conn
            .get_property(false, id, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 128)?
            .reply()?;
        if !class.value.starts_with(b"com.kkrainbow.easytier\0") {
            continue;
        }
        if show {
            conn.map_window(id)?.check()?;
        } else {
            conn.unmap_window(id)?.check()?;
        }
        return Ok(());
    }
    anyhow::bail!("EasyTier X11 window not found")
}

pub fn set_visible(show: bool, window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "windows")]
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[cfg(target_os = "windows")]
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(raw) = handle.as_raw()
    {
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{SW_HIDE, SW_RESTORE, ShowWindow},
        };
        // SAFETY: The handle is borrowed from the live window on its owning thread.
        unsafe {
            let _ = ShowWindow(
                HWND(raw.hwnd.get() as _),
                if show { SW_RESTORE } else { SW_HIDE },
            );
        }
    }
    #[cfg(target_os = "linux")]
    if (gpui::guess_compositor() != "X11" || x11_visibility(show).is_err()) && !show {
        window.minimize_window();
    }
    #[cfg(target_os = "macos")]
    if !show {
        cx.hide();
    }
    if show {
        cx.activate(true);
        window.activate_window();
        window.refresh();
    }
}

# GUI for EasyTier

## Desktop

The Windows, macOS and Linux binary renders the desktop window with GPUI. Run these commands from the workspace root.

```sh
cargo run --locked -p easytier-gui
cargo test --locked -p easytier-gui --bin easytier-gui
cargo build --locked --release -p easytier-gui
```

See [the build guide](../CONTRIBUTING.md) for OS packages. On Linux, use a Wayland or X11 session with a Vulkan driver and fonts for Chinese text. Local networks that create a TUN device need network administration privileges. You can also manage a running EasyTier service over TCP from an unprivileged desktop session.

- **Local / 本机** runs EasyTier inside the GUI over an in-process Ring tunnel. Leave the RPC port empty to disable TCP. If you set a port, the bind IP defaults to loopback. An external bind address lets other hosts manage networks. Restrict access with a firewall. Quitting stops local instances and remembers which ones to restart.
- **Remote / 远程** connects to a trusted TCP RPC endpoint. Each endpoint has its own saved networks. The UI respects read-only and deletion restrictions.
- **Service / 系统服务** lets administrators choose the configuration directory, log directory, startup log level, RPC address and configuration server. Confirm **Install / update and start** to apply changes and enable startup at boot. **Connect only** leaves the installed service unchanged. The service keeps running after the GUI exits.

### Using the desktop client

Create a network with a shared secret or an administrator-issued credential. In the address rows, paste a complete URL into the host field and press Tab to split the protocol, host, port and path. The advanced settings include routing, rate limits, SOCKS5 and WireGuard. Use **Forwarding** for port mappings. In **ACL**, declare groups, add inbound, outbound or forwarding chains, and drag rule titles to change their order. The first matching rule wins.

Start a network to inspect traffic, peers, routes and events. Expand **Node details** to view local addresses, public addresses and listeners. To provision a WireGuard device, use a nonempty network secret, enable the portal, start the network and add a device in **VPN portal**. Check the endpoint before scanning or downloading. QR codes are generated locally and contain the device private key.

The window follows the system appearance. Select English, Simplified Chinese or the system language in **Settings**. When a tray is available, closing the window keeps EasyTier running. The tray or a second launch brings it back. On Wayland, closing minimizes the window and the compositor controls activation. Use **Quit EasyTier** to exit.

Opening the executable with arguments still launches the EasyTier core CLI. Desktop release packaging uses the existing Tauri bundler and signing workflow. Only mobile targets run the Vue frontend build.

### Moving configurations from the WebView

Copy the TOML from the old GUI. In the native application, choose **新建网络 → TOML**, replace the text or select **从文件导入**, then choose **仅保存** or **保存并启动**. Each new network gets a fresh instance ID. Editing an existing network retains its ID. The native application leaves WebView storage untouched.

Profiles and connection settings contain secrets. The GUI stores them under `com.kkrainbow.easytier` in the platform data directory (`$XDG_DATA_HOME` or `~/.local/share` on Linux). Keep this directory and exported configurations private.

## Android

```sh
npm install -g pnpm
pnpm install
pnpm --filter tauri-plugin-vpnservice-api build
```

Need to install android SDK / emulator / NDK / Java (easy with android studio)

```
# For ArchLinux
sudo pacman -Sy sdkmanager
sudo sdkmanager --install platform-tools platforms\;android-34 ndk\;r26 build-tools
export PATH=/opt/android-sdk/platform-tools:$PATH
export ANDROID_HOME=/opt/android-sdk/
export NDK_HOME=/opt/android-sdk/ndk/26.0.10792818/
rustup target add aarch64-linux-android

install java 20
```

Java version depend on gradle version specified in (easytier-gui\src-tauri\gen\android\build.gradle.kts)

See [Gradle compatibility matrix](https://docs.gradle.org/current/userguide/compatibility.html) for detail .

```
pnpm install
pnpm tauri android init
pnpm tauri android build
```

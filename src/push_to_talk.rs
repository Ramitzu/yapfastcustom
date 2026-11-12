//! The push-to-talk key, held in any app: through the GlobalShortcuts portal
//! on Wayland, XInput 2's raw key events on X11, and a low-level keyboard or
//! mouse hook on Windows. Where none of these works, the key works while
//! Yapfast's window has the focus, and settings say so. Each tells
//! [`yapfast_core::push_to_talk::hold`] when the key goes down or comes up.
use std::sync::{
    Arc, LazyLock, Mutex,
    atomic::{AtomicBool, Ordering},
};

mod matcher;

use serde::{Deserialize, Serialize};
use slint::winit_030::winit::{
    event::{ElementState, KeyEvent, WindowEvent},
    keyboard::{Key, KeyLocation, NamedKey, PhysicalKey},
    platform::scancode::PhysicalKeyExtScancode,
};
use yapfast_core::runtime::BackgroundRuntime;

/// A key recorded in settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keybind {
    /// winit's scan code for it: evdev's on Linux, which X11 reports 8
    /// higher, and set 1's on Windows, with 0xE000 for an extended key.
    pub scancode: u32,
    /// As settings show it, such as "V" or "Right Ctrl".
    pub name: String,
    /// Its XKB keysym name, such as "v" or "Control_R", which the
    /// GlobalShortcuts portal takes as the shortcut it would like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    /// The other physical keys in a combination. Empty for older settings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<u32>,
}

/// A custom shortcut. Zero is reserved for Voice & video's push-to-talk key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub id: u64,
    pub action: usize,
    pub key: Option<Keybind>,
}

pub const ACTIONS: [&str; 6] = [
    "Push to talk",
    "Push to mute",
    "Toggle mute",
    "Toggle deafen",
    "Toggle voice activity",
    "Disconnect",
];
const MOUSE: u32 = 0x100000;

impl Keybind {
    pub fn mouse(button: slint::winit_030::winit::event::MouseButton) -> Option<Self> {
        use slint::winit_030::winit::event::MouseButton;
        let number = match button {
            MouseButton::Left => 1,
            MouseButton::Right => 2,
            MouseButton::Middle => 3,
            MouseButton::Back => 4,
            MouseButton::Forward => 5,
            _ => return None,
        };
        Some(Self {
            scancode: MOUSE + number,
            name: format!("Mouse {number}"),
            trigger: None,
            with: Vec::new(),
        })
    }

    pub fn combination(keys: &[Self]) -> Option<Self> {
        let mut key = keys.last()?.clone();
        key.with = keys[..keys.len() - 1]
            .iter()
            .map(|key| key.scancode)
            .collect();
        key.name = keys
            .iter()
            .map(|key| key.name.as_str())
            .collect::<Vec<_>>()
            .join(" + ");
        if keys.len() > 1 {
            key.trigger = keys
                .iter()
                .map(|key| match key.trigger.as_deref()? {
                    "Control_L" | "Control_R" => Some("CTRL"),
                    "Shift_L" | "Shift_R" => Some("SHIFT"),
                    "Alt_L" | "Alt_R" => Some("ALT"),
                    "Super_L" | "Super_R" => Some("LOGO"),
                    other => Some(other),
                })
                .collect::<Option<Vec<_>>>()
                .map(|parts| parts.join("+"));
        }
        Some(key)
    }

    pub(crate) fn codes(&self) -> Vec<u32> {
        let mut keys = self.with.clone();
        keys.push(self.scancode);
        keys.sort_unstable();
        keys.dedup();
        keys
    }
}

struct Engine {
    matcher: matcher::Matcher,
    action: Arc<dyn Fn(usize) + Send + Sync>,
}
static ENGINE: LazyLock<Mutex<Option<Engine>>> = LazyLock::new(|| Mutex::new(None));
static FOCUSED: AtomicBool = AtomicBool::new(false);

fn emit(action: &Arc<dyn Fn(usize) + Send + Sync>, id: usize, down: bool) {
    match id {
        0 => yapfast_core::push_to_talk::hold(down),
        1 => yapfast_core::push_to_talk::suppress(down),
        _ if down => action(id),
        _ => {}
    }
}
fn input(key: u32, down: bool) {
    if let Some(engine) = ENGINE.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
        let action = &engine.action;
        engine
            .matcher
            .key(key, down, |id, down| emit(action, id, down));
    }
}
#[cfg(target_os = "linux")]
fn shortcut(id: u64, down: bool) {
    if let Some(engine) = ENGINE.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
        let action = &engine.action;
        engine
            .matcher
            .shortcut(id, down, |id, down| emit(action, id, down));
    }
}
fn release() {
    if let Some(engine) = ENGINE.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
        let action = &engine.action;
        engine.matcher.release(|id, down| emit(action, id, down));
    }
}

#[cfg(test)]
fn testing_key(scancode: u32) {
    release();
    *ENGINE.lock().unwrap_or_else(|p| p.into_inner()) = Some(Engine {
        matcher: matcher::Matcher::new(vec![matcher::Binding::new(0, 0, vec![scancode])]),
        action: Arc::new(|_| {}),
    });
}

impl Keybind {
    /// The key a key press names, unless it has no scan code.
    pub fn recorded(event: &KeyEvent) -> Option<Self> {
        let scancode = event.physical_key.to_scancode()?;
        Some(Self {
            scancode,
            name: name(event),
            trigger: trigger(event),
            with: Vec::new(),
        })
    }
}

/// The key without Shift or Caps Lock, so a letter reads as itself.
fn unmodified(event: &KeyEvent) -> Key {
    #[cfg(any(target_os = "linux", windows))]
    {
        use slint::winit_030::winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
        event.key_without_modifiers()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        event.logical_key.clone()
    }
}

fn name(event: &KeyEvent) -> String {
    let side = match event.location {
        KeyLocation::Left => "Left ",
        KeyLocation::Right => "Right ",
        KeyLocation::Numpad => "Numpad ",
        KeyLocation::Standard => "",
    };
    match unmodified(event) {
        Key::Character(text) => format!("{side}{}", text.to_uppercase()),
        Key::Named(named) => {
            let named = match named {
                NamedKey::Control => "Ctrl".to_owned(),
                NamedKey::Super | NamedKey::Meta => "Super".to_owned(),
                NamedKey::ArrowUp => "Up".to_owned(),
                NamedKey::ArrowDown => "Down".to_owned(),
                NamedKey::ArrowLeft => "Left".to_owned(),
                NamedKey::ArrowRight => "Right".to_owned(),
                NamedKey::Space => "Space".to_owned(),
                named => format!("{named:?}"),
            };
            format!("{side}{named}")
        }
        _ => match event.physical_key {
            PhysicalKey::Code(code) => format!("{code:?}"),
            PhysicalKey::Unidentified(_) => "Unknown key".to_owned(),
        },
    }
}

/// The key's keysym name, as the XDG shortcuts specification writes a
/// trigger; on Linux, where only the portal needs it.
#[cfg(target_os = "linux")]
fn trigger(event: &KeyEvent) -> Option<String> {
    let right = event.location == KeyLocation::Right;
    let side =
        |left: &str, right_name: &str| Some(if right { right_name } else { left }.to_owned());
    match unmodified(event) {
        Key::Character(text) => {
            let mut chars = text.chars();
            let (Some(char), None) = (chars.next(), chars.next()) else {
                return None;
            };
            let name = xkeysym::Keysym::from_char(char).name()?;
            Some(name.strip_prefix("XK_").unwrap_or(name).to_owned())
        }
        Key::Named(named) => match named {
            NamedKey::Control => side("Control_L", "Control_R"),
            NamedKey::Shift => side("Shift_L", "Shift_R"),
            NamedKey::Alt => side("Alt_L", "Alt_R"),
            NamedKey::Super | NamedKey::Meta => side("Super_L", "Super_R"),
            NamedKey::AltGraph => Some("ISO_Level3_Shift".to_owned()),
            NamedKey::CapsLock => Some("Caps_Lock".to_owned()),
            NamedKey::ScrollLock => Some("Scroll_Lock".to_owned()),
            NamedKey::NumLock => Some("Num_Lock".to_owned()),
            NamedKey::PageUp => Some("Prior".to_owned()),
            NamedKey::PageDown => Some("Next".to_owned()),
            NamedKey::Space => Some("space".to_owned()),
            NamedKey::Enter => Some("Return".to_owned()),
            NamedKey::Backspace => Some("BackSpace".to_owned()),
            NamedKey::ArrowUp => Some("Up".to_owned()),
            NamedKey::ArrowDown => Some("Down".to_owned()),
            NamedKey::ArrowLeft => Some("Left".to_owned()),
            NamedKey::ArrowRight => Some("Right".to_owned()),
            NamedKey::Tab
            | NamedKey::Insert
            | NamedKey::Delete
            | NamedKey::Home
            | NamedKey::End
            | NamedKey::Pause => Some(format!("{named:?}")),
            NamedKey::ContextMenu => Some("Menu".to_owned()),
            named => {
                let name = format!("{named:?}");
                // F1 to F35 are their own keysyms.
                (name.starts_with('F') && name[1..].parse::<u8>().is_ok()).then_some(name)
            }
        },
        _ => None,
    }
}

#[cfg(not(target_os = "linux"))]
fn trigger(_event: &KeyEvent) -> Option<String> {
    None
}

/// Where the key works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Asking the desktop for it.
    Asking,
    /// In every app; with the shortcut the desktop gave it, in its own
    /// words, when it says.
    Everywhere(Option<String>),
    /// Only while Yapfast's window has the focus, for this reason, which
    /// the note goes on from.
    Focused(&'static str),
}

impl Reach {
    /// What settings say under the key.
    pub fn note(&self) -> String {
        match self {
            Reach::Asking => "Asking your desktop to let Yapfast use the key in every app...".into(),
            Reach::Everywhere(None) => "Keybinds work in any app, including while Yapfast is in the tray.".into(),
            Reach::Everywhere(Some(shortcut)) if shortcut.is_empty() => {
                "Your desktop hasn't allowed this shortcut yet. Approve it in your system's global shortcuts settings.".into()
            }
            Reach::Everywhere(Some(shortcut)) => format!(
                "Your desktop assigned: {shortcut}. Change these in your system's global shortcuts settings."
            ),
            Reach::Focused(why) => format!(
                "{why}, so keybinds work only while Yapfast's window is in front."
            ),
        }
    }
}

/// Whether the window's latest key press was a push-to-talk key, while push
/// to talk is on.
static PRESSED_TALK_KEY: AtomicBool = AtomicBool::new(false);

/// Whether the key press Slint is handling is the push-to-talk key, which
/// shouldn't also type into the composer.
pub fn pressed_talk_key() -> bool {
    PRESSED_TALK_KEY.load(Ordering::Relaxed)
}

/// Window events stand in where the desktop has no global listener, and on
/// Windows for the keys typed into Yapfast itself, which its hook doesn't get.
pub fn window_event(event: &WindowEvent) {
    if let WindowEvent::KeyboardInput { event, .. } = event
        && event.state == ElementState::Pressed
    {
        let talk = yapfast_core::push_to_talk::on()
            && event.physical_key.to_scancode().is_some_and(|key| {
                ENGINE
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .as_ref()
                    .is_some_and(|engine| engine.matcher.talks(key))
            });
        PRESSED_TALK_KEY.store(talk, Ordering::Relaxed);
    }
    let fallback = FOCUSED.load(Ordering::Relaxed);
    match event {
        WindowEvent::KeyboardInput {
            event,
            is_synthetic,
            ..
        } if !event.repeat && takes_window_key(fallback, *is_synthetic) => {
            if let Some(key) = event.physical_key.to_scancode() {
                input(key, event.state == ElementState::Pressed);
            }
        }
        WindowEvent::MouseInput { state, button, .. } if fallback => {
            if let Some(key) = Keybind::mouse(*button) {
                input(key.scancode, *state == ElementState::Pressed);
            }
        }
        WindowEvent::Focused(false) if fallback => release(),
        _ => {}
    }
}

/// Whether a key the window heard goes to the bindings. Windows keeps the
/// keys typed into a process that takes raw keyboard input, as winit does,
/// from that process's own hook while its window is in front. The keys
/// winit makes up when the focus moves are left to the hook.
fn takes_window_key(fallback: bool, synthetic: bool) -> bool {
    fallback || (cfg!(windows) && !synthetic)
}

/// One listener for all enabled shortcuts, independent of the window.
pub struct Watcher {
    bindings: Vec<Binding>,
    reach: Arc<Mutex<Reach>>,
    #[cfg(target_os = "linux")]
    _global: Option<linux::Global>,
    #[cfg(windows)]
    _global: Option<windows::Hook>,
}

impl Watcher {
    pub fn start(
        bindings: Vec<Binding>,
        runtime: &BackgroundRuntime,
        action: impl Fn(usize) + Send + Sync + 'static,
        told: impl Fn(Reach) + Send + Sync + 'static,
    ) -> Self {
        let matched = bindings
            .iter()
            .filter_map(|binding| {
                Some(matcher::Binding::new(
                    binding.id,
                    binding.action,
                    binding.key.as_ref()?.codes(),
                ))
            })
            .collect();
        *ENGINE.lock().unwrap_or_else(|p| p.into_inner()) = Some(Engine {
            matcher: matcher::Matcher::new(matched),
            action: Arc::new(action),
        });
        let reach = Arc::new(Mutex::new(Reach::Asking));
        let shared = reach.clone();
        let report: Report = Arc::new(move |now| {
            release();
            FOCUSED.store(matches!(now, Reach::Focused(_)), Ordering::Relaxed);
            *shared.lock().unwrap_or_else(|p| p.into_inner()) = now.clone();
            told(now);
        });
        #[cfg(target_os = "linux")]
        let global = linux::Global::start(&bindings, runtime, report);
        #[cfg(windows)]
        let global = {
            let _ = runtime;
            windows::Hook::start(report)
        };
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = runtime;
            report(Reach::Focused(
                "Yapfast can't watch keys in other apps on this system yet",
            ));
        }
        Self {
            bindings,
            reach,
            #[cfg(any(target_os = "linux", windows))]
            _global: global,
        }
    }
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }
    pub fn reach(&self) -> Reach {
        self.reach.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}
impl Drop for Watcher {
    fn drop(&mut self) {
        // End and join the old native listener before another manager starts.
        #[cfg(any(target_os = "linux", windows))]
        {
            self._global = None;
        }
        FOCUSED.store(false, Ordering::Relaxed);
        release();
        *ENGINE.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

type Report = Arc<dyn Fn(Reach) + Send + Sync>;

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        collections::HashMap,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    };

    use anyhow::{Context, Result, anyhow, bail};
    use futures_util::StreamExt;
    use x11rb::{
        connection::Connection as _,
        protocol::{
            Event,
            xinput::{self, ConnectionExt as _},
            xproto::{self, ConnectionExt as _},
        },
        rust_connection::RustConnection,
    };
    use yapfast_core::runtime::{BackgroundRuntime, BackgroundTask};
    use zbus::{
        Connection, MessageStream,
        zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
    };

    use super::{Binding, Reach, Report};

    fn shortcut_id(id: u64) -> String {
        if id == 0 {
            SHORTCUT.into()
        } else {
            format!("keybind-{id}")
        }
    }
    fn binding_id(id: &str) -> Option<u64> {
        if id == SHORTCUT {
            Some(0)
        } else {
            id.strip_prefix("keybind-")?.parse().ok()
        }
    }

    /// A global key on Wayland or X11; stops when dropped.
    pub enum Global {
        Portal { _session: BackgroundTask<()> },
        X11 { _events: X11 },
    }

    impl Global {
        /// Wayland's desktops grab keys through the portal; X11 lets any
        /// client hear every key.
        pub fn start(
            bindings: &[Binding],
            runtime: &BackgroundRuntime,
            report: Report,
        ) -> Option<Self> {
            let wayland =
                std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty());
            if wayland {
                report(Reach::Asking);
                let bindings = bindings.to_vec();
                return Some(Global::Portal {
                    _session: runtime.spawn(async move {
                        if let Err(error) = portal(bindings, &report).await {
                            tracing::info!(
                                error = format!("{error:#}"),
                                "no global push-to-talk key through the portal"
                            );
                            report(Reach::Focused(
                                "Your desktop doesn't offer Yapfast a global shortcut",
                            ));
                        }
                    }),
                });
            }
            match X11::start(report.clone()) {
                Ok(x11) => {
                    report(Reach::Everywhere(None));
                    Some(Global::X11 { _events: x11 })
                }
                Err(error) => {
                    tracing::info!(
                        error = format!("{error:#}"),
                        "no global push-to-talk key on X11"
                    );
                    report(Reach::Focused("Yapfast couldn't watch keys in other apps"));
                    None
                }
            }
        }
    }

    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
    /// The one shortcut Yapfast binds.
    const SHORTCUT: &str = "push-to-talk";

    /// Binds the key through the GlobalShortcuts portal and holds it as the
    /// desktop says, until the task is dropped, which ends the session with
    /// the connection.
    async fn portal(bindings: Vec<Binding>, report: &Report) -> Result<()> {
        let connection = Connection::session().await?;
        // Names Yapfast to the portal, which outside a sandbox can't tell
        // the app otherwise; older portals don't have it.
        let _ = connection
            .call_method(
                Some(PORTAL),
                PATH,
                Some("org.freedesktop.host.portal.Registry"),
                "Register",
                &(crate::icon::APP_ID, HashMap::<&str, Value>::new()),
            )
            .await;
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(PORTAL)?
            .build();
        let mut signals = MessageStream::for_match_rule(rule, &connection, Some(16)).await?;
        let sender = connection
            .unique_name()
            .context("no name on the session bus")?
            .trim_start_matches(':')
            .replace('.', "_");
        let token = format!("yapfast_{}", std::process::id());
        let request = |step: &str| format!("{PATH}/request/{sender}/{token}_{step}");

        let options = HashMap::from([
            ("handle_token", Value::from(format!("{token}_session"))),
            ("session_handle_token", Value::from(token.clone())),
        ]);
        connection
            .call_method(
                Some(PORTAL),
                PATH,
                Some(SHORTCUTS),
                "CreateSession",
                &(options,),
            )
            .await?;
        let results = response(&mut signals, &request("session")).await?;
        let session = match results.get("session_handle").map(|value| &**value) {
            Some(Value::Str(handle)) => OwnedObjectPath::try_from(handle.as_str())?,
            Some(Value::ObjectPath(handle)) => handle.clone().into(),
            _ => bail!("the portal gave no session"),
        };

        let wanted: Vec<_> = bindings
            .iter()
            .filter_map(|binding| {
                let key = binding.key.as_ref()?;
                let trigger = key.trigger.as_deref()?;
                let mut details =
                    HashMap::from([("description", Value::from(super::ACTIONS[binding.action]))]);
                details.insert("preferred_trigger", Value::from(trigger));
                Some((shortcut_id(binding.id), details))
            })
            .collect();
        if wanted.is_empty() {
            bail!("no shortcuts supported by the portal");
        }
        let options = HashMap::from([("handle_token", Value::from(format!("{token}_bind")))]);
        connection
            .call_method(
                Some(PORTAL),
                PATH,
                Some(SHORTCUTS),
                "BindShortcuts",
                &(&session, wanted, "", options),
            )
            .await?;
        let results = response(&mut signals, &request("bind")).await?;
        report(Reach::Everywhere(Some(described(&results))));

        while let Some(message) = signals.next().await {
            let message = message?;
            let header = message.header();
            let held = match header.member().map(|member| member.as_str()) {
                Some("Activated") => true,
                Some("Deactivated") => false,
                Some("ShortcutsChanged") => {
                    if let Ok((path, shortcuts)) = message
                        .body()
                        .deserialize::<(ObjectPath, Vec<(String, HashMap<String, OwnedValue>)>)>()
                        && path == *session
                    {
                        report(Reach::Everywhere(Some(trigger_description(&shortcuts))));
                    }
                    continue;
                }
                Some("Closed") if header.path().is_some_and(|path| *path == *session) => {
                    bail!("the desktop closed the shortcut's session");
                }
                _ => continue,
            };
            if let Ok((path, id, ..)) =
                message
                    .body()
                    .deserialize::<(ObjectPath, &str, u64, HashMap<String, OwnedValue>)>()
                && path == *session
            {
                if let Some(id) = binding_id(id) {
                    super::shortcut(id, held);
                }
            }
        }
        super::release();
        Err(anyhow!("the session bus closed"))
    }

    /// Waits for the portal's answer to a request, at its object path.
    async fn response(
        signals: &mut MessageStream,
        request: &str,
    ) -> Result<HashMap<String, OwnedValue>> {
        while let Some(message) = signals.next().await {
            let message = message?;
            let header = message.header();
            if header
                .member()
                .is_none_or(|member| member.as_str() != "Response")
                || header.path().is_none_or(|path| path.as_str() != request)
            {
                continue;
            }
            let (code, results) = message
                .body()
                .deserialize::<(u32, HashMap<String, OwnedValue>)>()?;
            return match code {
                0 => Ok(results),
                1 => Err(anyhow!("the shortcut was declined")),
                _ => Err(anyhow!("the portal failed ({code})")),
            };
        }
        Err(anyhow!("the session bus closed"))
    }

    /// The shortcut the desktop bound, in its words; empty when it bound
    /// none yet.
    fn described(results: &HashMap<String, OwnedValue>) -> String {
        results
            .get("shortcuts")
            .and_then(|value| {
                Vec::<(String, HashMap<String, OwnedValue>)>::try_from(value.try_clone().ok()?).ok()
            })
            .map(|shortcuts| trigger_description(&shortcuts))
            .unwrap_or_default()
    }

    fn trigger_description(shortcuts: &[(String, HashMap<String, OwnedValue>)]) -> String {
        shortcuts
            .iter()
            .filter_map(|(_, details)| {
                match details.get("trigger_description").map(|value| &**value) {
                    Some(Value::Str(text)) => Some(text.to_string()),
                    _ => None,
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// XInput 2's raw key events from the root window, which come whatever
    /// window has the focus and leave the key to it. A thread waits on them.
    pub struct X11 {
        connection: Arc<RustConnection>,
        window: xproto::Window,
        stop: Arc<AtomicBool>,
        worker: Option<std::thread::JoinHandle<()>>,
    }

    fn mouse_code(button: u32) -> Option<u32> {
        Some(
            super::MOUSE
                + match button {
                    1 => 1,
                    2 => 3,
                    3 => 2,
                    8 => 4,
                    9 => 5,
                    _ => return None,
                },
        )
    }
    impl X11 {
        fn start(report: Report) -> Result<Self> {
            let (connection, screen) = x11rb::connect(None)?;
            let root = connection.setup().roots[screen].root;
            let version = connection.xinput_xi_query_version(2, 2)?.reply()?;
            if version.major_version < 2 {
                bail!("the X server has no XInput 2");
            }
            // A window of its own to wake the thread with when stopping.
            let window = connection.generate_id()?;
            connection.create_window(
                0,
                window,
                root,
                0,
                0,
                1,
                1,
                0,
                xproto::WindowClass::INPUT_ONLY,
                0,
                &xproto::CreateWindowAux::new(),
            )?;
            connection.xinput_xi_select_events(
                root,
                &[xinput::EventMask {
                    deviceid: xinput::Device::ALL_MASTER.into(),
                    mask: vec![
                        xinput::XIEventMask::RAW_KEY_PRESS
                            | xinput::XIEventMask::RAW_KEY_RELEASE
                            | xinput::XIEventMask::RAW_BUTTON_PRESS
                            | xinput::XIEventMask::RAW_BUTTON_RELEASE,
                    ],
                }],
            )?;
            connection.flush()?;
            let connection = Arc::new(connection);
            let stop = Arc::new(AtomicBool::new(false));
            let (waiting, stopped) = (connection.clone(), stop.clone());
            // X11 keycodes are evdev's plus 8.

            let worker = std::thread::Builder::new()
                .name("yapfast-talk-key".into())
                .spawn(move || {
                    while !stopped.load(Ordering::Relaxed) {
                        match waiting.wait_for_event() {
                            Ok(Event::XinputRawKeyPress(event)) => {
                                super::input(event.detail.saturating_sub(8), true);
                            }
                            Ok(Event::XinputRawKeyRelease(event)) => {
                                super::input(event.detail.saturating_sub(8), false);
                            }
                            Ok(Event::XinputRawButtonPress(event)) => {
                                if let Some(key) = mouse_code(event.detail) {
                                    super::input(key, true);
                                }
                            }
                            Ok(Event::XinputRawButtonRelease(event)) => {
                                if let Some(key) = mouse_code(event.detail) {
                                    super::input(key, false);
                                }
                            }
                            Ok(_) => {}
                            Err(error) => {
                                tracing::warn!(%error, "lost the X server's keys");
                                super::release();
                                report(Reach::Focused("Yapfast lost the X server's keys"));
                                break;
                            }
                        }
                    }
                })?;
            Ok(Self {
                connection,
                window,
                stop,
                worker: Some(worker),
            })
        }
    }

    impl Drop for X11 {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let wake =
                xproto::ClientMessageEvent::new(32, self.window, xproto::AtomEnum::NONE, [0u32; 5]);
            let _ =
                self.connection
                    .send_event(false, self.window, xproto::EventMask::NO_EVENT, wake);
            let _ = self.connection.flush();
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use std::time::{Duration, Instant};

        use super::*;

        /// Waits up to two seconds for the key to be `held` or not.
        fn wait_held(held: bool) {
            let until = Instant::now() + Duration::from_secs(2);
            while yapfast_core::push_to_talk::held() != held {
                assert!(Instant::now() < until, "the key wasn't held: {held}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        /// Pressing the key in another client holds it. Needs `DISPLAY` on a
        /// private X server, such as `Xvfb :57`, and `xdotool`, which types
        /// through XTEST as a keyboard would.
        #[test]
        #[ignore = "needs DISPLAY on a private X server and xdotool"]
        fn x11_hears_the_key_whatever_has_the_focus() {
            super::super::testing_key(47);
            let x11 = X11::start(Arc::new(|_| {})).unwrap(); // evdev's V
            let xdotool = |action| {
                let status = std::process::Command::new("xdotool")
                    .args([action, "v"])
                    .status()
                    .unwrap();
                assert!(status.success());
            };
            xdotool("keydown");
            wait_held(true);
            xdotool("keyup");
            wait_held(false);
            // Another key leaves it alone.
            std::process::Command::new("xdotool")
                .args(["key", "b"])
                .status()
                .unwrap();
            std::thread::sleep(Duration::from_millis(100));
            assert!(!yapfast_core::push_to_talk::held());
            drop(x11);
        }

        /// A stand-in for xdg-desktop-portal's GlobalShortcuts: it answers
        /// each request with Response on the request's path, binds the
        /// shortcut to what was preferred, and then presses it.
        struct FakePortal;

        #[zbus::interface(name = "org.freedesktop.portal.GlobalShortcuts")]
        impl FakePortal {
            async fn create_session(
                &self,
                options: HashMap<String, OwnedValue>,
                #[zbus(header)] header: zbus::message::Header<'_>,
                #[zbus(connection)] connection: &Connection,
            ) -> OwnedObjectPath {
                let request = request_path(&header, &options);
                let session = format!("{PATH}/session/test/1");
                let results = HashMap::from([("session_handle", Value::from(session))]);
                respond(connection, &request, results).await;
                request
            }

            async fn bind_shortcuts(
                &self,
                session: OwnedObjectPath,
                shortcuts: Vec<(String, HashMap<String, OwnedValue>)>,
                _parent_window: String,
                options: HashMap<String, OwnedValue>,
                #[zbus(header)] header: zbus::message::Header<'_>,
                #[zbus(connection)] connection: &Connection,
            ) -> OwnedObjectPath {
                let request = request_path(&header, &options);
                let (id, details) = &shortcuts[0];
                let Some(Value::Str(trigger)) = details.get("preferred_trigger").map(|v| &**v)
                else {
                    panic!("no preferred trigger");
                };
                let bound = vec![(
                    id.clone(),
                    HashMap::from([(
                        "trigger_description".to_owned(),
                        Value::from(trigger.to_uppercase()),
                    )]),
                )];
                respond(
                    connection,
                    &request,
                    HashMap::from([("shortcuts", Value::from(bound))]),
                )
                .await;
                let connection = connection.clone();
                let (session, id) = (session.clone(), id.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(100));
                    zbus::block_on(press(&connection, &session, &id, "Activated"));
                });
                request
            }
        }

        fn request_path(
            header: &zbus::message::Header<'_>,
            options: &HashMap<String, OwnedValue>,
        ) -> OwnedObjectPath {
            let sender = header
                .sender()
                .unwrap()
                .trim_start_matches(':')
                .replace('.', "_");
            let Some(Value::Str(token)) = options.get("handle_token").map(|v| &**v) else {
                panic!("no handle token");
            };
            OwnedObjectPath::try_from(format!("{PATH}/request/{sender}/{token}")).unwrap()
        }

        async fn respond(
            connection: &Connection,
            request: &OwnedObjectPath,
            results: HashMap<&str, Value<'_>>,
        ) {
            connection
                .emit_signal(
                    None::<()>,
                    request,
                    "org.freedesktop.portal.Request",
                    "Response",
                    &(0u32, results),
                )
                .await
                .unwrap();
        }

        async fn press(connection: &Connection, session: &OwnedObjectPath, id: &str, signal: &str) {
            let options = HashMap::<&str, Value>::new();
            connection
                .emit_signal(
                    None::<()>,
                    PATH,
                    SHORTCUTS,
                    signal,
                    &(session, id, 0u64, options),
                )
                .await
                .unwrap();
        }

        /// The portal's handshake, and its shortcut going down and up. Needs
        /// a private session bus, as `dbus-run-session` gives.
        #[test]
        #[ignore = "needs a private session bus"]
        fn the_portal_binds_the_key_and_holds_it() {
            super::super::testing_key(47);
            let server = zbus::blocking::connection::Builder::session()
                .unwrap()
                .name(PORTAL)
                .unwrap()
                .serve_at(PATH, FakePortal)
                .unwrap()
                .build()
                .unwrap();
            let told = Arc::new(std::sync::Mutex::new(Vec::new()));
            let heard = told.clone();
            let report: Report = Arc::new(move |reach| heard.lock().unwrap().push(reach));
            let runtime = BackgroundRuntime::new().unwrap();
            let _task = runtime.spawn(async move {
                portal(
                    vec![Binding {
                        id: 0,
                        action: 0,
                        key: Some(super::super::Keybind {
                            scancode: 47,
                            name: "V".into(),
                            trigger: Some("v".into()),
                            with: vec![],
                        }),
                    }],
                    &report,
                )
                .await
            });
            let until = Instant::now() + Duration::from_secs(5);
            while !yapfast_core::push_to_talk::held() {
                assert!(
                    Instant::now() < until,
                    "the shortcut wasn't held: {:?}",
                    told.lock().unwrap()
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(*told.lock().unwrap(), [Reach::Everywhere(Some("V".into()))]);
            let session = OwnedObjectPath::try_from(format!("{PATH}/session/test/1")).unwrap();
            zbus::block_on(press(server.inner(), &session, SHORTCUT, "Deactivated"));
            wait_held(false);
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::{Reach, Report};
    use std::{ptr, sync::mpsc, thread::JoinHandle};
    use windows_sys::Win32::{
        Foundation::{LPARAM, LRESULT, WPARAM},
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{GetCurrentProcessId, GetCurrentThreadId},
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, MAPVK_VK_TO_VSC_EX, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW, VK_RSHIFT,
            },
            WindowsAndMessaging::{
                CallNextHookEx, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
                HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
                PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
                WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
                WM_MBUTTONDOWN, WM_MBUTTONUP, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
                WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
            },
        },
    };

    pub struct Hook {
        thread: u32,
        worker: Option<JoinHandle<()>>,
    }
    impl Hook {
        pub fn start(report: Report) -> Option<Self> {
            let (started, ready) = mpsc::sync_channel(1);
            let worker = std::thread::Builder::new()
                .name("yapfast-keybinds".into())
                .spawn(move || {
                    // SAFETY: native callbacks only inspect Windows' event structures.
                    unsafe {
                        let module = GetModuleHandleW(ptr::null());
                        let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), module, 0);
                        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0);
                        if keyboard.is_null() || mouse.is_null() {
                            if !keyboard.is_null() {
                                UnhookWindowsHookEx(keyboard);
                            }
                            if !mouse.is_null() {
                                UnhookWindowsHookEx(mouse);
                            }
                            let _ = started.send(None);
                            return;
                        }
                        if let Some(engine) = super::ENGINE
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .as_mut()
                        {
                            // Query outside the callbacks: do not trigger keys held when
                            // the recorder/settings page stopped listening.
                            for scan in 0..256u32 {
                                for extended in [0, 0xE000] {
                                    let key = scan | extended;
                                    let vk = MapVirtualKeyW(key, MAPVK_VSC_TO_VK_EX);
                                    if vk != 0 && GetAsyncKeyState(vk as i32) < 0 {
                                        engine.matcher.block(key);
                                    }
                                }
                            }
                            for (button, vk) in [(1, 1), (2, 2), (3, 4), (4, 5), (5, 6)] {
                                if GetAsyncKeyState(vk) < 0 {
                                    engine.matcher.block(super::MOUSE + button);
                                }
                            }
                        }
                        let mut message: MSG = std::mem::zeroed();
                        PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_NOREMOVE);
                        let _ = started.send(Some(GetCurrentThreadId()));
                        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {}
                        UnhookWindowsHookEx(keyboard);
                        UnhookWindowsHookEx(mouse);
                    }
                    super::release();
                })
                .ok()?;
            match ready.recv().ok().flatten() {
                Some(thread) => {
                    report(Reach::Everywhere(None));
                    Some(Self {
                        thread,
                        worker: Some(worker),
                    })
                }
                None => {
                    let _ = worker.join();
                    report(Reach::Focused("Windows didn't allow background keybinds"));
                    None
                }
            }
        }
    }
    impl Drop for Hook {
        fn drop(&mut self) {
            // SAFETY: this message ends our own hook thread's message loop.
            unsafe {
                PostThreadMessageW(self.thread, WM_QUIT, 0, 0);
            }
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }
    unsafe extern "system" fn proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 && !yapfast_in_front() {
            // SAFETY: HC_ACTION supplies a KBDLLHOOKSTRUCT for this callback.
            let key = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            let scan = scan_code(key);
            match wparam as u32 {
                WM_KEYDOWN | WM_SYSKEYDOWN => super::input(scan, true),
                WM_KEYUP | WM_SYSKEYUP => super::input(scan, false),
                _ => {}
            }
        }
        // SAFETY: every event continues unmodified to the target application.
        unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
    }
    /// Yapfast's window has the keys typed while it's in front, and Windows
    /// doesn't call the hook for them; should it, a key late through the
    /// window could press a shortcut a second time.
    fn yapfast_in_front() -> bool {
        // SAFETY: queries only; Windows writes the owner's process id here.
        unsafe {
            let mut process = 0;
            GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
            process == GetCurrentProcessId()
        }
    }
    fn scan_code(key: &KBDLLHOOKSTRUCT) -> u32 {
        // Virtual-key input from accessibility tools may omit the scan code.
        let scan = if key.scanCode == 0 {
            unsafe { MapVirtualKeyW(key.vkCode, MAPVK_VK_TO_VSC_EX) }
        } else {
            key.scanCode
        };
        // Right Shift's hook flag differs from its non-extended window scan code.
        scan | if key.flags & LLKHF_EXTENDED != 0 && key.vkCode != u32::from(VK_RSHIFT) {
            0xE000
        } else {
            0
        }
    }
    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let event = match wparam as u32 {
                WM_LBUTTONDOWN => Some((1, true)),
                WM_LBUTTONUP => Some((1, false)),
                WM_RBUTTONDOWN => Some((2, true)),
                WM_RBUTTONUP => Some((2, false)),
                WM_MBUTTONDOWN => Some((3, true)),
                WM_MBUTTONUP => Some((3, false)),
                WM_XBUTTONDOWN | WM_XBUTTONUP => {
                    // SAFETY: HC_ACTION supplies the mouse event structure.
                    let key = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
                    Some((
                        if key.mouseData >> 16 == 1 { 4 } else { 5 },
                        wparam as u32 == WM_XBUTTONDOWN,
                    ))
                }
                _ => None,
            };
            if let Some((key, down)) = event {
                super::input(super::MOUSE + key, down);
            }
        }
        // SAFETY: preserve other apps' mouse handling.
        unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
    }

    #[cfg(test)]
    mod tests {
        use std::{
            sync::Arc,
            time::{Duration, Instant},
        };

        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
            SendInput,
        };

        use super::*;

        #[test]
        fn keys_typed_into_yapfast_reach_its_global_bindings() {
            use super::super::takes_window_key;
            // The hook is listening, and Yapfast's window is in front: Windows
            // keeps those keys from the hook, so the window's own stand in.
            assert!(takes_window_key(false, false));
            // winit makes up presses and releases when the focus moves; the
            // hook already has the real ones.
            assert!(!takes_window_key(false, true));
            // Without the hook the window's keys are all there is, as before.
            assert!(takes_window_key(true, true));
        }

        #[test]
        fn right_shift_hook_events_match_recorded_mute_and_deafen_combinations() {
            let shift = KBDLLHOOKSTRUCT {
                vkCode: 0xA1,
                scanCode: 54,
                flags: LLKHF_EXTENDED,
                ..Default::default()
            };
            let mut matcher = super::super::matcher::Matcher::new(vec![
                super::super::matcher::Binding::new(1, 2, vec![54, 43]),
                super::super::matcher::Binding::new(2, 3, vec![54, 40]),
            ]);
            let mut actions = Vec::new();
            for (key, down) in [
                (scan_code(&shift), true),
                (43, true),
                (43, false),
                (40, true),
                (40, false),
                (scan_code(&shift), false),
            ] {
                matcher.key(key, down, |action, _| actions.push(action));
            }
            assert_eq!(actions, [2, 3]);
        }

        #[test]
        fn normalizing_shift_preserves_other_extended_and_virtual_keys() {
            for (vk, scan, flags, expected) in [
                (0xA1, 54, 0, 54),
                (0xA1, 0, LLKHF_EXTENDED, 54),
                (0xA0, 42, 0, 42),
                (0xA3, 29, LLKHF_EXTENDED, 0xE01D),
                (0x25, 75, LLKHF_EXTENDED, 0xE04B),
                (0x7C, 0, 0, 100),
            ] {
                assert_eq!(
                    scan_code(&KBDLLHOOKSTRUCT {
                        vkCode: vk,
                        scanCode: scan,
                        flags,
                        ..Default::default()
                    }),
                    expected
                );
            }
        }

        /// Types a key by its scan code, as a keyboard would.
        fn send(scancode: u16, up: bool) {
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: scancode,
                        dwFlags: KEYEVENTF_SCANCODE | if up { KEYEVENTF_KEYUP } else { 0 },
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            // SAFETY: one input, of the size Windows expects.
            let sent = unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
            assert_eq!(sent, 1);
        }

        fn wait_held(held: bool) {
            let until = Instant::now() + Duration::from_secs(2);
            while yapfast_core::push_to_talk::held() != held {
                assert!(Instant::now() < until, "the key wasn't held: {held}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        /// The hook hears the key typed anywhere, down and up. Run it alone,
        /// on a desktop, or under Wine with an X server.
        #[test]
        #[ignore = "types into the desktop"]
        fn the_hook_hears_the_key_go_down_and_up() {
            super::super::testing_key(0x2F);
            let hook = Hook::start(Arc::new(|_| {})).expect("no hook"); // V
            send(0x2F, false);
            wait_held(true);
            send(0x2F, true);
            wait_held(false);
            send(0x30, false); // B
            send(0x30, true);
            std::thread::sleep(Duration::from_millis(100));
            assert!(!yapfast_core::push_to_talk::held());
            drop(hook);
        }
    }
}

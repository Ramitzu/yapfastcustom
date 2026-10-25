//! Settings and recording use the same bindings as the background listeners.
use super::*;
use crate::push_to_talk::{ACTIONS, Binding, Keybind};
use slint::winit_030::winit::{
    event::{ElementState, WindowEvent},
    keyboard::{Key, NamedKey},
};

impl Adapter {
    pub(super) fn show_keybinds(&self, window: &YapfastWindow) {
        let rows: Vec<KeybindRow> = self
            .layout
            .keybinds
            .iter()
            .map(|binding| KeybindRow {
                action: binding.action.min(ACTIONS.len() - 1) as i32,
                key: binding
                    .key
                    .as_ref()
                    .map(|key| key.name.as_str())
                    .unwrap_or("No keybind set")
                    .into(),
            })
            .collect();
        window.set_keybind_rows(Rc::new(VecModel::from(rows)).into());
        let configured: Vec<_> = self
            .layout
            .keybinds
            .iter()
            .filter_map(|binding| {
                let key = binding.key.as_ref()?;
                let mut codes = key.with.clone();
                codes.push(key.scancode);
                codes.sort_unstable();
                codes.dedup();
                Some((binding.action, codes))
            })
            .collect();
        let conflict = configured
            .iter()
            .enumerate()
            .any(|(index, (action, keys))| {
                configured[..index].iter().any(|(other, combination)| {
                    action != other
                        && (keys.iter().all(|key| combination.contains(key))
                            || combination.iter().all(|key| keys.contains(key)))
                })
            });
        let mut note = if conflict {
            "Some keybinds overlap. They may activate together; record different combinations to separate them.".to_owned()
        } else {
            String::new()
        };
        if cfg!(target_os = "linux")
            && std::env::var_os("WAYLAND_DISPLAY").is_some()
            && self.layout.keybinds.iter().any(|binding| {
                binding
                    .key
                    .as_ref()
                    .is_some_and(|key| key.trigger.is_none())
            })
        {
            if !note.is_empty() {
                note.push(' ');
            }
            note.push_str("Your Wayland desktop can register keyboard shortcuts here; mouse buttons are not available through its global shortcuts portal.");
        }
        window.set_keybind_note(note.into());
        let extra_talk = self
            .layout
            .keybinds
            .iter()
            .any(|binding| binding.action == 0 && binding.key.is_some());
        window.set_talk_key(
            self.layout
                .push_to_talk_key
                .as_ref()
                .map(|key| key.name.as_str())
                .unwrap_or(if extra_talk { "Set in Keybinds" } else { "" })
                .into(),
        );
    }

    fn keybinds_changed(&mut self, window: &YapfastWindow) {
        self.layout.write(&self.root);
        self.show_keybinds(window);
        self.watch_talk_key(window);
    }

    pub(super) fn record_keybind(&mut self, window: &YapfastWindow, row: i32, on: bool) {
        self.recording_keys.clear();
        window.set_keybind_recording(row);
        window.set_talk_recording(on);
        self.watch_talk_key(window);
    }

    pub(super) fn record_input(&mut self, window: &YapfastWindow, event: &WindowEvent) -> bool {
        if !window.get_talk_recording() {
            return false;
        }
        // Keep the recorder's own Stop/Cancel button usable without recording
        // that click as Mouse 1. Other mouse buttons remain recordable here.
        if matches!(
            event,
            WindowEvent::MouseInput {
                button: slint::winit_030::winit::event::MouseButton::Left,
                ..
            }
        ) && window.get_keybind_cancel_hovered()
        {
            return false;
        }
        let (key, down) = match event {
            WindowEvent::KeyboardInput { event, .. } => {
                if event.repeat {
                    return true;
                }
                if event.logical_key == Key::Named(NamedKey::Escape) {
                    self.record_keybind(window, -1, false);
                    return true;
                }
                (
                    Keybind::recorded(event),
                    event.state == ElementState::Pressed,
                )
            }
            WindowEvent::MouseInput { state, button, .. } => {
                (Keybind::mouse(*button), *state == ElementState::Pressed)
            }
            WindowEvent::Focused(false) => {
                self.record_keybind(window, -1, false);
                return false;
            }
            _ => return false,
        };
        if let Some(key) = key {
            if down {
                if !self
                    .recording_keys
                    .iter()
                    .any(|held| held.scancode == key.scancode)
                {
                    self.recording_keys.push(key);
                }
            } else if self
                .recording_keys
                .iter()
                .any(|held| held.scancode == key.scancode)
            {
                let chosen = Keybind::combination(&self.recording_keys);
                let row = window.get_keybind_recording();
                self.recording_keys.clear();
                window.set_talk_recording(false);
                if let Some(key) = chosen {
                    if row < 0 {
                        self.set_talk_key(window, key);
                    } else if let Some(binding) = self.layout.keybinds.get_mut(row as usize) {
                        binding.key = Some(key);
                        self.keybinds_changed(window);
                    }
                }
            }
        }
        true
    }
}

pub(super) fn bind(window: &YapfastWindow, adapter: &Rc<RefCell<Adapter>>) {
    let (state, weak) = (adapter.clone(), window.as_weak());
    window.on_add_keybind(move || {
        if let Some(window) = weak.upgrade() {
            let mut adapter = state.borrow_mut();
            let highest = adapter
                .layout
                .keybinds
                .iter()
                .map(|b| b.id)
                .max()
                .unwrap_or(0)
                .max(adapter.layout.keybind_sequence);
            let Some(id) = highest.checked_add(1) else {
                return;
            };
            adapter.layout.keybind_sequence = id;
            adapter.layout.keybinds.push(Binding {
                id,
                action: 2,
                key: None,
            });
            adapter.keybinds_changed(&window);
        }
    });
    let (state, weak) = (adapter.clone(), window.as_weak());
    window.on_edit_keybind(move |row, action| {
        if let Some(window) = weak.upgrade() {
            let mut adapter = state.borrow_mut();
            if let Some(binding) = adapter.layout.keybinds.get_mut(row.max(0) as usize) {
                if (0..ACTIONS.len() as i32).contains(&action) {
                    binding.action = action as usize;
                }
                adapter.keybinds_changed(&window);
            }
        }
    });
    let (state, weak) = (adapter.clone(), window.as_weak());
    window.on_remove_keybind(move |row| {
        if let Some(window) = weak.upgrade() {
            let mut adapter = state.borrow_mut();
            if row >= 0 && (row as usize) < adapter.layout.keybinds.len() {
                adapter.record_keybind(&window, -1, false);
                adapter.layout.keybinds.remove(row as usize);
                adapter.keybinds_changed(&window);
            }
        }
    });
    let (state, weak) = (adapter.clone(), window.as_weak());
    window.on_record_keybind(move |row| {
        if let Some(window) = weak.upgrade() {
            let mut adapter = state.borrow_mut();
            let on = !window.get_talk_recording() || window.get_keybind_recording() != row;
            adapter.record_keybind(&window, row, on);
        }
    });
    let (state, weak) = (adapter.clone(), window.as_weak());
    window.on_keybinds_state_changed(move || {
        let (state, weak) = (state.clone(), weak.clone());
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(window) = weak.upgrade() {
                state.borrow_mut().watch_talk_key(&window);
            }
        });
    });
}

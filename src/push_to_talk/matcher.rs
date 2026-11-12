//! Input transitions shared by the keyboard, mouse and portal listeners.
//! No window or audio dependency: repeats and overlapping held bindings are
//! resolved before an action reaches either of them.

pub const TALK: usize = 0;
pub const PUSH_MUTE: usize = 1;

pub struct Binding {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub id: u64,
    pub action: usize,
    pub keys: Vec<u32>,
    active: bool,
}

impl Binding {
    pub fn new(id: u64, action: usize, keys: Vec<u32>) -> Self {
        Self {
            id,
            action,
            keys,
            active: false,
        }
    }
}

pub struct Matcher {
    bindings: Vec<Binding>,
    pressed: Vec<u32>,
    blocked: Vec<u32>,
}

impl Matcher {
    pub fn new(bindings: Vec<Binding>) -> Self {
        Self {
            bindings,
            pressed: Vec::new(),
            blocked: Vec::new(),
        }
    }

    /// Keys already down when listening resumes must be released first.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn block(&mut self, key: u32) {
        if !self.blocked.contains(&key) {
            self.blocked.push(key);
        }
    }

    pub fn key(&mut self, key: u32, down: bool, mut emit: impl FnMut(usize, bool)) {
        if self.blocked.contains(&key) {
            if !down {
                self.blocked.retain(|held| *held != key);
            }
            return;
        }
        if down {
            if self.pressed.contains(&key) {
                return;
            }
            // Ignore unrelated keys, without allocating on normal typing.
            if !self
                .bindings
                .iter()
                .any(|binding| binding.keys.contains(&key))
            {
                return;
            }
            self.pressed.push(key);
        } else {
            self.pressed.retain(|held| *held != key);
        }
        let before = self.held();
        for binding in &mut self.bindings {
            let active = !binding.keys.is_empty()
                && binding.keys.iter().all(|key| self.pressed.contains(key));
            if active != binding.active {
                binding.active = active;
                if binding.action > PUSH_MUTE && active {
                    emit(binding.action, true);
                }
            }
        }
        self.report_held(before, emit);
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn shortcut(&mut self, id: u64, down: bool, mut emit: impl FnMut(usize, bool)) {
        let before = self.held();
        if let Some(binding) = self.bindings.iter_mut().find(|binding| binding.id == id) {
            if binding.active == down {
                return;
            }
            binding.active = down;
            if binding.action > PUSH_MUTE && down {
                emit(binding.action, true);
            }
        }
        self.report_held(before, emit);
    }

    fn held(&self) -> [bool; 2] {
        [TALK, PUSH_MUTE].map(|action| {
            self.bindings
                .iter()
                .any(|binding| binding.action == action && binding.active)
        })
    }

    fn report_held(&self, before: [bool; 2], mut emit: impl FnMut(usize, bool)) {
        for (action, (old, new)) in before.into_iter().zip(self.held()).enumerate() {
            if old != new {
                emit(action, new);
            }
        }
    }

    /// Whether the key is one of a push-to-talk binding's.
    pub fn talks(&self, key: u32) -> bool {
        self.bindings
            .iter()
            .any(|binding| binding.action == TALK && binding.keys.contains(&key))
    }

    pub fn release(&mut self, mut emit: impl FnMut(usize, bool)) {
        let before = self.held();
        for binding in &mut self.bindings {
            binding.active = false;
        }
        self.pressed.clear();
        self.report_held(before, &mut emit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_push_to_talk_keys_talk() {
        let matcher = Matcher::new(vec![
            Binding::new(0, TALK, vec![29, 47]),
            Binding::new(1, 2, vec![50]),
        ]);
        assert!(matcher.talks(47));
        assert!(matcher.talks(29));
        assert!(!matcher.talks(50));
        assert!(!matcher.talks(48));
    }

    #[test]
    fn a_chord_fires_once_and_rearms_after_any_component_is_released() {
        let mut matcher = Matcher::new(vec![Binding::new(1, 2, vec![1, 2, 3])]);
        let mut events = Vec::new();
        for (key, down) in [
            (3, true),
            (1, true),
            (2, true),
            (3, true),
            (2, true),
            (1, false),
            (1, true),
        ] {
            matcher.key(key, down, |action, down| events.push((action, down)));
        }
        assert_eq!(events, [(2, true), (2, true)]);
    }

    #[test]
    fn overlapping_talk_bindings_release_only_when_both_are_up() {
        let mut matcher = Matcher::new(vec![
            Binding::new(1, TALK, vec![1]),
            Binding::new(2, TALK, vec![2]),
        ]);
        let mut events = Vec::new();
        for (key, down) in [(1, true), (2, true), (1, false), (2, false)] {
            matcher.key(key, down, |a, d| events.push((a, d)));
        }
        assert_eq!(events, [(TALK, true), (TALK, false)]);
    }

    #[test]
    fn temporary_mute_is_independent_and_shutdown_releases_held_actions() {
        let mut matcher = Matcher::new(vec![
            Binding::new(1, TALK, vec![1]),
            Binding::new(2, PUSH_MUTE, vec![2]),
        ]);
        let mut events = Vec::new();
        matcher.key(1, true, |a, d| events.push((a, d)));
        matcher.key(2, true, |a, d| events.push((a, d)));
        matcher.release(|a, d| events.push((a, d)));
        assert_eq!(
            events,
            [
                (TALK, true),
                (PUSH_MUTE, true),
                (TALK, false),
                (PUSH_MUTE, false)
            ]
        );
    }

    #[test]
    fn portal_ids_share_repeat_and_hold_semantics() {
        let mut matcher = Matcher::new(vec![
            Binding::new(41, 2, vec![]),
            Binding::new(42, TALK, vec![]),
        ]);
        let mut events = Vec::new();
        for (id, down) in [(41, true), (41, true), (41, false), (42, true), (42, false)] {
            matcher.shortcut(id, down, |a, d| events.push((a, d)));
        }
        assert_eq!(events, [(2, true), (TALK, true), (TALK, false)]);
    }

    #[test]
    fn resuming_does_not_trigger_keys_held_during_editing() {
        let mut matcher = Matcher::new(vec![Binding::new(1, 2, vec![1])]);
        matcher.block(1);
        let mut events = Vec::new();
        for down in [true, true, false, true] {
            matcher.key(1, down, |a, d| events.push((a, d)));
        }
        assert_eq!(events, [(2, true)]);
    }
}

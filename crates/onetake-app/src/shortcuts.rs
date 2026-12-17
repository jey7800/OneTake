use std::time::Instant;
use windows::Win32::UI::{
    Input::KeyboardAndMouse::*,
    WindowsAndMessaging::{MSG, WM_HOTKEY},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Record,
    Pause,
    Mark,
    Scroll,
    Toggle,
    Pass,
}
const ACTIONS: [Action; 6] = [
    Action::Record,
    Action::Pause,
    Action::Mark,
    Action::Scroll,
    Action::Toggle,
    Action::Pass,
];
const BASE: i32 = 0x4510;
pub fn message(msg: &MSG) -> Option<(Action, Instant)> {
    if msg.message != WM_HOTKEY || !msg.hwnd.0.is_null() {
        return None;
    }
    let index = msg.wParam.0.checked_sub(BASE as usize)?;
    Some((*ACTIONS.get(index)?, Instant::now()))
}

// Register only while sources are previewed. Windows owns conflict detection.
pub struct Keys {
    pub requested: [char; 3],
    pub letters: [char; 3],
    pub active: [bool; 3],
}
impl Keys {
    pub fn register(letters: [char; 3]) -> Self {
        let mut active = [false; 3];
        for (i, key) in letters.iter().enumerate() {
            if key.is_ascii_uppercase() {
                active[i] = unsafe {
                    RegisterHotKey(
                        None,
                        BASE + i as i32,
                        MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                        *key as u32,
                    )
                }
                .is_ok()
            }
        }
        let requested = letters;
        let mut letters = letters;
        if !active[2]
            && letters[2] == 'M'
            && !letters.contains(&'K')
            && unsafe {
                RegisterHotKey(
                    None,
                    BASE + 2,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    'K' as u32,
                )
            }
            .is_ok()
        {
            letters[2] = 'K';
            active[2] = true;
        }
        Self {
            requested,
            letters,
            active,
        }
    }
}
impl Drop for Keys {
    fn drop(&mut self) {
        for (i, &ok) in self.active.iter().enumerate() {
            if ok {
                unsafe {
                    let _ = UnregisterHotKey(None, BASE + i as i32);
                }
            }
        }
    }
}

// These keys exist only while the project has a script.
pub struct ReaderKeys {
    pub active: [bool; 3],
    pub play: &'static str,
}
impl ReaderKeys {
    pub fn register() -> Self {
        let bind = |i, key| unsafe {
            RegisterHotKey(
                None,
                BASE + 3 + i,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                key,
            )
            .is_ok()
        };
        let mut active = [
            bind(0, VK_SPACE.0 as u32),
            bind(1, 'T' as u32),
            bind(2, 'L' as u32),
        ];
        let play = if !active[0] && bind(0, VK_F8.0 as u32) {
            active[0] = true;
            "F8"
        } else {
            "Space"
        };
        Self { active, play }
    }
}
impl Drop for ReaderKeys {
    fn drop(&mut self) {
        for (i, &ok) in self.active.iter().enumerate() {
            if ok {
                unsafe {
                    let _ = UnregisterHotKey(None, BASE + 3 + i as i32);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY;
    #[test]
    fn filter_thread_messages() {
        let mut msg = MSG::default();
        msg.wParam.0 = BASE as usize;
        assert!(message(&msg).is_none());
        msg.message = WM_HOTKEY;
        for (i, key) in ACTIONS.iter().enumerate() {
            msg.wParam.0 = BASE as usize + i;
            assert_eq!(message(&msg).unwrap().0, *key);
        }
        msg.wParam.0 += 1;
        assert!(message(&msg).is_none());
    }
    #[test]
    #[ignore = "Temporarily registers shortcuts without generating any input"]
    fn register_release() {
        let reader = ReaderKeys::register();
        let active = reader.active;
        let play = reader.play;
        println!("Reader keys {play}, T, L: {active:?}");
        std::thread::spawn(move || {
            let competing = ReaderKeys::register();
            assert!(!competing.active[0] || competing.play != play);
            assert!(!competing.active[1] && !competing.active[2]);
        })
        .join()
        .unwrap();
        drop(reader);
        assert_eq!(ReaderKeys::register().active, active);
        let keys = Keys::register(['R', 'P', 'M']);
        assert_eq!(keys.active, [true; 3]);
        let bound = keys.letters;
        println!("Bound keys: {bound:?}");
        std::thread::spawn(move || {
            let competing = Keys::register(bound);
            assert!(!competing.active[0] && !competing.active[1]);
            assert!(!competing.active[2] || competing.letters[2] != bound[2]);
        })
        .join()
        .unwrap();
        drop(keys);
        assert_eq!(Keys::register(['R', 'P', 'M']).active, [true; 3]);
    }
}

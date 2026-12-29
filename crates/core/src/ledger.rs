//! What we have pressed and not yet released.

use crate::action::Key;

#[derive(Debug, Default)]
pub struct Ledger {
    held: Vec<(Key, u32)>,
}

impl Ledger {
    /// True when the press has to be sent: the key was not already down.
    pub fn press(&mut self, key: Key) -> bool {
        if let Some((_, count)) = self.held.iter_mut().find(|(k, _)| *k == key) {
            *count += 1;
            return false;
        }
        self.held.push((key, 1));
        true
    }

    /// True when the release has to be sent: nothing else is holding the key.
    pub fn release(&mut self, key: Key) -> bool {
        let Some(i) = self.held.iter().position(|(k, _)| *k == key) else { return false };
        self.held[i].1 -= 1;
        if self.held[i].1 > 0 {
            return false;
        }
        self.held.remove(i);
        true
    }

    /// Empties the ledger and returns what to release, last pressed first.
    pub fn release_all(&mut self) -> Vec<Key> {
        self.held.drain(..).rev().map(|(k, _)| k).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_keys_stay_down_until_the_last_release() {
        let mut l = Ledger::default();
        assert!(l.press(Key::Vk(17)));
        assert!(!l.press(Key::Vk(17)));
        assert!(!l.release(Key::Vk(17)));
        assert!(l.release(Key::Vk(17)));
        assert!(!l.release(Key::Vk(17)));
        l.press(Key::Vk(1));
        l.press(Key::Vk(2));
        assert_eq!(l.release_all(), [Key::Vk(2), Key::Vk(1)]);
        assert!(l.is_empty());
    }
}

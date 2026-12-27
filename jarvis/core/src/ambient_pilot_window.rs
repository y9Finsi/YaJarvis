//! Bounded RAM-only speech window for the local silent pilot. Not serializable
//! or debuggable, and never shared with normal voice sessions or long-term memory.

use crate::ambient_policy::MAX_RECENT_TEXT_CHARS;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const MAX_FRAGMENTS: usize = 12;

pub(super) struct EphemeralText(pub(super) String);

impl Drop for EphemeralText {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// Wipe the strings we own before release. This is not a guarantee about copies
/// in the recognizer, serializer, IPC, or decision process.
pub(super) fn wipe(text: &mut String) {
    // SAFETY: replacing UTF-8 bytes with NUL leaves valid UTF-8 at function exit.
    for byte in unsafe { text.as_bytes_mut() } {
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    text.clear();
}

struct Fragment {
    started_at: Instant,
    text: EphemeralText,
    chars: usize,
}

#[derive(Default)]
pub(super) struct SpeechWindow {
    generation: Option<u64>,
    fragments: VecDeque<Fragment>,
    chars: usize,
}

impl SpeechWindow {
    pub(super) fn clear(&mut self) {
        self.fragments.clear();
        self.chars = 0;
        self.generation = None;
    }

    fn drop_oldest(&mut self) {
        if let Some(fragment) = self.fragments.pop_front() {
            self.chars -= fragment.chars;
        }
    }

    pub(super) fn reconcile(&mut self, generation: u64, now: Instant, window: Duration) {
        if self.generation != Some(generation) {
            self.clear();
            self.generation = Some(generation);
        }
        while self.fragments.front().is_some_and(|fragment| {
            now.checked_duration_since(fragment.started_at)
                .is_none_or(|age| age >= window)
        }) {
            self.drop_oldest();
        }
    }

    pub(super) fn push(
        &mut self,
        started_at: Instant,
        now: Instant,
        window: Duration,
        spoken: EphemeralText,
    ) -> bool {
        if self.generation.is_none()
            || now
                .checked_duration_since(started_at)
                .is_none_or(|age| age >= window)
            || self
                .fragments
                .back()
                .is_some_and(|previous| started_at < previous.started_at)
        {
            return false;
        }
        // Keep one line per fragment. Do not retain STT control characters or
        // permit embedded line breaks to spoof the fragment boundaries.
        let mut text = EphemeralText(String::with_capacity(
            spoken.0.len().min(MAX_RECENT_TEXT_CHARS * 4),
        ));
        let mut chars = 0;
        let mut space = false;
        for c in spoken.0.chars() {
            if c.is_whitespace() || c.is_control() {
                space = chars > 0;
            } else {
                if chars + usize::from(space) >= MAX_RECENT_TEXT_CHARS {
                    break;
                }
                if space {
                    text.0.push(' ');
                    chars += 1;
                    space = false;
                }
                text.0.push(c);
                chars += 1;
            }
        }
        if chars == 0 {
            return false;
        }
        while self.fragments.len() >= MAX_FRAGMENTS
            || self.chars + chars + self.fragments.len() > MAX_RECENT_TEXT_CHARS
        {
            self.drop_oldest();
        }
        self.chars += chars;
        self.fragments.push_back(Fragment {
            started_at,
            text,
            chars,
        });
        true
    }

    pub(super) fn render(&self, now: Instant, window: Duration) -> Option<(EphemeralText, u64)> {
        let age = now.checked_duration_since(self.fragments.front()?.started_at)?;
        let remaining = window.checked_sub(age)?.as_millis() as u64;
        if remaining == 0 {
            return None;
        }
        let mut text = EphemeralText(String::with_capacity(self.chars * 4 + self.fragments.len()));
        for fragment in &self.fragments {
            if !text.0.is_empty() {
                text.0.push('\n');
            }
            text.0.push_str(&fragment.text.0);
        }
        Some((text, remaining))
    }
}

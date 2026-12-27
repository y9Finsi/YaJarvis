//! Passive, opt-in system events. No microphone, model requests, playback,
//! tools, identifiers in the response, or persistent event history.
use serde::Serialize;
use std::{collections::VecDeque, time::{Duration, Instant}};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    LocalProviderUnavailable,
    LocalProviderAvailable,
    VoiceReplyFailed,
    VoiceReplyRecovered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Event {
    sequence: u64,
    kind: Kind,
    at_ms: u64,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Snapshot {
    enabled: bool,
    audible: bool,
    expires_at_ms: Option<u64>,
    local_runtime_ready: Option<bool>,
    last_event: Option<Event>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AudioTicket {
    grant: u64,
    sequence: u64,
    kind: Kind,
}

impl AudioTicket {
    pub fn samples(self) -> Option<Vec<i16>> {
        let bytes: &[u8] = match self.kind {
            Kind::LocalProviderUnavailable => include_bytes!("../assets/proactive/local_provider_unavailable.pcm"),
            Kind::LocalProviderAvailable => include_bytes!("../assets/proactive/local_provider_available.pcm"),
            Kind::VoiceReplyFailed => include_bytes!("../assets/proactive/voice_reply_failed.pcm"),
            Kind::VoiceReplyRecovered => include_bytes!("../assets/proactive/voice_reply_recovered.pcm"),
        };
        // Raw PCM only: signed little-endian 16kHz mono, bounded to 0.3–3s.
        if !(9_600..=96_000).contains(&bytes.len()) || bytes.len() % 2 != 0 { return None; }
        let pcm: Vec<_> = bytes.chunks_exact(2).map(|p| i16::from_le_bytes([p[0], p[1]])).collect();
        pcm.iter().any(|s| s.unsigned_abs() >= 512).then_some(pcm)
    }
}

struct Grant {
    serial: u64,
    audible: bool,
    attempted: u64,
    playing_sequence: Option<u64>,
    audio_charged: bool,
    last_event_monotonic: Option<Instant>,
    profile: String,
    engine: String,
    expires: Instant,
    expires_at_ms: u64,
    runtime_ready: Option<bool>,
    voice_ok: Option<bool>,
    last_event: Option<Event>,
    sequence: u64,
}

#[derive(Default)]
pub(crate) struct Events {
    grant: Option<Grant>,
    serial: u64,
    spoken: VecDeque<Instant>,
}

impl Events {
    pub fn clear(&mut self) {
        self.grant = None;
    }

    pub fn synchronize(&mut self, profile: &str, engine: &str, private: bool, now: Instant) {
        if self.grant.as_ref().is_some_and(|g| {
            private || now >= g.expires || g.profile != profile || g.engine != engine
        }) {
            self.clear();
        }
    }

    pub fn enable(
        &mut self, profile: &str, engine: &str, consent: bool, minutes: u32,
        now: Instant, wall_ms: u64, audible: bool,
    ) -> Result<(), &'static str> {
        if !consent || !(1..=480).contains(&minutes) || profile.is_empty() || self.grant.is_some() {
            return Err("Нужно отдельное согласие на срок до 8 часов. Сначала остановите действующий режим.");
        }
        let duration = Duration::from_secs(u64::from(minutes) * 60);
        self.serial = self.serial.saturating_add(1);
        self.grant = Some(Grant {
            serial: self.serial,
            audible,
            attempted: 0,
            playing_sequence: None,
            audio_charged: false,
            last_event_monotonic: None,
            profile: profile.to_owned(),
            engine: engine.to_owned(),
            expires: now + duration,
            expires_at_ms: wall_ms.saturating_add(duration.as_millis() as u64),
            runtime_ready: None,
            voice_ok: None,
            last_event: None,
            sequence: 0,
        });
        Ok(())
    }

    pub fn enabled(&self) -> bool { self.grant.is_some() }

    // Initial process observation establishes a baseline, not a notification.
    // This is local runtime availability, never a claim about a remote service.
    pub fn runtime(&mut self, ready: bool, wall_ms: u64) {
        let Some(g) = self.grant.as_mut() else { return };
        if let Some(previous) = g.runtime_ready.replace(ready) && previous != ready {
            let kind = if ready { Kind::LocalProviderAvailable } else { Kind::LocalProviderUnavailable };
            Self::record(g, kind, wall_ms);
        }
    }

    // A real failed foreground turn, or its first successful loud PCM enqueue.
    // A successful initial turn is not recovery; errors are not sent as strings.
    pub fn voice(&mut self, profile: &str, engine: &str, success: bool, wall_ms: u64) {
        let Some(g) = self.grant.as_mut() else { return };
        if g.profile != profile || g.engine != engine { return; }
        let kind = match (g.voice_ok.replace(success), success) {
            (None | Some(true), false) => Kind::VoiceReplyFailed,
            (Some(false), true) => Kind::VoiceReplyRecovered,
            _ => return,
        };
        Self::record(g, kind, wall_ms);
    }

    fn record(g: &mut Grant, kind: Kind, wall_ms: u64) {
        g.sequence = g.sequence.saturating_add(1);
        // Latest-only replacement: bounded memory, no notifications queue/flood.
        g.last_event = Some(Event { sequence: g.sequence, kind, at_ms: wall_ms });
        g.last_event_monotonic = Some(Instant::now());
    }

    /// Drop any pending/playing announcement on wake, stop or mute; keep panel status.
    pub fn cancel_audio(&mut self) {
        if let Some(g) = self.grant.as_mut() {
            g.attempted = g.sequence;
            g.playing_sequence = None;
        }
    }

    /// Single-slot, one attempt per event, no stale speech replay after pauses.
    /// Rate history survives re-grants during this process; charge only first PCM.
    pub fn take_audio(&mut self, now: Instant) -> Option<AudioTicket> {
        self.spoken.retain(|t| now.saturating_duration_since(*t) < Duration::from_secs(3600));
        let g = self.grant.as_mut()?;
        let event = g.last_event?;
        if !g.audible || now >= g.expires || g.attempted >= event.sequence { return None; }
        g.attempted = event.sequence;
        if self.spoken.len() >= 2
            || self.spoken.back().is_some_and(|t| now.saturating_duration_since(*t) < Duration::from_secs(600))
            || g.last_event_monotonic.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(15))
        { return None; }
        g.playing_sequence = Some(event.sequence);
        g.audio_charged = false;
        Some(AudioTicket { grant: g.serial, sequence: event.sequence, kind: event.kind })
    }

    pub fn audio_current(&self, ticket: AudioTicket, now: Instant) -> bool {
        self.grant.as_ref().is_some_and(|g| g.audible && g.serial == ticket.grant
            && g.sequence == ticket.sequence && g.playing_sequence == Some(ticket.sequence)
            && now < g.expires
            && g.last_event_monotonic.is_some_and(|t| now.saturating_duration_since(t) <= Duration::from_secs(15)))
    }

    pub fn charge_audio(&mut self, ticket: AudioTicket, now: Instant) {
        if !self.audio_current(ticket, now) { return; }
        let Some(g) = self.grant.as_mut() else { return };
        if !g.audio_charged {
            g.audio_charged = true;
            self.spoken.push_back(now);
        }
    }

    pub fn finish_audio(&mut self, ticket: AudioTicket) {
        if let Some(g) = self.grant.as_mut() && g.serial == ticket.grant && g.playing_sequence == Some(ticket.sequence) {
            g.playing_sequence = None;
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            enabled: self.enabled(),
            audible: self.grant.as_ref().is_some_and(|g| g.audible),
            expires_at_ms: self.grant.as_ref().map(|g| g.expires_at_ms),
            local_runtime_ready: self.grant.as_ref().and_then(|g| g.runtime_ready),
            last_event: self.grant.as_ref().and_then(|g| g.last_event),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_observed_changes_are_reported_and_payload_is_neutral() {
        let mut events = Events::default();
        let now = Instant::now();
        events.voice("p1", "engine", false, 1);
        assert!(events.snapshot().last_event.is_none());
        assert!(events.enable("p1", "engine", false, 30, now, 0, false).is_err());
        assert!(events.enable("p1", "engine", true, 0, now, 0, false).is_err());
        events.enable("p1", "engine", true, 30, now, 0, false).unwrap();
        assert!(events.enable("p1", "engine", true, 30, now, 0, false).is_err());
        events.runtime(true, 1);
        events.voice("p1", "engine", true, 100);
        assert!(events.snapshot().last_event.is_none());
        events.voice("foreign", "engine", false, 101);
        assert!(events.snapshot().last_event.is_none());
        events.voice("p1", "changed_engine", false, 102);
        assert!(events.snapshot().last_event.is_none());
        events.voice("p1", "engine", false, 2);
        events.voice("p1", "engine", false, 3);
        assert_eq!(events.snapshot().last_event.unwrap().sequence, 1);
        events.voice("p1", "engine", true, 4);
        events.voice("p1", "engine", true, 5);
        assert_eq!(events.snapshot().last_event.unwrap().kind, Kind::VoiceReplyRecovered);
        events.runtime(false, 6);
        events.runtime(false, 7);
        events.runtime(true, 8);
        let last = events.snapshot().last_event.unwrap();
        assert_eq!(last.sequence, 4);
        assert_eq!(last.kind, Kind::LocalProviderAvailable);
        let wire = serde_json::to_value(events.snapshot()).unwrap();
        assert!(wire.get("profile").is_none());
        assert!(wire.get("engine").is_none());
        assert!(wire["last_event"].get("text").is_none());
        assert!(!serde_json::to_string(&wire).unwrap().contains("p1"));
    }
    #[test]
    fn audio_requires_separate_opt_in_and_is_single_slot_rate_limited() {
        let mut events = Events::default();
        let now = Instant::now();
        events.enable("p1", "engine", true, 480, now, 0, false).unwrap();
        events.voice("p1", "engine", false, 1);
        assert!(events.take_audio(now).is_none());
        events.clear();
        events.enable("p1", "engine", true, 480, now, 0, true).unwrap();
        events.voice("p1", "engine", false, 2);
        let first = events.take_audio(Instant::now()).unwrap();
        assert!(first.samples().is_some());
        events.cancel_audio();
        assert!(!events.audio_current(first, now));
        assert!(events.take_audio(now).is_none());
        events.voice("p1", "engine", true, 3);
        let second = events.take_audio(Instant::now()).unwrap();
        assert!(events.audio_current(second, now));
        assert!(!events.audio_current(second, Instant::now() + Duration::from_secs(16)), "stale event cannot play after a slow device open");
        events.charge_audio(second, now);
        events.charge_audio(second, now);
        assert_eq!(events.spoken.len(), 1);
        events.finish_audio(second);
        events.voice("p1", "engine", false, 4);
        assert!(events.take_audio(now).is_none(), "minimum interval charged only on PCM");
        events.clear();
        events.enable("p1", "engine", true, 480, now, 0, true).unwrap();
        events.voice("p1", "engine", false, 5);
        assert!(events.take_audio(now).is_none(), "regrant cannot reset rate limit");
    }

    #[test]
    fn consent_expires_monotonically_and_never_survives_private_mode_or_profile_change() {
        let mut events = Events::default();
        let now = Instant::now();
        events.enable("p1", "e1", true, 1, now, 0, false).unwrap();
        events.voice("p1", "e1", false, 1);
        events.synchronize("p1", "e1", false, now + Duration::from_secs(60));
        assert!(!events.enabled());
        assert!(events.snapshot().last_event.is_none());
        events.enable("p1", "e1", true, 1, now, 0, false).unwrap();
        events.synchronize("p2", "e1", false, now);
        assert!(!events.enabled());
        events.enable("p1", "e1", true, 1, now, 0, false).unwrap();
        events.synchronize("p1", "e2", false, now);
        assert!(!events.enabled());
        events.enable("p1", "e1", true, 1, now, 0, false).unwrap();
        events.synchronize("p1", "e1", true, now);
        assert!(!events.enabled());
        events.enable("p1", "e1", true, 1, now, 0, false).unwrap();
        events.clear();
        assert!(!events.enabled());
        assert!(!Events::default().enabled());
    }
}

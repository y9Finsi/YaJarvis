//! Opt-in system metadata and individually approved fixed offline audio.
//! No microphone subscription, model requests, tools, or persistent event history.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, time::{Duration, Instant}};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
enum Kind {
    LocalProviderUnavailable,
    LocalProviderAvailable,
    VoiceReplyFailed,
    VoiceReplyRecovered,
}

const KINDS: [Kind; 4] = [
    Kind::LocalProviderUnavailable,
    Kind::LocalProviderAvailable,
    Kind::VoiceReplyFailed,
    Kind::VoiceReplyRecovered,
];

struct Phrase {
    text: &'static str,
    sha256: &'static str,
    pcm: &'static [u8],
}

impl Kind {
    fn bit(self) -> u8 { 1 << (self as u8) }

    fn phrase(self) -> Phrase {
        let (text, sha256, pcm): (_, _, &[u8]) = match self {
            Self::LocalProviderUnavailable => (
                "Голосовой сервис пока недоступен.",
                "ee6c75d2745035427fcd7086294384d28c2b1d07b14865147a309ad7e1cf283f",
                include_bytes!("../assets/proactive/local_provider_unavailable.pcm"),
            ),
            Self::LocalProviderAvailable => (
                "Голосовой сервис снова доступен.",
                "00a34355eec52698bd41bebe17e90d16e14c218a40e4ca5d2bffcbcf106bddbb",
                include_bytes!("../assets/proactive/local_provider_available.pcm"),
            ),
            Self::VoiceReplyFailed => (
                "Не удалось ответить голосом.",
                "09a2221c9600b56d25eca4b6500138b26d3ac5c02392578c3a34c5da7c0b05f3",
                include_bytes!("../assets/proactive/voice_reply_failed.pcm"),
            ),
            Self::VoiceReplyRecovered => (
                "Я снова могу отвечать.",
                "69521b03b02b15c64d873bd96daab161874d3e4351b8b3d3057e1765eba67c0b",
                include_bytes!("../assets/proactive/voice_reply_recovered.pcm"),
            ),
        };
        Phrase { text, sha256, pcm }
    }
}

#[derive(Serialize)]
struct CatalogPhrase {
    id: Kind,
    text: &'static str,
    sha256: &'static str,
}

#[derive(Serialize)]
pub(crate) struct Catalog {
    revision: String,
    phrases: Vec<CatalogPhrase>,
}

pub(crate) fn audio_catalog() -> &'static Catalog {
    static CATALOG: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| {
        let phrases: Vec<_> = KINDS.into_iter().map(|id| {
            let Phrase { text, sha256, .. } = id.phrase();
            CatalogPhrase { id, text, sha256 }
        }).collect();
        // Consent is bound to the exact IDs, text, and reviewed audio bytes.
        let wire = serde_json::to_vec(&phrases).expect("fixed public phrase catalog");
        Catalog { revision: hex::encode(Sha256::digest(wire)), phrases }
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AudioConsent {
    route_generation: u64,
    audience_generation: u64,
    catalog_revision: String,
    public_ack: bool,
    phrases: Vec<Kind>,
}

impl AudioConsent {
    fn approved(self, route_generation: u64, audience_generation: u64) -> Result<u8, &'static str> {
        const ERR: &str = "Отметьте точные фразы и подтвердите, что их могут слышать все присутствующие.";
        if self.route_generation != route_generation || self.audience_generation != audience_generation {
            return Err("Профиль или аудитория изменились. Подтвердите выбранные фразы заново.");
        }
        if !self.public_ack || self.catalog_revision != audio_catalog().revision
            || self.phrases.is_empty() || self.phrases.len() > KINDS.len()
        {
            return Err(ERR);
        }
        let mut approved = 0;
        for kind in self.phrases {
            if approved & kind.bit() != 0 { return Err(ERR); }
            approved |= kind.bit();
        }
        Ok(approved)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Event {
    sequence: u64,
    kind: Kind,
    at_ms: u64,
}

#[derive(Clone, Debug, Serialize)]
struct AudioScope { route_generation: u64, audience_generation: u64 }

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Snapshot {
    #[serde(skip_serializing_if = "Option::is_none")]
    audio_scope: Option<AudioScope>,
    enabled: bool,
    audible: bool,
    approved_phrases: Vec<Kind>,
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
        let Phrase { pcm: bytes, sha256, .. } = self.kind.phrase();
        // Signed little-endian 16kHz mono, bounded to 0.3–3s. A modified
        // asset is never played under a grant for the reviewed exact clip.
        if !(9_600..=96_000).contains(&bytes.len()) || bytes.len() % 2 != 0
            || hex::encode(Sha256::digest(bytes)) != sha256
        {
            return None;
        }
        let pcm: Vec<_> = bytes.chunks_exact(2).map(|p| i16::from_le_bytes([p[0], p[1]])).collect();
        pcm.iter().any(|s| s.unsigned_abs() >= 512).then_some(pcm)
    }
}

struct Grant {
    serial: u64,
    approved: u8,
    attempted: u64,
    playing_sequence: Option<u64>,
    audio_charged: bool,
    last_event_monotonic: Option<Instant>,
    profile: String,
    engine: String,
    route_generation: u64,
    audience_generation: u64,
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

    pub fn synchronize(&mut self, profile: &str, engine: &str, route_generation: u64, audience_generation: u64, private: bool, now: Instant) {
        if self.grant.as_ref().is_some_and(|g| {
            private || now >= g.expires || g.profile != profile || g.engine != engine || g.route_generation != route_generation
                || (g.approved != 0 && g.audience_generation != audience_generation)
        }) {
            self.clear();
        }
    }

    pub fn enable(
        &mut self, profile: &str, engine: &str, route_generation: u64, audience_generation: u64, consent: bool, minutes: u32,
        now: Instant, wall_ms: u64, audio_consent: Option<AudioConsent>,
    ) -> Result<(), &'static str> {
        if !consent || !(1..=480).contains(&minutes) || profile.is_empty() || self.grant.is_some() {
            return Err("Нужно отдельное согласие на срок до 8 часов. Сначала остановите действующий режим.");
        }
        let approved = audio_consent.map(|consent| consent.approved(route_generation, audience_generation)).transpose()?.unwrap_or(0);
        let duration = Duration::from_secs(u64::from(minutes) * 60);
        self.serial = self.serial.saturating_add(1);
        self.grant = Some(Grant {
            serial: self.serial,
            approved,
            attempted: 0,
            playing_sequence: None,
            audio_charged: false,
            last_event_monotonic: None,
            profile: profile.to_owned(),
            engine: engine.to_owned(),
            route_generation,
            audience_generation,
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

    pub fn revoke_audible(&mut self) {
        if self.grant.as_ref().is_some_and(|g| g.approved != 0) { self.clear(); }
    }

    // Initial process observation establishes a baseline, not a notification.
    // This is local runtime availability, never a claim about a remote service.
    pub fn runtime(&mut self, ready: bool, now: Instant, wall_ms: u64) {
        let Some(g) = self.grant.as_mut() else { return };
        if let Some(previous) = g.runtime_ready.replace(ready) && previous != ready {
            let kind = if ready { Kind::LocalProviderAvailable } else { Kind::LocalProviderUnavailable };
            Self::record(g, kind, now, wall_ms);
        }
    }

    // A real failed foreground turn, or its first successful loud PCM enqueue.
    // A successful initial turn is not recovery; errors are not sent as strings.
    pub fn voice(&mut self, profile: &str, engine: &str, success: bool, now: Instant, wall_ms: u64) {
        let Some(g) = self.grant.as_mut() else { return };
        if g.profile != profile || g.engine != engine { return; }
        let kind = match (g.voice_ok.replace(success), success) {
            (None | Some(true), false) => Kind::VoiceReplyFailed,
            (Some(false), true) => Kind::VoiceReplyRecovered,
            _ => return,
        };
        Self::record(g, kind, now, wall_ms);
    }

    fn record(g: &mut Grant, kind: Kind, now: Instant, wall_ms: u64) {
        g.sequence = g.sequence.saturating_add(1);
        // Latest-only replacement: bounded memory, no notifications queue/flood.
        g.last_event = Some(Event { sequence: g.sequence, kind, at_ms: wall_ms });
        g.last_event_monotonic = Some(now);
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
        if now >= g.expires || g.attempted >= event.sequence { return None; }
        g.attempted = event.sequence;
        if g.approved & event.kind.bit() == 0 || self.spoken.len() >= 2
            || self.spoken.back().is_some_and(|t| now.saturating_duration_since(*t) < Duration::from_secs(600))
            || g.last_event_monotonic.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(15))
        { return None; }
        g.playing_sequence = Some(event.sequence);
        g.audio_charged = false;
        Some(AudioTicket { grant: g.serial, sequence: event.sequence, kind: event.kind })
    }

    pub fn audio_current(&self, ticket: AudioTicket, now: Instant) -> bool {
        self.grant.as_ref().is_some_and(|g| g.approved & ticket.kind.bit() != 0 && g.serial == ticket.grant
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
            audio_scope: None,
            enabled: self.enabled(),
            audible: self.grant.as_ref().is_some_and(|g| g.approved != 0),
            approved_phrases: self.grant.as_ref().map_or_else(Vec::new, |g| {
                KINDS.into_iter().filter(|kind| g.approved & kind.bit() != 0).collect()
            }),
            expires_at_ms: self.grant.as_ref().map(|g| g.expires_at_ms),
            local_runtime_ready: self.grant.as_ref().and_then(|g| g.runtime_ready),
            last_event: self.grant.as_ref().and_then(|g| g.last_event),
        }
    }

    pub fn snapshot_for(&self, route_generation: u64, audience_generation: u64) -> Snapshot {
        let mut snapshot = self.snapshot();
        snapshot.audio_scope = Some(AudioScope { route_generation, audience_generation });
        snapshot
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn approval(phrases: Vec<Kind>) -> AudioConsent {
        AudioConsent { route_generation: 0, audience_generation: 0, catalog_revision: audio_catalog().revision.clone(), public_ack: true, phrases }
    }

    #[test]
    fn exact_public_catalog_clips_pass_format_digest_and_signal_check() {
        let wire = serde_json::to_value(audio_catalog()).unwrap();
        assert_eq!(wire["phrases"].as_array().unwrap().len(), KINDS.len());
        assert_eq!(wire["phrases"][0]["id"], "local_provider_unavailable");
        assert_eq!(wire["phrases"][0]["text"], "Голосовой сервис пока недоступен.");
        for kind in KINDS {
            assert!(AudioTicket { grant: 0, sequence: 0, kind }.samples().is_some());
        }
    }

    #[test]
    fn speech_consent_binds_revision_public_scope_and_each_phrase() {
        let now = Instant::now();
        let kind = Kind::VoiceReplyRecovered;
        let mut events = Events::default();
        for rejected in [
            approval(vec![]),
            approval(vec![kind, kind]),
            AudioConsent { catalog_revision: "stale".into(), ..approval(vec![kind]) },
            AudioConsent { public_ack: false, ..approval(vec![kind]) },
        ] {
            assert!(events.enable("p1", "engine", 0, 0, true, 30, now, 0, Some(rejected)).is_err());
            assert!(!events.enabled());
        }
        events.enable("p1", "engine", 0, 0, true, 30, now, 0, Some(approval(vec![kind]))).unwrap();
        events.voice("p1", "engine", false, now, 1);
        assert!(events.take_audio(now).is_none());
        assert_eq!(events.snapshot().last_event.unwrap().kind, Kind::VoiceReplyFailed);
        events.voice("p1", "engine", true, now, 2);
        let allowed = events.take_audio(now).unwrap();
        assert_eq!(allowed.kind, kind);
        assert_eq!(events.snapshot().approved_phrases, vec![kind]);
        assert!(!events.audio_current(allowed, now + Duration::from_secs(16)));
        events.clear();
        assert!(!events.audio_current(allowed, now));
    }
    #[test]
    fn old_route_or_audience_approval_cannot_activate_new_audible_grant() {
        let now = Instant::now();
        let mut events = Events::default();
        let old = approval(vec![Kind::VoiceReplyFailed]);
        assert!(events.enable("p1", "engine", 2, 0, true, 30, now, 0, Some(old)).is_err());
        assert!(events.enable("p1", "engine", 0, 2, true, 30, now, 0, Some(approval(vec![Kind::VoiceReplyFailed]))).is_err());
        let approved = AudioConsent { route_generation: 2, audience_generation: 2, ..approval(vec![Kind::VoiceReplyFailed]) };
        events.enable("p1", "engine", 2, 2, true, 30, now, 0, Some(approved)).unwrap();
        events.voice("p1", "engine", false, now, 1);
        let ticket = events.take_audio(now).unwrap();
        // Audience changes and changes back before a playback tick.
        events.synchronize("p1", "engine", 2, 4, false, now);
        assert!(!events.audio_current(ticket, now));
        assert!(!events.enabled());
        events.enable("p1", "engine", 2, 4, true, 30, now, 0, None).unwrap();
        events.revoke_audible();
        events.synchronize("p1", "engine", 2, 5, false, now);
        assert!(events.enabled(), "neutral panel-only metadata does not grant audio");
        assert!(events.take_audio(now).is_none());
    }

    #[test]
    fn only_observed_changes_are_reported_and_payload_is_neutral() {
        let mut events = Events::default();
        let now = Instant::now();
        events.voice("p1", "engine", false, now, 1);
        assert!(events.snapshot().last_event.is_none());
        assert!(events.enable("p1", "engine", 0, 0, false, 30, now, 0, None).is_err());
        assert!(events.enable("p1", "engine", 0, 0, true, 0, now, 0, None).is_err());
        events.enable("p1", "engine", 0, 0, true, 30, now, 0, None).unwrap();
        assert!(events.enable("p1", "engine", 0, 0, true, 30, now, 0, None).is_err());
        events.runtime(true, now, 1);
        events.voice("p1", "engine", true, now, 100);
        assert!(events.snapshot().last_event.is_none());
        events.voice("foreign", "engine", false, now, 101);
        assert!(events.snapshot().last_event.is_none());
        events.voice("p1", "changed_engine", false, now, 102);
        assert!(events.snapshot().last_event.is_none());
        events.voice("p1", "engine", false, now, 2);
        events.voice("p1", "engine", false, now, 3);
        assert_eq!(events.snapshot().last_event.unwrap().sequence, 1);
        events.voice("p1", "engine", true, now, 4);
        events.voice("p1", "engine", true, now, 5);
        assert_eq!(events.snapshot().last_event.unwrap().kind, Kind::VoiceReplyRecovered);
        events.runtime(false, now, 6);
        events.runtime(false, now, 7);
        events.runtime(true, now, 8);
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
        events.enable("p1", "engine", 0, 0, true, 480, now, 0, None).unwrap();
        events.voice("p1", "engine", false, now, 1);
        assert!(events.take_audio(now).is_none());
        events.clear();
        events.enable("p1", "engine", 0, 0, true, 480, now, 0, Some(approval(KINDS.to_vec()))).unwrap();
        events.voice("p1", "engine", false, now, 2);
        let first = events.take_audio(now).unwrap();
        assert!(first.samples().is_some());
        events.cancel_audio();
        assert!(!events.audio_current(first, now));
        assert!(events.take_audio(now).is_none());
        events.voice("p1", "engine", true, now, 3);
        let second = events.take_audio(now).unwrap();
        assert!(events.audio_current(second, now));
        assert!(!events.audio_current(second, now + Duration::from_secs(16)), "stale event cannot play after a slow device open");
        events.charge_audio(second, now);
        events.charge_audio(second, now);
        assert_eq!(events.spoken.len(), 1);
        events.finish_audio(second);
        events.voice("p1", "engine", false, now, 4);
        assert!(events.take_audio(now).is_none(), "minimum interval charged only on PCM");
        events.clear();
        events.enable("p1", "engine", 0, 0, true, 480, now, 0, Some(approval(KINDS.to_vec()))).unwrap();
        events.voice("p1", "engine", false, now, 5);
        assert!(events.take_audio(now).is_none(), "regrant cannot reset rate limit");
    }

    #[test]
    fn consent_expires_monotonically_and_never_survives_private_mode_or_profile_change() {
        let mut events = Events::default();
        let now = Instant::now();
        events.enable("p1", "e1", 0, 0, true, 1, now, 0, None).unwrap();
        events.voice("p1", "e1", false, now, 1);
        events.synchronize("p1", "e1", 0, 0, false, now + Duration::from_secs(60));
        assert!(!events.enabled());
        assert!(events.snapshot().last_event.is_none());
        events.enable("p1", "e1", 0, 0, true, 1, now, 0, None).unwrap();
        events.synchronize("p2", "e1", 0, 0, false, now);
        assert!(!events.enabled());
        events.enable("p1", "e1", 0, 0, true, 1, now, 0, None).unwrap();
        events.synchronize("p1", "e2", 0, 0, false, now);
        assert!(!events.enabled());
        events.enable("p1", "e1", 0, 0, true, 1, now, 0, None).unwrap();
        events.synchronize("p1", "e1", 2, 0, false, now);
        assert!(!events.enabled(), "A → B → A invalidates the first A grant");
        events.enable("p1", "e1", 0, 0, true, 1, now, 0, None).unwrap();
        events.synchronize("p1", "e1", 0, 0, true, now);
        assert!(!events.enabled());
        events.enable("p1", "e1", 0, 0, true, 1, now, 0, None).unwrap();
        events.clear();
        assert!(!events.enabled());
        assert!(!Events::default().enabled());
    }
}

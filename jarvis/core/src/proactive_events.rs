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
    audio_delivery: AudioDelivery,
}

/// Redacted result of the fixed local route. Opting in is not proof of sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum AudioDelivery {
    NotApproved,
    Pending,
    RateLimited,
    Expired,
    Cancelled,
    LocalOutputCompleted,
    Skipped,
    Interrupted,
    OutputError,
}

#[derive(Clone, Debug, Serialize)]
struct AudioScope { route_generation: u64, audience_generation: u64 }

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Snapshot {
    grant_revision: Option<u64>,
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
enum TicketPurpose { Event, Test }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AudioTicket {
    purpose: TicketPurpose,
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

/// A diagnostic is an explicit one-time panel action for an already-approved
/// exact local clip. There is no arbitrary phrase, provider, or event payload.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TestRequest {
    profile: String,
    engine: String,
    route_generation: u64,
    audience_generation: u64,
    grant_revision: u64,
    catalog_revision: String,
    phrase_id: Kind,
    consent_ack: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlaybackOutcome {
    LocalOutputCompleted,
    Skipped,
    Interrupted,
    OutputError,
}

#[derive(Clone, Copy)]
pub(crate) enum AudioAdmission {
    Ready,
    ForegroundBusy,
    Paused,
}

#[derive(Clone, Copy)]
struct TestSlot {
    id: u64,
    kind: Kind,
    expires: Instant,
}

struct Grant {
    serial: u64,
    approved: u8,
    attempted: u64,
    playing_sequence: Option<u64>,
    test_slot: Option<TestSlot>,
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
    test_serial: u64,
    last_test_attempt: Option<Instant>,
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
            test_slot: None,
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

    pub fn has_audio_grant(&self) -> bool {
        self.grant.as_ref().is_some_and(|g| g.approved != 0)
    }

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
        let audio_delivery = if g.approved & kind.bit() == 0 { AudioDelivery::NotApproved } else { AudioDelivery::Pending };
        g.last_event = Some(Event { sequence: g.sequence, kind, at_ms: wall_ms, audio_delivery });
        g.last_event_monotonic = Some(now);
    }

    /// Drop any pending/playing announcement on wake, stop or mute; keep panel status.
    pub fn cancel_audio(&mut self) {
        if let Some(g) = self.grant.as_mut() {
            g.attempted = g.sequence;
            if let Some(event) = g.last_event.as_mut().filter(|e| e.audio_delivery == AudioDelivery::Pending) {
                event.audio_delivery = AudioDelivery::Cancelled;
            }
            g.playing_sequence = None;
            g.test_slot = None;
        }
    }

    fn rate_available(&mut self, now: Instant) -> bool {
        self.spoken.retain(|t| now.saturating_duration_since(*t) < Duration::from_secs(3600));
        self.spoken.len() < 2
            && self.spoken.back().is_none_or(|t| now.saturating_duration_since(*t) >= Duration::from_secs(600))
    }

    /// Reserve a single diagnostic clip without manufacturing a runtime event.
    /// The ordinary limiter is shared with real notifications; no bypass.
    pub fn take_test_audio(&mut self, req: &TestRequest, now: Instant) -> Result<AudioTicket, &'static str> {
        if !req.consent_ack || req.catalog_revision != audio_catalog().revision {
            return Err("Подтвердите выбранную тестовую фразу по текущему каталогу.");
        }
        let rate_available = self.rate_available(now);
        let Some(g) = self.grant.as_mut() else { return Err("Голосовые уведомления не разрешены."); };
        if now >= g.expires || req.grant_revision != g.serial
            || req.profile != g.profile || req.engine != g.engine
            || req.route_generation != g.route_generation || req.audience_generation != g.audience_generation
            || g.approved & req.phrase_id.bit() == 0
        {
            return Err("Эта фраза не разрешена в текущем профиле и аудитории.");
        }
        if g.test_slot.is_some() || g.playing_sequence.is_some() {
            return Err("Уже есть голосовое уведомление. Тест не поставлен в очередь.");
        }
        if !rate_available {
            return Err("Общий лимит голосовых уведомлений: 10 минут между фразами, не более двух в час.");
        }
        if self.last_test_attempt.is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(30)) {
            return Err("Повторить попытку теста можно через 30 секунд.");
        }
        self.last_test_attempt = Some(now);
        self.test_serial = self.test_serial.checked_add(1).ok_or("Тестовый слот недоступен.")?;
        let id = self.test_serial;
        g.test_slot = Some(TestSlot { id, kind:req.phrase_id, expires:now + Duration::from_secs(5) });
        g.audio_charged = false;
        Ok(AudioTicket { purpose: TicketPurpose::Test, grant:g.serial, sequence:id, kind:req.phrase_id })
    }

    /// Single-slot, one attempt per event, no stale speech replay after pauses.
    /// Rate history survives re-grants during this process; charge only first PCM.
    #[cfg(test)]
    fn take_audio(&mut self, now: Instant) -> Option<AudioTicket> {
        self.take_audio_when(now, AudioAdmission::Ready)
    }

    pub fn take_audio_when(&mut self, now: Instant, admission: AudioAdmission) -> Option<AudioTicket> {
        let rate_available = self.rate_available(now);
        let g = self.grant.as_mut()?;
        let event = g.last_event.as_mut()?;
        if now >= g.expires || g.attempted >= event.sequence { return None; }
        if g.approved & event.kind.bit() == 0 {
            g.attempted = event.sequence;
            return None;
        }
        if g.last_event_monotonic.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(15)) {
            g.attempted = event.sequence;
            event.audio_delivery = AudioDelivery::Expired;
            return None;
        }
        // A real response can consume the output when its recovery event is
        // observed. Wait only for that transient foreground contention and
        // only within this event's existing single-slot freshness deadline.
        // Quiet/policy pauses are never deferred or replayed after they end.
        if matches!(admission, AudioAdmission::Paused) {
            g.attempted = event.sequence;
            event.audio_delivery = AudioDelivery::Skipped;
            return None;
        }
        if !rate_available {
            g.attempted = event.sequence;
            event.audio_delivery = AudioDelivery::RateLimited;
            return None;
        }
        if matches!(admission, AudioAdmission::ForegroundBusy) || g.test_slot.is_some() || g.playing_sequence.is_some() {
            return None;
        }
        g.attempted = event.sequence;
        g.playing_sequence = Some(event.sequence);
        g.audio_charged = false;
        Some(AudioTicket { purpose: TicketPurpose::Event, grant: g.serial, sequence: event.sequence, kind: event.kind })
    }

    pub fn audio_current(&self, ticket: AudioTicket, now: Instant) -> bool {
        self.grant.as_ref().is_some_and(|g| g.approved & ticket.kind.bit() != 0 && g.serial == ticket.grant
            && now < g.expires && match ticket.purpose {
                TicketPurpose::Event => g.sequence == ticket.sequence && g.playing_sequence == Some(ticket.sequence)
                    && g.last_event_monotonic.is_some_and(|t| now.saturating_duration_since(t) <= Duration::from_secs(15)),
                TicketPurpose::Test => g.test_slot.is_some_and(|test|
                    test.id == ticket.sequence && test.kind == ticket.kind && now < test.expires),
            })
    }

    pub fn charge_audio(&mut self, ticket: AudioTicket, now: Instant) {
        if !self.audio_current(ticket, now) { return; }
        let Some(g) = self.grant.as_mut() else { return };
        if !g.audio_charged {
            g.audio_charged = true;
            self.spoken.push_back(now);
        }
    }

    pub fn finish_audio(&mut self, ticket: AudioTicket, outcome: PlaybackOutcome) {
        if let Some(g) = self.grant.as_mut() && g.serial == ticket.grant {
            match ticket.purpose {
                TicketPurpose::Event if g.playing_sequence == Some(ticket.sequence) => {
                    g.playing_sequence = None;
                    if let Some(event) = g.last_event.as_mut().filter(|e| e.sequence == ticket.sequence) {
                        event.audio_delivery = match outcome {
                            PlaybackOutcome::LocalOutputCompleted => AudioDelivery::LocalOutputCompleted,
                            PlaybackOutcome::Skipped => AudioDelivery::Skipped,
                            PlaybackOutcome::Interrupted => AudioDelivery::Interrupted,
                            PlaybackOutcome::OutputError => AudioDelivery::OutputError,
                        };
                    }
                },
                TicketPurpose::Test if g.test_slot.is_some_and(|test| test.id == ticket.sequence) => {
                    g.test_slot = None;
                },
                _ => {}
            }
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            grant_revision: self.grant.as_ref().map(|g| g.serial),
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
            assert!(AudioTicket { purpose: TicketPurpose::Event, grant: 0, sequence: 0, kind }.samples().is_some());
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
    fn test_request(kind: Kind, grant_revision: u64) -> TestRequest {
        TestRequest { profile:"p1".into(), engine:"engine".into(), route_generation:0,
            audience_generation:0, grant_revision, catalog_revision:audio_catalog().revision.clone(),
            phrase_id:kind, consent_ack:true }
    }

    #[test]
    fn diagnostic_requires_exact_active_audible_scope_and_never_creates_event() {
        let now = Instant::now();
        let kind = Kind::VoiceReplyFailed;
        let mut events = Events::default();
        assert!(events.take_test_audio(&test_request(kind, 1), now).is_err());
        events.enable("p1", "engine", 0, 0, true, 30, now, 0, None).unwrap();
        assert!(events.take_test_audio(&test_request(kind, 1), now).is_err());
        events.clear();
        events.enable("p1", "engine", 0, 0, true, 30, now, 0, Some(approval(vec![kind]))).unwrap();
        events.runtime(true, now, 1); // Establish baseline, not a notification.
        let req = test_request(kind, 2);
        for bad in [
            TestRequest { consent_ack:false, ..test_request(kind, 2) },
            TestRequest { catalog_revision:"stale".into(), ..test_request(kind, 2) },
            TestRequest { profile:"other".into(), ..test_request(kind, 2) },
            TestRequest { engine:"other".into(), ..test_request(kind, 2) },
            TestRequest { route_generation:1, ..test_request(kind, 2) },
            TestRequest { audience_generation:1, ..test_request(kind, 2) },
            TestRequest { grant_revision:1, ..test_request(kind, 2) },
            test_request(Kind::VoiceReplyRecovered, 2),
        ] { assert!(events.take_test_audio(&bad, now).is_err()); }
        let ticket = events.take_test_audio(&req, now).unwrap();
        assert_eq!(ticket.purpose, TicketPurpose::Test);
        assert!(ticket.samples().is_some()); // only reads the embedded exact asset
        assert!(events.audio_current(ticket, now));
        assert!(events.snapshot().last_event.is_none());
        assert_eq!(events.snapshot().local_runtime_ready, Some(true));
        assert!(events.take_test_audio(&req, now).is_err(), "single slot, no queue");
        events.finish_audio(ticket, PlaybackOutcome::LocalOutputCompleted);
        assert!(!events.audio_current(ticket, now));
        assert!(events.take_test_audio(&req, now + Duration::from_secs(29)).is_err());
        let next = events.take_test_audio(&req, now + Duration::from_secs(30)).unwrap();
        assert!(!events.audio_current(next, now + Duration::from_secs(35)), "preview expires before late playback");
        events.finish_audio(next, PlaybackOutcome::LocalOutputCompleted);
        assert!(events.snapshot().last_event.is_none());
        assert!(events.spoken.is_empty(), "reservation is not proof of actual sound");
    }

    #[test]
    fn diagnostic_and_event_share_rate_budget_and_cancellation_invalidates_old_lease() {
        let now = Instant::now();
        let kind = Kind::VoiceReplyFailed;
        let mut events = Events::default();
        events.enable("p1","engine",0,0,true,120,now,0,Some(approval(vec![kind]))).unwrap();
        let req = test_request(kind, 1);
        let test = events.take_test_audio(&req, now).unwrap();
        events.voice("p1", "engine", false, now, 1);
        assert!(events.take_audio(now).is_none(), "test occupies the same output slot");
        events.charge_audio(test, now);
        events.charge_audio(test, now);
        assert_eq!(events.spoken.len(), 1);
        events.finish_audio(test, PlaybackOutcome::LocalOutputCompleted);
        assert!(events.take_audio(now).is_none(), "diagnostic cannot bypass the actual notification limiter");
        assert!(events.take_test_audio(&req, now + Duration::from_secs(599)).is_err());
        let test2 = events.take_test_audio(&req, now + Duration::from_secs(600)).unwrap();
        events.cancel_audio();
        assert!(!events.audio_current(test2, now + Duration::from_secs(600)));
        events.clear();
        events.enable("p1","engine",0,0,true,120,now,0,Some(approval(vec![kind]))).unwrap();
        assert!(events.take_test_audio(&req, now + Duration::from_secs(700)).is_err(), "another grant cannot use an old test click");
        let test3 = events.take_test_audio(&test_request(kind,2), now + Duration::from_secs(700)).unwrap();
        events.synchronize("p1","engine",0,1,false,now + Duration::from_secs(701));
        assert!(!events.audio_current(test3, now + Duration::from_secs(701)));
    }

    #[test]
    fn late_preview_cleanup_never_clears_or_charges_replacement_ticket() {
        let now = Instant::now();
        let kind = Kind::VoiceReplyFailed;
        let mut events = Events::default();
        events.enable("p1","engine",0,0,true,120,now,0,Some(approval(vec![kind]))).unwrap();
        let old = events.take_test_audio(&test_request(kind,1),now).unwrap();
        // Simulate cancellation while a blocking output worker still owns its
        // old ticket (e.g. stop/foreground during drain or a delayed response).
        events.cancel_audio();
        assert!(!events.audio_current(old,now));
        let later = now + Duration::from_secs(30);
        let fresh = events.take_test_audio(&test_request(kind,1),later).unwrap();
        assert_ne!(old, fresh);
        events.finish_audio(old, PlaybackOutcome::LocalOutputCompleted);
        events.charge_audio(old,later);
        assert!(events.audio_current(fresh,later));
        assert!(events.spoken.is_empty());
        events.clear();
        events.enable("p1","engine",0,0,true,120,later,0,Some(approval(vec![kind]))).unwrap();
        let later = later + Duration::from_secs(30);
        let fresh_grant = events.take_test_audio(&test_request(kind,2),later).unwrap();
        events.finish_audio(fresh, PlaybackOutcome::LocalOutputCompleted);
        events.charge_audio(fresh,later);
        assert!(events.audio_current(fresh_grant,later));
        assert!(events.spoken.is_empty());
        events.finish_audio(fresh_grant, PlaybackOutcome::LocalOutputCompleted);
        assert!(!events.audio_current(fresh_grant,later));
    }

    #[test]
    fn diagnostic_hourly_limit_and_grant_expiry_hold_at_exact_boundaries() {
        let now = Instant::now();
        let kind = Kind::VoiceReplyFailed;
        let mut events = Events::default();
        events.enable("p1","engine",0,0,true,120,now,0,Some(approval(vec![kind]))).unwrap();
        let req = test_request(kind,1);
        for elapsed in [0,600] {
            let at = now + Duration::from_secs(elapsed);
            let ticket = events.take_test_audio(&req,at).unwrap();
            events.charge_audio(ticket,at);
            events.finish_audio(ticket, PlaybackOutcome::LocalOutputCompleted);
        }
        assert_eq!(events.spoken.len(), 2);
        // Full hour is measured from the first accepted sample, not the click.
        assert!(events.take_test_audio(&req,now+Duration::from_secs(3599)).is_err());
        let boundary = now+Duration::from_secs(3600);
        let third = events.take_test_audio(&req,boundary).unwrap();
        events.finish_audio(third, PlaybackOutcome::LocalOutputCompleted);
        assert_eq!(events.spoken.len(), 1);
        // A ticket started near grant expiry cannot survive even if its own
        // independent 5-second diagnostic slot is still within its lifetime.
        let near_expiry = now+Duration::from_secs(7199);
        let last = events.take_test_audio(&req,near_expiry).unwrap();
        assert!(events.audio_current(last,near_expiry));
        let expires = now+Duration::from_secs(7200);
        assert!(!events.audio_current(last,expires));
        events.charge_audio(last,expires);
        assert!(events.take_test_audio(&req,expires).is_err());
        events.finish_audio(last, PlaybackOutcome::LocalOutputCompleted);
        assert!(events.spoken.is_empty());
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
    fn foreground_deferral_is_fresh_only_and_never_replays_past_pause_or_new_turn() {
        let now = Instant::now();
        let mut events = Events::default();
        events.enable("p1", "engine", 0, 0, true, 30, now, 0, Some(approval(KINDS.to_vec()))).unwrap();
        let voice = |events: &mut Events, success, sec| events.voice("p1", "engine", success, now + Duration::from_secs(sec), sec);
        voice(&mut events, false, 0);
        assert!(events.take_audio_when(now, AudioAdmission::ForegroundBusy).is_none());
        assert_eq!(events.snapshot().last_event.unwrap().audio_delivery, AudioDelivery::Pending);
        let ticket = events.take_audio(now + Duration::from_secs(8)).unwrap();
        assert!(ticket.samples().is_some());
        events.finish_audio(ticket, PlaybackOutcome::LocalOutputCompleted);
        assert_eq!(events.snapshot().last_event.unwrap().audio_delivery, AudioDelivery::LocalOutputCompleted);

        voice(&mut events, true, 20);
        assert!(events.take_audio_when(now + Duration::from_secs(22), AudioAdmission::ForegroundBusy).is_none());
        assert!(events.take_audio(now + Duration::from_secs(36)).is_none());
        assert_eq!(events.snapshot().last_event.unwrap().audio_delivery, AudioDelivery::Expired);
        voice(&mut events, false, 40);
        assert!(events.take_audio_when(now + Duration::from_secs(42), AudioAdmission::Paused).is_none());
        assert!(events.take_audio(now + Duration::from_secs(44)).is_none());
        assert_eq!(events.snapshot().last_event.unwrap().audio_delivery, AudioDelivery::Skipped);

        voice(&mut events, true, 50);
        assert!(events.take_audio_when(now + Duration::from_secs(52), AudioAdmission::ForegroundBusy).is_none());
        events.cancel_audio();
        assert!(events.take_audio(now + Duration::from_secs(54)).is_none());
        assert_eq!(events.snapshot().last_event.unwrap().audio_delivery, AudioDelivery::Cancelled);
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
        events.finish_audio(second, PlaybackOutcome::LocalOutputCompleted);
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

use super::*;
use crate::ambient_policy::{AmbientSettings, ApprovedFact, Availability, FactScope, ReasonCode};

const START_MS: u64 = 10_000;

fn now(at: Instant, offset: u64) -> Now {
    Now {
        wall: START_MS + offset,
        monotonic: at + Duration::from_millis(offset),
    }
}

fn fact(id: &str, topic: &str, line: &str) -> ApprovedFact {
    ApprovedFact {
        id: id.into(),
        topic: topic.into(),
        line: line.into(),
        profile: "test-owner".into(),
        source_ref: "fixture-only".into(),
        audience_scope: FactScope::Public,
        approved: true,
        expires_at_ms: START_MS + 120_000,
        revoked: false,
    }
}

fn start(policy: &mut AmbientPolicy, pilot: &mut Pilot, at: u64) -> Turn {
    policy
        .enable_grant(
            EnableGrantRequest {
                ttl_minutes: 1,
                consent_ack: true,
                stt_provider: RNNT_ID.into(),
            },
            at,
        )
        .unwrap();
    let scope = ConsentScope {
        grant_generation: policy.generation(),
        observed_audience: policy.audience,
    };
    pilot.scope = Some(scope);
    Turn {
        scope,
        generation: policy.generation(),
        pause_ms: 1200,
    }
}

fn setup() -> (Pilot, AmbientPolicy, Turn, Instant) {
    let mut policy = AmbientPolicy::from_settings(&AmbientSettings::default(), "test-owner", true);
    policy.availability = Availability::all_available();
    let mut pilot = Pilot::default();
    let turn = start(&mut policy, &mut pilot, START_MS);
    (pilot, policy, turn, Instant::now())
}

fn recognized(
    pilot: &mut Pilot,
    policy: &mut AmbientPolicy,
    turn: Turn,
    at: Now,
    text: &str,
    pending: bool,
) -> Option<PilotRequest> {
    pilot.decide_request(
        policy,
        turn,
        at,
        SegmentTiming {
            started_at: at.monotonic,
            utterance_end: at.monotonic,
        },
        EphemeralText(text.into()),
        pending,
    )
}

#[test]
fn multiple_fragments_rank_the_relevant_fourth_fact_before_truncating() {
    let (mut pilot, mut policy, turn, at) = setup();
    for (id, topic, line) in [
        ("a", "погода", "Сегодня ожидается дождь."),
        ("b", "автомобиль", "После поездки проверьте колеса."),
        ("c", "лес", "Поездка через заповедник."),
        (
            "d",
            "велосипеды",
            "Перед выездом проверьте давление в шинах.",
        ),
    ] {
        policy.facts.approve(fact(id, topic, line)).unwrap();
    }
    assert!(
        recognized(
            &mut pilot,
            &mut policy,
            turn,
            now(at, 1000),
            "Мы говорили о ВЕЛОСИПЕДАХ",
            true
        )
        .is_none()
    );
    assert_eq!(policy.budget.decision_calls_today, 0); // New speech cancels RPC, not history.
    let request = recognized(
        &mut pilot,
        &mut policy,
        turn,
        now(at, 4100),
        "А поездка завтра?",
        false,
    )
    .unwrap()
    .0
    .clone();
    assert_eq!(
        request.allowed_context.recent_text,
        "Мы говорили о ВЕЛОСИПЕДАХ\nА поездка завтра?"
    );
    // The top ranked candidate comes from the earlier fragment and was approved fourth.
    let ids: Vec<_> = request
        .candidates
        .iter()
        .map(|candidate| candidate.id.as_str())
        .collect();
    assert_eq!(ids, ["d", "b", "c"]);
    assert_eq!(request.audience, Audience::Unknown);
    assert_eq!(
        request.allowed_context.speaker_confidence,
        SpeakerConfidence::UnknownGroup
    );
}

#[test]
fn candidates_are_public_current_approved_owned_and_not_on_cooldown() {
    let (mut pilot, mut policy, _, at) = setup();
    // Even recognized owner does not grant the ambient pilot any more visibility.
    policy.set_audience(Audience::OwnerOnly);
    let turn = start(&mut policy, &mut pilot, START_MS);
    for scope in [FactScope::OwnerOnly, FactScope::Household] {
        let mut private = fact(
            &format!("private-{scope:?}"),
            "велосипед",
            "Велосипед, маршрут, мастерская.",
        );
        private.audience_scope = scope;
        policy.facts.approve(private).unwrap();
    }
    let mut foreign = fact("foreign", "велосипед", "Велосипед, маршрут, мастерская.");
    foreign.profile = "somebody-else".into();
    policy.facts.approve(foreign).unwrap();
    let mut expired = fact("expired", "велосипед", "Велосипед, маршрут, мастерская.");
    expired.expires_at_ms = START_MS + 100;
    policy.facts.approve(expired).unwrap();
    let mut unapproved = fact("unapproved", "велосипед", "Велосипед, маршрут, мастерская.");
    unapproved.approved = false;
    policy.facts.approve(unapproved).unwrap();
    policy
        .facts
        .approve(fact(
            "revoked",
            "велосипед",
            "Велосипед, маршрут, мастерская.",
        ))
        .unwrap();
    policy.revoke_fact("revoked");
    let turn = Turn {
        generation: policy.generation(),
        ..turn
    };
    policy
        .facts
        .approve(fact(
            "cooldown",
            "маршрут",
            "Велосипед, маршрут, мастерская.",
        ))
        .unwrap();
    policy.facts.mark_topic_used("маршрут", START_MS);
    for id in ["b-public", "a-public"] {
        policy
            .facts
            .approve(fact(id, "велосипед", "Мастерская открывается по субботам."))
            .unwrap();
    }
    let request = recognized(
        &mut pilot,
        &mut policy,
        turn,
        now(at, 100),
        "Велосипед, маршрут, мастерская",
        false,
    )
    .unwrap();
    assert_eq!(
        request
            .0
            .candidates
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["a-public", "b-public"]
    );
    let wire = serde_json::to_string(&request.0).unwrap();
    for secret in [
        "private",
        "foreign",
        "expired",
        "unapproved",
        "revoked",
        "cooldown",
        "fixture-only",
    ] {
        assert!(!wire.contains(secret));
    }
}

#[test]
fn no_public_candidates_or_consent_fail_closed_and_lexical_misses_do_not_call_rpc() {
    let (mut pilot, mut policy, turn, at) = setup();
    let mut private = fact("private", "поездка", "Велосипед.");
    private.audience_scope = FactScope::OwnerOnly;
    policy.facts.approve(private).unwrap();
    assert!(!pilot.synchronize(&mut policy, turn.scope, now(at, 100)));
    assert!(
        recognized(
            &mut pilot,
            &mut policy,
            turn,
            now(at, 100),
            "Первый велосипед",
            false
        )
        .is_none()
    );
    assert!(pilot.speech.render(at, Duration::from_secs(40)).is_none());
    policy
        .facts
        .approve(fact("public", "велосипед", "Велосипед готов."))
        .unwrap();
    assert!(
        recognized(
            &mut pilot,
            &mut policy,
            turn,
            now(at, 200),
            "Где тут есть кофе",
            false
        )
        .is_none()
    );
    policy.grant.consent_ack = false;
    assert!(
        recognized(
            &mut pilot,
            &mut policy,
            turn,
            now(at, 300),
            "Велосипед",
            false
        )
        .is_none()
    );
    assert!(
        pilot
            .speech
            .render(at + Duration::from_millis(300), Duration::from_secs(40))
            .is_none()
    );
    assert_eq!(policy.budget.decision_calls_today, 0);
}

#[test]
fn invalidation_wipes_window_and_never_reuses_already_recognized_speech() {
    for reason in [
        "revoke",
        "audience",
        "expiry",
        "voice-stop",
        "mute",
        "memory-off",
        "profile",
        "dnd",
    ] {
        let (mut pilot, mut policy, turn, at) = setup();
        policy
            .facts
            .approve(fact("public", "велосипед", "Велосипед готов."))
            .unwrap();
        assert!(
            recognized(
                &mut pilot,
                &mut policy,
                turn,
                now(at, 100),
                "Первый велосипед",
                true
            )
            .is_none()
        );
        assert!(
            pilot
                .speech
                .render(at + Duration::from_millis(100), Duration::from_secs(40))
                .is_some()
        );
        let mut second = now(at, 200);
        match reason {
            "revoke" => policy.stop_and_revoke(),
            "audience" => {
                policy.set_audience(Audience::Guest);
            }
            "expiry" => second.wall = START_MS + 60_000,
            "voice-stop" => policy.on_voice_stop(),
            "mute" => policy.set_muted(true),
            "memory-off" => policy.set_memory_enabled(false),
            "profile" => policy.set_profile("different-profile"),
            "dnd" => policy.silencers.dnd = true,
            _ => unreachable!(),
        }
        assert!(
            recognized(
                &mut pilot,
                &mut policy,
                turn,
                second,
                "Второй велосипед",
                false
            )
            .is_none(),
            "{reason}"
        );
        assert!(
            pilot
                .speech
                .render(second.monotonic, Duration::from_secs(40))
                .is_none(),
            "{reason}"
        );
        assert_eq!(policy.budget.decision_calls_today, 0, "{reason}");
        if matches!(reason, "revoke" | "audience" | "expiry") {
            assert!(pilot.scope.is_none(), "{reason}");
        }
    }
}

#[test]
fn a_late_old_grant_cannot_read_or_clear_the_new_grant() {
    let (mut pilot, mut policy, stale, at) = setup();
    policy
        .facts
        .approve(fact("public", "велосипед", "Велосипед готов."))
        .unwrap();
    assert!(
        recognized(
            &mut pilot,
            &mut policy,
            stale,
            now(at, 100),
            "Старый велосипед",
            true
        )
        .is_none()
    );
    policy.stop_and_revoke();
    let active = start(&mut policy, &mut pilot, START_MS + 200);
    assert!(
        recognized(
            &mut pilot,
            &mut policy,
            active,
            now(at, 300),
            "Первая новая фраза",
            true
        )
        .is_none()
    );
    assert!(
        recognized(
            &mut pilot,
            &mut policy,
            stale,
            now(at, 400),
            "Поздний старый результат",
            false
        )
        .is_none()
    );
    let request = recognized(
        &mut pilot,
        &mut policy,
        active,
        now(at, 500),
        "Велосипед теперь готов",
        false,
    )
    .unwrap();
    assert_eq!(
        request.0.allowed_context.recent_text,
        "Первая новая фраза\nВелосипед теперь готов"
    );
}

#[test]
fn old_future_and_foreign_generation_fragments_are_excluded_and_unicode_is_bounded() {
    let mut window = SpeechWindow::default();
    let start = Instant::now();
    let ttl = Duration::from_secs(2);
    let second = start + Duration::from_secs(1);
    let boundary = start + ttl;
    window.reconcile(7, start, ttl);
    assert!(window.push(start, start, ttl, EphemeralText("старый".into())));
    assert!(window.push(
        second,
        second,
        ttl,
        EphemeralText("новый\r\n кусок\0".into())
    ));
    window.reconcile(7, boundary, ttl);
    let (rendered, remaining) = window.render(boundary, ttl).unwrap();
    assert_eq!(rendered.0, "новый кусок");
    assert_eq!(remaining, 1000);
    assert!(!window.push(start, boundary, ttl, EphemeralText("просроченный".into())));
    assert!(!window.push(
        boundary + ttl,
        boundary,
        ttl,
        EphemeralText("будущий".into())
    ));
    let too_large = "я".repeat(ambient_policy::MAX_RECENT_TEXT_CHARS + 1);
    assert!(window.push(boundary, boundary, ttl, EphemeralText(too_large)));
    let (rendered, _) = window.render(boundary, ttl).unwrap();
    assert_eq!(
        rendered.0.chars().count(),
        ambient_policy::MAX_RECENT_TEXT_CHARS
    );
    assert!(rendered.0.chars().all(|c| c == 'я'));
    window.reconcile(8, boundary, ttl);
    assert!(window.render(boundary, ttl).is_none());
    for _ in 0..32 {
        assert!(window.push(boundary, boundary, ttl, EphemeralText("новая фраза".into())));
    }
    assert!(window.render(boundary, ttl).unwrap().0.0.lines().count() <= 12);
    window.reconcile(8, boundary + ttl, ttl);
    assert!(window.render(boundary + ttl, ttl).is_none());
}

fn accepted_reply(request: &PilotRequest, now_ms: u64) -> ambient_policy::ValidatedDecision {
    let candidate = request.0.candidates.first().unwrap();
    let wire = json!({
        "schema_version": ambient_policy::SCHEMA_VERSION,
        "generation": request.0.generation,
        "request_id": request.0.request_id,
        "decision": "comment",
        "candidate_id": candidate.id,
        "reason_code": "candidate_selected"
    });
    let accepted = ambient_policy::validate_decision_response(
        &request.0, Some(&wire.to_string()), request.0.generation,
        now_ms, now_ms + request.0.remaining_ms,
    );
    assert!(accepted.accepted);
    accepted
}

#[test]
fn decision_is_dry_run_only_and_one_request_can_resolve_once() {
    let (mut pilot, mut policy, turn, at) = setup();
    policy.facts.approve(fact("public", "велосипед", "Велосипед готов.")).unwrap();
    let request = recognized(&mut pilot, &mut policy, turn, now(at, 100), "Велосипед готов?", false).unwrap();
    let accepted = accepted_reply(&request, START_MS + 110);
    let response = json!({
        "schema_version": ambient_policy::SCHEMA_VERSION,
        "generation": turn.generation,
        "request_id": request.0.request_id,
        "decision": "comment",
        "candidate_id": "public",
        "reason_code": "candidate_selected",
        "tool_calls":[{"name":"example"}]
    });
    let bad = ambient_policy::validate_decision_response(
        &request.0, Some(&response.to_string()), turn.generation, START_MS + 120, START_MS + 1000,
    );
    assert_eq!(bad.reason_code, ReasonCode::MalformedReply);
    pilot.finish_decision(&mut policy, turn, &request.0, bad, now(at, 120), SegmentTiming { started_at: at, utterance_end: at });
    pilot.finish_decision(&mut policy, turn, &request.0, accepted, now(at, 130), SegmentTiming { started_at: at, utterance_end: at });
    assert_eq!(policy.budget.would_comment_today, 0, "a malformed first resolution cannot be replaced");
    assert_eq!(policy.budget.skipped_today, 1);

    let request = recognized(&mut pilot, &mut policy, turn, now(at, 200), "Велосипед ещё готов?", false).unwrap();
    let accepted = accepted_reply(&request, START_MS + 210);
    pilot.finish_decision(&mut policy, turn, &request.0, accepted.clone(), now(at, 210), SegmentTiming { started_at: at, utterance_end: at });
    pilot.finish_decision(&mut policy, turn, &request.0, accepted, now(at, 220), SegmentTiming { started_at: at, utterance_end: at });
    assert_eq!(policy.budget.decision_calls_today, 2);
    assert_eq!(policy.budget.would_comment_today, 1);
    assert_eq!(policy.budget.skipped_today, 1);
    assert_eq!(policy.budget.comments_completed_today, 0);
    assert!(policy.budget.recent_comment_timestamps_ms.is_empty());
    assert!(policy.continuation().is_none());
    assert!(!policy.evaluate_gate(GateStage::RunTool, START_MS + 220).allowed);
    assert!(!serde_json::to_string(&policy.status_snapshot(START_MS + 220)).unwrap().contains("Велосипед"));
}

#[test]
fn accepted_reply_cannot_mutate_stats_after_new_speech_fact_expiry_or_grant_revocation() {
    for case in ["new_speech", "expired_fact", "revoked", "hard_deadline", "stale_generation"] {
        let (mut pilot, mut policy, turn, at) = setup();
        let mut public = fact("public", "велосипед", "Велосипед готов.");
        if case == "expired_fact" { public.expires_at_ms = START_MS + 500; }
        policy.facts.approve(public).unwrap();
        let first = recognized(&mut pilot, &mut policy, turn, now(at, 100), "Велосипед готов?", false).unwrap();
        let old_reply = accepted_reply(&first, START_MS + 110);
        let mut finish_at = now(at, 300);
        let mut second = None;
        match case {
            "new_speech" => {
                second = recognized(&mut pilot, &mut policy, turn, now(at, 200), "Новая фраза о велосипеде", false);
                assert!(second.is_some());
            },
            "expired_fact" => finish_at = now(at, 500),
            "revoked" => policy.stop_and_revoke(),
            "hard_deadline" => {
                // Even if wall-clock time has not advanced, the monotonic
                // deadline cannot be extended by a clock correction.
                finish_at.monotonic = at + Duration::from_millis(100 + first.0.remaining_ms);
                finish_at.wall = START_MS + 100;
            },
            "stale_generation" => policy.on_voice_stop(),
            _ => unreachable!(),
        }
        pilot.finish_decision(&mut policy, turn, &first.0, old_reply, finish_at, SegmentTiming { started_at: at, utterance_end: at });
        assert_eq!(policy.budget.would_comment_today, 0, "{case}");
        assert_eq!(policy.budget.comments_completed_today, 0, "{case}");
        if let Some(second) = second {
            let accepted = accepted_reply(&second, START_MS + 310);
            pilot.finish_decision(&mut policy, turn, &second.0, accepted, now(at, 310), SegmentTiming { started_at: at, utterance_end: at });
            assert_eq!(policy.budget.would_comment_today, 1, "stale reply did not consume the new slot");
        }
    }
}

#[test]
fn future_or_reversed_segment_timing_never_enters_later_decision_context() {
    let (mut pilot, mut policy, turn, at) = setup();
    policy.facts.approve(fact("public", "велосипед", "Велосипед готов.")).unwrap();
    for timing in [
        SegmentTiming { started_at: at + Duration::from_millis(20), utterance_end: at + Duration::from_millis(10) },
        SegmentTiming { started_at: at + Duration::from_millis(10), utterance_end: at + Duration::from_millis(101) },
    ] {
        assert!(pilot.decide_request(&mut policy, turn, now(at, 100), timing,
            EphemeralText("Synthetic invalid timing велосипед".into()), false).is_none());
    }
    assert_eq!(policy.budget.decision_calls_today, 0);
    let valid = recognized(&mut pilot, &mut policy, turn, now(at, 200), "Велосипед?", false).unwrap();
    assert_eq!(valid.0.allowed_context.recent_text, "Велосипед?");
}

#[test]
fn status_uses_the_same_eligibility_as_the_silent_runtime() {
    use ambient_policy::{AmbientState, PauseReason};

    let (mut pilot, mut policy, turn, at) = setup();
    let when = now(at, 100);
    let status_is = |pilot: &mut Pilot,
                     policy: &mut AmbientPolicy,
                     state: AmbientState,
                     reason: PauseReason| {
        let snapshot = pilot.status(policy, when.wall);
        assert_eq!(snapshot.state, state);
        assert_eq!(snapshot.pause_reason, reason);
        assert_eq!(snapshot.enabled, state != AmbientState::Disabled);
        assert_eq!(snapshot.grant_active, state != AmbientState::Disabled);
        assert_eq!(
            pilot.synchronize(policy, turn.scope, when),
            state == AmbientState::Active
        );
        snapshot
    };
    status_is(
        &mut pilot,
        &mut policy,
        AmbientState::Paused,
        PauseReason::WaitingForContext,
    );

    // Private, revoked, expired, cooldown and foreign records cannot make
    // the status (or the mic admission) active. The neutral reason reveals
    // neither their existence nor why they are ineligible.
    let mut private = fact("secret", "secret-topic", "Secret text");
    private.audience_scope = FactScope::OwnerOnly;
    policy.facts.approve(private).unwrap();
    let mut expired = fact("expired", "expired-topic", "Expired text");
    expired.expires_at_ms = when.wall;
    policy.facts.approve(expired).unwrap();
    let mut foreign = fact("foreign", "foreign-topic", "Foreign text");
    foreign.profile = "somebody-else".into();
    policy.facts.approve(foreign).unwrap();
    policy
        .facts
        .approve(fact("revoked", "revoked-topic", "Revoked text"))
        .unwrap();
    policy.revoke_fact("revoked");
    policy
        .facts
        .approve(fact("cooldown", "cooldown-topic", "Cooldown text"))
        .unwrap();
    policy.facts.mark_topic_used("cooldown-topic", when.wall);
    let snapshot = status_is(
        &mut pilot,
        &mut policy,
        AmbientState::Paused,
        PauseReason::WaitingForContext,
    );
    let wire = serde_json::to_string(&snapshot).unwrap();
    assert!(wire.contains("waiting_for_context"));
    for private in [
        "secret",
        "expired-topic",
        "foreign-topic",
        "revoked-topic",
        "cooldown-topic",
        "Secret text",
    ] {
        assert!(!wire.contains(private));
    }

    policy
        .facts
        .approve(fact("useful", "велосипед", "Велосипед готов"))
        .unwrap();
    policy.availability.stt_available = false;
    status_is(
        &mut pilot,
        &mut policy,
        AmbientState::Paused,
        PauseReason::SttUnavailable,
    );
    policy.availability.stt_available = true;
    policy.availability.decision_plugin_available = false;
    status_is(
        &mut pilot,
        &mut policy,
        AmbientState::Paused,
        PauseReason::DecisionUnavailable,
    );
    policy.silencers.dnd = true;
    status_is(
        &mut pilot,
        &mut policy,
        AmbientState::Paused,
        PauseReason::Dnd,
    );
    policy.silencers.dnd = false;
    policy.availability.decision_plugin_available = true;
    status_is(
        &mut pilot,
        &mut policy,
        AmbientState::Active,
        PauseReason::None,
    );
    policy.facts.mark_topic_used("велосипед", when.wall);
    status_is(
        &mut pilot,
        &mut policy,
        AmbientState::Paused,
        PauseReason::WaitingForContext,
    );
}

#[test]
fn status_never_claims_an_active_grant_after_consent_changes_or_expires() {
    use ambient_policy::{AmbientState, PauseReason};

    for event in [
        "audience-changed",
        "audience-changed-back",
        "removed-consent",
        "no-pilot-scope",
        "expiry-while-muted",
        "stopped",
    ] {
        let (mut pilot, mut policy, turn, at) = setup();
        policy
            .facts
            .approve(fact("public", "велосипед", "Велосипед готов"))
            .unwrap();
        assert_eq!(
            pilot.status(&mut policy, START_MS).state,
            AmbientState::Active
        );
        assert!(
            recognized(
                &mut pilot,
                &mut policy,
                turn,
                now(at, 10),
                "Велосипед",
                true
            )
            .is_none()
        );
        let when = match event {
            "audience-changed" => {
                policy.set_audience(Audience::Guest);
                now(at, 100)
            }
            "audience-changed-back" => {
                policy.set_audience(Audience::Guest);
                policy.set_audience(Audience::Unknown);
                now(at, 100)
            }
            "removed-consent" => {
                policy.grant.consent_ack = false;
                now(at, 100)
            }
            "no-pilot-scope" => {
                pilot.scope = None;
                now(at, 100)
            }
            "expiry-while-muted" => {
                policy.set_muted(true);
                now(at, 60_000)
            }
            "stopped" => {
                policy.stop_and_revoke();
                now(at, 100)
            }
            _ => unreachable!(),
        };
        let snapshot = pilot.status(&mut policy, when.wall);
        assert_eq!(snapshot.state, AmbientState::Disabled, "{event}");
        assert_eq!(
            snapshot.pause_reason,
            if event == "expiry-while-muted" {
                PauseReason::GrantExpired
            } else {
                PauseReason::Disabled
            },
            "{event}"
        );
        assert!(!snapshot.enabled && !snapshot.grant_active, "{event}");
        assert!(!pilot.synchronize(&mut policy, turn.scope, when), "{event}");
        assert!(
            pilot
                .speech
                .render(when.monotonic, Duration::from_secs(40))
                .is_none(),
            "{event}"
        );
    }
}

#[test]
fn ambient_panel_consent_rejects_stale_profile_engine_route_and_audience() {
    let current = AmbientConsentScope {
        profile: "synthetic-owner".into(),
        engine: "synthetic-engine".into(),
        route_generation: 19,
        audience_generation: 8,
    };
    assert!(verify_consent_scope(&current, &current).is_ok());
    let mut stale = current.clone();
    stale.profile = "other".into();
    assert!(verify_consent_scope(&stale, &current).is_err());
    stale = current.clone();
    stale.engine = "other".into();
    assert!(verify_consent_scope(&stale, &current).is_err());
    stale = current.clone();
    stale.route_generation -= 2;
    assert!(verify_consent_scope(&stale, &current).is_err());
    stale = current.clone();
    stale.audience_generation -= 2;
    assert!(verify_consent_scope(&stale, &current).is_err());
    stale = current.clone();
    stale.profile.clear();
    assert!(verify_consent_scope(&stale, &stale).is_err());
}

#[test]
fn ambient_stt_destination_ack_is_exact_and_never_implicitly_substituted() {
    let current = SttRoute::Vosk("127.0.0.1:2700".parse().unwrap());
    let previous = SttRoute::Vosk("127.0.0.1:2701".parse().unwrap());
    assert!(verify_destination(current, &current.destination()).is_ok());
    assert!(verify_destination(current, &previous.destination()).is_err());
    assert!(verify_destination(current, &SttRoute::Rnnt.destination()).is_err());
    assert!(verify_destination(current, "").is_err());
    assert!(verify_destination(SttRoute::Rnnt, &SttRoute::Rnnt.destination()).is_ok());
    assert!(verify_destination(SttRoute::Rnnt, &current.destination()).is_err());
}

#[test]
fn pending_decision_rejects_replaced_public_manifest_even_if_each_fact_is_approved() {
    let (mut pilot, mut policy, turn, at) = setup();
    policy.facts.approve(fact("bike", "велосипед", "Велосипед готов.")).unwrap();
    let original = recognized(&mut pilot, &mut policy, turn, now(at, 100), "Велосипед готов?", false).unwrap();
    assert_eq!(original.0.candidates.len(), 1);
    assert_eq!(original.0.candidates[0].id, "bike");
    // Install a valid second fact only after the original request snapshot.
    // Avoid lexical overlap ("готов") including both in the original manifest.
    policy.facts.approve(fact("tea", "чайник", "Чайник готов.")).unwrap();
    assert_eq!(policy.generation(), turn.generation);
    let response = accepted_reply(&original, START_MS + 110);
    let mut substitute = original.0.clone();
    substitute.candidates = vec![ambient_policy::CandidateView {
        id:"tea".into(), topic:"чайник".into(), line:"Чайник готов.".into(),
    }];
    let substitute = PilotRequest(substitute);
    let forged = accepted_reply(&substitute, START_MS + 110);
    // Both facts are valid, but the second was never part of this pending request.
    pilot.finish_decision(&mut policy, turn, &substitute.0, forged, now(at, 120), SegmentTiming { started_at: at, utterance_end: at });
    pilot.finish_decision(&mut policy, turn, &original.0, response, now(at, 130), SegmentTiming { started_at: at, utterance_end: at });
    assert_eq!(policy.budget.skipped_today, 1);
    assert_eq!(policy.budget.would_comment_today, 0);
    assert_eq!(policy.budget.comments_completed_today, 0);
    assert!(policy.continuation().is_none());
}

#[test]
fn duplicated_candidate_id_cannot_resolve_to_an_ambiguous_line() {
    let (mut pilot, mut policy, turn, at) = setup();
    policy.facts.approve(fact("bike", "велосипед", "Велосипед готов.")).unwrap();
    let mut request = recognized(&mut pilot, &mut policy, turn, now(at, 100), "Велосипед готов?", false).unwrap();
    request.0.candidates.push(ambient_policy::CandidateView {
        id:"bike".into(), topic:"велосипед".into(), line:"Подменённая фраза.".into(),
    });
    let wire = json!({
        "schema_version":ambient_policy::SCHEMA_VERSION, "request_id":request.0.request_id,
        "generation":request.0.generation, "decision":"comment",
        "candidate_id":"bike", "reason_code":"candidate_selected"
    });
    let decision = ambient_policy::validate_decision_response(
        &request.0, Some(&wire.to_string()), turn.generation, START_MS+110, START_MS+1000,
    );
    assert!(!decision.accepted);
    assert_eq!(decision.reason_code, ReasonCode::InvalidCandidateId);
    assert!(decision.resolved_line.is_none());
}

// Test only: proof of what a future independently reviewed W5 fixed-clip
// manifest and fresh room consent must bind. These are deliberately NOT PCM;
// neither this fixture nor the system-event catalog can produce a W5 ticket.
mod fixed_w5_binding_fixture {
    use super::*;
    use sha2::{Digest, Sha256};
    use crate::ambient_policy::{AmbientConsentScope, CandidateView};

    const FIXTURE_BYTES: &[u8] = b"synthetic-digest-fixture-not-audio";

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Purpose { Conversation, SystemEvent }

    #[derive(Clone)]
    struct Grant {
        purpose: Purpose,
        scope: AmbientConsentScope,
        candidate: CandidateView,
        digest: [u8;32],
        acknowledged_by_room: bool,
        expires: Instant,
    }

    // Only checks exact byte identity, never interprets or plays audio.
    fn binding_current(
        grant: &Grant, scope: &AmbientConsentScope, bytes: &[u8],
        pilot: &Pilot, policy: &AmbientPolicy, request: &DecisionRequest,
        decision: &ambient_policy::ValidatedDecision, now: Now,
    ) -> bool {
        let digest: [u8; 32] = Sha256::digest(bytes).into();
        grant.purpose == Purpose::Conversation
            && grant.acknowledged_by_room
            && &grant.scope == scope
            && now.monotonic < grant.expires
            && scope.profile == policy.active_profile
            && scope.audience_generation == policy.audience_generation()
            && matches!(policy.audience, Audience::OwnerOnly | Audience::Household)
            && request.audience == PILOT_AUDIENCE
            && request.generation == policy.generation()
            && pilot.pending_decision.as_ref().is_some_and(|p|
                p.id == request.request_id && p.generation == request.generation
                && p.manifest == decision_manifest(request) && now.monotonic < p.deadline)
            && decision.accepted && decision.decision == Decision::Comment
            && decision.candidate_id.as_ref() == Some(&grant.candidate.id)
            && decision.resolved_line.as_deref() == Some(grant.candidate.line.as_str())
            && request.candidates.iter().filter(|c| c.id == grant.candidate.id).count() == 1
            && request.candidates.contains(&grant.candidate)
            && policy.facts.is_candidate_current(&grant.candidate, &scope.profile, PILOT_AUDIENCE,
                now.wall, policy.limits.topic_cooldown_seconds)
            && digest == grant.digest
            && policy.evaluate_pilot_gate(now.wall).allowed
            && policy.evaluate_gate(GateStage::Speak, now.wall).allowed
    }

    #[test]
    fn exact_public_candidate_fixture_never_reuses_system_event_grant_or_stale_scope() {
        let (mut pilot, mut policy, _, at) = setup();
        policy.set_audience(Audience::OwnerOnly);
        let turn = start(&mut policy, &mut pilot, START_MS);
        policy.facts.approve(fact("bike", "велосипед", "Велосипед готов.")).unwrap();
        let request = recognized(&mut pilot, &mut policy, turn, now(at, 100), "Велосипед готов?", false).unwrap();
        let decision = accepted_reply(&request, START_MS + 110);
        let scope = AmbientConsentScope{profile:"test-owner".into(),engine:"fixture".into(),
            route_generation:101,audience_generation:policy.audience_generation()};
        let grant = Grant { purpose:Purpose::Conversation, scope:scope.clone(),
            candidate:request.0.candidates[0].clone(), digest:Sha256::digest(FIXTURE_BYTES).into(),
            acknowledged_by_room:true,expires:at+Duration::from_secs(2) };
        let check = |grant: &Grant, scope: &AmbientConsentScope, bytes: &[u8], policy: &AmbientPolicy, time: Now|
            binding_current(grant, scope, bytes, &pilot, policy, &request.0, &decision, time);
        assert!(check(&grant, &scope, FIXTURE_BYTES, &policy, now(at, 110)));
        assert!(!check(&Grant {purpose:Purpose::SystemEvent,..grant.clone()}, &scope, FIXTURE_BYTES, &policy, now(at, 110)));
        assert!(!check(&Grant {acknowledged_by_room:false,..grant.clone()}, &scope, FIXTURE_BYTES, &policy, now(at, 110)));
        assert!(!check(&grant, &scope, b"tampered", &policy, now(at, 110)));
        for candidate in [
            CandidateView {id:"other".into(), ..grant.candidate.clone()},
            CandidateView {topic:"other".into(), ..grant.candidate.clone()},
            CandidateView {line:"Другой текст.".into(), ..grant.candidate.clone()},
        ] {
            assert!(!check(&Grant{candidate,..grant.clone()}, &scope, FIXTURE_BYTES, &policy, now(at, 110)));
        }
        for changed in [
            AmbientConsentScope {profile:"other".into(),..scope.clone()},
            AmbientConsentScope {engine:"other".into(),..scope.clone()},
            AmbientConsentScope {route_generation:103,..scope.clone()},
            AmbientConsentScope {audience_generation:scope.audience_generation+2,..scope.clone()},
        ] {
            assert!(!check(&grant, &changed, FIXTURE_BYTES, &policy, now(at, 110)));
        }
        // Every proposed chunk/drain must recheck the same scope and local
        // gate. Exercise the real policy gate without any Player or lease.
        policy.silencers.dnd = true;
        assert!(!check(&grant, &scope, FIXTURE_BYTES, &policy, now(at, 111)));
        policy.silencers.dnd = false;
        assert!(!check(&grant, &scope, FIXTURE_BYTES, &policy, now(at, 2000)));
        assert!(check(&grant, &scope, FIXTURE_BYTES, &policy, now(at, 112)));
        policy.set_audience(Audience::Guest);
        policy.set_audience(Audience::OwnerOnly);
        assert!(!check(&grant, &scope, FIXTURE_BYTES, &policy, now(at, 113)));
        assert!(!policy.grant.enabled);
        assert_eq!(policy.budget.comments_completed_today, 0);
        assert!(policy.continuation().is_none());
        // The shipping catalog contains only system status clips, never this
        // synthetic conversational fact. No event or diagnostic ticket minted.
        let catalog = serde_json::to_value(crate::proactive_events::audio_catalog()).unwrap();
        assert!(catalog["phrases"].as_array().unwrap().iter().all(|p|
            p["text"].as_str() != Some(grant.candidate.line.as_str())));
    }
}

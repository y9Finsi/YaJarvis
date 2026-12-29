//! Страница «Память»: досье, конспект, летопись и архив реплик — посмотреть, поправить, удалить.
//! Любая правка отменяет сжатие, которое шло в этот момент (оно повторится само).

use super::{App, bad, reply};
use crate::ambient_policy::AmbientPolicy;
use crate::memory::{Memory, clip};
use axum::{
    body::Bytes,
    extract::{Query, State},
    http::StatusCode,
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc};

struct ScopedMemory {
    memory: Arc<Memory>,
    profile: Option<String>,
    settings: crate::settings::Settings,
}

fn scoped_mem(app: &App) -> Option<ScopedMemory> {
    let settings = app.store.get();
    let profile = settings.memory.separate.then(|| settings.active_profile().id);
    let memory = app.engine.tools.memory.as_ref()?.scoped(profile.as_deref());
    // Resolve the scope once, with the settings response from the same snapshot.
    Some(ScopedMemory { memory, profile, settings })
}

fn mem(app: &App) -> Option<Arc<Memory>> {
    scoped_mem(app).map(|scope| scope.memory)
}

fn require_profile(scope: Option<&str>, expected: Option<&str>) -> Result<(), Response> {
    if expected.is_none_or(|id| id == scope.unwrap_or("")) { Ok(()) } else {
        Err(reply(StatusCode::CONFLICT, json!({"error":"Профиль памяти изменился. Перечитайте память перед изменением."})))
    }
}

fn scoped_reply(app: &App, scope: &ScopedMemory) -> Response {
    let mut st = scope.memory.state();
    if let Some(o) = st.as_object_mut() { o.remove("recent"); }
    reply(StatusCode::OK, json!({"memory": st, "profile_id": scope.profile.as_deref().unwrap_or(""),
        "settings": super::state::memory_state(&scope.settings, &app.plugins)}))
}

fn body<T: for<'de> Deserialize<'de>>(b: &Bytes) -> Option<T> {
    serde_json::from_slice(b).ok()
}

pub async fn get(State(app): State<App>) -> Response {
    let Some(scope) = scoped_mem(&app) else { return bad("память выключена в этой сборке") };
    scoped_reply(&app, &scope)
}

pub async fn context_preview(State(app): State<App>) -> Response {
    reply(StatusCode::OK, app.engine.preview_context().await)
}

pub async fn put(State(app): State<App>, b: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        profile: Option<String>,
        base_profile: Option<String>,
        summary: Option<String>,
        expected_profile: Option<String>,
        family: Option<String>,
    }
    let (Some(scope), Some(req)) = (scoped_mem(&app), body::<Req>(&b)) else { return bad("пустой запрос") };
    if let Err(response) = require_profile(scope.profile.as_deref(), req.expected_profile.as_deref()) { return response; }
    let m = &scope.memory;
    if let Some(p) = req.profile {
        let result = match req.base_profile {
            Some(base) => m.set_profile_if_current(Some(&base), &p),
            None => m.set_profile(&p),
        };
        if let Err(e) = result {
            return bad(e);
        }
        log::info!("память: досье изменено в панели");
    }
    if let Some(s) = req.summary {
        if let Err(e) = m.set_summary(&s) {
            return bad(e);
        }
        log::info!("память: конспект изменён в панели");
    }
    if let Some(f) = req.family {
        if let Err(e) = m.set_family(&f) {
            return bad(e);
        }
        log::info!("память: семейный слой изменён в панели");
    }
    scoped_reply(&app, &scope)
}

pub async fn month(State(app): State<App>, b: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        month: String,
        #[serde(default)]
        text: String,
        expected_profile: Option<String>,
    }
    let (Some(scope), Some(req)) = (scoped_mem(&app), body::<Req>(&b)) else { return bad("пустой запрос") };
    if let Err(response) = require_profile(scope.profile.as_deref(), req.expected_profile.as_deref()) { return response; }
    let m = &scope.memory;
    if req.month.is_empty() {
        return bad("пустой запрос");
    }
    if let Err(e) = m.set_month(&req.month, &req.text) {
        return bad(e);
    }
    log::info!("память: летопись за {} изменена в панели", req.month);
    scoped_reply(&app, &scope)
}

pub async fn archive(State(app): State<App>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(scope) = scoped_mem(&app) else { return reply(StatusCode::OK, json!({"turns": []})) };
    if let Err(response) = require_profile(scope.profile.as_deref(), q.get("expected_profile").map(String::as_str)) { return response; }
    let m = &scope.memory;
    let num = |k: &str| q.get(k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    let (turns, more) = m.archive_page(&clip(q.get("q").map_or("", String::as_str), 200), num("before"), num("limit").max(0) as usize);
    reply(StatusCode::OK, json!({"turns": turns, "more": more, "profile_id": scope.profile.as_deref().unwrap_or("")}))
}

fn forget_turns(
    memory: &Memory,
    policy: &mut AmbientPolicy,
    scope: Option<&str>,
    ids: &[i64],
) -> (usize, usize) {
    let deleted = memory.delete_turns(ids);
    let revoked = if deleted > 0 { policy.invalidate_memory_sources(scope) } else { 0 };
    (deleted, revoked)
}

fn reset_chat(memory: &Memory, policy: &mut AmbientPolicy, scope: Option<&str>, all: bool) -> usize {
    if all { memory.erase(); } else { memory.reset(); }
    policy.invalidate_memory_sources(scope)
}

pub async fn forget(State(app): State<App>, b: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        n: Vec<i64>,
        expected_profile: Option<String>,
    }
    let (Some(scope), Some(req)) = (scoped_mem(&app), body::<Req>(&b)) else { return bad("какие реплики удалить?") };
    if let Err(response) = require_profile(scope.profile.as_deref(), req.expected_profile.as_deref()) { return response; }
    if req.n.is_empty() || req.n.len() > 500 {
        return bad("какие реплики удалить?");
    }
    // Serialize the memory change with reads/writes of approved facts and candidates.
    let (n, revoked) = forget_turns(&scope.memory, &mut app.engine.ambient_policy.lock().unwrap(), scope.profile.as_deref(), &req.n);
    log::info!("память: из архива удалено реплик в панели: {n}");
    reply(StatusCode::OK, json!({"ok": true, "deleted": n, "ambient_approvals_removed": revoked}))
}

/// «Обновить досье сейчас»: сжать реплики в досье и конспект, не дожидаясь длинного разговора.
pub async fn compact(State(app): State<App>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(scope) = scoped_mem(&app) else { return bad("память выключена в этой сборке") };
    if let Err(response) = require_profile(scope.profile.as_deref(), q.get("expected_profile").map(String::as_str)) { return response; }
    match tokio::time::timeout(std::time::Duration::from_secs(180), scope.memory.compact_now()).await {
        Ok(Ok(n)) => reply(StatusCode::OK, json!({"ok": true, "turns": n})),
        Ok(Err(e)) => bad(clip(&e, 300)),
        Err(_) => bad("модель не ответила за 3 минуты"),
    }
}

/// «Начать новый чат» (конспект и недавние реплики забыть, архив остаётся); ?all=1 — стереть всю память.
pub async fn new_chat(State(app): State<App>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(scope) = scoped_mem(&app) else { return bad("память выключена в этой сборке") };
    if let Err(response) = require_profile(scope.profile.as_deref(), q.get("expected_profile").map(String::as_str)) { return response; }
    let all = q.get("all").map(String::as_str) == Some("1");
    let revoked = reset_chat(&scope.memory, &mut app.engine.ambient_policy.lock().unwrap(), scope.profile.as_deref(), all);
    if all {
        log::info!("память: стёрта целиком из панели");
    }
    crate::gemini_agent::reset_all_sessions();
    reply(StatusCode::OK, json!({"ok": true, "ambient_approvals_removed": revoked}))
}

/// Что записано — для общего состояния панели («chat»).
pub fn chat_state(app: &App) -> Value {
    mem(app).map_or(Value::Null, |m| m.state())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ambient_policy::{AmbientSettings, ApprovedFact, Audience, FactScope, PlaybackOutcome};

    fn approve(policy: &mut AmbientPolicy, profile: &str) {
        policy.facts.approve(ApprovedFact {
            id: format!("fact-{profile}"),
            profile: profile.into(),
            topic: "fixture".into(),
            line: "Синтетическая формулировка.".into(),
            source_ref: "Метка без номера реплики".into(),
            audience_scope: FactScope::Public,
            approved: true,
            expires_at_ms: 2_000_000_000_000,
            revoked: false,
        }).unwrap();
    }

    #[test]
    fn memory_rejects_stale_profile_and_shared_scope_before_mutation() {
        assert!(require_profile(Some("p1"), Some("p1")).is_ok());
        assert!(require_profile(None, Some("")).is_ok());
        assert!(require_profile(Some("p2"), None).is_ok()); // legacy callers
        for (current, expected) in [(Some("p2"), Some("p1")), (Some("p1"), Some("")), (None, Some("p1"))] {
            assert_eq!(require_profile(current, expected).unwrap_err().status(), StatusCode::CONFLICT);
        }
    }

    #[test]
    fn memory_forget_and_new_chat_retire_ambient_facts_in_the_same_scope() {
        let dir = std::env::temp_dir().join(format!("jarvis-memory-revoke-{}", crate::settings::rand_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let shared = Memory::load(dir.join("memory.json"), Box::new(|| true), Box::new(jiff::Zoned::now));
        let p1 = shared.scoped(Some("p1"));
        p1.add("Тестовая реплика p1", "Тестовый ответ");
        let turn = p1.archive_page("", 0, 10).0[0].n;
        shared.add("Общая тестовая реплика", "Тестовый ответ");

        let mut policy = AmbientPolicy::from_settings(&AmbientSettings::default(), "p1", true);
        approve(&mut policy, "p1");
        approve(&mut policy, "p2");
        assert_eq!(forget_turns(&p1, &mut policy, Some("p1"), &[turn + 10]), (0, 0));
        assert_eq!(policy.facts.len(), 2);

        let generation = policy.generation();
        assert!(policy.on_playback_result(
            PlaybackOutcome::Completed, generation, "p1", Audience::Unknown,
            "fact-p1", "fixture", "Синтетическая формулировка.", 1_000,
        ));
        assert_eq!(forget_turns(&p1, &mut policy, Some("p1"), &[turn]), (1, 1));
        assert!(policy.generation() > generation);
        assert!(policy.continuation().is_none());
        assert_eq!(policy.facts.snapshot().facts[0].profile, "p2");

        approve(&mut policy, "p1");
        assert_eq!(reset_chat(&p1, &mut policy, Some("p1"), true), 1);
        assert_eq!(policy.facts.snapshot().facts[0].profile, "p2");

        approve(&mut policy, "p1");
        assert_eq!(reset_chat(&shared, &mut policy, None, false), 2);
        assert!(policy.facts.is_empty());
        assert_eq!(shared.archive_page("", 0, 10).0.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

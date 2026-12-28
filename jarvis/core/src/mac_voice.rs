//! W9 foreground-only typed Mac requests. No model/tool registration, ambient
//! access, shell parameters or authority claims from the utterance.
use crate::{ambient_policy::Audience, bio::SpeakerMatch, engine::Engine, session::UserTurnSnapshot};
use serde_json::{Value, json};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action<'a> {
    DeviceStatus, Git(&'a str), Review(&'a str), Open(&'a str), View(&'a str), Cancel(&'a str), Show(&'a str),
    Clarify { id: &'a str, version: u64 }, Help,
}

fn id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}
fn task(s: &str) -> bool { id(s) && s.starts_with("mac-task-") && s.len() > "mac-task-".len() }

/// Stable explicit command grammar. Do not recover from extra words or treat a
/// surrounding conversation, opaque address or a "yes" as an action.
pub(crate) fn parse(text: &str) -> Option<Action<'_>> {
    if text.chars().any(|c| c.is_control()) { return None; }
    let mut args = text.trim().trim_end_matches(['.', '?', '!']).split_whitespace();
    let prefix = args.next()?.trim_end_matches([',', ':']);
    if !matches!(prefix.to_lowercase().as_str(),"мак" | "mac") { return None; }
    let v: Vec<&str> = args.take(8).collect();
    match v.as_slice() {
        ["статус"] => Some(Action::DeviceStatus),
        ["гит" | "git" | "проверь", project] | ["проверь", "проект", project] if id(project) => Some(Action::Git(project)),
        ["агент" | "ревью", project] if id(project) => Some(Action::Review(project)),
        ["открой", project] | ["открой", "проект", project] if id(project) => Some(Action::Open(project)),
        ["задача", task_id] | ["статус", "задачи", task_id] if task(task_id) => Some(Action::View(task_id)),
        ["отмени", task_id] if task(task_id) => Some(Action::Cancel(task_id)),
        ["покажи", task_id] if task(task_id) => Some(Action::Show(task_id)),
        ["уточни", task_id, "версия", rev, "агент"] if task(task_id) => rev.parse::<u64>().ok()
            .filter(|&v| v > 0).map(|version| Action::Clarify {id:task_id,version}).or(Some(Action::Help)),
        _ => Some(Action::Help),
    }
}

impl Action<'_> {
    fn request(&self, event_id: &str) -> Option<Value> {
        Some(match self {
            Self::DeviceStatus => json!({"action":"status"}),
            Self::Git(project) => json!({"action":"start_task","event_id":event_id,"project_id":project,"operation_type":"git_status"}),
            Self::Review(project) => json!({"action":"start_task","event_id":event_id,"project_id":project,"operation_type":"agent_review"}),
            Self::Open(project) => json!({"action":"start_task","event_id":event_id,"project_id":project,"operation_type":"project_open"}),
            Self::View(id) => json!({"action":"view_task","task_id":id}),
            Self::Cancel(id) => json!({"action":"cancel_task","task_id":id,"event_id":event_id}),
            Self::Show(id) => json!({"action":"show_result","task_id":id,"event_id":event_id}),
            Self::Clarify{id,version} => json!({"action":"clarify_task","task_id":id,"event_id":event_id,
                "expected_state_version":version,"updated_operation_type":"agent_review"}),
            Self::Help => return None,
        })
    }
}

fn admit(private: bool, audience: Audience, profile: &str, speaker: Option<&SpeakerMatch>, turn: &UserTurnSnapshot) -> bool {
    !private && !matches!(audience, Audience::Guest | Audience::Household)
        && turn.turn_id != 0 && turn.user_turns == 1 && turn.user_finalized && turn.has_recent_input
        && speaker.is_some_and(|s| s.confident && s.profile_id == profile && id(&s.id))
}

pub(crate) async fn execute(e: &Engine, action: Action<'_>, speaker: Option<SpeakerMatch>,
    profile: &str, turn: &UserTurnSnapshot, expected_epoch: u64) -> String {
    // These are tiny neutral receipts only. Unknown room occupancy never
    // discloses a private project, result or transcript. Any real agent task
    // needs a separate local Mac review of the exact approved operation.
    let (active, _, _) = e.store.active_route_scope();
    if active != profile || e.speech_generation() != expected_epoch
        || !admit(e.is_private_mode(),e.current_audience(),profile,speaker.as_ref(),turn) {
        return "Команды Mac доступны владельцу сразу после слова активации.".into();
    }
    let Some(speaker) = speaker else { return "Владелец не подтверждён.".into(); };
    let Some(params) = action.request(&format!("speaker-{}-{}",turn.turn_id,crate::settings::rand_hex(8))) else {
        return "Доступны команды: Мак статус, Мак проверь проект, Мак агент проект, Мак открой проект, Мак задача номер, Мак отмени номер, Мак покажи номер.".into();
    };
    let result = e.host.owner_mac_voice_request(&speaker.id,params).await;
    if e.speech_generation() != expected_epoch || e.is_private_mode()
        || matches!(e.current_audience(), Audience::Guest | Audience::Household)
        || e.store.active_route_scope().0 != profile {
        return "Ответ Mac закрыт: голосовой контекст изменился.".into();
    }
    match result {
        Ok(result) => neutral_reply(action, &result),
        Err("mac_owner_required") => "Владелец Mac для этого голоса не подтверждён.".into(),
        Err("mac_disabled_or_unconfigured") => "Клиент Mac не подключён или отключён владельцем.".into(),
        Err(_) => "Не удалось подтвердить действие на Mac. Повторять автоматически не буду.".into(),
    }
}

fn neutral_reply(action: Action<'_>, value: &Value) -> String {
    if value["unavailable"].as_bool() == Some(true) {
        return "Mac не ответил. Ничего автоматически не повторю.".into();
    }
    if action == Action::DeviceStatus {
        return if matches!(value["status"].as_str(),Some("unknown" | "free" | "in_meeting")) {
            "Связь с Mac есть. История и файлы не открывались.".into()
        } else { "Состояние Mac не подтверждено.".into() };
    }
    let Some(key) = value["task_id"].as_str().filter(|v| task(v)) else {
        return "Mac не подтвердил номер задачи.".into();
    };
    let status = value["status"].as_str().unwrap_or("");
    if matches!(action,Action::Show(_)) {
        return if value["displayed_on_mac"].as_bool() == Some(true) {
            "Результат открыт на Mac.".into()
        } else { "Mac не подтвердил открытие результата.".into() };
    }
    let suffix = if matches!(action,Action::View(_)) { value["state_version"].as_u64().map(|n|format!(" Версия {n}.")).unwrap_or_default() } else { String::new() };
    let state = match status {
        "needs_confirmation" if value["confirmation_pending"].as_bool() == Some(false) => "запрос на подтверждение истёк или больше не доступен",
        "needs_confirmation" => "ждёт подтверждения точного действия на Mac; ещё не запущена",
        "queued" => "в очереди", "running" => "выполняется", "completed" => "завершена",
        "failed" => "не завершилась успешно", "cancelled" => "отменена", _ => "не подтверждена",
    };
    format!("Задача {key}: {state}.{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_typed_mac_grammar_and_no_authority_args() {
        assert_eq!(parse("на столе Мак агент х"),None);
        assert_eq!(parse("Мак агент ya-jarvis"),Some(Action::Review("ya-jarvis")));
        assert_eq!(parse("Мак, открой проект ya-jarvis."),Some(Action::Open("ya-jarvis")));
        assert_eq!(parse("Мак агент ../../etc"),Some(Action::Help));
        assert_eq!(parse("Мак агент site && sh x"),Some(Action::Help));
        assert_eq!(parse("Мак да"),Some(Action::Help));
        assert_eq!(parse("Мак покажи https://localhost"),Some(Action::Help));
        assert!(parse("Мак агент safe").unwrap().request("id").unwrap().get("speaker_id").is_none());
    }
    #[test]
    fn only_first_final_owner_foreground_and_neutral_receipt() {
        let mut turn = UserTurnSnapshot{ turn_id:1,text:"Мак агент тест".into(),user_turns:1,
            turn_complete:false,user_finalized:true,since_last_user_chunk:std::time::Duration::from_secs(1),has_recent_input:true };
        let owner = SpeakerMatch{id:"owner".into(),name:"Owner".into(),profile_id:"home".into(),score:0.93,confident:true};
        assert!(admit(false,Audience::Unknown,"home",Some(&owner),&turn));
        assert!(!admit(true,Audience::Unknown,"home",Some(&owner),&turn));
        assert!(!admit(false,Audience::Guest,"home",Some(&owner),&turn));
        assert!(!admit(false,Audience::Unknown,"other",Some(&owner),&turn));
        turn.user_turns = 2;
        assert!(!admit(false,Audience::Unknown,"home",Some(&owner),&turn));
        assert!(!neutral_reply(Action::View("mac-task-2"),&json!({"task_id":"mac-task-2","status":"completed","neutral_summary":"PRIVATE SECRET"})).contains("PRIVATE"));
        assert!(!neutral_reply(Action::Show("mac-task-2"),&json!({"task_id":"mac-task-2","status":"completed"})).contains("открыт на"));
    }
}

//! Сценарии Джарвиса: «когда» (фраза, время, кнопка, состояние устройства) → «если» → «сделать».

use super::{Home, Signal};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Weak, mpsc},
    time::Duration,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    Phrase { phrases: Vec<String> },
    /// «07:30», дни недели 1–7 (пн–вс); пусто — каждый день.
    Time {
        at: String,
        #[serde(default)]
        days: Vec<u8>,
    },
    Device {
        device: String,
        property: String,
        #[serde(default = "eq")]
        op: String,
        #[serde(default)]
        value: Value,
        /// Сколько секунд состояние должно держаться, прежде чем сценарий сработает (0 — сразу).
        #[serde(default, rename = "for", skip_serializing_if = "is_zero")]
        hold: f64,
    },
    Button {
        device: String,
        #[serde(default)]
        action: String,
    },
}

fn eq() -> String {
    "eq".into()
}

fn is_zero(v: &f64) -> bool {
    *v <= 0.0
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Condition {
    /// Время между «22:00» и «06:00» (через полночь — тоже).
    Time { from: String, to: String },
    Days { days: Vec<u8> },
    Device {
        device: String,
        property: String,
        #[serde(default = "eq")]
        op: String,
        #[serde(default)]
        value: Value,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// {on, brightness, color, temperature_k, toggle}
    Device {
        devices: Vec<String>,
        command: Value,
        /// An intentionally unbound light step doesn't fail a routine.
        #[serde(default, skip_serializing_if = "is_false")]
        optional: bool,
    },
    /// Устройства Home Assistant (или совместимого сервера): та же команда, что и своим.
    Ha { entities: Vec<String>, command: Value },
    Say {
        text: String,
        /// Read native alarm metadata instead of the fallback text. Never change an alarm.
        #[serde(default, skip_serializing_if = "is_false")]
        check_alarm: bool,
    },
    Music { query: String },
    MusicControl { command: String },
    Delay { seconds: f64 },
    /// Команда другим источникам умного дома так, как её сказали бы голосом.
    Command { text: String },
    Plugin { id: String, text: String },
    Scenario { id: String },
    Volume { level: i64 },
    /// Поставить или снять устойчивую ночную паузу (переживает ребут, не включает ambient).
    NightPause {
        enabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<String>,
        #[serde(default = "yes")]
        respect_dnd: bool,
    },
    /// Асинхронный брифинг в порядке status -> changes -> risk -> needs confirm (не упирается в 2с command).
    Briefing {
        #[serde(default = "yes")]
        async_mode: bool,
        #[serde(default)]
        sources: Vec<String>,
        /// Play the existing notification cue before the briefing (no media provider).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cue_volume: Option<u8>,
    },
}

/// Упорядоченный отчёт брифинга (частичный результат допустим при сбое отдельных источников).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BriefingReport {
    pub status: Vec<String>,
    pub changes: Vec<String>,
    pub risk: Vec<String>,
    pub needs_confirm: Vec<String>,
    pub failed_sources: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BriefingLine {
    visibility: String,
    section: PublicBriefingSection,
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PublicBriefingSection { Status, Changes, Risk, NeedsConfirm }

impl BriefingLine {
    pub(crate) fn from_public_provider(value: Value) -> Option<Self> {
        let reply: Self = serde_json::from_value(value).ok()?;
        (reply.visibility == "public" && !reply.text.trim().is_empty()
            && reply.text.chars().count() <= 160 && !reply.text.chars().any(char::is_control))
            .then_some(reply)
    }

    pub(crate) fn append(self, report: &mut BriefingReport) {
        let out = match self.section {
            PublicBriefingSection::Status => &mut report.status,
            PublicBriefingSection::Changes => &mut report.changes,
            PublicBriefingSection::Risk => &mut report.risk,
            PublicBriefingSection::NeedsConfirm => &mut report.needs_confirm,
        };
        out.push(self.text);
    }
}

impl BriefingReport {
    /// Короткая сводка в обязательном порядке: status -> changes -> risk -> needs confirm.
    pub fn format_ordered(&self) -> String {
        let mut parts = Vec::new();
        for group in [&self.status, &self.changes, &self.risk, &self.needs_confirm] {
            for item in group {
                let t = item.trim();
                if !t.is_empty() {
                    parts.push(t.to_string());
                }
            }
        }
        if !self.failed_sources.is_empty() {
            parts.push(format!("Часть источников недоступна: {}.", self.failed_sources.join(", ")));
        }
        parts.join(" ")
    }

    pub fn is_partial(&self) -> bool {
        !self.failed_sources.is_empty()
    }
}

/// An originating foreground voice turn may hand off a saved routine after dialogue closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BriefingOrigin {
    pub speech_epoch: u64,
    pub active_route: (String, String, u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BriefingGate { Ready, WaitingForVoice, Blocked }

const BRIEFING_WAIT_TTL: Duration = Duration::from_secs(3);

#[derive(Clone, Debug)]
pub(crate) struct BriefingTicket {
    origin: BriefingOrigin,
    expires: std::time::Instant,
    scenario: Scenario,
}

/// Дополнительные хуки W7 без изменения речевого тракта.
#[derive(Clone)]
pub struct ScenarioExtHooks {
    pub night_pause: Arc<dyn Fn(bool, bool, Option<String>) -> Result<(), String> + Send + Sync>,
    pub briefing: Arc<dyn Fn(Vec<String>, bool) -> Result<BriefingReport, String> + Send + Sync>,
    pub say_with_outcome: Arc<dyn Fn(String) -> Result<(), String> + Send + Sync>,
    pub cue: Arc<dyn Fn(u8) -> Result<(), String> + Send + Sync>,
    pub alarm_check: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    pub may_play_after_briefing: Arc<dyn Fn() -> bool + Send + Sync>,
    pub briefing_origin: Arc<dyn Fn() -> Option<BriefingOrigin> + Send + Sync>,
    pub briefing_gate: Arc<dyn Fn(Option<&BriefingOrigin>) -> BriefingGate + Send + Sync>,
}

static EXT_HOOKS: std::sync::OnceLock<ScenarioExtHooks> = std::sync::OnceLock::new();

pub fn set_ext_hooks(hooks: ScenarioExtHooks) -> Result<(), ScenarioExtHooks> {
    EXT_HOOKS.set(hooks)
}

pub fn ext_hooks() -> Option<&'static ScenarioExtHooks> {
    EXT_HOOKS.get()
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Scenario {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub actions: Vec<Action>,
    /// Что сказать после запуска голосом («Спокойной ночи!»). Пусто — короткий звук.
    #[serde(default)]
    pub reply: String,
    /// Ждать фактического окончания речи (`Say`/`Briefing`) перед следующими `Volume`/`Music`.
    #[serde(default, alias = "after_speech", skip_serializing_if = "is_false")]
    pub wait_for_speech_end: bool,
    /// Optional once-per-local-day gate across time, voice and panel triggers.
    #[serde(default, skip_serializing_if = "is_false")]
    pub once_per_day: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<i64>,
}

fn yes() -> bool {
    true
}

pub fn parse_hm(s: &str) -> Option<(u8, u8)> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m) = (h.trim().parse::<u8>().ok()?, m.trim().parse::<u8>().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

impl Scenario {
    pub fn normalize(&mut self) -> Result<(), String> {
        self.name = self.name.trim().chars().take(80).collect();
        if self.name.is_empty() {
            return Err("Назовите сценарий.".into());
        }
        if self.actions.is_empty() {
            return Err("Добавьте хотя бы одно действие.".into());
        }
        for t in &mut self.triggers {
            match t {
                Trigger::Phrase { phrases } => {
                    phrases.iter_mut().for_each(|p| *p = p.trim().to_string());
                    phrases.retain(|p| !p.is_empty());
                    if phrases.is_empty() {
                        return Err("Впишите фразу для запуска голосом.".into());
                    }
                }
                Trigger::Time { at, days } => {
                    let (h, m) = parse_hm(at).ok_or("Время запуска — в формате ЧЧ:ММ.")?;
                    *at = format!("{h:02}:{m:02}");
                    days.retain(|d| (1..=7).contains(d));
                    days.sort();
                    days.dedup();
                }
                Trigger::Device { device, property, op, hold, .. } => {
                    if device.is_empty() || property.is_empty() {
                        return Err("Выберите устройство и что отслеживать.".into());
                    }
                    *hold = if op == "changed" { 0.0 } else { hold.clamp(0.0, 86_400.0) };
                }
                Trigger::Button { device, .. } if device.is_empty() => return Err("Выберите кнопку.".into()),
                _ => {}
            }
        }
        for c in &self.conditions {
            if let Condition::Time { from, to } = c
                && (parse_hm(from).is_none() || parse_hm(to).is_none())
            {
                return Err("Время в условии — в формате ЧЧ:ММ.".into());
            }
        }
        for a in &mut self.actions {
            if let Action::Plugin { id, text } = a {
                *text = text.trim().to_owned();
                if !crate::plugins::valid_id(id) {
                    return Err("Выберите плагин для команды.".into());
                }
                if text.is_empty() || text.chars().count() > 300 {
                    return Err("Введите команду плагина от 1 до 300 символов.".into());
                }
            }
            if let Action::Ha { entities, command } = a {
                if entities.is_empty() {
                    return Err("Отметьте хотя бы одно устройство Home Assistant.".into());
                }
                for id in entities.iter() {
                    ha_args(id, command)?;
                }
            }
            if let Action::Delay { seconds } = a {
                *seconds = seconds.clamp(0.0, 3600.0);
            }
            if let Action::NightPause { until: Some(until), .. } = a {
                let (h, m) = parse_hm(until).ok_or("Окончание ночной паузы — в формате ЧЧ:ММ.")?;
                *until = format!("{h:02}:{m:02}");
            }
            if let Action::Briefing { sources, cue_volume, .. } = a {
                *cue_volume = cue_volume.map(|volume| volume.min(100)).filter(|&volume| volume != 0);
                sources.iter_mut().for_each(|s| *s = s.trim().to_ascii_lowercase());
                sources.retain(|s| !s.is_empty());
                sources.dedup();
                sources.truncate(16);
            }
        }
        Ok(())
    }
}

/// Only check native alarm metadata. Never expose labels, URLs or modify a timer.
pub(crate) fn night_alarm_reply(now: &jiff::Zoned, items: &[crate::timers::Item]) -> &'static str {
    let since = now.timestamp().as_second();
    let until = since.saturating_add(24 * 3600);
    if items.iter().any(|item| item.kind == crate::timers::Kind::Alarm && item.active()
        && (since..=until).contains(&item.deadline())) {
        "Спокойной ночи. На ближайшие сутки будильник уже есть."
    } else {
        "Спокойной ночи. На ближайшие сутки будильника нет. Нужен будильник? Назовите время после обращения к Джарвису."
    }
}

/// Next station-local occurrence, including across midnight and DST changes.
pub fn next_local_occurrence(now: &jiff::Zoned, until: &str) -> Option<u64> {
    let (h, m) = parse_hm(until)?;
    let at = |date: jiff::civil::Date| {
        date.at(h as i8, m as i8, 0, 0).to_zoned(now.time_zone().clone()).ok()
    };
    let today = at(now.date())?;
    let due = if today.timestamp() > now.timestamp() {
        today
    } else {
        at(now.date().tomorrow().ok()?)?
    };
    u64::try_from(due.timestamp().as_millisecond()).ok()
}

fn ran_on_local_date(s: &Scenario, now: &jiff::Zoned) -> bool {
    s.last_run
        .and_then(|ts| jiff::Timestamp::from_second(ts).ok())
        .is_some_and(|ts| ts.to_zoned(now.time_zone().clone()).date() == now.date())
}

pub(crate) fn can_request_run(s: &Scenario, now: &jiff::Zoned) -> Result<(), &'static str> {
    if !s.enabled {
        return Err("Сценарий выключен");
    }
    if s.once_per_day && ran_on_local_date(s, now) {
        return Err("Сценарий уже запускался сегодня");
    }
    Ok(())
}

/// Проверяет, совпадает ли `Trigger::Time` с текущим временем, и защищает от повторного
/// запуска в ту же локальную минуту после перезапуска через персистентный `last_run`.
pub fn time_trigger_due(s: &Scenario, now: &jiff::Zoned) -> bool {
    if !s.enabled || s.once_per_day && ran_on_local_date(s, now) {
        return false;
    }
    let wd = now.weekday().to_monday_one_offset() as u8;
    let stamp = (now.year(), now.month(), now.day(), now.hour(), now.minute());
    let matched = s.triggers.iter().any(|t| match t {
        Trigger::Time { at, days } => {
            parse_hm(at) == Some((now.hour() as u8, now.minute() as u8))
                && (days.is_empty() || days.contains(&wd))
        }
        _ => false,
    });
    if !matched {
        return false;
    }
    if let Some(ts) = s.last_run
        && let Ok(prev_ts) = jiff::Timestamp::from_second(ts)
    {
        let prev = prev_ts.to_zoned(now.time_zone().clone());
        let prev_stamp = (prev.year(), prev.month(), prev.day(), prev.hour(), prev.minute());
        if prev_stamp == stamp {
            return false;
        }
    }
    true
}

pub fn compare(actual: Option<&Value>, op: &str, want: &Value) -> bool {
    let Some(a) = actual else { return false };
    match op {
        "changed" => true,
        "gt" | "lt" | "ge" | "le" => match (a.as_f64(), want.as_f64()) {
            (Some(x), Some(y)) => match op {
                "gt" => x > y,
                "lt" => x < y,
                "ge" => x >= y,
                _ => x <= y,
            },
            _ => false,
        },
        "ne" => a != want,
        _ => a == want || a.as_f64().zip(want.as_f64()).is_some_and(|(x, y)| (x - y).abs() < 1e-9),
    }
}

fn minutes(h: u8, m: u8) -> u32 {
    h as u32 * 60 + m as u32
}

pub fn conditions_hold(home: &Home, s: &Scenario, now: &jiff::Zoned) -> bool {
    let cur = minutes(now.hour() as u8, now.minute() as u8);
    let wd = now.weekday().to_monday_one_offset() as u8;
    s.conditions.iter().all(|c| match c {
        Condition::Time { from, to } => {
            let (Some((fh, fm)), Some((th, tm))) = (parse_hm(from), parse_hm(to)) else { return true };
            let (f, t) = (minutes(fh, fm), minutes(th, tm));
            if f <= t { cur >= f && cur < t } else { cur >= f || cur < t }
        }
        Condition::Days { days } => days.is_empty() || days.contains(&wd),
        Condition::Device { device, property, op, value } => home.device(device).is_some_and(|d| compare(d.state.get(property), op, value)),
    })
}

/// Фраза сценария, если текст — это она (без «Джарвис», «пожалуйста» и т. п.).
pub fn phrase_match<'a>(list: &'a [Scenario], text: &str) -> Option<&'a Scenario> {
    let said = crate::fastcmd::strip_lead(&crate::fastcmd::norm_text(text));
    let said = said.trim();
    if said.is_empty() {
        return None;
    }
    list.iter().filter(|s| s.enabled).find(|s| {
        s.triggers.iter().any(|t| match t {
            Trigger::Phrase { phrases } => phrases.iter().any(|p| {
                let p = crate::fastcmd::strip_lead(&crate::fastcmd::norm_text(p));
                !p.is_empty() && p.trim() == said
            }),
            _ => false,
        })
    })
}

fn has_briefing(s: &Scenario) -> bool {
    s.actions.iter().any(|a| matches!(a, Action::Briefing { .. }))
}

/// These native actions are intentionally bounded. A delayed handoff never
/// gives a model, text client or arbitrary plugin a method to defer commands.
fn is_voice_handoff_shape(s: &Scenario, light: impl Fn(&str) -> bool) -> bool {
    !s.actions.is_empty() && s.actions.iter().all(|a| match a {
        Action::Device { devices, .. } => devices.iter().all(|d| light(d)),
        Action::Ha { entities, .. } => entities.iter().all(|d| d.starts_with("light.")),
        Action::NightPause { .. } | Action::Briefing { .. } | Action::Say { .. }
        | Action::Volume { .. } | Action::Music { .. } | Action::MusicControl { .. } => true,
        Action::Delay { .. } | Action::Command { .. } | Action::Plugin { .. } | Action::Scenario { .. } => false,
    })
}

pub(crate) fn prepare_briefing_run(s: &Scenario, from_voice: bool, home: &Home) -> Result<Option<BriefingTicket>, &'static str> {
    let handoff = from_voice && is_voice_handoff_shape(s, |id| home.device(id).is_some_and(|d| d.kind == "light"));
    if !has_briefing(s) && !handoff { return Ok(None); }
    let hooks = ext_hooks().ok_or("Брифинг ещё не подключён")?;
    prepare_briefing_with(s, handoff, hooks, std::time::Instant::now())
}

fn prepare_briefing_with(s: &Scenario, handoff: bool, hooks: &ScenarioExtHooks, now: std::time::Instant)
    -> Result<Option<BriefingTicket>, &'static str>
{
    match (hooks.briefing_gate)(None) {
        BriefingGate::Ready => Ok(None),
        BriefingGate::WaitingForVoice if handoff => {
            let origin = (hooks.briefing_origin)().ok_or("Разговор уже изменился; повторите запрос")?;
            if (hooks.briefing_gate)(Some(&origin)) == BriefingGate::Blocked {
                return Err("Сценарий сейчас недоступен");
            }
            Ok(Some(BriefingTicket { origin, expires: now + BRIEFING_WAIT_TTL, scenario: s.clone() }))
        }
        _ => Err("Сценарий сейчас недоступен: дождитесь свободной колонки"),
    }
}

fn deferred_gate(ticket: &BriefingTicket, scenario: Option<&Scenario>, now: std::time::Instant, hooks: &ScenarioExtHooks) -> BriefingGate {
    if now >= ticket.expires || scenario != Some(&ticket.scenario) {
        return BriefingGate::Blocked;
    }
    (hooks.briefing_gate)(Some(&ticket.origin))
}

pub(crate) fn spawn_engine(home: Weak<Home>, rx: mpsc::Receiver<Signal>) {
    let _ = std::thread::Builder::new().name("home-scenarios".into()).stack_size(256 * 1024).spawn(move || {
        let mut last_minute: Option<(i16, i8, i8, i8, i8)> = None;
        // защита от дребезга: один и тот же сценарий не чаще раза в 2 с от событий устройств
        let mut recent: HashMap<String, std::time::Instant> = HashMap::new();
        // Триггеры «держаться N секунд»: (сценарий, номер триггера) → когда сработать.
        let mut pending: Vec<(String, usize, std::time::Instant)> = vec![];
        let mut deferred: HashMap<String, (BriefingTicket, String)> = HashMap::new();
        loop {
            let wait = pending
                .iter()
                .map(|(_, _, at)| at.saturating_duration_since(std::time::Instant::now()))
                .min()
                .map_or(Duration::from_secs(5), |d| d.min(Duration::from_secs(5)).max(Duration::from_millis(50)));
            let wait = if deferred.is_empty() { wait } else { wait.min(Duration::from_millis(50)) };
            let sig = rx.recv_timeout(wait);
            let Some(h) = home.upgrade() else { return };
            let Some(hooks) = h.hooks.get() else { continue };
            let now = (hooks.now)();
            let stamp = (now.year(), now.month(), now.day(), now.hour(), now.minute());
            let list = h.scenarios();
            let mut fire: Vec<(Scenario, String)> = vec![];
            if last_minute != Some(stamp) {
                last_minute = Some(stamp);
                for s in list.iter().filter(|s| time_trigger_due(s, &now)) {
                    fire.push((s.clone(), "по времени".into()));
                }
            }
            match sig {
                Ok(Signal::Changed { device, property, value }) => {
                    for s in list.iter().filter(|s| s.enabled) {
                        let mut hit = false;
                        for (i, t) in s.triggers.iter().enumerate() {
                            let Trigger::Device { device: d, property: p, op, value: want, hold } = t else { continue };
                            if *d != device || *p != property {
                                continue;
                            }
                            let matched = compare(Some(&value), op, want);
                            if *hold > 0.0 && op != "changed" {
                                // Сработает, только если состояние продержится hold секунд.
                                let (id, idx) = (s.id.clone(), i);
                                let waiting = pending.iter().any(|(x, y, _)| *x == id && *y == idx);
                                if matched {
                                    if !waiting {
                                        pending.push((id, idx, std::time::Instant::now() + Duration::from_secs_f64(*hold)));
                                    }
                                } else {
                                    pending.retain(|(x, y, _)| !(*x == id && *y == idx));
                                }
                            } else if matched {
                                hit = true;
                            }
                        }
                        if hit {
                            fire.push((s.clone(), "по датчику".into()));
                        }
                    }
                }
                Ok(Signal::Button { device, action }) => {
                    for s in list.iter().filter(|s| s.enabled) {
                        let hit = s.triggers.iter().any(|t| match t {
                            Trigger::Button { device: d, action: a } => *d == device && (a.is_empty() || *a == action),
                            _ => false,
                        });
                        if hit {
                            fire.push((s.clone(), "кнопкой".into()));
                        }
                    }
                }
                Ok(Signal::Run { id, reason, briefing, voice_config }) => {
                    if let Some(ticket) = briefing {
                        // One request per scenario; repeats must not extend consent TTL.
                        if deferred.len() < 8 { deferred.entry(id).or_insert((ticket, reason)); }
                    } else if let Some(s) = list.iter().find(|s| s.id == id
                        && voice_config.as_ref().is_none_or(|expected| expected == *s)) {
                        // ручной запуск и голос — без условий
                        run(&h, s.clone(), reason, false, None);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            // Отложенные срабатывания: состояние всё ещё должно совпадать.
            let now_instant = std::time::Instant::now();
            let due: Vec<(String, usize)> = pending.iter().filter(|(_, _, at)| *at <= now_instant).map(|(id, i, _)| (id.clone(), *i)).collect();
            for (id, i) in due {
                pending.retain(|(x, y, _)| !(*x == id && *y == i));
                let Some(s) = list.iter().find(|s| s.id == id && s.enabled) else { continue };
                let Some(Trigger::Device { device, property, op, value: want, .. }) = s.triggers.get(i) else { continue };
                if h.device(device).is_some_and(|d| compare(d.state.get(property), op, want)) {
                    fire.push((s.clone(), "по датчику".into()));
                }
            }
            // Забыть ожидания по удалённым, выключенным или изменённым сценариям.
            pending.retain(|(id, i, _)| list.iter().any(|s| s.enabled && s.id == *id && s.triggers.get(*i).is_some()));
            for (s, reason) in fire {
                if recent.get(&s.id).is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                    continue;
                }
                recent.insert(s.id.clone(), std::time::Instant::now());
                run(&h, s, reason, true, None);
            }
            recent.retain(|_, t| t.elapsed() < Duration::from_secs(10));
            if let Some(ext) = ext_hooks() {
                let mut ready = Vec::new();
                // Fresh state: a scheduled/direct run, edit, disable or delete invalidates the ticket.
                let current = h.scenarios();
                deferred.retain(|id, (ticket, reason)| {
                    match deferred_gate(ticket, current.iter().find(|s| s.id == *id), std::time::Instant::now(), ext) {
                        BriefingGate::Ready => { ready.push((ticket.clone(), reason.clone())); false }
                        BriefingGate::WaitingForVoice => true,
                        BriefingGate::Blocked => { h.push_log("Отложенный голосовой сценарий отменён"); false }
                    }
                });
                for (ticket, reason) in ready {
                    run(&h, ticket.scenario.clone(), reason, false, Some(&ticket.origin));
                }
            } else { deferred.clear(); }
        }
    });
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunState { Running, Finished, Partial, Failed, Skipped }

#[derive(Clone, Debug, Serialize)]
pub(crate) struct RunStatus {
    #[serde(skip)]
    pub(crate) seq: u64,
    pub(crate) state: RunState,
    pub(crate) failed_steps: usize,
}

fn run(h: &Arc<Home>, s: Scenario, reason: String, check: bool, origin: Option<&BriefingOrigin>) {
    let Some(hooks) = h.hooks.get() else { return };
    let now = (hooks.now)();
    if check && !conditions_hold(h, &s, &now) {
        log::info!("сценарий «{}»: условия не выполнены", s.name);
        return;
    }
    // A skipped briefing must not consume the daily claim or perform any actions.
    let briefing_blocked = (has_briefing(&s) || origin.is_some())
        && !ext_hooks().is_some_and(|ext| (ext.briefing_gate)(origin) == BriefingGate::Ready);
    let run_seq = {
        let mut l = h.scenarios.lock().unwrap();
        let Some(x) = l.iter_mut().find(|x| x.id == s.id && x.enabled) else { return };
        if *x != s { return; }
        if (x.once_per_day && ran_on_local_date(x, &now))
            || (check && reason == "по времени" && !time_trigger_due(x, &now))
        {
            return;
        }
        if briefing_blocked {
            h.begin_scenario_run(&s.id, RunState::Skipped);
            h.push_log("Брифинг пропущен: колонка занята или включён тихий режим");
            return;
        }
        x.last_run = Some(now.timestamp().as_second());
        h.begin_scenario_run(&s.id, RunState::Running)
    };
    h.save_scenarios();
    h.push_log(&format!("Сценарий «{}» запущен {reason}", s.name));
    log::info!("сценарий «{}» запущен {reason}", s.name);
    let origin = origin.cloned();
    let w = Arc::downgrade(h);
    let id = s.id.clone();
    if let Err(err) = std::thread::Builder::new().name("home-scenario".into()).stack_size(256 * 1024).spawn(move || {
        let Some(h) = w.upgrade() else { return };
        let (state, failed_steps) = execute_run(&h, &s, ext_hooks(), origin.as_ref());
        h.finish_scenario_run(&s.id, run_seq, state, failed_steps);
    }) {
        log::warn!("не удалось начать выполнение сценария: {err}");
        h.finish_scenario_run(&id, run_seq, RunState::Failed, 0);
    }
}

fn execute_run(h: &Arc<Home>, s: &Scenario, ext: Option<&ScenarioExtHooks>, origin: Option<&BriefingOrigin>) -> (RunState, usize) {
    let (mut handled, mut failed) = (0, 0);
    for a in &s.actions {
        // A later wake/profile switch/stop may arrive after the queue handed
        // off or during briefing synthesis. Do not start any subsequent step.
        if origin.is_some() && !ext.is_some_and(|ext| (ext.briefing_gate)(origin) == BriefingGate::Ready) {
            failed += 1;
            break;
        }
        match act_with_opts(h, a, 0, s.wait_for_speech_end, ext, origin) {
            Ok(()) => handled += 1,
            Err(e) => {
                failed += 1;
                log::warn!("сценарий «{}»: {e}", s.name);
                h.push_log(&format!("«{}»: {e}", s.name));
                // A failed briefing or awaited speech must not be followed by music.
                if matches!(a, Action::Briefing { .. })
                    || s.wait_for_speech_end && matches!(a, Action::Say { .. } | Action::Scenario { .. })
                {
                    break;
                }
            }
        }
    }
    if origin.is_some() && failed == 0 && !s.reply.trim().is_empty()
        && !s.actions.iter().any(|a| matches!(a, Action::Say { .. } | Action::Briefing { .. }))
        && let Some(ext) = ext.filter(|ext| (ext.briefing_gate)(origin) == BriefingGate::Ready)
    {
        // Unlike the enqueue-time message, this response only follows a real
        // confirmed outcome. Do not retry an interrupted or failed output.
        if (ext.say_with_outcome)(s.reply.clone()).is_err() { failed += 1; }
    }
    let state = match (handled, failed) {
        (_, 0) => RunState::Finished,
        (0, _) => RunState::Failed,
        _ => RunState::Partial,
    };
    (state, failed)
}

/// Команда сценария («вкл», яркость, цвет) → действие Home Assistant для конкретного устройства.
/// Замки сценарии не трогают.
pub fn ha_args(entity_id: &str, command: &Value) -> Result<Value, String> {
    let domain = entity_id.split_once('.').map_or("", |(d, _)| d);
    let toggle = command["toggle"].as_bool() == Some(true);
    let on = command["on"].as_bool() != Some(false);
    let action = match domain {
        "light" | "switch" | "input_boolean" | "fan" | "humidifier" | "media_player" | "climate" => {
            if toggle { "toggle" } else if on { "turn_on" } else { "turn_off" }
        }
        "cover" => if toggle { "toggle" } else if on { "open_cover" } else { "close_cover" },
        "vacuum" => if on { "start" } else { "return_to_base" },
        "scene" | "script" => "turn_on",
        _ => return Err(format!("«{entity_id}» сценарием не управляется.")),
    };
    let mut args = json!({"entity_id": entity_id, "action": action});
    if domain == "light" && action == "turn_on" {
        if let Some(level) = command["brightness"].as_f64() {
            args["brightness_pct"] = json!(level.clamp(1.0, 100.0));
        }
        if let Some(kelvin) = command["temperature_k"].as_f64() {
            args["color_temp_kelvin"] = json!(kelvin);
        }
        if let Some(color) = command["color"].as_str() {
            let hex = color.trim_start_matches('#');
            let channel = |i: usize| hex.get(i..i + 2).and_then(|c| u8::from_str_radix(c, 16).ok());
            let (Some(r), Some(g), Some(b)) = (channel(0), channel(2), channel(4)) else {
                return Err("Цвет — в виде #rrggbb.".into());
            };
            args["rgb_color"] = json!([r, g, b]);
        }
    }
    Ok(args)
}

/// Выполнить одно действие прямо из редактора — кнопка «Проверить».
pub fn try_action(h: &Arc<Home>, a: &Action) -> Result<(), String> {
    act(h, a, 0)
}

fn act(h: &Arc<Home>, a: &Action, depth: u8) -> Result<(), String> {
    act_with_opts(h, a, depth, false, ext_hooks(), None)
}

fn act_with_opts(
    h: &Arc<Home>,
    a: &Action,
    depth: u8,
    wait_for_speech_end: bool,
    ext: Option<&ScenarioExtHooks>,
    origin: Option<&BriefingOrigin>,
) -> Result<(), String> {
    let hooks = h.hooks.get().ok_or("дом ещё не готов")?;
    match a {
        Action::Device { devices, command, optional } => {
            if devices.is_empty() && *optional { return Ok(()); }
            if devices.is_empty() {
                return Err("Свет не менялся: устройства не выбраны.".into());
            }
            let mut errs = vec![];
            for d in devices {
                if let Err(e) = h.control(d, command) {
                    errs.push(format!("{}: {e}", h.device(d).map(|x| x.name).unwrap_or_else(|| d.clone())));
                }
            }
            if errs.is_empty() { Ok(()) } else { Err(errs.join("; ")) }
        }
        Action::Ha { entities, command } => {
            let mut errs = vec![];
            for id in entities {
                if let Err(e) = ha_args(id, command).and_then(|args| hooks.rt.block_on((hooks.ha)(args))) {
                    errs.push(format!("{id}: {e}"));
                }
            }
            if errs.is_empty() { Ok(()) } else { Err(errs.join("; ")) }
        }
        Action::Say { text, check_alarm } => {
            if *check_alarm {
                let ext = ext.ok_or("проверка будильника недоступна")?;
                return (ext.alarm_check)();
            }
            if wait_for_speech_end {
                let ext = ext.ok_or("подтверждение озвучки недоступно")?;
                (ext.say_with_outcome)(text.clone())
            } else {
                (hooks.say)(text.clone());
                Ok(())
            }
        }
        Action::Music { query } => {
            if wait_for_speech_end
                && !ext.is_some_and(|x| (x.may_play_after_briefing)())
            {
                return Err("воспроизведение после брифинга отложено".into());
            }
            hooks.rt.block_on((hooks.music)(query.clone()))?;
            h.push_log("Плеер подтвердил запуск музыки сценария");
            log::info!("сценарий: плеер подтвердил запуск");
            Ok(())
        }
        Action::MusicControl { command } => hooks.rt.block_on((hooks.music_ctl)(command.clone())),
        Action::Delay { seconds } => {
            std::thread::sleep(Duration::from_secs_f64(seconds.clamp(0.0, 3600.0)));
            Ok(())
        }
        Action::Plugin { id, text } => {
            hooks.rt.block_on((hooks.plugin)(id.clone(), text.clone()))
        }
        Action::Command { text } => {
            if phrase_match(&h.scenarios(), text).is_some() {
                return Err(format!("команда «{text}» запускает сценарий — так нельзя, будет петля"));
            }
            hooks.rt.block_on((hooks.command)(text.clone()))
        }
        Action::Scenario { id } => {
            if depth > 3 {
                return Err("слишком глубокая вложенность сценариев".into());
            }
            let s = h.scenarios().into_iter().find(|s| s.id == *id).ok_or("вложенный сценарий не найден")?;
            for a in &s.actions {
                act_with_opts(h, a, depth + 1, wait_for_speech_end || s.wait_for_speech_end, ext, origin)?;
            }
            Ok(())
        }
        Action::Volume { level } => {
            if wait_for_speech_end
                && !ext.is_some_and(|x| (x.may_play_after_briefing)())
            {
                return Err("громкость не менялась в тихом режиме".into());
            }
            (hooks.volume)((*level).clamp(0, 10))
        }
        Action::NightPause { enabled, respect_dnd, until } => {
            let ext = ext.ok_or("ночная пауза ещё не подключена")?;
            (ext.night_pause)(*enabled, *respect_dnd, until.clone())
        }
        Action::Briefing { async_mode, sources, cue_volume } => {
            let ext = ext.ok_or("брифинг ещё не подключён")?;
            if origin.is_some() && (ext.briefing_gate)(origin) != BriefingGate::Ready {
                return Err("Исходный голосовой запрос отменён".into());
            }
            if let Some(volume) = cue_volume.filter(|&volume| volume != 0) {
                // Sound is optional; the briefing hook still checks the current output gate.
                if let Err(e) = (ext.cue)(volume.min(100)) {
                    h.push_log(&format!("Сигнал перед брифингом не воспроизведён: {e}"));
                }
            }
            let report = (ext.briefing)(sources.clone(), *async_mode)?;
            if origin.is_some() && (ext.briefing_gate)(origin) != BriefingGate::Ready {
                return Err("Исходный голосовой запрос отменён".into());
            }
            let text = report.format_ordered();
            if text.is_empty() {
                return Err("брифинг пуст".into());
            }
            // Briefing is a barrier even in older configs without the scenario flag.
            (ext.say_with_outcome)(text)
        }
    }
}

/// Explicit opt-in templates; never installed or run on upgrade.
pub fn templates() -> Value {
    serde_json::from_str(include_str!("jarvis_next_scenarios.json")).expect("embedded scenario templates")
}

/// A queued scenario may have one short voice acknowledgement; scenarios with
/// their own speech/briefing own that response instead. A failed enqueue never speaks success.
pub(crate) fn queued_voice_reply(scenario: &Scenario, accepted: bool) -> Option<&str> {
    if !accepted || scenario.reply.trim().is_empty()
        || scenario.actions.iter().any(|a| matches!(a, Action::Say { .. } | Action::Briefing { .. })) {
        return None;
    }
    if scenario.actions.iter().any(|a| matches!(a, Action::Music { .. } | Action::MusicControl { .. } | Action::Scenario { .. })) {
        // The worker has not executed the music (including nested actions) at
        // enqueue time, so never speak a configured playback-success message.
        return Some("Запуск сценария запрошен.");
    }
    Some(scenario.reply.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_briefing_deferral_is_voice_only_bounded_and_cancelled_on_edits() {
        use std::sync::atomic::{AtomicU8, Ordering};
        let g = Arc::new(AtomicU8::new(1));
        let read = g.clone();
        let ext = ScenarioExtHooks {
            night_pause: Arc::new(|_,_,_| panic!("no real actions")),
            briefing: Arc::new(|_,_| panic!("no real sources")),
            say_with_outcome: Arc::new(|_| panic!("no speech")),
            cue: Arc::new(|_| panic!("no real cue")),
            alarm_check: Arc::new(|| panic!("no alarm read")),
            may_play_after_briefing: Arc::new(|| false),
            briefing_origin: Arc::new(|| Some(BriefingOrigin { speech_epoch: 7, active_route: ("p1".into(), "fixture-voice".into(), 5) })),
            briefing_gate: Arc::new(move |origin| {
                if let Some(o) = origin { assert_eq!(o.speech_epoch, 7); assert_eq!(o.active_route.2, 5); }
                match read.load(Ordering::SeqCst) { 0 => BriefingGate::Ready, 1 => BriefingGate::WaitingForVoice, _ => BriefingGate::Blocked }
            }),
        };
        let now = std::time::Instant::now();
        let s: Scenario = serde_json::from_value(templates()[0].clone()).unwrap();
        assert!(is_voice_handoff_shape(&s, |_| false));
        assert!(prepare_briefing_with(&s, false, &ext, now).is_err());
        let ticket = prepare_briefing_with(&s, true, &ext, now).unwrap().unwrap();
        assert_eq!(deferred_gate(&ticket, Some(&s), now, &ext), BriefingGate::WaitingForVoice);
        g.store(0, Ordering::SeqCst);
        assert_eq!(deferred_gate(&ticket, Some(&s), now, &ext), BriefingGate::Ready);
        assert_eq!(deferred_gate(&ticket, Some(&s), now + BRIEFING_WAIT_TTL, &ext), BriefingGate::Blocked);
        let mut edited = s.clone(); edited.name.push('!');
        assert_eq!(deferred_gate(&ticket, Some(&edited), now, &ext), BriefingGate::Blocked);
        assert_eq!(deferred_gate(&ticket, None, now, &ext), BriefingGate::Blocked);
        assert!(prepare_briefing_with(&s, false, &ext, now).unwrap().is_none());
        g.store(2, Ordering::SeqCst);
        assert_eq!(deferred_gate(&ticket, Some(&s), now, &ext), BriefingGate::Blocked);
        g.store(1, Ordering::SeqCst);
        let mut lights = s;
        lights.actions.push(Action::Device { devices: vec!["fixture-light".into()], command: json!({"on":true}), optional: false });
        assert!(!is_voice_handoff_shape(&lights, |_| false));
        assert!(is_voice_handoff_shape(&lights, |id| id == "fixture-light"));
        let mut arbitrary = lights;
        arbitrary.actions.push(Action::Plugin { id: "fixture".into(), text: "anything".into() });
        assert!(!is_voice_handoff_shape(&arbitrary, |_| true));
    }

    #[test]
    fn direct_run_rejects_disabled_or_already_run_in_station_day() {
        let mut s: Scenario = serde_json::from_value(json!({
            "id": "morning", "name": "Утро", "enabled": false, "once_per_day": true
        })).unwrap();
        let now: jiff::Zoned = "2026-12-27T01:15:00+03:00[Europe/Moscow]".parse().unwrap();
        assert_eq!(can_request_run(&s, &now), Err("Сценарий выключен"));
        s.enabled = true;
        let earlier: jiff::Timestamp = "2026-12-26T21:40:00Z".parse().unwrap();
        s.last_run = Some(earlier.as_second());
        assert_eq!(can_request_run(&s, &now), Err("Сценарий уже запускался сегодня"));
        s.last_run = Some(earlier.as_second() - 3_600);
        assert!(can_request_run(&s, &now).is_ok());
    }

    #[test]
    fn scenario_commands_become_home_assistant_actions() {
        let args = ha_args("light.lamp", &json!({"on": true, "brightness": 40, "color": "#ff7a00"})).unwrap();
        assert_eq!(args, json!({"entity_id": "light.lamp", "action": "turn_on", "brightness_pct": 40.0, "rgb_color": [255, 122, 0]}));
        assert_eq!(ha_args("switch.strip", &json!({"on": true, "brightness": 40})).unwrap(), json!({"entity_id": "switch.strip", "action": "turn_on"}));
        assert_eq!(ha_args("cover.blind", &json!({"on": false})).unwrap()["action"], "close_cover");
        assert_eq!(ha_args("scene.evening", &json!({"on": false})).unwrap()["action"], "turn_on");
        assert!(ha_args("lock.door", &json!({"on": false})).is_err());
        let mut empty: Scenario = serde_json::from_value(json!({"name": "x", "actions": [{"type": "ha", "entities": [], "command": {"on": true}}]})).unwrap();
        assert!(empty.normalize().is_err());
    }

    #[test]
    fn normalizes_and_validates() {
        let mut s: Scenario = serde_json::from_value(json!({
            "name": " Ночь ", "triggers": [{"type": "time", "at": "7:5", "days": [1, 9, 1]}],
            "actions": [{"type": "say", "text": "пора"}]
        }))
        .unwrap();
        s.normalize().unwrap();
        assert_eq!(s.name, "Ночь");
        assert_eq!(s.triggers[0], Trigger::Time { at: "07:05".into(), days: vec![1] });
        let mut bad = s.clone();
        bad.actions.clear();
        assert!(bad.normalize().is_err());
    }

    #[test]
    fn plugin_target_is_required_and_command_is_literal() {
        let mut s: Scenario = serde_json::from_value(json!({
            "name":"Радио", "triggers":[],
            "actions":[{"type":"plugin","id":"my-radio","text":"  Включи мою волну  "}]
        })).unwrap();
        s.normalize().unwrap();
        assert_eq!(s.actions[0], Action::Plugin { id:"my-radio".into(), text:"Включи мою волну".into() });
        for (id, text) in [("", "пуск"), ("../bad", "пуск"), ("my-radio", "   ")] {
            s.actions[0] = Action::Plugin { id:id.into(), text:text.into() };
            assert!(s.normalize().is_err());
        }
    }

    #[test]
    fn compares_values() {
        assert!(compare(Some(&json!(25.5)), "gt", &json!(25)));
        assert!(!compare(Some(&json!(true)), "eq", &json!(false)));
        assert!(compare(Some(&json!(1)), "eq", &json!(1.0)));
        assert!(!compare(None, "changed", &json!(null)));
    }

    #[test]
    fn device_trigger_holds_for_seconds() {
        let mut s: Scenario = serde_json::from_value(json!({
            "name": "Свет в ванной", "triggers": [{"type": "device", "device": "zb:1", "property": "motion", "op": "eq", "value": false, "for": 180}],
            "actions": [{"type": "say", "text": "x"}]
        }))
        .unwrap();
        s.normalize().unwrap();
        assert_eq!(s.triggers[0], Trigger::Device { device: "zb:1".into(), property: "motion".into(), op: "eq".into(), value: json!(false), hold: 180.0 });
        let back = serde_json::to_value(&s).unwrap();
        assert_eq!(back["triggers"][0]["for"], json!(180.0));
        // Без «for» — сразу, и в JSON поле не пишется.
        let mut plain: Scenario = serde_json::from_value(json!({
            "name": "x", "triggers": [{"type": "device", "device": "zb:1", "property": "motion", "op": "eq", "value": true}],
            "actions": [{"type": "say", "text": "x"}]
        }))
        .unwrap();
        plain.normalize().unwrap();
        let back = serde_json::to_value(&plain).unwrap();
        assert!(back["triggers"][0].get("for").is_none());
        // «изменилось» нечего держать, а отрицательное/огромное — зажимаем.
        let mut changed: Scenario = serde_json::from_value(json!({
            "name": "x", "triggers": [{"type": "device", "device": "zb:1", "property": "motion", "op": "changed", "value": true, "for": 30}],
            "actions": [{"type": "say", "text": "x"}]
        }))
        .unwrap();
        changed.normalize().unwrap();
        assert!(matches!(changed.triggers[0], Trigger::Device { hold, .. } if hold == 0.0));
        let mut wild: Scenario = serde_json::from_value(json!({
            "name": "x", "triggers": [{"type": "device", "device": "zb:1", "property": "motion", "op": "eq", "value": false, "for": 999999}],
            "actions": [{"type": "say", "text": "x"}]
        }))
        .unwrap();
        wild.normalize().unwrap();
        assert!(matches!(wild.triggers[0], Trigger::Device { hold, .. } if hold == 86_400.0));
    }

    #[test]
    fn phrase_ignores_name_and_case() {
        let s: Scenario = serde_json::from_value(json!({
            "id": "a", "name": "Ночь", "triggers": [{"type": "phrase", "phrases": ["Спокойной ночи"]}],
            "actions": [{"type": "say", "text": "x"}]
        }))
        .unwrap();
        let list = vec![s];
        assert!(phrase_match(&list, "Джарвис, спокойной ночи!").is_some());
        assert!(phrase_match(&list, "спокойной ночи всем").is_none());
    }

    #[test]
    fn loads_jarvis_next_scenario_fixtures_and_checks_no_double_reply() {
        let mut list: Vec<Scenario> = serde_json::from_value(templates()).unwrap();
        assert_eq!(list.len(), 3);
        for s in &mut list {
            s.normalize().unwrap();
            let has_say = s.actions.iter().any(|a| matches!(a, Action::Say { .. }));
            let has_reply = !s.reply.trim().is_empty();
            assert!(!(has_say && has_reply), "{} has both Say and reply", s.id);
            assert!(queued_voice_reply(s, false).is_none());
            assert_eq!(queued_voice_reply(s, true).is_some(), s.id == "jarvis-next-rest");
            match s.id.as_str() {
                "jarvis-next-night" => {
                    assert!(has_say && !has_reply);
                    assert!(matches!(s.actions.first(), Some(Action::NightPause {
                        enabled: true, until: Some(until), ..
                    }) if until == "08:15"));
                    assert!(matches!(s.actions.get(1), Some(Action::MusicControl { command }) if crate::music::command(command).is_some_and(|(op, _, _)| op == "stop")));
                    assert!(matches!(s.actions.last(), Some(Action::Say { check_alarm: true, .. })));
                }
                "jarvis-next-rest" => {
                    assert!(!has_say && has_reply);
                    assert_eq!(queued_voice_reply(s, true), Some("Запуск сценария запрошен."));
                }
                "jarvis-next-morning" => {
                    assert!(!has_say && !has_reply && s.wait_for_speech_end && s.once_per_day);
                    assert!(matches!(s.actions.first(), Some(Action::NightPause { enabled: false, .. })));
                    assert!(matches!(&s.actions[2..], [Action::Briefing { cue_volume: Some(35), .. }, Action::Volume { level: 6 }, Action::Music { .. }]));
                }
                _ => panic!("unexpected embedded scenario"),
            }
        }
    }

    #[test]
    fn night_pause_expiry_crosses_midnight_in_station_timezone() {
        let late: jiff::Zoned = "2026-12-27T23:10:00[Europe/Moscow]".parse().unwrap();
        let due: jiff::Zoned = "2026-12-28T08:15:00[Europe/Moscow]".parse().unwrap();
        assert_eq!(next_local_occurrence(&late, "08:15"), Some(due.timestamp().as_millisecond() as u64));
        assert_eq!(next_local_occurrence(&late, "55:01"), None);
    }

    #[test]
    fn time_trigger_dedupes_across_reboot_same_minute() {
        let tz = jiff::tz::TimeZone::get("UTC").unwrap();
        let now: jiff::Zoned = "2026-12-27T08:15:30[UTC]".parse::<jiff::Zoned>().unwrap().with_time_zone(tz.clone());
        let mut s: Scenario = serde_json::from_value(json!({
            "id": "m",
            "name": "Утро",
            "triggers": [{"type": "time", "at": "08:15", "days": []}],
            "actions": [{"type": "volume", "level": 6}]
        }))
        .unwrap();
        assert!(time_trigger_due(&s, &now));
        // Simulate reboot after firing at 08:15:02 in the same local minute.
        let same_min = "2026-12-27T08:15:02[UTC]".parse::<jiff::Zoned>().unwrap();
        s.last_run = Some(same_min.timestamp().as_second());
        assert!(!time_trigger_due(&s, &now));
        // Previous day same minute must still fire.
        let prev_day = "2026-12-26T08:15:02[UTC]".parse::<jiff::Zoned>().unwrap();
        s.last_run = Some(prev_day.timestamp().as_second());
        assert!(time_trigger_due(&s, &now));
        s.once_per_day = true;
        let earlier_same_day: jiff::Zoned = "2026-12-27T07:30:00[UTC]".parse().unwrap();
        s.last_run = Some(earlier_same_day.timestamp().as_second());
        assert!(!time_trigger_due(&s, &now));
    }

    #[test]
    fn night_pause_briefing_and_speech_wait_parse_and_normalize() {
        let mut s: Scenario = serde_json::from_value(json!({
            "id": "morning-next",
            "name": "Утро",
            "triggers": [{"type": "time", "at": "08:15"}],
            "wait_for_speech_end": true,
            "actions": [
                {"type": "night_pause", "enabled": false, "respect_dnd": true},
                {"type": "briefing", "async_mode": true, "sources": [" Weather ", "weather", "news", ""]},
                {"type": "volume", "level": 6}
            ]
        }))
        .unwrap();
        s.normalize().unwrap();
        assert!(s.wait_for_speech_end);
        assert_eq!(s.actions[1], Action::Briefing { async_mode: true, sources: vec!["weather".into(), "news".into()], cue_volume: None });
        let report = BriefingReport {
            status: vec!["Система в норме.".into()],
            changes: vec!["Обновлений нет.".into()],
            risk: vec!["Риск: низкий.".into()],
            needs_confirm: vec!["Подтвердить задачу.".into()],
            failed_sources: vec!["mac".into()],
        };
        assert!(report.is_partial());
        assert_eq!(
            report.format_ordered(),
            "Система в норме. Обновлений нет. Риск: низкий. Подтвердить задачу. Часть источников недоступна: mac."
        );
    }

    #[test]
    fn lamp_failure_isolation_and_speech_end_sequencing() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let dir = std::env::temp_dir().join(format!("jarvis-w7-test-{}", crate::settings::rand_hex(6)));
        let home = Home::open(dir.clone());
        let ev_vol = events.clone();
        let ev_mus = events.clone();
        let _ = home.hooks.set(super::super::Hooks {
            rt: rt.handle().clone(),
            now: Arc::new(|| jiff::Zoned::now()),
            say: Arc::new(|_| {}),
            music: Arc::new(move |query| {
                ev_mus.lock().unwrap().push("music".into());
                Box::pin(async move { if query == "unconfirmed" { Err("player did not acknowledge".into()) } else { Ok(()) } })
            }),
            music_ctl: Arc::new(|_| Box::pin(async { Err("player rejected control".into()) })),
            command: Arc::new(|_| Box::pin(async { Err("controller rejected command".into()) })),
            plugin: Arc::new(|_, _| Box::pin(async { Ok(()) })),
            ha: Arc::new(|_| Box::pin(async { Err("lamp offline".into()) })),
            volume: Arc::new(move |v| { ev_vol.lock().unwrap().push(format!("vol:{v}")); Ok(()) }),
            room: Arc::new(|| String::new()),
        });
        let ev_np = events.clone();
        let ev_say = events.clone();
        let ev_cue = events.clone();
        let ext = ScenarioExtHooks {
            night_pause: Arc::new(move |en, dnd, _until| {
                ev_np.lock().unwrap().push(format!("night_pause:{en}:{dnd}"));
                Ok(())
            }),
            briefing: Arc::new(|_, _| Ok(BriefingReport {
                status: vec!["Ок.".into()],
                failed_sources: vec!["news".into()],
                ..Default::default()
            })),
            say_with_outcome: Arc::new(move |text| {
                ev_say.lock().unwrap().push(format!("speech_done:{text}"));
                Ok(())
            }),
            cue: Arc::new(move |volume| {
                ev_cue.lock().unwrap().push(format!("cue:notification:{volume}"));
                Ok(())
            }),
            alarm_check: Arc::new(|| Ok(())),
            may_play_after_briefing: Arc::new(|| true),
            briefing_origin: Arc::new(|| None),
            briefing_gate: Arc::new(|_| BriefingGate::Ready),
        };
        let optional: Action = serde_json::from_value(json!({"type":"device", "devices":[], "command":{"on":true}, "optional":true})).unwrap();
        assert_eq!(act_with_opts(&home, &optional, 0, false, Some(&ext), None), Ok(()));
        let required: Action = serde_json::from_value(json!({"type":"device", "devices":[], "command":{"on":true}})).unwrap();
        assert!(act_with_opts(&home, &required, 0, false, Some(&ext), None).is_err());
        let command = Action::Command { text: "выключи фикстуру".into() };
        assert_eq!(act_with_opts(&home, &command, 0, false, Some(&ext), None), Err("controller rejected command".into()));
        let actions = vec![
            Action::Ha { entities: vec!["light.missing".into()], command: json!({"on": false}) },
            Action::NightPause { enabled: true, respect_dnd: true, until: None },
            Action::Briefing { async_mode: true, sources: vec!["news".into()], cue_volume: Some(35) },
            Action::Volume { level: 6 },
            Action::Music { query: "morning".into() },
        ];
        let mut s: Scenario = serde_json::from_value(json!({"name":"fixture", "id":"fixture", "wait_for_speech_end":true})).unwrap();
        s.actions = actions;
        assert_eq!(execute_run(&home, &s, Some(&ext), None), (RunState::Partial, 1), "only the missing lamp should error");
        assert_eq!(
            *events.lock().unwrap(),
            vec![
                "night_pause:true:true",
                "cue:notification:35",
                "speech_done:Ок. Часть источников недоступна: news.",
                "vol:6",
                "music",
            ]
        );
        let ctl = Action::MusicControl { command: "выключи музыку".into() };
        assert_eq!(act_with_opts(&home, &ctl, 0, false, Some(&ext), None), Err("player rejected control".into()));
        let mut queued = serde_json::from_value::<Scenario>(json!({"name":"Ночь", "reply":"Уже выключил"})).unwrap();
        queued.actions.push(ctl);
        assert_eq!(queued_voice_reply(&queued, true), Some("Запуск сценария запрошен."));
        let first = home.begin_scenario_run(&s.id, RunState::Running);
        let newest = home.begin_scenario_run(&s.id, RunState::Running);
        home.finish_scenario_run(&s.id, first, RunState::Finished, 0);
        assert_eq!(home.scenario_runs.lock().unwrap()[&s.id].state, RunState::Running);
        home.finish_scenario_run(&s.id, newest, RunState::Partial, 1);
        assert_eq!(home.scenario_runs.lock().unwrap()[&s.id].state, RunState::Partial);
        let failed = Action::Music { query: "unconfirmed".into() };
        assert_eq!(act_with_opts(&home, &failed, 0, true, Some(&ext), None), Err("player did not acknowledge".into()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn night_alarm_check_ignores_disabled_expired_or_non_alarm_items() {
        use crate::timers::{Item, Kind};
        let now: jiff::Zoned = "2026-12-27T23:10:00[Europe/Moscow]".parse().unwrap();
        let since = now.timestamp().as_second();
        let item = Item { kind: Kind::Alarm, fire_at: since + 8 * 3600, label: "private fixture".into(), ..Default::default() };
        let disabled = Item { enabled: false, ..item.clone() };
        let old = Item { fire_at: since - 1, ..item.clone() };
        let later = Item { fire_at: since + 25 * 3600, ..item.clone() };
        let timer = Item { kind: Kind::Timer, ..item.clone() };
        assert!(night_alarm_reply(&now, &[disabled, old, later, timer]).contains("Нужен будильник?"));
        let reply = night_alarm_reply(&now, &[item]);
        assert!(reply.contains("будильник уже есть"));
        assert!(!reply.contains("private fixture"));
    }

    #[test]
    fn legacy_scenario_json_stays_backward_compatible() {
        let raw = r#"[{"id":"old","name":"Тест","enabled":true,"triggers":[{"type":"phrase","phrases":["привет"]}],"conditions":[],"actions":[{"type":"say","text":"Привет"}],"reply":"Ок"}]"#;
        let mut list: Vec<Scenario> = serde_json::from_str(raw).unwrap();
        list[0].normalize().unwrap();
        assert!(!list[0].wait_for_speech_end);
        let back = serde_json::to_value(&list[0]).unwrap();
        assert!(back.get("wait_for_speech_end").is_none());
    }
}

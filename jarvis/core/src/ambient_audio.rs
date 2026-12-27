//! Фоновый захват аудио для YaJarvis Next (W1).
//!
//! Модуль подписывается на [`crate::audio::Mic::subscribe`] (обработанный моно-канал VQE,
//! 16 кГц s16le) и локально выделяет короткие речевые сегменты для дальнейшей обработки в W2/W5.
//!
//! # Архитектурные ограничения и инварианты
//!
//! - **Ноль сетевых вызовов.** В первой итерации ведутся только локальные счётчики и буферы в RAM.
//! - **Независимость от основного тракта.** Модуль НИКОГДА не вызывает
//!   `Player::take_render` и `crate::audio::multi().take(...)` (оба вызова деструктивно дренируют
//!   очередь/поток для основного диалога в `engine.rs`).
//! - **Выключен по умолчанию.** В фазе B фоновый захват стартует с `enabled = false` и после
//!   перезагрузки остаётся выключенным. При выключении, остановке или `mute` буферы pre-roll,
//!   активный сегмент и очередь потребителя немедленно обнуляются и очищаются — на стороне
//!   потребителя гарантируется 0 удержанных фоновых кадров.
//! - **Отсутствие `unsafe` и внешних зависимостей** — используется только `std` и типы
//!   `crate::audio::{Frame, MIC_RATE, Mic}`.
//! - **Без LED/подсветки.** Управление кольцом и индикацией отложено.
//!
//! # Проверка AEC3+NS и VAD в простое (engine.rs, read-only аудит W1)
//!
//! По коду `jarvis/core/src/engine.rs` и `jarvis/core/src/cmdspot.rs`:
//! 1. **AEC3+NS (`engine.rs:1746`).** `e.player.take_render(&mut render_chunk)` и `VoiceProcessor`
//!    активны только внутри ветки `if (live.is_some() || holding) && !mic_muted`. В режиме ожидания
//!    (`live.is_none() && !holding`, `engine.rs:1770`) `voice_proc` сбрасывается в `None`, а
//!    `activity_pcm` (`engine.rs:1782`) переключается на `&raw`.
//! 2. **VAD (`engine.rs:1989`).** `e.human_vad.get()` получает `v.feed_multi(&clean, ...)` только при
//!    `live.is_some() && !mic_muted && !closing && !input_locked && !clean.is_empty()`. В простое
//!    вызывается `v.idle()` (`engine.rs:1993`, реализация в `cmdspot.rs:539-549`), который через
//!    `IDLE_STOP` (120 с) завершает процесс детектора.
//! 3. **Следствие.** В простое сейчас нет готового постоянно очищенного AEC3+NS фона. Этот модуль
//!    использует ограниченный локальный энергетический детектор с гистерезисом поверх `Mic::subscribe`
//!    (выход `vqe_0`). Подавление собственной речи, музыки, ТВ и хвоста эха обеспечивается политикой
//!    W2 (`ambient_policy.rs`) и требует отдельной живой проверки на колонке с согласия владельца.
//! 4. **Потеря кадров в `Mic::subscribe` (`audio.rs:101,213`).** Подписка использует ограниченный
//!    `std::sync::mpsc::sync_channel(buf)`, и при переполнении `Mic::publish_inner` молча
//!    отбрасывает кадры (`TrySendError::Full`) без порядкового номера. Поэтому обработка потери
//!    кадров поддерживается через [`FrameEvent::Lagged`] (в абстракции [`FrameSource`]), явный
//!    [`AmbientAudio::on_frame_loss`] и опциональную проверку разрыва меток времени
//!    [`AmbientAudioConfig::max_frame_gap_ms`].

use crate::audio::{Frame, MIC_RATE, Mic};
use std::{
    collections::VecDeque,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, TryRecvError},
    },
    time::Instant,
};

/// Частота дискретизации входного потока по умолчанию (16 кГц).
pub const DEFAULT_SAMPLE_RATE: u32 = MIC_RATE;
/// Ожидаемый размер одного кадра от `Mic::subscribe` (~10 мс при 16 кГц).
pub const DEFAULT_FRAME_SAMPLES: usize = 160;
/// Длина ограниченной очереди подписчика `Mic::subscribe` (~320 мс при кадрах по 10 мс).
pub const DEFAULT_QUEUE_CAPACITY: usize = 32;
/// Длительность кольцевого pre-roll буфера для сохранения начала слова.
pub const DEFAULT_PRE_ROLL_MS: u64 = 400;
/// Стартовая гипотеза паузы конца реплики (W0 / JARVIS-NEXT-PLAN.md: 1,2 с).
pub const DEFAULT_PAUSE_TRIGGER_MS: u64 = 1200;
/// Максимальная длительность одного речевого сегмента.
pub const DEFAULT_MAX_SEGMENT_MS: u64 = 12_000;
/// Минимальная длительность сегмента для отправки (защита от коротких хлопков).
pub const DEFAULT_MIN_SEGMENT_MS: u64 = 250;
/// Порог RMS для фиксации начала речи (в единицах s16le).
pub const DEFAULT_ONSET_RMS_THRESHOLD: f32 = 350.0;
/// Порог RMS для удержания речи / фиксации паузы (ниже onset для гистерезиса).
pub const DEFAULT_OFFSET_RMS_THRESHOLD: f32 = 220.0;
/// Сколько подряд громких кадров требуется для срабатывания onset (гистерезис).
pub const DEFAULT_ONSET_FRAMES: usize = 3;
/// Сколько готовых сегментов максимум удерживает локальный буфер потребителя.
pub const DEFAULT_MAX_CONSUMER_SEGMENTS: usize = 1;

/// Конфигурация фонового аудиомодуля.
#[derive(Debug, Clone, PartialEq)]
pub struct AmbientAudioConfig {
    pub sample_rate: u32,
    pub queue_capacity: usize,
    pub pre_roll_ms: u64,
    pub pause_trigger_ms: u64,
    pub max_segment_ms: u64,
    pub min_segment_ms: u64,
    pub onset_rms_threshold: f32,
    pub offset_rms_threshold: f32,
    pub onset_frames: usize,
    pub consumer_capacity: usize,
    /// Опциональный порог разрыва между соседними метками времени (мс), при превышении
    /// которого фиксируется потеря кадров и активный сегмент сбрасывается.
    /// По умолчанию `None`, чтобы джиттер планировщика не вызывал ложных сбросов.
    pub max_frame_gap_ms: Option<u64>,
}

impl Default for AmbientAudioConfig {
    fn default() -> Self {
        Self {
            sample_rate: DEFAULT_SAMPLE_RATE,
            queue_capacity: DEFAULT_QUEUE_CAPACITY,
            pre_roll_ms: DEFAULT_PRE_ROLL_MS,
            pause_trigger_ms: DEFAULT_PAUSE_TRIGGER_MS,
            max_segment_ms: DEFAULT_MAX_SEGMENT_MS,
            min_segment_ms: DEFAULT_MIN_SEGMENT_MS,
            onset_rms_threshold: DEFAULT_ONSET_RMS_THRESHOLD,
            offset_rms_threshold: DEFAULT_OFFSET_RMS_THRESHOLD,
            onset_frames: DEFAULT_ONSET_FRAMES,
            consumer_capacity: DEFAULT_MAX_CONSUMER_SEGMENTS,
            max_frame_gap_ms: None,
        }
    }
}

impl AmbientAudioConfig {
    /// Возвращает безопасную копию с выровненными границами параметров.
    pub fn sanitized(&self) -> Self {
        let sample_rate = self.sample_rate.max(1);
        let max_segment_ms = self.max_segment_ms.max(100);
        let min_segment_ms = self.min_segment_ms.min(max_segment_ms);
        let onset = if self.onset_rms_threshold.is_finite() && self.onset_rms_threshold > 0.0 {
            self.onset_rms_threshold
        } else {
            DEFAULT_ONSET_RMS_THRESHOLD
        };
        let offset = if self.offset_rms_threshold.is_finite() && self.offset_rms_threshold >= 0.0 {
            self.offset_rms_threshold.min(onset)
        } else {
            DEFAULT_OFFSET_RMS_THRESHOLD.min(onset)
        };
        Self {
            sample_rate,
            queue_capacity: self.queue_capacity.max(1),
            pre_roll_ms: self.pre_roll_ms.min(max_segment_ms),
            pause_trigger_ms: self.pause_trigger_ms.max(10),
            max_segment_ms,
            min_segment_ms,
            onset_rms_threshold: onset,
            offset_rms_threshold: offset,
            onset_frames: self.onset_frames.max(1),
            consumer_capacity: self.consumer_capacity.max(1),
            max_frame_gap_ms: self.max_frame_gap_ms.filter(|&g| g > 0),
        }
    }
}

/// Причина завершения и выдачи сегмента.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentReason {
    /// Выдержана тишина длительностью не меньше `pause_trigger_ms`.
    Pause,
    /// Достигнут потолок длительности `max_segment_ms`.
    MaxDuration,
}

/// Завершённый речевой фрагмент, включающий pre-roll начала фразы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSegment {
    pub pcm: Vec<i16>,
    pub sample_rate: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    pub speech_frames: u64,
    pub pre_roll_frames: u64,
    pub reason: SegmentReason,
}

impl AudioSegment {
    /// Длительность сегмента в миллисекундах (по числу отсчётов).
    pub fn duration_ms(&self) -> u64 {
        samples_to_ms(self.pcm.len(), self.sample_rate)
    }

    /// Обнуляет и освобождает буфер аудиоданных.
    pub fn clear_and_zero(&mut self) {
        zero_and_clear_vec(&mut self.pcm);
    }
}

/// Событие от источника кадров.
#[derive(Debug, Clone)]
pub enum FrameEvent {
    Frame { pcm: Frame, timestamp_ms: u64 },
    /// Источник сообщил о потере указанного числа кадров (переполнение/lag).
    Lagged { dropped: u64 },
    /// Новых кадров прямо сейчас нет.
    Empty,
    /// Источник закрыт.
    Disconnected,
}

/// Причина сброса внутренних буферов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetReason {
    Disabled,
    Stopped,
    Muted,
    FrameLoss,
    Manual,
}

/// Абстракция ограниченного источника кадров (позволяет тестировать модуль без ALSA и `Mic`).
pub trait FrameSource: Send {
    fn try_next(&mut self) -> FrameEvent;

    /// Сообщает, заглушён ли источник аппаратно/программно.
    fn is_muted(&self) -> bool {
        false
    }
}

/// Адаптер подписки на [`Mic::subscribe`].
///
/// Не вызывает `take_render` и `multi().take`. При завершении рекомендуется явно вызвать
/// [`AmbientAudio::detach_mic`]; даже без него [`Mic::publish_inner`] автоматически удаляет
/// отключившийся `Sender` при следующей публикации кадра (`audio.rs:213`).
pub struct MicFrameSource {
    id: u64,
    rx: Receiver<Frame>,
    losses: std::sync::Arc<AtomicU64>,
    start: Instant,
    muted: bool,
}

impl MicFrameSource {
    /// Идентификатор подписки в `Mic`.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Обновляет флаг `muted`, синхронизированный с `mic.is_muted()`.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Забирает внутренний `Receiver` и возвращает `(id, rx)` для явного `mic.unsubscribe(id)`.
    fn into_parts(self) -> (u64, Receiver<Frame>) {
        (self.id, self.rx)
    }
}

impl FrameSource for MicFrameSource {
    fn try_next(&mut self) -> FrameEvent {
        let dropped = self.losses.swap(0, Ordering::AcqRel);
        if dropped != 0 {
            // Discard any queued packets around an overflow; the exact gap
            // position cannot be recovered from this receiver.
            while self.rx.try_recv().is_ok() {}
            return FrameEvent::Lagged { dropped };
        }
        match self.rx.try_recv() {
            Ok(pcm) => FrameEvent::Frame {
                pcm,
                timestamp_ms: self.start.elapsed().as_millis() as u64,
            },
            Err(TryRecvError::Empty) => FrameEvent::Empty,
            Err(TryRecvError::Disconnected) => FrameEvent::Disconnected,
        }
    }

    fn is_muted(&self) -> bool {
        self.muted
    }
}

/// Локальные счётчики и мгновенные метрики буферов (без сети и без текста разговоров).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AmbientAudioCounters {
    pub frames_seen: u64,
    pub frames_dropped: u64,
    pub segments_emitted: u64,
    pub resets: u64,
    /// Число кадров, удержанных/переданных потребителю в выключенном состоянии.
    /// По инварианту модуля всегда равно `0`.
    pub consumer_frames_when_disabled: u64,
    /// Число кадров, немедленно отброшенных при `disabled`/`muted`.
    pub frames_ignored_disabled: u64,
    /// Текущее число отсчётов в кольцевом pre-roll буфере.
    pub pre_roll_samples: usize,
    /// Текущее число отсчётов в активном сегменте.
    pub active_samples: usize,
    /// Текущее число готовых сегментов в очереди потребителя.
    pub consumer_segments_queued: usize,
    /// Текущее число отсчётов в очереди потребителя.
    pub consumer_samples_retained: usize,
    /// Число логических кадров (чанков), удержанных в очереди потребителя.
    pub consumer_frames_retained: usize,
}

#[derive(Debug, Clone, Copy)]
struct PreRollMeta {
    len: usize,
    timestamp_ms: u64,
}

struct Inner {
    config: AmbientAudioConfig,
    enabled: bool,
    muted: bool,

    pre_roll: VecDeque<i16>,
    pre_roll_meta: VecDeque<PreRollMeta>,
    pre_roll_cap: usize,

    active: Vec<i16>,
    max_segment_samples: usize,
    pause_trigger_samples: usize,

    in_speech: bool,
    onset_run: usize,
    silence_samples: usize,
    speech_start_ms: u64,
    speech_frames: u64,
    pre_roll_frames: u64,
    active_frames: u64,
    last_timestamp_ms: Option<u64>,

    consumer: VecDeque<(AudioSegment, u64)>,

    frames_seen: u64,
    frames_dropped: u64,
    segments_emitted: u64,
    resets: u64,
    consumer_frames_when_disabled: u64,
}

impl Inner {
    fn new(config: AmbientAudioConfig) -> Self {
        let cfg = config.sanitized();
        let pre_roll_cap = ms_to_samples(cfg.pre_roll_ms, cfg.sample_rate);
        let max_segment_samples = ms_to_samples(cfg.max_segment_ms, cfg.sample_rate).max(1);
        let pause_trigger_samples = ms_to_samples(cfg.pause_trigger_ms, cfg.sample_rate).max(1);
        Self {
            config: cfg,
            enabled: false,
            muted: false,
            pre_roll: VecDeque::new(),
            pre_roll_meta: VecDeque::new(),
            pre_roll_cap,
            active: Vec::new(),
            max_segment_samples,
            pause_trigger_samples,
            in_speech: false,
            onset_run: 0,
            silence_samples: 0,
            speech_start_ms: 0,
            speech_frames: 0,
            pre_roll_frames: 0,
            active_frames: 0,
            last_timestamp_ms: None,
            consumer: VecDeque::new(),
            frames_seen: 0,
            frames_dropped: 0,
            segments_emitted: 0,
            resets: 0,
            consumer_frames_when_disabled: 0,
        }
    }

    fn accepting(&self) -> bool {
        self.enabled && !self.muted
    }

    fn has_buffered_data(&self) -> bool {
        !self.pre_roll.is_empty()
            || !self.active.is_empty()
            || !self.consumer.is_empty()
            || self.in_speech
            || self.onset_run > 0
    }

    fn clear_capture_buffers(&mut self) {
        zero_and_clear_deque(&mut self.pre_roll);
        self.pre_roll_meta.clear();
        self.pre_roll_meta.shrink_to(0);
        zero_and_clear_vec(&mut self.active);
        self.in_speech = false;
        self.onset_run = 0;
        self.silence_samples = 0;
        self.speech_start_ms = 0;
        self.speech_frames = 0;
        self.pre_roll_frames = 0;
        self.active_frames = 0;
        self.last_timestamp_ms = None;
    }

    fn clear_consumer_queue(&mut self) {
        for (seg, _) in self.consumer.iter_mut() {
            seg.clear_and_zero();
        }
        self.consumer.clear();
        self.consumer.shrink_to(0);
    }

    fn reset_all(&mut self, clear_consumer: bool, count_reset: bool) {
        self.clear_capture_buffers();
        if clear_consumer {
            self.clear_consumer_queue();
        }
        if count_reset {
            self.resets += 1;
        }
    }

    fn push_pre_roll(&mut self, pcm: &[i16], timestamp_ms: u64) {
        if self.pre_roll_cap == 0 || pcm.is_empty() {
            return;
        }
        if pcm.len() >= self.pre_roll_cap {
            zero_and_clear_deque(&mut self.pre_roll);
            self.pre_roll_meta.clear();
            let start = pcm.len() - self.pre_roll_cap;
            self.pre_roll.extend(pcm[start..].iter().copied());
            self.pre_roll_meta.push_back(PreRollMeta {
                len: self.pre_roll_cap,
                timestamp_ms,
            });
            return;
        }
        let overflow = (self.pre_roll.len() + pcm.len()).saturating_sub(self.pre_roll_cap);
        if overflow > 0 {
            let mut to_drop = overflow;
            while to_drop > 0 {
                if let Some(slot) = self.pre_roll.front_mut() {
                    *slot = 0;
                }
                self.pre_roll.pop_front();
                if let Some(front) = self.pre_roll_meta.front_mut() {
                    if front.len <= 1 {
                        self.pre_roll_meta.pop_front();
                    } else {
                        front.len -= 1;
                    }
                }
                to_drop -= 1;
            }
        }
        self.pre_roll.extend(pcm.iter().copied());
        self.pre_roll_meta.push_back(PreRollMeta {
            len: pcm.len(),
            timestamp_ms,
        });
    }

    fn promote_pre_roll_to_active(&mut self, fallback_ts_ms: u64) {
        self.speech_start_ms = self
            .pre_roll_meta
            .front()
            .map_or(fallback_ts_ms, |m| m.timestamp_ms);
        self.pre_roll_frames = self.pre_roll_meta.len() as u64;
        self.active_frames = self.pre_roll_frames;
        let pre_len = self.pre_roll.len();
        let take_len = pre_len.min(self.max_segment_samples);
        let skip = pre_len - take_len;
        self.active.clear();
        self.active.reserve(take_len);
        self.active.extend(self.pre_roll.iter().skip(skip).copied());
        zero_and_clear_deque(&mut self.pre_roll);
        self.pre_roll_meta.clear();
        self.in_speech = true;
        self.silence_samples = 0;
        self.speech_frames = self.onset_run as u64;
    }

    fn emit_active(&mut self, reason: SegmentReason, end_ms: u64) -> bool {
        let dur_ms = samples_to_ms(self.active.len(), self.config.sample_rate);
        let should_emit = !self.active.is_empty()
            && self.speech_frames > 0
            && (reason == SegmentReason::MaxDuration || dur_ms >= self.config.min_segment_ms);

        let emitted = if should_emit {
            let pcm = std::mem::take(&mut self.active);
            let frame_count = self.active_frames.max(1);
            let seg = AudioSegment {
                pcm,
                sample_rate: self.config.sample_rate,
                start_ms: self.speech_start_ms,
                end_ms: end_ms.max(self.speech_start_ms),
                speech_frames: self.speech_frames,
                pre_roll_frames: self.pre_roll_frames,
                reason,
            };
            while self.consumer.len() >= self.config.consumer_capacity {
                if let Some((mut evicted, evicted_frames)) = self.consumer.pop_front() {
                    evicted.clear_and_zero();
                    self.frames_dropped += evicted_frames;
                }
            }
            self.consumer.push_back((seg, frame_count));
            self.segments_emitted += 1;
            true
        } else {
            false
        };

        self.clear_capture_buffers();
        emitted
    }

    fn ingest_frame(&mut self, pcm: &[i16], timestamp_ms: u64) -> bool {
        if !self.accepting() || pcm.is_empty() {
            return false;
        }
        self.frames_seen += 1;

        if let Some(max_gap) = self.config.max_frame_gap_ms
            && let Some(last_ts) = self.last_timestamp_ms
        {
            let gap = timestamp_ms.saturating_sub(last_ts);
            if gap > max_gap {
                let frame_ms = samples_to_ms(pcm.len(), self.config.sample_rate).max(1);
                let est_dropped = gap.saturating_sub(frame_ms) / frame_ms;
                self.frames_dropped += est_dropped.max(1);
                self.reset_all(false, true);
            }
        }
        self.last_timestamp_ms = Some(timestamp_ms);

        let rms = frame_rms(pcm);
        let frame_end_ms = timestamp_ms.saturating_add(samples_to_ms(pcm.len(), self.config.sample_rate));

        if !self.in_speech {
            self.push_pre_roll(pcm, timestamp_ms);
            if rms >= self.config.onset_rms_threshold {
                self.onset_run += 1;
                if self.onset_run >= self.config.onset_frames {
                    self.promote_pre_roll_to_active(timestamp_ms);
                    if self.active.len() >= self.max_segment_samples {
                        return self.emit_active(SegmentReason::MaxDuration, frame_end_ms);
                    }
                }
            } else {
                self.onset_run = 0;
            }
            return false;
        }

        let remaining = self.max_segment_samples.saturating_sub(self.active.len());
        let to_copy = remaining.min(pcm.len());
        if to_copy > 0 {
            self.active.extend_from_slice(&pcm[..to_copy]);
            self.active_frames += 1;
        }

        if rms >= self.config.offset_rms_threshold {
            self.silence_samples = 0;
            self.speech_frames += 1;
        } else {
            self.silence_samples = self.silence_samples.saturating_add(pcm.len());
        }

        if self.active.len() >= self.max_segment_samples {
            return self.emit_active(SegmentReason::MaxDuration, frame_end_ms);
        }
        if self.silence_samples >= self.pause_trigger_samples {
            return self.emit_active(SegmentReason::Pause, frame_end_ms);
        }
        false
    }

    fn counters(&self, ignored_disabled: u64) -> AmbientAudioCounters {
        let mut consumer_samples = 0usize;
        let mut consumer_frames = 0usize;
        for (seg, frames) in &self.consumer {
            consumer_samples = consumer_samples.saturating_add(seg.pcm.len());
            consumer_frames = consumer_frames.saturating_add(*frames as usize);
        }
        AmbientAudioCounters {
            frames_seen: self.frames_seen,
            frames_dropped: self.frames_dropped,
            segments_emitted: self.segments_emitted,
            resets: self.resets,
            consumer_frames_when_disabled: self.consumer_frames_when_disabled,
            frames_ignored_disabled: ignored_disabled,
            pre_roll_samples: self.pre_roll.len(),
            active_samples: self.active.len(),
            consumer_segments_queued: self.consumer.len(),
            consumer_samples_retained: consumer_samples,
            consumer_frames_retained: consumer_frames,
        }
    }
}

/// Локальный буферизатор и детектор границ речи для фонового аудио.
///
/// Создаётся выключенным ([`AmbientAudio::new`] / [`AmbientAudio::disabled`]) и не запускает
/// фоновых потоков. Интегратор W5 опрашивает [`MicFrameSource`] с заданной частотой и
/// передаёт готовые сегменты в однопровайдерный STT после проверки политики W2.
pub struct AmbientAudio {
    /// Быстрый lock-free флаг `enabled && !muted` для нулевых накладных расходов при отключении.
    accepting: AtomicBool,
    frames_ignored_disabled: AtomicU64,
    inner: Mutex<Inner>,
}

impl AmbientAudio {
    pub fn new(config: AmbientAudioConfig) -> Self {
        Self {
            accepting: AtomicBool::new(false),
            frames_ignored_disabled: AtomicU64::new(0),
            inner: Mutex::new(Inner::new(config)),
        }
    }

    pub fn disabled() -> Self {
        Self::new(AmbientAudioConfig::default())
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.lock().unwrap().enabled
    }

    pub fn is_muted(&self) -> bool {
        self.inner.lock().unwrap().muted
    }

    pub fn is_accepting(&self) -> bool {
        self.accepting.load(Ordering::Acquire)
    }

    pub fn config(&self) -> AmbientAudioConfig {
        self.inner.lock().unwrap().config.clone()
    }

    pub fn update_config(&self, config: AmbientAudioConfig) {
        let mut inner = self.inner.lock().unwrap();
        let cfg = config.sanitized();
        inner.pre_roll_cap = ms_to_samples(cfg.pre_roll_ms, cfg.sample_rate);
        inner.max_segment_samples = ms_to_samples(cfg.max_segment_ms, cfg.sample_rate).max(1);
        inner.pause_trigger_samples = ms_to_samples(cfg.pause_trigger_ms, cfg.sample_rate).max(1);
        inner.config = cfg;
        if !inner.accepting() {
            inner.reset_all(true, false);
        } else if inner.pre_roll.len() > inner.pre_roll_cap {
            let overflow = inner.pre_roll.len() - inner.pre_roll_cap;
            for _ in 0..overflow {
                if let Some(s) = inner.pre_roll.front_mut() {
                    *s = 0;
                }
                inner.pre_roll.pop_front();
                if let Some(front) = inner.pre_roll_meta.front_mut() {
                    if front.len <= 1 {
                        inner.pre_roll_meta.pop_front();
                    } else {
                        front.len -= 1;
                    }
                }
            }
        }
    }

    /// Включает или выключает фоновый захват.
    ///
    /// При `enabled = false` немедленно запрещает приём кадров, обнуляет и очищает pre-roll,
    /// активный сегмент и очередь потребителя.
    pub fn set_enabled(&self, enabled: bool) {
        let mut inner = self.inner.lock().unwrap();
        let was_accepting = inner.accepting();
        let had_data = inner.has_buffered_data();
        inner.enabled = enabled;
        self.accepting.store(inner.accepting(), Ordering::Release);
        if !enabled {
            inner.reset_all(true, was_accepting || had_data);
        }
    }

    /// Устанавливает флаг `muted`.
    ///
    /// При `muted = true` немедленно запрещает приём кадров и обнуляет все буферы.
    pub fn set_muted(&self, muted: bool) {
        let mut inner = self.inner.lock().unwrap();
        let was_accepting = inner.accepting();
        let had_data = inner.has_buffered_data();
        inner.muted = muted;
        self.accepting.store(inner.accepting(), Ordering::Release);
        if muted {
            inner.reset_all(true, was_accepting || had_data);
        }
    }

    /// Полная остановка (выключает режим и гарантирует 0 удержанных кадров).
    pub fn stop(&self) {
        self.set_enabled(false);
    }

    /// Явный сброс буферов. При `Disabled`/`Stopped`/`Muted` также очищается очередь потребителя.
    pub fn reset(&self, reason: ResetReason) {
        let mut inner = self.inner.lock().unwrap();
        match reason {
            ResetReason::Disabled | ResetReason::Stopped => {
                inner.enabled = false;
                self.accepting.store(false, Ordering::Release);
                inner.reset_all(true, true);
            }
            ResetReason::Muted => {
                inner.muted = true;
                self.accepting.store(false, Ordering::Release);
                inner.reset_all(true, true);
            }
            ResetReason::FrameLoss | ResetReason::Manual => {
                inner.reset_all(false, true);
            }
        }
    }

    /// Тонкий адаптер к `crate::audio::Mic::subscribe(queue_capacity)`.
    ///
    /// Не трогает `Player::take_render` и `crate::audio::multi().take(...)`.
    pub fn attach_mic(&self, mic: &Mic) -> MicFrameSource {
        let cap = self.inner.lock().unwrap().config.queue_capacity;
        let (id, rx, losses) = mic.subscribe_tracked(cap);
        MicFrameSource {
            id,
            rx,
            losses,
            start: Instant::now(),
            muted: mic.is_muted(),
        }
    }

    /// Немедленно отписывает адаптер от `Mic`.
    pub fn detach_mic(&self, mic: &Mic, source: MicFrameSource) {
        let (id, rx) = source.into_parts();
        drop(rx);
        mic.unsubscribe(id);
    }

    /// Регистрирует потерю/переполнение кадров: увеличивает `frames_dropped` и `resets`,
    /// очищает pre-roll и активный сегмент без выдачи повреждённого фрагмента.
    pub fn on_frame_loss(&self, dropped_frames: u64) {
        let mut inner = self.inner.lock().unwrap();
        inner.frames_dropped = inner.frames_dropped.saturating_add(dropped_frames);
        inner.reset_all(false, true);
    }

    /// Подаёт один кадр PCM s16le. Возвращает `true`, если завершён и поставлен в очередь сегмент.
    ///
    /// В выключенном/заглушённом состоянии работает по lock-free fast-path: не трогает буферы,
    /// не считает RMS и ничего не удерживает.
    pub fn ingest_frame(&self, pcm: &[i16], timestamp_ms: u64) -> bool {
        if !self.accepting.load(Ordering::Acquire) {
            self.frames_ignored_disabled.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let mut inner = self.inner.lock().unwrap();
        if !inner.accepting() {
            self.frames_ignored_disabled.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        inner.ingest_frame(pcm, timestamp_ms)
    }

    /// Вычитывает все доступные события из `source` (без блокировки).
    /// Возвращает число новых сегментов, поставленных в очередь потребителя.
    ///
    /// Если модуль выключен или источник заглушён, кадры дренируются и немедленно отбрасываются,
    /// чтобы устаревший звук не копился в очереди канала до повторного включения.
    pub fn poll_source<S: FrameSource>(&self, source: &mut S) -> usize {
        if source.is_muted() {
            self.set_muted(true);
        } else if self.is_muted() {
            // Автоматически не снимаем явный mute, установленный через set_muted(true),
            // пока вызывающий сам не вызовет set_muted(false).
        }

        let mut emitted = 0usize;
        loop {
            match source.try_next() {
                FrameEvent::Frame { pcm, timestamp_ms } => {
                    if self.ingest_frame(&pcm, timestamp_ms) {
                        emitted += 1;
                    }
                }
                FrameEvent::Lagged { dropped } => {
                    if self.accepting.load(Ordering::Acquire) {
                        self.on_frame_loss(dropped);
                    } else {
                        self.frames_ignored_disabled
                            .fetch_add(dropped.max(1), Ordering::Relaxed);
                    }
                }
                FrameEvent::Empty | FrameEvent::Disconnected => break,
            }
        }
        emitted
    }

    /// Удобная обёртка для опроса `MicFrameSource` с синхронизацией `mic.is_muted()`.
    /// Не снимает явный `set_muted(true)` автоматически, если микрофон не заглушён.
    pub fn poll_mic(&self, mic: &Mic, source: &mut MicFrameSource) -> usize {
        source.set_muted(mic.is_muted());
        self.poll_source(source)
    }

    /// Забирает следующий готовый сегмент из очереди потребителя.
    /// В выключенном/заглушённом состоянии гарантированно возвращает `None`.
    pub fn pop_segment(&self) -> Option<AudioSegment> {
        if !self.accepting.load(Ordering::Acquire) {
            return None;
        }
        let mut inner = self.inner.lock().unwrap();
        if !inner.accepting() {
            inner.clear_consumer_queue();
            return None;
        }
        inner.consumer.pop_front().map(|(seg, _)| seg)
    }

    /// Снимок локальных счётчиков и текущих размеров буферов.
    pub fn counters(&self) -> AmbientAudioCounters {
        let ignored = self.frames_ignored_disabled.load(Ordering::Relaxed);
        self.inner.lock().unwrap().counters(ignored)
    }

    /// Сколько логических кадров прямо сейчас удержано в очереди потребителя.
    pub fn consumer_retained_frames(&self) -> usize {
        self.inner
            .lock()
            .unwrap()
            .consumer
            .iter()
            .map(|(_, frames)| *frames as usize)
            .sum()
    }
}

fn frame_rms(pcm: &[i16]) -> f32 {
    if pcm.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = pcm.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum_sq / pcm.len() as f64).sqrt() as f32
}

fn ms_to_samples(ms: u64, sample_rate: u32) -> usize {
    let samples = (ms as u128) * (sample_rate as u128) / 1000;
    samples.min(usize::MAX as u128) as usize
}

fn samples_to_ms(samples: usize, sample_rate: u32) -> u64 {
    if sample_rate == 0 {
        return 0;
    }
    ((samples as u128) * 1000 / (sample_rate as u128)) as u64
}

fn zero_and_clear_vec(buf: &mut Vec<i16>) {
    buf.fill(0);
    buf.clear();
    buf.shrink_to(0);
}

fn zero_and_clear_deque(buf: &mut VecDeque<i16>) {
    for s in buf.iter_mut() {
        *s = 0;
    }
    buf.clear();
    buf.shrink_to(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    struct FakeSource {
        events: VecDeque<FrameEvent>,
        muted: bool,
    }

    impl FakeSource {
        fn new() -> Self {
            Self {
                events: VecDeque::new(),
                muted: false,
            }
        }

        fn push_frame(&mut self, value: i16, len: usize, ts_ms: u64) {
            self.events.push_back(FrameEvent::Frame {
                pcm: Arc::from(vec![value; len]),
                timestamp_ms: ts_ms,
            });
        }

        fn push_lagged(&mut self, dropped: u64) {
            self.events.push_back(FrameEvent::Lagged { dropped });
        }
    }

    impl FrameSource for FakeSource {
        fn try_next(&mut self) -> FrameEvent {
            self.events.pop_front().unwrap_or(FrameEvent::Empty)
        }

        fn is_muted(&self) -> bool {
            self.muted
        }
    }

    fn feed_frames(audio: &AmbientAudio, value: i16, count: usize, start_ms: u64) -> (usize, u64) {
        let mut emitted = 0usize;
        let mut ts = start_ms;
        let frame = vec![value; DEFAULT_FRAME_SAMPLES];
        for _ in 0..count {
            if audio.ingest_frame(&frame, ts) {
                emitted += 1;
            }
            ts += 10;
        }
        (emitted, ts)
    }

    #[test]
    fn actual_mic_queue_loss_discards_pre_roll_and_never_emits_a_broken_segment() {
        let mic = Mic::new(std::env::temp_dir().join("unused-mic-test.sock"), Box::new(|| 0));
        let audio = AmbientAudio::new(AmbientAudioConfig { queue_capacity: 2, ..Default::default() });
        audio.set_enabled(true);
        let mut source = audio.attach_mic(&mic);
        mic.publish(vec![1000; 160]);
        audio.poll_mic(&mic, &mut source);
        assert!(audio.counters().pre_roll_samples > 0);
        for _ in 0..10 { mic.publish(vec![1000; 160]); }
        assert_eq!(audio.poll_mic(&mic, &mut source), 0);
        let counters = audio.counters();
        assert_eq!(counters.frames_dropped, 8);
        assert_eq!((counters.pre_roll_samples, counters.active_samples), (0, 0));
        audio.detach_mic(&mic, source);
    }

    #[test]
    fn default_disabled_is_zero_cost_and_retains_zero_frames() {
        let audio = AmbientAudio::disabled();
        assert!(!audio.is_enabled());
        assert!(!audio.is_accepting());

        let (emitted, ts) = feed_frames(&audio, 2500, 50, 0);
        assert_eq!(emitted, 0);
        // Длинная пауза тоже ничего не выдаёт.
        let (emitted2, _) = feed_frames(&audio, 0, 150, ts);
        assert_eq!(emitted2, 0);
        assert!(audio.pop_segment().is_none());

        let c = audio.counters();
        assert_eq!(c.frames_seen, 0);
        assert_eq!(c.segments_emitted, 0);
        assert_eq!(c.pre_roll_samples, 0);
        assert_eq!(c.active_samples, 0);
        assert_eq!(c.consumer_segments_queued, 0);
        assert_eq!(c.consumer_frames_retained, 0);
        assert_eq!(c.consumer_frames_when_disabled, 0);
        assert_eq!(c.frames_ignored_disabled, 200);
    }

    #[test]
    fn pre_roll_preserves_leading_onset_samples() {
        let cfg = AmbientAudioConfig {
            pre_roll_ms: 100, // 10 кадров по 10 мс
            onset_frames: 3,
            pause_trigger_ms: 200,
            min_segment_ms: 100,
            ..Default::default()
        };
        let audio = AmbientAudio::new(cfg);
        audio.set_enabled(true);

        // 7 тихих помеченных кадров перед речью (значение 42 < порога onset).
        let (_, ts) = feed_frames(&audio, 42, 7, 1000);
        // 5 громких кадров (3 на гистерезис + 2 продолжения).
        let (_, ts) = feed_frames(&audio, 1200, 5, ts);
        // 20 тихих кадров = 200 мс -> срабатывает пауза.
        let (emitted, _) = feed_frames(&audio, 0, 20, ts);
        assert_eq!(emitted, 1);

        let seg = audio.pop_segment().expect("segment should be emitted");
        assert_eq!(seg.reason, SegmentReason::Pause);
        assert_eq!(seg.start_ms, 1000);
        assert_eq!(seg.pre_roll_frames, 10); // 7 ведущих + 3 onset
        assert!(seg.pcm.starts_with(&[42; 160]));
        assert_eq!(seg.pcm.len(), (7 + 5 + 20) * DEFAULT_FRAME_SAMPLES);
    }

    #[test]
    fn pause_trigger_emits_exactly_one_segment_at_1200ms() {
        let audio = AmbientAudio::new(AmbientAudioConfig::default()); // pause_trigger_ms = 1200
        audio.set_enabled(true);

        let (e1, ts) = feed_frames(&audio, 1500, 30, 0);
        assert_eq!(e1, 0);
        // 119 кадров тишины = 1190 мс -> ещё рано.
        let (e2, ts) = feed_frames(&audio, 0, 119, ts);
        assert_eq!(e2, 0);
        // 120-й кадр тишины = 1200 мс -> ровно один сегмент.
        let (e3, ts) = feed_frames(&audio, 0, 1, ts);
        assert_eq!(e3, 1);
        // Ещё 2 секунды тишины -> дубликат не создаётся.
        let (e4, _) = feed_frames(&audio, 0, 200, ts);
        assert_eq!(e4, 0);

        let seg = audio.pop_segment().expect("expected single segment");
        assert_eq!(seg.reason, SegmentReason::Pause);
        assert!(audio.pop_segment().is_none());
        assert_eq!(audio.counters().segments_emitted, 1);
    }

    #[test]
    fn onset_hysteresis_rejects_short_clicks() {
        let cfg = AmbientAudioConfig {
            onset_frames: 3,
            pause_trigger_ms: 100,
            ..Default::default()
        };
        let audio = AmbientAudio::new(cfg);
        audio.set_enabled(true);

        let (_, ts) = feed_frames(&audio, 2000, 2, 0);
        let (_, ts) = feed_frames(&audio, 0, 5, ts);
        let (_, ts) = feed_frames(&audio, 2000, 1, ts);
        let (emitted, _) = feed_frames(&audio, 0, 20, ts);
        assert_eq!(emitted, 0);
        assert!(audio.pop_segment().is_none());
        assert_eq!(audio.counters().segments_emitted, 0);
    }

    #[test]
    fn max_segment_duration_caps_continuous_speech() {
        let cfg = AmbientAudioConfig {
            max_segment_ms: 500, // 50 кадров по 10 мс
            pre_roll_ms: 100,
            pause_trigger_ms: 1200,
            onset_frames: 2,
            min_segment_ms: 100,
            ..Default::default()
        };
        let audio = AmbientAudio::new(cfg);
        audio.set_enabled(true);

        let (emitted, _) = feed_frames(&audio, 1800, 50, 0);
        assert_eq!(emitted, 1);

        let seg = audio.pop_segment().expect("max duration segment expected");
        assert_eq!(seg.reason, SegmentReason::MaxDuration);
        assert_eq!(seg.pcm.len(), ms_to_samples(500, DEFAULT_SAMPLE_RATE));
        assert_eq!(seg.duration_ms(), 500);
        assert_eq!(audio.counters().active_samples, 0);
    }

    #[test]
    fn frame_loss_resets_active_buffer_without_emitting_corrupted_chunk() {
        let cfg = AmbientAudioConfig {
            pre_roll_ms: 100,
            pause_trigger_ms: 200,
            min_segment_ms: 100,
            onset_frames: 2,
            ..Default::default()
        };
        let audio = AmbientAudio::new(cfg);
        audio.set_enabled(true);

        let mut src = FakeSource::new();
        let mut ts = 0;
        for _ in 0..15 {
            src.push_frame(1600, DEFAULT_FRAME_SAMPLES, ts);
            ts += 10;
        }
        src.push_lagged(7);
        assert_eq!(audio.poll_source(&mut src), 0);
        let c_after_lag = audio.counters();
        assert_eq!(c_after_lag.frames_dropped, 7);
        assert_eq!(c_after_lag.resets, 1);
        assert_eq!(c_after_lag.segments_emitted, 0);
        assert_eq!(c_after_lag.pre_roll_samples, 0);
        assert_eq!(c_after_lag.active_samples, 0);

        // Тишина сразу после потери не должна «добить» оборванный сегмент.
        for _ in 0..30 {
            src.push_frame(0, DEFAULT_FRAME_SAMPLES, ts);
            ts += 10;
        }
        assert_eq!(audio.poll_source(&mut src), 0);
        assert!(audio.pop_segment().is_none());

        let c = audio.counters();
        assert_eq!(c.frames_dropped, 7);
        assert_eq!(c.resets, 1);
        assert_eq!(c.segments_emitted, 0);
        assert_eq!(c.pre_roll_samples, ms_to_samples(100, DEFAULT_SAMPLE_RATE));
        assert_eq!(c.active_samples, 0);

        // Следующая чистая фраза корректно собирается заново.
        let (_, ts) = feed_frames(&audio, 1700, 10, ts);
        let (emitted, _) = feed_frames(&audio, 0, 20, ts);
        assert_eq!(emitted, 1);
        let seg = audio.pop_segment().expect("clean segment after reset");
        assert_eq!(seg.reason, SegmentReason::Pause);
        // pre-roll сохраняет 8 тихих кадров после сброса + 10 кадров речи + 20 кадров паузы = 38 кадров.
        assert_eq!(seg.pre_roll_frames, 10);
        assert_eq!(seg.pcm[0], 0);
        assert!(seg.pcm.iter().all(|&s| s == 0 || s == 1700));
        assert_eq!(seg.pcm.len(), 38 * DEFAULT_FRAME_SAMPLES);
    }

    #[test]
    fn disable_stop_and_mute_clear_buffers_and_leave_zero_consumer_frames() {
        let cfg = AmbientAudioConfig {
            pause_trigger_ms: 100,
            min_segment_ms: 50,
            onset_frames: 2,
            ..Default::default()
        };
        let audio = AmbientAudio::new(cfg);

        // 1) Disable очищает уже готовый сегмент в очереди потребителя.
        audio.set_enabled(true);
        let (_, ts) = feed_frames(&audio, 1500, 10, 0);
        let (emitted, _) = feed_frames(&audio, 0, 10, ts);
        assert_eq!(emitted, 1);
        assert!(audio.consumer_retained_frames() > 0);
        audio.set_enabled(false);
        assert_eq!(audio.consumer_retained_frames(), 0);
        assert!(audio.pop_segment().is_none());
        let c = audio.counters();
        assert_eq!(c.pre_roll_samples, 0);
        assert_eq!(c.active_samples, 0);
        assert_eq!(c.consumer_segments_queued, 0);
        assert_eq!(c.consumer_frames_when_disabled, 0);

        // 2) Stop очищает незавершённый активный сегмент.
        audio.set_enabled(true);
        let (_, _) = feed_frames(&audio, 1500, 10, 200);
        assert!(audio.counters().active_samples > 0);
        audio.stop();
        assert!(!audio.is_enabled());
        assert_eq!(audio.counters().active_samples, 0);
        assert_eq!(audio.counters().pre_roll_samples, 0);
        assert_eq!(audio.consumer_retained_frames(), 0);

        // 3) Mute через источник немедленно обнуляет буферы и блокирует приём.
        audio.set_enabled(true);
        let (_, ts) = feed_frames(&audio, 1500, 8, 500);
        assert!(audio.counters().active_samples > 0);
        let mut src = FakeSource::new();
        src.muted = true;
        src.push_frame(1500, DEFAULT_FRAME_SAMPLES, ts);
        assert_eq!(audio.poll_source(&mut src), 0);
        assert!(audio.is_muted());
        assert!(!audio.is_accepting());
        assert_eq!(audio.counters().active_samples, 0);
        assert_eq!(audio.counters().pre_roll_samples, 0);
        assert_eq!(audio.consumer_retained_frames(), 0);
    }

    #[test]
    fn gap_detection_resets_when_configured() {
        let cfg = AmbientAudioConfig {
            max_frame_gap_ms: Some(100),
            pause_trigger_ms: 200,
            onset_frames: 2,
            min_segment_ms: 100,
            ..Default::default()
        };
        let audio = AmbientAudio::new(cfg);
        audio.set_enabled(true);

        let (_, ts) = feed_frames(&audio, 1500, 10, 0);
        assert!(audio.counters().active_samples > 0);
        // Скачок на 500 мс трактуется как потеря кадров.
        let frame = vec![0i16; DEFAULT_FRAME_SAMPLES];
        assert!(!audio.ingest_frame(&frame, ts + 500));
        assert!(audio.counters().frames_dropped > 0);
        assert_eq!(audio.counters().resets, 1);
        assert_eq!(audio.counters().active_samples, 0);
    }

    #[test]
    fn normal_wake_and_barge_in_subscriber_remains_untouched() {
        let mic = Mic::new("unused.sock".into(), Box::new(|| 0));
        let (main_id, main_rx) = mic.subscribe(64);

        let audio = AmbientAudio::new(AmbientAudioConfig {
            pause_trigger_ms: 100,
            min_segment_ms: 50,
            onset_frames: 2,
            ..Default::default()
        });
        let mut amb_sub = audio.attach_mic(&mic);
        audio.set_enabled(true);

        // Имитируем параллельную доставку кадров для wake/barge-in и фонового подписчика.
        for i in 0..25i16 {
            let amp = if i < 10 { 1500 + i } else { 0 };
            mic.publish(vec![amp; DEFAULT_FRAME_SAMPLES]);
        }

        // Основной тракт получает все 25 кадров без потерь и изменений.
        for i in 0..25i16 {
            let frame = main_rx.try_recv().expect("main subscriber missed frame");
            let expected = if i < 10 { 1500 + i } else { 0 };
            assert_eq!(frame.len(), DEFAULT_FRAME_SAMPLES);
            assert_eq!(frame[0], expected);
        }
        assert!(main_rx.try_recv().is_err());

        // Фоновый подписчик независимо собрал сегмент из тех же кадров.
        let emitted = audio.poll_mic(&mic, &mut amb_sub);
        assert_eq!(emitted, 1);
        let seg = audio.pop_segment().expect("ambient segment expected");
        assert_eq!(seg.pcm[0], 1500);
        assert_eq!(seg.pcm.len(), 20 * DEFAULT_FRAME_SAMPLES);

        audio.detach_mic(&mic, amb_sub);
        mic.unsubscribe(main_id);
    }

    #[test]
    fn disabled_poll_mic_drains_without_retaining_stale_frames() {
        let mic = Mic::new("unused.sock".into(), Box::new(|| 0));
        let audio = AmbientAudio::disabled();
        let mut amb_sub = audio.attach_mic(&mic);

        for _ in 0..10 {
            mic.publish(vec![2000; DEFAULT_FRAME_SAMPLES]);
        }
        assert_eq!(audio.poll_mic(&mic, &mut amb_sub), 0);
        assert_eq!(audio.consumer_retained_frames(), 0);
        assert_eq!(audio.counters().frames_ignored_disabled, 10);

        // После включения устаревшие кадры не всплывают.
        audio.set_enabled(true);
        assert_eq!(audio.poll_mic(&mic, &mut amb_sub), 0);
        assert_eq!(audio.counters().frames_seen, 0);

        audio.detach_mic(&mic, amb_sub);
    }

    #[test]
    fn pre_roll_ring_evicts_oldest_frames_beyond_capacity() {
        let cfg = AmbientAudioConfig {
            pre_roll_ms: 50, // 5 кадров по 10 мс
            onset_frames: 2,
            pause_trigger_ms: 100,
            min_segment_ms: 50,
            ..Default::default()
        };
        let audio = AmbientAudio::new(cfg);
        audio.set_enabled(true);

        // 10 тихих кадров с возрастающим значением: сохраниться должны только 7, 8, 9 + 2 onset.
        let mut ts = 0;
        for v in 0..10i16 {
            audio.ingest_frame(&vec![v; DEFAULT_FRAME_SAMPLES], ts);
            ts += 10;
        }
        let (_, ts) = feed_frames(&audio, 1500, 3, ts);
        let (emitted, _) = feed_frames(&audio, 0, 10, ts);
        assert_eq!(emitted, 1);

        let seg = audio.pop_segment().expect("segment expected");
        assert_eq!(seg.pre_roll_frames, 5);
        assert_eq!(seg.start_ms, 70);
        assert_eq!(seg.pcm[0], 7);
    }

    #[test]
    fn short_burst_below_min_segment_ms_is_dropped() {
        let cfg = AmbientAudioConfig {
            pre_roll_ms: 20,
            onset_frames: 2,
            pause_trigger_ms: 50,
            min_segment_ms: 300,
            ..Default::default()
        };
        let audio = AmbientAudio::new(cfg);
        audio.set_enabled(true);

        let (_, ts) = feed_frames(&audio, 1500, 4, 0); // 40 мс
        let (emitted, _) = feed_frames(&audio, 0, 6, ts); // 60 мс тишины -> всего 100 мс < 300 мс
        assert_eq!(emitted, 0);
        assert!(audio.pop_segment().is_none());
        assert_eq!(audio.counters().segments_emitted, 0);
        assert_eq!(audio.counters().active_samples, 0);
    }

    #[test]
    fn config_update_and_explicit_reset_work_cleanly() {
        let mic = Mic::new("unused.sock".into(), Box::new(|| 0));
        let audio = AmbientAudio::disabled();
        let sub = audio.attach_mic(&mic);
        assert!(sub.id() > 0);
        audio.detach_mic(&mic, sub);

        let mut cfg = audio.config();
        cfg.pre_roll_ms = 50;
        cfg.pause_trigger_ms = 100;
        cfg.min_segment_ms = 50;
        cfg.onset_frames = 2;
        audio.update_config(cfg.clone());
        assert_eq!(audio.config().pre_roll_ms, 50);

        audio.set_enabled(true);
        let _ = feed_frames(&audio, 1500, 5, 0);
        assert!(audio.counters().active_samples > 0);
        audio.reset(ResetReason::FrameLoss);
        assert!(audio.is_enabled());
        assert_eq!(audio.counters().active_samples, 0);

        let _ = feed_frames(&audio, 1500, 5, 100);
        audio.reset(ResetReason::Muted);
        assert!(audio.is_muted());
        assert!(!audio.is_accepting());
        assert_eq!(audio.counters().active_samples, 0);

        audio.set_muted(false);
        audio.set_enabled(true);
        let _ = feed_frames(&audio, 1500, 5, 200);
        audio.reset(ResetReason::Manual);
        assert!(audio.is_enabled());
        assert_eq!(audio.counters().active_samples, 0);

        let _ = feed_frames(&audio, 1500, 5, 300);
        audio.reset(ResetReason::Disabled);
        assert!(!audio.is_enabled());
        assert_eq!(audio.counters().active_samples, 0);

        audio.set_enabled(true);
        let _ = feed_frames(&audio, 1500, 5, 400);
        audio.reset(ResetReason::Stopped);
        assert!(!audio.is_enabled());
        assert_eq!(audio.counters().active_samples, 0);
        assert_eq!(audio.consumer_retained_frames(), 0);
    }
}

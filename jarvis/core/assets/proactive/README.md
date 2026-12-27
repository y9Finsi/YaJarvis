# Fixed offline event speech
Four synthetic, non-personal, short Russian phrases rendered locally with macOS Milena `say -r 195 -o ...` and converted using `afconvert -f WAVE -d LEI16@16000 -c 1`. Raw 16-bit little-endian mono PCM, 16 kHz, no recording of a human, no microphone, no model requests, no music. Playback only through separately enabled, finite, guarded proactive event mode; default off. These neutral event clips do not represent the user's chosen conversational voice.

- local_provider_unavailable: «Голосовой сервис пока недоступен.»
- local_provider_available: «Голосовой сервис снова доступен.»
- voice_reply_failed: «Не удалось ответить голосом.»
- voice_reply_recovered: «Я снова могу отвечать.»

Each clip's metadata and byte digest are pinned in `src/proactive_events.rs`. The current catalog revision binds every phrase ID, its visible wording, and its reviewed PCM digest. Approving a generic sound toggle or a stale catalog cannot authorize playback. Owners select exact phrases individually, acknowledge that current listeners agree to hear them, and grant at most eight hours for the current profile and engine. This grants no microphone access and no other spoken content.

W8 commitment due events are separate: they create a durable one-time offer in the owner panel only. They are never sent through this public catalog, the shared missed-message list, or the ordinary (potentially remote) TTS route.

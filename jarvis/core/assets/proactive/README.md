# Fixed offline event speech
Four synthetic, non-personal, short Russian phrases rendered locally with macOS Milena `say -r 195 -o ...` and converted using `afconvert -f WAVE -d LEI16@16000 -c 1`. Raw 16-bit little-endian mono PCM, 16 kHz, no recording of a human, no microphone, no model requests, no music. Playback only through separately enabled, finite, guarded proactive event mode; default off. These neutral event clips do not represent the user's chosen conversational voice.

- local_provider_unavailable: «Голосовой сервис пока недоступен.»
- local_provider_available: «Голосовой сервис снова доступен.»
- voice_reply_failed: «Не удалось ответить голосом.»
- voice_reply_recovered: «Я снова могу отвечать.»

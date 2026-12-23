# Loki Project Roadmap

Updated: 2026-09-18

## Current working baseline

- Loki Core runs on Windows with PostgreSQL, FastAPI, Ollama, and Qwen3.5 9B.
- Qwen uses a 32K context and runs fully on the RTX 5080.
- HTTP chat and health endpoints are working.
- Authenticated WebSocket Edge connections are working across the LAN.
- `frostey-pc` and `frostey-client` can be connected simultaneously.
- Edge text input, queued requests, heartbeat, reconnect, Windows SAPI TTS, and TTS interruption are working.

## Next milestone: Core state and working memory

Goal: make consecutive messages part of one continuing conversation instead of independent prompts.

- [ ] Add Alembic migrations.
- [ ] Add persistent `devices` table.
- [ ] Add persistent `device_sessions` table.
- [ ] Add append-only `events` table.
- [ ] Add `conversations` and `messages` tables.
- [ ] Assign each Edge connection a conversation/session identity.
- [ ] Save `speech.final` and `speech.say` events.
- [ ] Rebuild recent conversation context for every inference request.
- [ ] Limit context by token budget rather than message count alone.
- [ ] Add conversation reset and new-session commands.
- [ ] Add event retention and privacy controls before storing sensor data.
- [ ] Verify that a conversation can continue across `frostey-pc` and `frostey-client`.

Completion test:

1. Tell Loki a temporary fact from one Edge.
2. Ask about it in a later message without repeating it.
3. Ask from the other Edge and receive the correct contextual answer.
4. Restart Loki Server and confirm recent context is restored.

## Voice and audio backlog

### Configurable interim Windows voice

- [ ] Enumerate installed SAPI voices with `/voices`.
- [ ] Select a voice with `/voice <number or name>`.
- [ ] Configure `/rate` and `/volume`.
- [ ] Persist voice, rate, volume, and TTS-enabled state per Edge.
- [ ] Select output audio device.
- [ ] Keep SAPI as a fallback engine.

### Final neural TTS

- [ ] Evaluate local neural TTS engines for Traditional Chinese, Japanese, and English.
- [ ] Choose a stable Loki voice instead of a generic system voice.
- [ ] Keep synthesis on Edge; Core sends text plus delivery metadata.
- [ ] Support `emotion`, `speed`, `pitch`, and emphasis hints.
- [ ] Cache frequently used short phrases.
- [ ] Benchmark first-audio latency and total synthesis latency.
- [ ] Preserve `/stop` and barge-in behavior.

### Speech input

- [ ] Microphone device selection.
- [ ] Local VAD.
- [ ] Local wake-word detection for "Loki".
- [ ] Local STT with Traditional Chinese and mixed-language support.
- [ ] Send final transcripts by default; send partials only for interruption.
- [ ] Add a 15-30 second in-memory audio ring buffer.
- [ ] Allow requested audio fallback for low-confidence segments.
- [ ] Prevent Loki's own TTS from entering STT.
- [ ] Speaker/source identification for microphone, Discord, media, and system audio.

## Loki GUI and avatar backlog

The GUI belongs on each Edge. Loki Core sends semantic state; the Edge renders it.

### GUI foundation

- [ ] Choose renderer after a small prototype comparison: Unity, Godot, or web-based transparent overlay.
- [ ] Transparent always-on-top desktop window.
- [ ] Click-through and interactive modes.
- [ ] Multiple monitor and DPI scaling support.
- [ ] System tray controls.
- [ ] OBS-friendly capture mode.
- [ ] Text chat panel and speech subtitles.
- [ ] Connection, listening, thinking, speaking, and error indicators.

### Expressions and actions

- [ ] Define neutral, happy, amused, mischievous, annoyed, confused, worried, tired, and thinking expressions.
- [ ] Define idle, listening, thinking, speaking, interrupting, greeting, teasing, and error animations.
- [ ] Add blinking, breathing, gaze, and idle motion.
- [ ] Add mouth movement driven by local TTS audio amplitude or phoneme timing.
- [ ] Add head and body gestures selected from semantic action tags.
- [ ] Add animation priority and interruption rules.
- [ ] Prevent repetitive or constant motion.

### Core-to-GUI protocol

- [ ] Extend `speech.say` with optional `emotion`, `speed`, and `intensity`.
- [ ] Add `avatar.expression` events.
- [ ] Add `avatar.action` events.
- [ ] Add `agent.state` events: idle, listening, thinking, speaking, acting.
- [ ] Keep final animation choice on Edge so different avatars can interpret the same semantic event.
- [ ] Provide fallback behavior when an Edge has no GUI capability.

Example future event:

```json
{
  "type": "speech.say",
  "data": {
    "text": "You did that on purpose, did you not?",
    "emotion": "mischievous",
    "speed": 1.05,
    "intensity": 0.7,
    "avatar_action": "lean_in"
  }
}
```

## Later Core milestones

- [ ] In-process asynchronous Event Bus.
- [ ] Attention Manager.
- [ ] Personality state separated from prompt text.
- [ ] Mood and drives with bounded state transitions.
- [ ] Episodic memory.
- [ ] Semantic memory and pgvector only after retrieval requirements are measured.
- [ ] Tool router and capability-aware device selection.
- [ ] Server policy plus final Edge ACL for every tool.
- [ ] Scheduler and autonomy loop.
- [ ] OBS control on the streaming Edge.
- [ ] Twitch and YouTube chat aggregation on Core.
- [ ] Edge screenshot crop/change detection with Core-side vision inference.
- [ ] TLS and secure remote access after LAN behavior is stable.

## Recommended implementation order

1. Conversation sessions, working memory, and persistent event storage.
2. Local VAD and STT on one Edge.
3. Configurable SAPI voice controls.
4. Neural TTS evaluation and integration.
5. Minimal GUI state prototype: idle, listening, thinking, speaking.
6. Avatar expressions, actions, and lip sync.
7. Long-term memory, tools, attention, and autonomy.

This order keeps cognition authoritative on Core while audio, rendering, and device actions remain local to Edge.

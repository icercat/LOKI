import { expressionOf, type CompanionEvent } from "../lib/companion";
import { audioOutput, deviceVoiceList, useAudio } from "./audioOptions";
import { create } from "zustand";
import { plainText } from "../genui/parse";
import { isDesktop, loadSettings, noteUsage, onLooked, speakLocal, type VoiceSettings } from "../lib/platform";
import { cutSentences } from "../lib/sentences";
import { speechCues, type DialogueLine, type SpeechCue } from "../lib/narration";
import type { TurnView } from "../protocol/TurnView";
import { isFinished } from "./reduce";
import { notify, useLoki } from "./store";
import { isViewerScript } from "./viewerQuestions";
import { wakeReplies } from "../lib/wakeReplies";

/** In place of a turn, for a remark about the screen. */
const REMARK = "remark";
const READ_ALOUD = "loki.read-aloud";

interface SpeechState {
  /** A host status describes the server, never the speaker on this device. */
  voice: VoiceSettings | null;
  canSpeak: boolean;
  /** Read every new reply without being asked. */
  automatic: boolean;
  /** The turn being read. */
  turnId: string | null;
}

export const useSpeech = create<SpeechState>(() => ({
  automatic: localStorage.getItem(READ_ALOUD) === "yes",
  turnId: null,
  voice: null,
  canSpeak: false,
}));

export function localVoiceChanged(voice: VoiceSettings): void {
  stopReading();
  clips.clear();
  useSpeech.setState({ voice, canSpeak: voice.kind !== "off" || useAudio.getState().system });
}

interface Reading {
  turnId: string;
  next: number;
  /** Sentences are fetched one at a time, in order, ahead of the playing. */
  fetched: Promise<unknown>;
  played: Promise<void>;
  audio: HTMLAudioElement | null;
  cancelSystem?: () => void;
  isStopped: boolean;
  isWhole: boolean;
}

let reading: Reading | null = null;

export function stopReading(): void {
  if (!reading) return;
  reading.isStopped = true;
  reading.cancelSystem?.();
  reading.audio?.pause();
  // An audio element that never ends would keep its promise waiting.
  reading.audio?.dispatchEvent(new Event("ended"));
  reading = null;
  useSpeech.setState({ turnId: null });
}

/** A browser tab uses only voices the operating system marks as local. */
function browserVoice(): SpeechSynthesisVoice | undefined {
  if (!window.speechSynthesis) return undefined;
  const voices = deviceVoiceList();
  return voices.find((v) => v.voiceURI === useAudio.getState().voice) ?? voices.find((voice) => /^zh[-_]TW/i.test(voice.lang)) ??
    voices.find((voice) => /^zh/i.test(voice.lang)) ?? voices[0];
}

/** To be played from a blob address, the only kind the app's own policy allows. */
export function soundOf({ audio, media_type }: { audio: string; media_type: string }): Blob {
  const bytes = Uint8Array.from(atob(audio), (char) => char.charCodeAt(0));
  return new Blob([bytes], { type: media_type });
}

const clips = new Map<string, Blob>();
export const synthesisMs: number[] = [];
useAudio.subscribe((next, before) => {
  if (next.system === before.system && next.voice === before.voice) return;
  stopReading();
  useSpeech.setState({ canSpeak: next.system || !!useSpeech.getState().voice && useSpeech.getState().voice?.kind !== "off" });
});

function systemPhrase(text: string, voice = browserVoice()): SpeechSynthesisUtterance {
  if (!voice) throw new Error("沒有本機語音");
  const phrase = new SpeechSynthesisUtterance(text);
  const { rate, volume, pitch, mood } = useAudio.getState();
  phrase.voice = voice;
  phrase.lang = voice.lang;
  phrase.rate = rate * (mood === "calm" ? 0.9 : mood === "bright" ? 1.1 : 1);
  phrase.volume = volume;
  phrase.pitch = Math.min(2, pitch * (mood === "emphatic" ? 1.15 : mood === "calm" ? 0.9 : 1));
  return phrase;
}

async function fetchSpeech(text: string): Promise<Blob | SpeechSynthesisUtterance> {
  if (!isDesktop || useAudio.getState().system) return systemPhrase(text);
  const source = useSpeech.getState().voice;
  const cacheable = text.length <= 40 && useSpeech.getState().voice?.kind === "built_in";
  const cached = cacheable && clips.get(text);
  if (cached) return cached;
  const begun = performance.now();
  try {
    const answer = await speakLocal(text);
    const ms = Math.round(performance.now() - begun);
    noteUsage({ kind: "speech", ms });
    synthesisMs.push(ms);
    if (synthesisMs.length > 30) synthesisMs.shift();
    const blob = soundOf(answer);
    if (cacheable && source === useSpeech.getState().voice && blob.size <= 512_000) {
      if (clips.size >= 20) clips.delete(clips.keys().next().value!);
      clips.set(text, blob);
    }
    return blob;
  } catch (error) {
    if (!browserVoice()) throw error;
    return systemPhrase(text);
  }
}

let bus: BroadcastChannel | undefined;
let startedAudio: AudioContext | undefined;
function animate(sound: HTMLAudioElement | undefined, text: string) {
  if (!isDesktop || typeof BroadcastChannel === "undefined") return () => {};
  bus ??= new BroadcastChannel("loki-character-speech");
  let node: AnalyserNode | undefined;
  if (sound && !useAudio.getState().output && typeof AudioContext !== "undefined") {
    try {
      startedAudio ??= new AudioContext();
      if (startedAudio.state === "running") {
        node = startedAudio.createAnalyser();
        node.fftSize = 256;
        startedAudio.createMediaElementSource(sound).connect(node).connect(startedAudio.destination);
      }
    } catch { /* Keep the character's talking animation. */ }
  }
  const samples = new Float32Array(256);
  const { rate: speed, volume: intensity } = useAudio.getState();
  const event: CompanionEvent = { type: "speech.say", text, emotion: expressionOf(text), speed, intensity };
  const update = () => {
    node?.getFloatTimeDomainData(samples);
    const energy = Math.min(1, Math.sqrt(samples.reduce((n, v) => n + v * v, 0) / samples.length) * 5);
    bus?.postMessage({ ...event, energy });
  };
  update();
  const timer = setInterval(update, node ? 85 : 900);
  return () => {
    clearInterval(timer);
    node?.disconnect();
    bus?.postMessage(null);
  };
}

async function play(current: Reading, sound: Blob | SpeechSynthesisUtterance, text: string): Promise<void> {
  if (!(sound instanceof Blob)) {
    const finish = animate(undefined, text);
    try {
      await new Promise<void>((resolve, reject) => {
        current.cancelSystem = () => {
          window.speechSynthesis.cancel();
          resolve();
        };
        sound.onend = () => resolve();
        sound.onerror = () => reject(new Error("無法播放系統語音"));
        window.speechSynthesis.speak(sound);
      });
    } finally {
      finish();
      delete current.cancelSystem;
    }
    return;
  }
  const url = URL.createObjectURL(sound);
  const audio = new Audio(url);
  current.audio = audio;
  let finish: () => void = () => {};
  try {
    await audioOutput(audio);
    if (current.isStopped) return;
    finish = animate(audio, text);
    await new Promise<void>((resolve, reject) => {
      audio.addEventListener("ended", () => resolve(), { once: true });
      audio.onerror = () => reject(new Error("the sound could not be played"));
      audio.play().catch(reject);
    });
  } finally {
    finish();
    URL.revokeObjectURL(url);
  }
}

function say(current: Reading, { caption, speech }: SpeechCue): void {
  const sound = current.fetched.then(() =>
    current.isStopped ? null : fetchSpeech(speech),
  );
  current.fetched = sound;
  // Both chains end in the same failure; it is reported by the playing one.
  sound.catch(() => undefined);
  current.played = current.played.then(async () => {
    const ready = await sound;
    if (ready && !current.isStopped) await play(current, ready, caption);
  });
  current.played.catch(() => {
    if (current.isStopped) return;
    stopReading();
    noteUsage({ kind: "error", code: "speech_failed" });
    notify("無法朗讀，請檢查語音服務");
  });
}

function feed(current: Reading, turn: TurnView, script?: readonly DialogueLine[]): void {
  if (current.isWhole) return;
  const isDone = isFinished(turn.status);
  const { sentences, next } = cutSentences(plainText(turn.reply_text, !isDone), current.next, isDone);
  current.next = next;
  const lines = turn.status === "completed" ? script : undefined;
  for (const cue of speechCues(sentences, lines)) say(current, cue);
  if (!isDone) return;
  current.isWhole = true;
  finishAfter(current);
}

function begin(turnId: string): Reading {
  stopReading();
  const begun: Reading = {
    turnId,
    next: 0,
    fetched: Promise.resolve(),
    played: Promise.resolve(),
    audio: null,
    isStopped: false,
    isWhole: false,
  };
  reading = begun;
  useSpeech.setState({ turnId });
  return begun;
}

export function readTurn(turn: TurnView, script?: readonly DialogueLine[]): void {
  feed(begin(turn.id), turn, script);
}

function finishAfter(current: Reading): void {
  const finish = () => {
    if (reading === current) stopReading();
  };
  current.played.then(finish, () => undefined);
}

/** Something said without being asked never talks over a reply. */
function readRemark(text: string): void {
  if (reading) return;
  const current = begin(REMARK);
  current.isWhole = true;
  const { sentences } = cutSentences(plainText(text), 0, true);
  for (const cue of speechCues(sentences)) say(current, cue);
  finishAfter(current);
}

/** Only an explicit local click can reach here. Check the fixed script
 * again at the speech boundary. No viewer text is accepted for synthesis. */
export function readViewerAnswer(answer: string): void {
  const { canSpeak, voice } = useSpeech.getState();
  if (isViewerScript(answer) && canSpeak && (useAudio.getState().system || voice?.kind === "built_in")) {
    readRemark(answer);
  }
}

/** Only a completed local acknowledgement can start a follow-up recording. */
export async function acknowledgeWake(index: number, tone: () => void): Promise<boolean> {
  const text = wakeReplies[index];
  const { wakeFeedback, system, volume, voice } = useAudio.getState();
  if (!text || reading) return false;
  if (!volume || wakeFeedback === "silent") return true;
  const signal = () => {
    tone();
    return true;
  };
  if (wakeFeedback === "tone") return signal();
  const character = wakeFeedback === "character" && !system && useSpeech.getState().voice?.kind === "built_in";
  let phrase: SpeechSynthesisUtterance | undefined;
  if (!character) {
    const local = deviceVoiceList().filter(v => /^(zh|cmn)(-|_|$)/i.test(v.lang));
    const speaker = local.find(v => v.voiceURI === voice) ?? local.find(v => /^zh-TW/i.test(v.lang)) ?? local[0];
    if (!speaker || typeof SpeechSynthesisUtterance === "undefined") return signal();
    phrase = systemPhrase(text, speaker);
  }
  const current = begin(REMARK);
  current.isWhole = true;
  // A late model load must not play over the recording or open a mic long after a wake.
  let timeout = 0;
  try {
    const playback = (async () => {
      const sound = phrase ?? await fetchSpeech(text);
      if (current.isStopped) return false;
      await play(current, sound, text);
      return !current.isStopped;
    })();
    return await Promise.race([playback, new Promise<false>(resolve => {
      timeout = window.setTimeout(() => resolve(false), character ? 10_000 : 5_000);
    })]);
  } catch {
    return !current.isStopped && signal();
  } finally {
    window.clearTimeout(timeout);
    if (reading === current) stopReading();
  }
}

export async function followRemarks(): Promise<void> {
  if (!isDesktop) {
    const refresh = () => useSpeech.setState({ canSpeak: !!browserVoice() });
    refresh();
    window.speechSynthesis?.addEventListener("voiceschanged", refresh);
    return;
  }
  try {
    localVoiceChanged((await loadSettings()).voice);
  } catch (error) {
    console.warn("Cannot read local speech settings", error);
  }
  await onLooked(({ outcome }) => {
    const canSpeak = useSpeech.getState().canSpeak && useSpeech.getState().automatic;
    if (outcome.kind === "said" && canSpeak) readRemark(outcome.text);
  });
}

export function setAutomatic(automatic: boolean): void {
  localStorage.setItem(READ_ALOUD, automatic ? "yes" : "no");
  useSpeech.setState({ automatic });
  if (!automatic) stopReading();
}

/** The reply that automatic reading has started, whatever became of it. */
let begunId: string | null = null;

/** Reads replies as they are written, to the device that asked. */
useLoki.subscribe((state, before) => {
  if (state.turns === before.turns) return;
  if (reading && reading.turnId !== REMARK) {
    const known = state.turns.find(({ id }) => id === reading?.turnId);
    if (known) feed(reading, known);
    else stopReading();
  }
  const turn = state.turns.at(-1);
  if (!turn || !useSpeech.getState().automatic) return;
  // A new question ends the answer to the last one.
  const isNew = turn.id !== before.turns.at(-1)?.id;
  if (isNew && !isFinished(turn.status) && turn.id !== reading?.turnId) stopReading();
  const isMine = turn.device === state.welcome?.device_name;
  if (!useSpeech.getState().canSpeak || !isMine || turn.status !== "streaming") return;
  // Once per reply: after a failure, or when another one was picked by hand,
  // the next word must not start it again.
  if (turn.id === begunId) return;
  begunId = turn.id;
  if (turn.id !== reading?.turnId) readTurn(turn);
});

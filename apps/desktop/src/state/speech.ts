import { announceCharacter, expressionOf, type CompanionEvent, type Expression } from "../lib/companion";
import { audioOutput, deviceVoiceList, type SpeechLanguage, useAudio } from "./audioOptions";
import { create } from "zustand";
import { usePrivacy } from "./privacy";
import { plainText } from "../genui/parse";
import { isDesktop, loadSettings, onLooked, speakLocal, type VoiceSettings } from "../lib/platform";
import { cutSentences } from "../lib/sentences";
import type { TurnView } from "../protocol/TurnView";
import { isFinished } from "./reduce";
import { japaneseSpeech, notify, useLoki } from "./store";
import { isViewerScript, japaneseViewerAnswer } from "./viewerQuestions";
import { japaneseWakeReplies, wakeReplies } from "../lib/wakeReplies";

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
  language: SpeechLanguage;
  expression?: Expression;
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
function browserVoice(language: SpeechLanguage = useAudio.getState().language): SpeechSynthesisVoice | undefined {
  if (!window.speechSynthesis) return undefined;
  const voices = deviceVoiceList(language);
  const audio = useAudio.getState();
  const preferred = language === "ja" ? audio.japaneseVoice : audio.voice;
  return voices.find(v => v.voiceURI === preferred) ??
    voices.find(v => /^(zh[-_]TW|ja[-_]JP)$/i.test(v.lang)) ?? voices[0];
}

/** To be played from a blob address, the only kind the app's own policy allows. */
export function soundOf({ audio, media_type }: { audio: string; media_type: string }): Blob {
  const bytes = Uint8Array.from(atob(audio), (char) => char.charCodeAt(0));
  return new Blob([bytes], { type: media_type });
}

const clips = new Map<string, Blob>();
export const synthesisMs: number[] = [];
useAudio.subscribe((next, before) => {
  if (next.system === before.system && next.voice === before.voice &&
      next.japaneseVoice === before.japaneseVoice && next.language === before.language) return;
  stopReading();
  const voice = useSpeech.getState().voice;
  useSpeech.setState({ canSpeak: isDesktop ? next.system || (!!voice && voice.kind !== "off") : !!browserVoice() });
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

export function systemSample(language: SpeechLanguage): SpeechSynthesisUtterance {
  const voice = browserVoice(language);
  if (!voice) throw new Error(language === "ja" ? "找不到本機日文語音" : "找不到本機中文語音");
  return systemPhrase(language === "ja" ? "やっほー、ロキだよ。今日は何の話をしようか？" :
    "嗨，我是洛基。今天想跟我聊點什麼呢？", voice);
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

function say(current: Reading, sentence: string, caption = sentence): void {
  current.expression = expressionOf(caption);
  const sound = current.fetched.then(() =>
    current.isStopped ? null : fetchSpeech(sentence),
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
    notify("無法朗讀，請檢查語音服務");
  });
}

/** Wait until the model has finished its normal reply. Batch short phrases
 * so that the same model can translate a joke and its punchline together. */
async function inJapanese(current: Reading, sentences: string[]): Promise<void> {
  try {
    for (let i = 0; i < sentences.length && !current.isStopped;) {
      let caption = sentences[i++]!;
      while (i < sentences.length && caption.length + sentences[i]!.length < 480) {
        caption += " " + sentences[i++]!;
      }
      const translated = /[\p{L}]/u.test(caption) ? await japaneseSpeech(caption) : caption;
      if (current.isStopped) return;
      const parts = cutSentences(plainText(translated), 0, true).sentences;
      if (!parts.length) throw new Error("empty speech");
      for (const part of parts) say(current, part, caption);
      // Synthesis errors are already reported by the playback chain.
      await current.fetched.catch(() => undefined);
    }
    finishAfter(current);
  } catch {
    if (current.isStopped) return;
    stopReading();
    notify("日文朗讀失敗。請確認主機已更新、聊天模型可用，或切回中文。");
  }
}

function feed(current: Reading, turn: TurnView): void {
  if (current.isWhole) return;
  const isDone = isFinished(turn.status);
  if (current.language === "ja") {
    if (!isDone) return;
    if (turn.status !== "completed") return stopReading();
    current.isWhole = true;
    void inJapanese(current, cutSentences(plainText(turn.reply_text), 0, true).sentences);
    return;
  }
  const { sentences, next } = cutSentences(plainText(turn.reply_text, !isDone), current.next, isDone);
  current.next = next;
  for (const sentence of sentences) say(current, sentence);
  if (!isDone) return;
  current.isWhole = true;
  finishAfter(current);
}

function begin(turnId: string): Reading {
  stopReading();
  const begun: Reading = {
    turnId,
    language: useAudio.getState().language,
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

export function readTurn(turn: TurnView): void {
  feed(begin(turn.id), turn);
}

function finishAfter(current: Reading): void {
  const finish = () => {
    if (reading !== current) return;
    stopReading();
    // One gesture after the final phrase, based on the visible words. Do
    // not interrupt lip sync, or carry a cancelled phrase into the next reply.
    const emotion = current.expression;
    if (isDesktop && emotion && emotion !== "neutral" && emotion !== "thinking") {
      announceCharacter({ type: "avatar.expression", emotion });
    }
  };
  current.played.then(finish, () => undefined);
}

/** Something said without being asked never talks over a reply. */
function readRemark(text: string, fixedJapanese?: string): void {
  if (reading || usePrivacy.getState().paused) return;
  const current = begin(REMARK);
  current.isWhole = true;
  const { sentences } = cutSentences(plainText(text), 0, true);
  if (current.language === "ja") {
    if (!fixedJapanese) {
      void inJapanese(current, sentences);
      return;
    }
    say(current, fixedJapanese, text);
  } else {
    for (const sentence of sentences) say(current, sentence);
  }
  finishAfter(current);
}

/** Only an explicit local click can reach here. Check the fixed script
 * again at the speech boundary. No viewer text is accepted for synthesis. */
export function readViewerAnswer(answer: string): void {
  const { canSpeak, voice } = useSpeech.getState();
  const fixed = japaneseViewerAnswer(answer);
  if (fixed && isViewerScript(answer) && canSpeak && (useAudio.getState().system || voice?.kind === "built_in")) {
    readRemark(answer, fixed);
  }
}

/** Only a completed local acknowledgement can start a follow-up recording. */
export async function acknowledgeWake(index: number, tone: () => void): Promise<boolean> {
  if (usePrivacy.getState().paused) return false;
  const { wakeFeedback, system, volume, language } = useAudio.getState();
  const caption = wakeReplies[index];
  const text = language === "ja" ? japaneseWakeReplies[index] : caption;
  if (!caption || !text || reading) return false;
  if (!volume || wakeFeedback === "silent") return true;
  const signal = () => {
    tone();
    return true;
  };
  if (wakeFeedback === "tone") return signal();
  const character = wakeFeedback === "character" && !system && useSpeech.getState().voice?.kind === "built_in";
  let phrase: SpeechSynthesisUtterance | undefined;
  if (!character) {
    const speaker = browserVoice(language);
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
      await play(current, sound, caption);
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

/** Main and Quick share device preferences. Only Main subscribes to remarks. */
export async function refreshSpeaker(): Promise<void> {
  try {
    const voice = (await loadSettings()).voice;
    if (JSON.stringify(voice) !== JSON.stringify(useSpeech.getState().voice)) localVoiceChanged(voice);
  } catch (error) {
    console.warn("Cannot read local speech settings", error);
  }
}

usePrivacy.subscribe(({ paused }) => {
  if (paused && reading?.turnId === REMARK) stopReading();
});

export async function followRemarks(): Promise<void> {
  if (!isDesktop) {
    const refresh = () => useSpeech.setState({ canSpeak: !!browserVoice() });
    refresh();
    window.speechSynthesis?.addEventListener("voiceschanged", refresh);
    return;
  }
  await refreshSpeaker();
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

window.addEventListener("storage", ({ key, newValue }) => {
  if (key !== READ_ALOUD) return;
  useSpeech.setState({ automatic: newValue === "yes" });
  if (newValue !== "yes") stopReading();
});

/** The reply that automatic reading has started, whatever became of it. */
let begunId: string | null = null;

/** Reads replies as they are written, to the device that asked. */
useLoki.subscribe((state, before) => {
  if (state.session !== before.session && reading?.language === "ja") stopReading();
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
  const justCompleted = turn.status === "completed" && !isNew && !isFinished(before.turns.at(-1)!.status);
  if (!useSpeech.getState().canSpeak || !isMine || (turn.status !== "streaming" && !justCompleted)) return;
  // Once per reply: after a failure, or when another one was picked by hand,
  // the next word must not start it again.
  if (turn.id === begunId) return;
  begunId = turn.id;
  // Main and Quick can both have the same conversation open.
  if (isDesktop && state.session) {
    if (localStorage.getItem("loki.last-spoken-turn") === turn.id) return;
    localStorage.setItem("loki.last-spoken-turn", turn.id);
  }
  if (turn.id !== reading?.turnId) readTurn(turn);
});

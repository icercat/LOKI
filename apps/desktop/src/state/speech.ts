import { announceCharacter, expressionOf, type CompanionEvent, type Expression } from "../lib/companion";
import { audioOutput, READ_ALOUD, type SpeechLanguage, useAudio, useSpeech } from "./audioOptions";
export { useSpeech } from "./audioOptions";
import { usePrivacy } from "./privacy";
import { plainText } from "../genui/parse";
import { isDesktop, onLooked, type VoiceSettings } from "../lib/platform";
import { RequestError } from "../lib/socket";
import { cutSentences } from "../lib/sentences";
import type { TurnView } from "../protocol/TurnView";
import { isFinished } from "./reduce";
import { directOmni, japaneseSpeech, notify, omniReply, request, useLoki } from "./store";
import { isViewerScript, japaneseViewerAnswer } from "./viewerQuestions";
import { japaneseWakeReplies, wakeReplies } from "../lib/wakeReplies";

/** In place of a turn, for a remark about the screen. */
const REMARK = "remark";

// Local helper changes cannot override the paired host's capabilities.
export function localVoiceChanged(_voice: VoiceSettings): void {
  refreshSpeaker();
}

interface Reading {
  turnId: string;
  language: SpeechLanguage;
  omni: boolean;
  samePass: boolean;
  expression?: Expression;
  next: number;
  /** Sentences are fetched one at a time, in order, ahead of the playing. */
  fetched: Promise<unknown>;
  played: Promise<void>;
  audio: HTMLAudioElement | null;
  isStopped: boolean;
  isWhole: boolean;
}

let reading: Reading | null = null;

export function stopReading(): void {
  if (!reading) return;
  reading.isStopped = true;
  reading.audio?.pause();
  // An audio element that never ends would keep its promise waiting.
  reading.audio?.dispatchEvent(new Event("ended"));
  reading = null;
  useSpeech.setState({ turnId: null });
}

/** To be played from a blob address, the only kind the app's own policy allows. */
export function soundOf({ audio, media_type }: { audio: string; media_type: string }): Blob {
  const bytes = Uint8Array.from(atob(audio), (char) => char.charCodeAt(0));
  return new Blob([bytes], { type: media_type });
}

export const synthesisMs: number[] = [];
useAudio.subscribe((next, before) => {
  if (next.language !== before.language || next.omniDirect !== before.omniDirect) {
    stopReading();
    refreshSpeaker();
  }
});

export function speechProblem(error: unknown): string {
  if (error instanceof RequestError) {
    if (error.code === "no_voice") return "主機未啟用朗讀，請確認主機的 Qwen TTS 設定。";
    if (error.code === "offline") return "未連線到主機，無法朗讀。";
    if (error.code === "busy") return "主機正在朗讀，請稍後再試。";
    if (error.code === "timeout") return "主機朗讀逾時，請稍後再試。";
  }
  return "無法朗讀，請確認主機的 Qwen TTS 服務正在執行。";
}

export async function fetchSpeech(text: string, japanese = false, turnId?: string): Promise<Blob> {
  const begun = performance.now();
  const answer = await request(turnId
    ? { type: "omni.audio", data: { turn_id: turnId } }
    : { type: japanese ? "omni.japanese" : "speech.get", data: { text } }, 70_000);
  if (answer.type !== "speech" || !answer.data.audio || !answer.data.media_type.startsWith("audio/") ||
      (turnId && answer.data.audio.length > 4 * Math.ceil(2 * 1024 * 1024 / 3))) {
    throw new Error("invalid speech");
  }
  const blob = soundOf(answer.data);
  if (turnId && blob.size > 2 * 1024 * 1024) throw new Error("oversized speech");
  synthesisMs.push(Math.round(performance.now() - begun));
  if (synthesisMs.length > 30) synthesisMs.shift();
  return blob;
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

async function play(current: Reading, sound: Blob, text: string): Promise<void> {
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
  const japanese = current.omni && current.language === "ja";
  const sound = current.fetched.then(() =>
    current.isStopped ? null : fetchSpeech(sentence, japanese, current.samePass ? current.turnId : undefined),
  );
  current.fetched = sound;
  // Both chains end in the same failure; it is reported by the playing one.
  sound.catch(() => undefined);
  current.played = current.played.then(async () => {
    const ready = await sound;
    if (ready && !current.isStopped) await play(current, ready, caption);
  });
  current.played.catch((error) => {
    if (current.isStopped) return;
    stopReading();
    if (current.samePass) {
      notify(error instanceof RequestError && error.code === "omni_audio_missing"
        ? "這次的 Omni 語音已過期或不存在。文字回覆已保留。"
        : "無法取得 Omni 語音，請確認主機服務。文字回覆已保留。");
    } else {
      notify(japanese ? "日文朗讀失敗，請確認主機的 Qwen TTS（18093）正在執行。" : speechProblem(error));
    }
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
  if (current.samePass) {
    if (!isDone) return;
    if (turn.status !== "completed") return stopReading();
    current.isWhole = true;
    say(current, "", plainText(turn.reply_text));
    finishAfter(current);
    return;
  }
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
  const omni = directOmni();
  const { language } = useAudio.getState();
  const begun: Reading = {
    turnId,
    language,
    omni,
    samePass: omni && language === "zh" && omniReply?.id === turnId && omniReply.language === "zh",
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
  const { canSpeak } = useSpeech.getState();
  const fixed = japaneseViewerAnswer(answer);
  if (fixed && isViewerScript(answer) && canSpeak) {
    readRemark(answer, fixed);
  }
}

/** Only a completed acknowledgement can start a follow-up recording. */
export async function acknowledgeWake(index: number, tone: () => void): Promise<boolean> {
  if (usePrivacy.getState().paused) return false;
  const { wakeFeedback, volume, language } = useAudio.getState();
  const caption = wakeReplies[index];
  const text = language === "ja" ? japaneseWakeReplies[index] : caption;
  if (!caption || !text || reading) return false;
  if (!volume || wakeFeedback === "silent") return true;
  const signal = () => {
    tone();
    return true;
  };
  if (wakeFeedback === "tone") return signal();
  // Only this fixed greeting goes to the host, never the wake microphone buffer.
  if (!useSpeech.getState().canSpeak) return signal();
  const current = begin(REMARK);
  current.isWhole = true;
  // A late model load must not play over the recording or open a mic long after a wake.
  let timeout = 0;
  try {
    const playback = (async () => {
      const sound = await fetchSpeech(text, current.omni && language === "ja");
      if (current.isStopped) return false;
      await play(current, sound, caption);
      return !current.isStopped;
    })();
    return await Promise.race([playback, new Promise<false>(resolve => {
      timeout = window.setTimeout(() => resolve(false), 10_000);
    })]);
  } catch {
    return !current.isStopped && signal();
  } finally {
    window.clearTimeout(timeout);
    if (reading === current) stopReading();
  }
}

/** Main and Quick each follow their own authenticated connection. */
export function refreshSpeaker(): void {
  const { link, status } = useLoki.getState();
  const canSpeak = link === "online" && (directOmni() || status?.can_speak === true);
  if (!canSpeak || (reading && reading.omni !== directOmni())) stopReading();
  // A fresh Omni installation should demonstrate a spoken answer immediately.
  // An explicit choice (including turning it off) always takes precedence.
  const firstUse = localStorage.getItem(READ_ALOUD) === null && status != null;
  useSpeech.setState({ canSpeak, ...(firstUse ? { automatic: directOmni() } : {}) });
}

usePrivacy.subscribe(({ paused }) => {
  if (paused && (reading?.turnId === REMARK || reading?.omni)) stopReading();
});

export async function followRemarks(): Promise<void> {
  refreshSpeaker();
  if (!isDesktop) return;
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
  if (state.session !== before.session) stopReading();
  if (state.status !== before.status || state.link !== before.link) refreshSpeaker();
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
  // Neither snapshots from the other window nor viewer events authorize speech.
  if (directOmni() || omniReply?.id === turn.id) {
    if (!directOmni() || usePrivacy.getState().paused || omniReply?.id !== turn.id ||
        omniReply.language !== useAudio.getState().language) return;
  }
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

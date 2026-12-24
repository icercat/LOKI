import { create } from "zustand";
import { plainText } from "../genui/parse";
import { isDesktop, noteUsage, onLooked } from "../lib/platform";
import { cutSentences } from "../lib/sentences";
import type { TurnView } from "../protocol/TurnView";
import { isFinished } from "./reduce";
import { notify, request, useLoki } from "./store";

/** In place of a turn, for a remark about the screen. */
const REMARK = "remark";
const READ_ALOUD = "loki.read-aloud";
/** A sentence of speech, and before the first one possibly making the voice. */
const SPEECH_TIMEOUT_MS = 125_000;

interface SpeechState {
  /** Read every new reply without being asked. */
  automatic: boolean;
  /** The turn being read. */
  turnId: string | null;
}

export const useSpeech = create<SpeechState>(() => ({
  automatic: localStorage.getItem(READ_ALOUD) === "yes",
  turnId: null,
}));

interface Reading {
  turnId: string;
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

async function fetchSpeech(text: string): Promise<Blob> {
  const begun = performance.now();
  const answer = await request({ type: "speech.get", data: { text } }, SPEECH_TIMEOUT_MS);
  if (answer.type !== "speech") throw new Error("not speech");
  noteUsage({ kind: "speech", ms: Math.round(performance.now() - begun) });
  const bytes = Uint8Array.from(atob(answer.data.audio), (char) => char.charCodeAt(0));
  return new Blob([bytes], { type: answer.data.media_type });
}

async function play(current: Reading, sound: Blob): Promise<void> {
  const url = URL.createObjectURL(sound);
  const audio = new Audio(url);
  current.audio = audio;
  try {
    await new Promise<void>((resolve, reject) => {
      audio.onended = () => resolve();
      audio.onerror = () => reject(new Error("the sound could not be played"));
      audio.play().catch(reject);
    });
  } finally {
    URL.revokeObjectURL(url);
  }
}

function say(current: Reading, sentence: string): void {
  const sound = current.fetched.then(() =>
    current.isStopped ? null : fetchSpeech(sentence),
  );
  current.fetched = sound;
  // Both chains end in the same failure; it is reported by the playing one.
  sound.catch(() => undefined);
  current.played = current.played.then(async () => {
    const ready = await sound;
    if (ready && !current.isStopped) await play(current, ready);
  });
  current.played.catch(() => {
    if (current.isStopped) return;
    stopReading();
    noteUsage({ kind: "error", code: "speech_failed" });
    notify("無法朗讀，請檢查語音服務");
  });
}

function feed(current: Reading, turn: TurnView): void {
  if (current.isWhole) return;
  const isDone = isFinished(turn.status);
  const { sentences, next } = cutSentences(plainText(turn.reply_text), current.next, isDone);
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
    if (reading === current) stopReading();
  };
  current.played.then(finish, () => undefined);
}

/** Something said without being asked never talks over a reply. */
function readRemark(text: string): void {
  if (reading) return;
  const current = begin(REMARK);
  current.isWhole = true;
  for (const sentence of cutSentences(text, 0, true).sentences) say(current, sentence);
  finishAfter(current);
}

export async function followRemarks(): Promise<void> {
  if (!isDesktop) return;
  await onLooked(({ outcome }) => {
    const canSpeak = useLoki.getState().status?.can_speak && useSpeech.getState().automatic;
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
  if (!state.status?.can_speak || !isMine || turn.status !== "streaming") return;
  // Once per reply: after a failure, or when another one was picked by hand,
  // the next word must not start it again.
  if (turn.id === begunId) return;
  begunId = turn.id;
  if (turn.id !== reading?.turnId) readTurn(turn);
});

import { create } from "zustand";
import { cutSentences } from "../lib/sentences";
import type { TurnView } from "../protocol/TurnView";
import { isFinished } from "./reduce";
import { notify, request, useLoki } from "./store";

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
  const answer = await request({ type: "speech.get", data: { text } }, SPEECH_TIMEOUT_MS);
  if (answer.type !== "speech") throw new Error("not speech");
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
    notify("無法朗讀，請檢查語音服務");
  });
}

function feed(current: Reading, turn: TurnView): void {
  if (current.isWhole) return;
  const isDone = isFinished(turn.status);
  const { sentences, next } = cutSentences(turn.reply_text, current.next, isDone);
  current.next = next;
  for (const sentence of sentences) say(current, sentence);
  if (!isDone) return;
  current.isWhole = true;
  const finish = () => {
    if (reading === current) stopReading();
  };
  current.played.then(finish, () => undefined);
}

export function readTurn(turn: TurnView): void {
  stopReading();
  reading = {
    turnId: turn.id,
    next: 0,
    fetched: Promise.resolve(),
    played: Promise.resolve(),
    audio: null,
    isStopped: false,
    isWhole: false,
  };
  useSpeech.setState({ turnId: turn.id });
  feed(reading, turn);
}

export function setAutomatic(automatic: boolean): void {
  localStorage.setItem(READ_ALOUD, automatic ? "yes" : "no");
  useSpeech.setState({ automatic });
  if (!automatic) stopReading();
}

/** Reads replies as they are written, to the device that asked. */
useLoki.subscribe((state, before) => {
  if (state.turns === before.turns) return;
  const turn = state.turns.at(-1);
  if (reading) {
    const known = state.turns.find(({ id }) => id === reading?.turnId);
    if (!known) stopReading();
    else feed(reading, known);
  }
  if (!turn || turn.id === reading?.turnId || !useSpeech.getState().automatic) return;
  const isMine = turn.device === state.welcome?.device_name;
  if (state.status?.can_speak && isMine && turn.status === "streaming") readTurn(turn);
  // A new question ends the answer to the last one.
  else if (reading && !isFinished(turn.status)) stopReading();
});

import { useEffect } from "react";
import { create } from "zustand";
import { isDesktop, loadSettings, type Session } from "../lib/platform";
import { newConversation, openSettings, useLoki } from "./store";

const DONE = "loki.welcomed";

export type Step = "meet" | "brain" | "memory" | "voice" | "character" | "ready";

const STEPS: readonly Step[] = ["meet", "brain", "memory", "voice", "character", "ready"];
/** Another host has its own model, memory and voice. */
const STEPS_ELSEWHERE: readonly Step[] = ["meet", "character", "ready"];

export const stepsFor = (mode: Session["mode"]): readonly Step[] =>
  mode === "remote" ? STEPS_ELSEWHERE : STEPS;

interface Welcome {
  isOpen: boolean;
  step: Step;
  /** The conversation the welcome led to: it suggests what to ask. */
  startedIn: string | null;
}

export const useWelcome = create<Welcome>(() => ({ isOpen: false, step: "meet", startedIn: null }));

export function openWelcome(): void {
  openSettings(false);
  useWelcome.setState({ isOpen: true, step: "meet" });
}

/** Goes one step on or back; `false` when there is none. */
export function moveWelcome(by: 1 | -1): boolean {
  const steps = stepsFor(useLoki.getState().session?.mode ?? "embedded");
  const next = steps[steps.indexOf(useWelcome.getState().step) + by];
  if (next) useWelcome.setState({ step: next });
  return next !== undefined;
}

const remember = () => localStorage.setItem(DONE, "1");

/** Ends in an empty conversation, the open one if nothing was said in it. */
export async function finishWelcome(): Promise<void> {
  remember();
  const { openId, loaded, turns } = useLoki.getState();
  const isEmpty = openId !== null && loaded && turns.length === 0;
  if (!isEmpty) await newConversation();
  useWelcome.setState({ isOpen: false, startedIn: useLoki.getState().openId });
}

/** Whether nobody has used this app yet: nothing said and no model chosen. */
async function isFirstRun(): Promise<boolean> {
  const { session, conversations, turns } = useLoki.getState();
  if (!isDesktop || session?.mode !== "embedded" || localStorage.getItem(DONE)) return false;
  const isUsed =
    turns.length > 0 ||
    conversations.some(({ title }) => title !== "") ||
    (await loadSettings()).model.kind !== "scripted";
  // Deleting every conversation later does not make it a first run again.
  if (isUsed) remember();
  return !isUsed;
}

/** Whether the welcome is shown; it opens by itself on a first run. */
export function useWelcoming(): boolean {
  const isOpen = useWelcome((state) => state.isOpen);
  const isSettled = useLoki((state) => state.link === "online" && state.loaded);
  useEffect(() => {
    if (!isSettled || useWelcome.getState().isOpen) return;
    isFirstRun().then(
      (isFirst) => isFirst && openWelcome(),
      () => undefined,
    );
  }, [isSettled]);
  return isOpen;
}

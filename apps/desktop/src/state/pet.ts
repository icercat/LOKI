import { invoke } from "@tauri-apps/api/core";
import { create } from "zustand";
import template from "../../src-tauri/themes/avatar-prompt.md?raw";
import type { Session } from "../lib/platform";
import type { Character } from "../lib/theme";
import { connect, notify } from "./store";

const LOOK_EVERY_MS = 1_000;

export interface PetView {
  state: "idle" | "drawing" | "done" | "failed";
  problem: string | null;
  /** How long it has been drawing, or took. */
  seconds: number;
}

interface Pet {
  view: PetView | null;
  /** What the user is writing. */
  appearance: string;
  /** The description that belongs to the picture. */
  drawn: string;
  /** The finished one, not in use yet. */
  character: Character | null;
}

/** A character in the making. Lives on while the settings are closed. */
export const usePet = create<Pet>(() => ({ view: null, appearance: "", drawn: "", character: null }));

/** The text for another image tool. */
export const petPrompt = (appearance: string) =>
  template.replace("{appearance}", () => appearance.trim());

export const describePet = (appearance: string) => usePet.setState({ appearance });

async function keep(view: PetView): Promise<PetView> {
  const character = view.state === "done" ? await invoke<Character>("pet_character") : null;
  usePet.setState({ view, character });
  return view;
}

let isFollowing = false;

async function follow(): Promise<void> {
  if (isFollowing) return;
  isFollowing = true;
  try {
    while (usePet.getState().view?.state === "drawing") {
      await new Promise((resolve) => setTimeout(resolve, LOOK_EVERY_MS));
      // Cancelled in the meantime.
      if (usePet.getState().view?.state !== "drawing") return;
      const view = await invoke<PetView>("pet_status");
      if (usePet.getState().view?.state !== "drawing") return;
      const { state } = await keep(view);
      if (state === "done") notify("角色畫好了");
    }
  } catch (error) {
    usePet.setState({ view: { state: "failed", problem: String(error), seconds: 0 } });
  } finally {
    isFollowing = false;
  }
}

/** Finds out what is there, for a page that has just opened. */
export async function lookAtPet(): Promise<void> {
  if (isFollowing) return;
  await keep(await invoke<PetView>("pet_status"));
  void follow();
}

export async function drawPet(): Promise<void> {
  const drawn = usePet.getState().appearance.trim();
  await keep(await invoke<PetView>("pet_draw", { appearance: drawn }));
  usePet.setState({ drawn });
  void follow();
}

export async function dropPet(): Promise<void> {
  await keep(await invoke<PetView>("pet_cancel"));
}

export async function importPet(picture: ArrayBuffer): Promise<void> {
  const drawn = usePet.getState().appearance.trim();
  await keep(await invoke<PetView>("pet_import", picture));
  usePet.setState({ drawn });
}

/** Makes a theme of its own out of it, and uses that. */
export async function adoptPet(name: string): Promise<void> {
  const { drawn } = usePet.getState();
  connect(await invoke<Session>("pet_use", { name, appearance: drawn }));
  usePet.setState({ view: null, appearance: "", drawn: "", character: null });
}

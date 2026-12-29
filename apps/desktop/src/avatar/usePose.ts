import { useState, useEffect } from "react";
import { poseFor, type Expression, type CompanionEvent } from "../lib/companion";
import { useTheme } from "../lib/theme";
import { type Activity, mood } from "./activity";

/** Desktop and OBS use the same pose selection. Only the desktop draws words. */
export function usePose(activity: Activity) {
  const character = useTheme((state) => state.character);
  const { turn, gesture } = activity;
  const [played, setPlayed] = useState<Activity["gesture"]>(null);
  const isGesturing =
    gesture !== null && gesture !== played && character.actions[gesture.action]?.loop === false;

  const [mourned, setMourned] = useState<string | null>(null);
  const current = mood(activity);
  const resting = current === "sad" && mourned === turn?.id ? "idle" : current;
  const [listening, setListening] = useState(false);
  const [expression, setExpression] = useState<Expression>("neutral");
  const [requested, setRequested] = useState<string | null>(null);
  useEffect(() => {
    if (typeof BroadcastChannel === "undefined") return;
    const link = new BroadcastChannel("loki-character-events");
    let expiry: number | undefined;
    let resetMood: number | undefined;
    link.onmessage = ({ data }: MessageEvent<CompanionEvent>) => {
      if (data.type === "agent.state") {
        setListening(data.state === "listening");
        window.clearTimeout(expiry);
        if (data.state === "listening") expiry = window.setTimeout(() => setListening(false), 61000);
      }
      if (data.type === "avatar.expression") {
        setExpression(data.emotion);
        window.clearTimeout(resetMood);
        resetMood = window.setTimeout(() => setExpression("neutral"), 4500);
      }
      if (data.type === "avatar.action" && data.action !== "tool") setRequested(data.action);
    };
    return () => {
      window.clearTimeout(expiry);
      window.clearTimeout(resetMood);
      link.close();
    };
  }, []);
  const [speech, setSpeech] = useState<{ text: string; energy: number; emotion?: Expression } | null>(null);
  useEffect(() => {
    if (typeof BroadcastChannel === "undefined") return;
    const bus = new BroadcastChannel("loki-character-speech");
    let expiry: number | undefined;
    bus.onmessage = ({ data }) => {
      if (data && typeof data.text !== "string") return;
      window.clearTimeout(expiry);
      setSpeech(data);
      if (data) expiry = window.setTimeout(() => setSpeech(null), 1800);
    };
    return () => {
      window.clearTimeout(expiry);
      bus.close();
    };
  }, []);
  // A sentence from before the tool call may still be playing.
  const busy = resting === "tool" || resting === "asking";
  const talking = speech !== null && !busy;
  const feeling = speech?.emotion ?? expression;
  const intent = busy ? resting : listening ? "listening" : talking ? "talking" :
    isGesturing ? gesture.action : requested ?? (resting === "idle" ? feeling : resting);
  const action = poseFor(character.actions, intent === "listening" && !character.actions.listening ? "thinking" : intent);
  useEffect(() => {
    if (!requested) return;
    const expiry = setTimeout(() => setRequested(null), 3000);
    return () => clearTimeout(expiry);
  }, [requested]);

  const onEnd = () => {
    if (busy) return;
    if (requested) setRequested(null);
    if (isGesturing) setPlayed(gesture);
    else if (expression !== "neutral" && intent === expression) setExpression("neutral");
    else if (turn) setMourned(turn.id);
  };
  const key = !busy && isGesturing ? `gesture-${gesture.count}` : resting;
  return { action, intent, feeling, speech, talking, onEnd, key };
}

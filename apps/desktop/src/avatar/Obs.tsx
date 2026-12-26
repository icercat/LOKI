import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isDesktop } from "../lib/platform";
import { useTheme } from "../lib/theme";
import { useActivity, useAvatar } from "./useActivity";
import { usePose } from "./usePose";

/** Re-publish on theme changes even when the script path stays the same. */
export function useObsSource(enabled = true) {
  const [source, setSource] = useState<{ path: string | null }>();
  useEffect(() => {
    if (!enabled || !isDesktop) return;
    let active = true;
    let changed = false;
    const following = listen<string | null>("obs-changed", ({ payload }) => {
      changed = true;
      if (active) setSource({ path: payload });
    });
    void following.then(() => invoke<string | null>("obs_status")).then((path) => {
      if (active && !changed) setSource({ path });
    }).catch(console.error);
    return () => {
      active = false;
      void following.then((stop) => stop()).catch(console.error);
    };
  }, [enabled]);
  return source;
}

/** The bridge receives a pose name, never the utterance that triggered it.
 *  Only active poses need a lease. Idle and walking require no writes. */
export function useObsPose(pose: string, source: ReturnType<typeof useObsSource>) {
  useEffect(() => {
    if (!source?.path) return;
    const send = () => void invoke("obs_pose", { pose }).catch(console.error);
    send();
    if (pose === "idle") return;
    const timer = setInterval(send, 2500);
    return () => clearInterval(timer);
  }, [pose, source]);
}

/** If the desktop character is hidden (e.g. display capture), the main
 *  window takes over the activity subscription without creating a window. */
export function ObsFallback() {
  const source = useObsSource();
  return source?.path ? <FollowVisibility source={source} /> : null;
}

type Props = { source: NonNullable<ReturnType<typeof useObsSource>> };

function FollowVisibility({ source }: Props) {
  const { shown } = useAvatar();
  return shown ? null : <FollowPose source={source} />;
}

function FollowPose({ source }: Props) {
  const { activity } = useActivity();
  const { action, onEnd, key } = usePose(activity);
  const move = useTheme((state) => state.character.actions[action]);
  useObsPose(action, source);
  const finish = useRef(onEnd);
  finish.current = onEnd;
  useEffect(() => {
    if (!move || move.loop) return;
    const timer = setTimeout(() => finish.current(), 1000 * move.frames / move.fps);
    return () => clearTimeout(timer);
  }, [key, move]);
  return null;
}

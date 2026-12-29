import { useEffect, useRef, useState } from "react";
import {
  type AvatarSettings, type Look, loadSession, loadSettings, onAvatarChanged, onLooked, onWatchChanged,
} from "../lib/platform";
import { HostLink } from "../lib/socket";
import { usePrivacy } from "../state/privacy";
import { type Character, useTheme } from "../lib/theme";
import { follow, QUIET } from "./activity";

const LOOK_AGAIN_MS = 2_000;

/** What the model may ask for: moves that end by themselves. */
const gestures = (actions: Character["actions"]) =>
  Object.keys(actions).filter((name) => name !== "tool" && actions[name]?.loop === false);

/** Follows the host. A changed setting starts it anew at another address, so
 *  every reconnection asks the shell where it is now. */
export function useActivity() {
  const [activity, setActivity] = useState(QUIET);
  const link = useRef<HostLink | null>(null);
  const actions = useTheme((state) => state.character.actions);
  const offered = useRef(actions);
  offered.current = actions;

  const watch = () =>
    void link.current
      ?.request({ type: "activity.watch", data: { actions: gestures(offered.current) } })
      .catch(() => undefined);
  useEffect(watch, [actions]);

  useEffect(() => {
    let isOver = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const lookAgain = () => {
      link.current?.close();
      link.current = null;
      setActivity(QUIET);
      clearTimeout(timer);
      if (!isOver) timer = setTimeout(() => void connect(), LOOK_AGAIN_MS);
    };
    const connect = async () => {
      const session = await loadSession().catch(() => null);
      if (isOver) return;
      if (!session || session.error) return lookAgain();
      link.current = new HostLink(session, session.device_name, {
        onState: (state) => {
          if (state === "offline" || state === "refused") lookAgain();
        },
        onWelcome: watch,
        onMessage: (message) => setActivity((known) => follow(known, message)),
      });
    };
    void connect();
    return () => {
      isOver = true;
      lookAgain();
    };
  }, []);

  const answer = async (allow: boolean) => {
    const { turn } = activity;
    if (!turn?.pending) return;
    const data = { turn_id: turn.id, call_id: turn.pending.call_id, allow, lasting: false };
    await link.current?.request({ type: "turn.approve", data });
  };
  return { activity, answer };
}

/** The window cannot be measured for its size: it also grows for the bubble. */
export function useAvatar(): AvatarSettings {
  const [avatar, setAvatar] = useState<AvatarSettings>({ shown: true, size: 0, roams: false });
  useEffect(() => {
    void loadSettings().then(({ avatar }) => setAvatar(avatar));
    const following = onAvatarChanged(setAvatar);
    return () => void following.then((stop) => stop());
  }, []);
  return avatar;
}

/** The eye shows for as long as the character may look at the screen. */
export function useWatch(): { isWatching: boolean; look: Look | null } {
  const paused = usePrivacy(state => state.paused);
  const [isWatching, setWatching] = useState(false);
  const [look, setLook] = useState<Look | null>(null);
  useEffect(() => { if (paused) setLook(null); }, [paused]);
  useEffect(() => {
    void loadSettings().then(({ watch }) => setWatching(watch.enabled));
    const following = [
      onWatchChanged(({ enabled }) => {
        setWatching(enabled);
        if (!enabled) setLook(null);
      }),
      onLooked((next) => {
        // A quiet follow-up check must not cut short a visible remark.
        if (next.outcome.kind === "said") setLook({ ...next, picture: null });
      }),
    ];
    return () => {
      for (const each of following) void each.then((stop) => stop());
    };
  }, []);
  return { isWatching: isWatching && !paused, look: paused ? null : look };
}

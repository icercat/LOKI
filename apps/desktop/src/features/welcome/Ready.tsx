import { useState } from "react";
import { type AvatarSettings, setAvatar, type Settings } from "../../lib/platform";
import { finishWelcome } from "../../state/welcome";
import { Keys } from "../../ui/Keys";
import { UsageChoice } from "../settings/UsageChoice";
import { useAct } from "./acting";
import { Sheet } from "./Sheet";

export function Ready({ values }: { values: Settings }) {
  const [avatar, setShown] = useState(values.avatar);
  const [problem, setProblem] = useState<string | null>(null);
  const [isLeaving, setLeaving] = useState(false);
  const change = async (next: AvatarSettings) => {
    setProblem(null);
    try {
      setShown(await setAvatar(next));
    } catch (error) {
      setProblem(String(error));
    }
  };
  const leave = () => {
    setLeaving(true);
    void finishWelcome();
  };
  useAct("happy", avatar.shown ? "我會在桌面上陪你" : "隨時叫我");

  return (
    <Sheet title="隨時都能找到我" next={{ label: "開始聊天", run: leave, isDisabled: isLeaving }}>
      <div className="setting-row">
        <div>
          <p className="setting-name" id="welcome-avatar">
            住在桌面上
          </p>
          <p className="setting-note">有事會冒出來說一聲，點一下就能聊</p>
        </div>
        <button
          type="button"
          className="switch"
          role="switch"
          aria-checked={avatar.shown}
          aria-labelledby="welcome-avatar"
          onClick={() => void change({ ...avatar, shown: !avatar.shown })}
        />
      </div>
      {values.shortcut && (
        <div className="setting-row">
          <div>
            <p className="setting-name">在任何程式裡叫我</p>
            <p className="setting-note">{values.shortcut_problem ?? "按一下打字，按住說話"}</p>
          </div>
          <Keys shortcut={values.shortcut} />
        </div>
      )}
      {problem && (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      )}
      <UsageChoice />
    </Sheet>
  );
}

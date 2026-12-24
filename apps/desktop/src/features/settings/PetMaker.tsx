import { useEffect, useState } from "react";
import { type Character, useTheme } from "../../lib/theme";
import {
  adoptPet,
  describePet,
  drawPet,
  dropPet,
  importPet,
  lookAtPet,
  petPrompt,
  usePet,
} from "../../state/pet";
import { Sprite } from "../../ui/Sprite";
import { CodexLogin } from "./CodexLogin";
import { DrawElsewhere } from "./DrawElsewhere";
import { useCodex } from "./useCodex";

const EXAMPLE = "一隻圓滾滾的小松鼠，尾巴很大、有條紋，圍著綠色圍巾";
const MAX_APPEARANCE = 2_000;

const clock = (seconds: number) =>
  `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;

/** From a description to a character on the desktop. */
export function PetMaker({ onUsed }: { onUsed?(): void }) {
  const { view, appearance, character } = usePet();
  const link = useCodex(true);
  const [isBusy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const isDrawing = view?.state === "drawing";
  const isDescribed = appearance.trim() !== "";
  const trouble = problem ?? view?.problem;

  useEffect(() => {
    lookAtPet().catch((error) => setProblem(String(error)));
  }, []);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setProblem(null);
    try {
      await action();
    } catch (error) {
      setProblem(String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="pet-maker">
      <label className="field">
        <span className="field-label">角色的樣子</span>
        <textarea
          className="input area"
          rows={3}
          maxLength={MAX_APPEARANCE}
          value={appearance}
          placeholder={EXAMPLE}
          disabled={isDrawing}
          onChange={(event) => describePet(event.target.value)}
        />
      </label>
      {isDrawing && (
        <Waiting seconds={view.seconds} isBusy={isBusy} onCancel={() => void run(dropPet)} />
      )}
      {character && !isDrawing && (
        <Result
          character={character}
          isBusy={isBusy}
          onUse={(name) =>
            void run(async () => {
              await adoptPet(name);
              onUsed?.();
            })
          }
        />
      )}
      {trouble && (
        <p className="settings-error" role="alert">
          {trouble}
        </p>
      )}
      {!isDrawing &&
        (link.status?.state === "ready" ? (
          <div className="settings-actions">
            <button
              type="button"
              className={`button ${character ? "" : "button-key"}`}
              disabled={isBusy || !isDescribed}
              onClick={() => void run(drawPet)}
            >
              {character ? "重畫" : "讓 Codex 畫"}
            </button>
            <p className="setting-note">需要幾分鐘，會用到 ChatGPT 帳號的額度</p>
          </div>
        ) : (
          <>
            <p className="setting-note">
              登入後，Codex 會照你的描述畫出角色。也可以寫好描述，改用其他工具畫
            </p>
            <CodexLogin link={link} />
          </>
        ))}
      {!isDrawing && isDescribed && (
        <DrawElsewhere
          title="用其他工具畫"
          prompt={petPrompt(appearance)}
          isBusy={isBusy}
          onPick={(file) => void run(async () => importPet(await file.arrayBuffer()))}
        />
      )}
    </div>
  );
}

function Waiting({
  seconds,
  isBusy,
  onCancel,
}: {
  seconds: number;
  isBusy: boolean;
  onCancel(): void;
}) {
  return (
    <div className="token">
      <div className="pet-wait">
        <p className="setting-name shimmer" role="status">
          Codex 正在畫
        </p>
        <span className="setting-note data">{clock(seconds)}</span>
      </div>
      <p className="setting-note">通常需要幾分鐘，可以先離開這一頁</p>
      <div className="settings-actions">
        <button type="button" className="button" disabled={isBusy} onClick={onCancel}>
          取消
        </button>
      </div>
    </div>
  );
}

function Result({
  character,
  isBusy,
  onUse,
}: {
  character: Character;
  isBusy: boolean;
  onUse(name: string): void;
}) {
  const [name, setName] = useState(useTheme.getState().theme.name);
  return (
    <div className="token pet-result">
      <div className="pet-poses">
        {["idle", "talking", "happy"].map((action) => (
          <Sprite key={action} character={character} action={action} height={112} />
        ))}
      </div>
      <label className="field">
        <span className="field-label">名稱</span>
        <input
          className="input"
          value={name}
          maxLength={24}
          onChange={(event) => setName(event.target.value)}
        />
      </label>
      <div className="settings-actions">
        <button
          type="button"
          className="button button-key"
          disabled={isBusy || !name.trim()}
          onClick={() => onUse(name.trim())}
        >
          用這個角色
        </button>
      </div>
    </div>
  );
}

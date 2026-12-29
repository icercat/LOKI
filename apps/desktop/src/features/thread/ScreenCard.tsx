import { useCallback, useEffect, useState } from "react";
import { explainTool } from "../../lib/explain";
import { captureScreens, isDesktop } from "../../lib/platform";
import { useTheme } from "../../lib/theme";
import type { Question } from "../../protocol/Question";
import type { TurnView } from "../../protocol/TurnView";
import { useLoki } from "../../state/store";
import { usePrivacy } from "../../state/privacy";
import { Dialog } from "../../ui/Dialog";
import { Icon } from "../../ui/Icon";
import { AskActions } from "./AskActions";
import { useAnswer } from "./useAnswer";

const ELSEWHERE = "請在要看的那台電腦上，用 Loki 的 App 回答";

const source = (picture: string) => `data:image/jpeg;base64,${picture}`;

type Shots =
  | { state: "taking" }
  | { state: "taken"; pictures: string[] }
  | { state: "failed"; problem: string };

/** Pictures of the screens, taken when the question comes up and again on request. */
function useShots(): Shots & { retake(): void } {
  const { paused, epoch } = usePrivacy();
  const [shots, setShots] = useState<Shots>(
    isDesktop ? { state: "taking" } : { state: "failed", problem: ELSEWHERE },
  );
  const [round, setRound] = useState(0);
  useEffect(() => {
    if (!isDesktop) return;
    setShots({ state: "taking" });
    if (paused) return;
    let isOver = false;
    const show = (next: Shots) => !isOver && epoch === usePrivacy.getState().epoch && setShots(next);
    captureScreens().then(
      (pictures) => show({ state: "taken", pictures }),
      (problem) => show({ state: "failed", problem: String(problem) }),
    );
    return () => {
      isOver = true;
    };
  }, [round, paused, epoch]);
  const retake = useCallback(() => {
    setShots({ state: "taking" });
    setRound((count) => count + 1);
  }, []);
  if (paused) return { state: "failed", problem: "隱私暫停中，無法擷取或分享螢幕。", retake };
  return { ...shots, retake };
}

/** Shows the user what Loki would see. Only a yes sends it, and only this one. */
export function ScreenCard({ turn, question }: { turn: TurnView; question: Question }) {
  const asked = useAnswer(turn);
  const name = useTheme((state) => state.theme.name);
  const model = useLoki((state) => state.status?.model);
  const { ask, detail } = explainTool(question);
  const shots = useShots();
  const paused = usePrivacy(state => state.paused);
  const [place, setPlace] = useState(0);
  const pictures = shots.state === "taken" ? shots.pictures : [];
  // One screen fewer than before, when one was unplugged.
  const picked = place < pictures.length ? place : 0;
  const picture = pictures[picked];
  const [isLarge, setLarge] = useState(false);

  return (
    <div className="ask" role="group" aria-label={ask}>
      <div className="ask-main">
        <span className="ask-mark">
          <Icon name="eye" />
        </span>
        <div>
          <p className="ask-title">{ask}</p>
          {detail && (
            <p className="ask-who">
              {name} 想知道：{detail}
            </p>
          )}
        </div>
        {shots.state === "failed" ? (
          <p className="ask-note" role="alert">
            <Icon name="alert" size={14} />
            {shots.problem}
          </p>
        ) : (
          <div className="shot">
            {picture ? (
              <button type="button" aria-label="放大截圖" onClick={() => setLarge(true)}>
                <img src={source(picture)} alt="會傳出去的截圖" />
              </button>
            ) : (
              <span className="shimmer" role="status">
                正在截圖
              </span>
            )}
          </div>
        )}
        {pictures.length > 1 && (
          <div className="shot-row" role="radiogroup" aria-label="要看哪個螢幕">
            {pictures.map((each, index) => (
              // The screens stay in order.
              <label key={index} className="shot-pick">
                <input
                  type="radio"
                  name={question.call_id}
                  aria-label={`螢幕 ${index + 1}`}
                  checked={index === picked}
                  disabled={asked.isAnswered}
                  onChange={() => setPlace(index)}
                />
                <img src={source(each)} alt="" />
              </label>
            ))}
          </div>
        )}
        {picture && (
          <p className="ask-note">允許後，這張截圖會傳給 {model || "目前的模型"}，Loki 不會留存</p>
        )}
      </div>
      <AskActions {...asked} once="允許" picture={picture} canAllow={picture !== undefined}>
        {isDesktop && (
          <button
            type="button"
            className="button"
            disabled={paused || asked.isAnswered || shots.state === "taking"}
            onClick={shots.retake}
          >
            重新截圖
          </button>
        )}
      </AskActions>
      {isLarge && picture && (
        <Dialog className="shot-large" label="會傳出去的截圖" onClose={() => setLarge(false)}>
          <button type="button" aria-label="關閉" onClick={() => setLarge(false)}>
            <img src={source(picture)} alt="" />
          </button>
        </Dialog>
      )}
    </div>
  );
}

import { useEffect, useState } from "react";
import { loadSettings, type Settings } from "../../lib/platform";
import { useLoki } from "../../state/store";
import { finishWelcome, type Step, useWelcome } from "../../state/welcome";
import { type Act, ActContext } from "./acting";
import { Brain } from "./Brain";
import { Looks } from "./Looks";
import { Meet } from "./Meet";
import { Ready } from "./Ready";
import { Recall } from "./Recall";
import { Stage } from "./Stage";
import { Voice } from "./Voice";

/** Shows somebody new around: who this is, what it needs and where to find it. */
export function Welcome() {
  const step = useWelcome((state) => state.step);
  const session = useLoki((state) => state.session);
  const [act, setAct] = useState<Act>({ action: "idle", says: "" });
  const [values, setValues] = useState<Settings | null>(null);
  // Every change of the host comes with a new session.
  useEffect(() => {
    loadSettings().then(setValues, () => undefined);
  }, [session]);

  return (
    <ActContext value={setAct}>
      <div className="welcome" data-step={step}>
        <div className="welcome-bar" data-tauri-drag-region />
        <Stage act={act} />
        {values && <StepSheet key={step} step={step} values={values} />}
        <button type="button" className="button button-small welcome-skip" onClick={() => void finishWelcome()}>
          略過引導
        </button>
      </div>
    </ActContext>
  );
}

function StepSheet({ step, values }: { step: Step; values: Settings }) {
  if (step === "meet") return <Meet />;
  if (step === "brain") return <Brain saved={values.model} />;
  if (step === "memory") return <Recall saved={values.memory} />;
  if (step === "voice") return <Voice values={values} />;
  if (step === "character") return <Looks />;
  return <Ready values={values} />;
}

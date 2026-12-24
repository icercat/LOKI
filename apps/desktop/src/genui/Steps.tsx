import { Icon } from "../ui/Icon";
import { useKept } from "./kept";
import { Panel } from "./Panel";
import { useTimer } from "./Timer";
import type { ComponentOf } from "./types";

/** Instructions to follow along: the step at hand is open, the others wait. */
export function Steps({ id, title, items }: ComponentOf<"steps"> & { id: string }) {
  const [at, setAt] = useKept(`${id}/step`, 0);
  const isLast = at >= items.length - 1;
  return (
    <Panel
      kind="steps"
      title={title}
      isBare
      aside={
        <span className="panel-aside">
          {at < items.length ? `${at + 1} / ${items.length}` : "完成"}
        </span>
      }
    >
      <ol className="steps">
        {items.map((step, place) =>
          place === at ? (
            <li key={place} className="panel-card step is-open" aria-current="step">
              <span className="step-number">{place + 1}</span>
              <div className="step-body">
                <h4>{step.title}</h4>
                {step.text && <p>{step.text}</p>}
                <div className="step-keys">
                  {step.seconds && <StepTimer id={`${id}/${place}`} seconds={step.seconds} />}
                  <button type="button" className="button button-key" onClick={() => setAt(at + 1)}>
                    {isLast ? "完成" : "下一步"}
                  </button>
                </div>
              </div>
            </li>
          ) : (
            <li key={place} className={place < at ? "step is-done" : "step"}>
              <button type="button" onClick={() => setAt(place)}>
                <span className="step-number">
                  {place < at ? <Icon name="check" size={15} /> : place + 1}
                </span>
                <span>{step.title}</span>
              </button>
            </li>
          ),
        )}
      </ol>
    </Panel>
  );
}

function StepTimer({ id, seconds }: { id: string; seconds: number }) {
  const { clock, isOver, isRunning, toggle, reset } = useTimer(id, seconds);
  const label = isOver ? "重新計時" : isRunning ? "暫停計時" : "開始計時";
  return (
    <button
      type="button"
      className="button step-timer"
      aria-label={`${label}，${clock}`}
      onClick={isOver ? reset : toggle}
    >
      <Icon name={isOver ? "retry" : isRunning ? "pause" : "play"} size={15} />
      {isOver ? "時間到" : clock}
    </button>
  );
}

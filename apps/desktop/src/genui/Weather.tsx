import { Icon, type IconName } from "../ui/Icon";
import { Panel } from "./Panel";
import type { ComponentOf, Sky } from "./types";

const SKIES: Record<Sky, { icon: IconName; word: string }> = {
  sun: { icon: "sun", word: "晴" },
  partly: { icon: "partly", word: "晴時多雲" },
  cloud: { icon: "cloud", word: "多雲" },
  rain: { icon: "rain", word: "雨" },
  storm: { icon: "storm", word: "雷雨" },
  snow: { icon: "snow", word: "雪" },
  fog: { icon: "fog", word: "霧" },
};

/** Below, between and above these the colours are pure. */
const [COLD, MILD, HOT] = [2, 17, 33];

/** Colour here is a measure: the same degrees have the same colour in every reply. */
const shadeOf = (degrees: number) => {
  const [from, to, part] =
    degrees < MILD
      ? ["--cold", "--mild", (degrees - COLD) / (MILD - COLD)]
      : ["--mild", "--hot", (degrees - MILD) / (HOT - MILD)];
  const share = Math.round(Math.min(1, Math.max(0, part)) * 100);
  return `color-mix(in oklab, var(${to}) ${share}%, var(${from}))`;
};

export function Weather({ place, now, sky, text, days }: ComponentOf<"weather">) {
  const low = Math.min(...days.map((day) => day.low));
  const span = Math.max(...days.map((day) => day.high)) - low || 1;
  const at = (degrees: number) => `${((degrees - low) / span) * 100}%`;
  const hasRain = days.some(({ rain }) => rain !== undefined);
  return (
    <Panel kind="weather" title={place}>
      {now !== undefined && (
        <div className="weather-now">
          <p className="weather-degrees">{`${Math.round(now)}°`}</p>
          <div>
            <p className="weather-word">{SKIES[sky].word}</p>
            {text && <p className="weather-text">{text}</p>}
          </div>
          <Icon name={SKIES[sky].icon} size={52} />
        </div>
      )}
      {now === undefined && text && <p className="weather-text">{text}</p>}
      {days.length > 0 && (
        <ul className={hasRain ? "weather-days has-rain" : "weather-days"}>
          {days.map((day, row) => (
            <li key={row}>
              <span className="weather-day">{day.label}</span>
              <Icon name={SKIES[day.sky].icon} size={20} />
              <span className="visually-hidden">{SKIES[day.sky].word}</span>
              {hasRain && (
                <span className="weather-rain">
                  {day.rain !== undefined && (
                    <>
                      <span className="visually-hidden">降雨機率 </span>
                      {`${day.rain}%`}
                    </>
                  )}
                </span>
              )}
              <span className="weather-low">{`${Math.round(day.low)}°`}</span>
              <span className="weather-track" aria-hidden="true">
                <span
                  style={{
                    left: at(day.low),
                    right: `calc(100% - ${at(day.high)})`,
                    background: `linear-gradient(to right in oklab, ${shadeOf(day.low)}, ${shadeOf(day.high)})`,
                  }}
                />
              </span>
              <span className="weather-high">{`${Math.round(day.high)}°`}</span>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

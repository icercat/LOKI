import { useState } from "react";
import type { Acting } from "./Actions";
import { Icon } from "../ui/Icon";
import { useNear } from "../ui/useNear";
import { Panel } from "./Panel";
import { usePictures } from "./pictures";
import type { ComponentOf, Offer } from "./types";

/** Things to choose between, side by side. */
export function Compare({ title, items, isLive, onSend }: ComponentOf<"compare"> & Acting) {
  const [chosen, setChosen] = useState<number | null>(null);
  const sources = items.flatMap(({ src }) => (src ? [src] : []));
  const { node, isNear } = useNear();
  const loaded = usePictures(isNear ? sources : []);
  // All with a picture or none: otherwise the names do not line up.
  const hasPictures = sources.length === items.length && !loaded.includes(false);
  const choose = async (at: number) => {
    setChosen(at);
    if (!(await onSend(`選「${items[at]?.name}」`))) setChosen(null);
  };
  return (
    <Panel kind="compare" title={title} isBare>
      <div ref={node} />
      <ul className="offers">
        {items.map((item, at) => (
          <li key={at} className={item.pick ? "panel-card offer is-pick" : "panel-card offer"}>
            {hasPictures && (
              <div className="offer-picture">
                {loaded[at] && <img src={loaded[at].url} alt="" />}
              </div>
            )}
            <OfferText {...item} />
            <button
              type="button"
              className={item.pick ? "button button-key" : "button"}
              disabled={!isLive || chosen !== null}
              onClick={() => void choose(at)}
            >
              {chosen === at ? "已選" : "選這個"}
            </button>
          </li>
        ))}
      </ul>
    </Panel>
  );
}

function OfferText({ name, price, text, good, bad, pick }: Offer) {
  return (
    <div className="offer-text">
      <div className="offer-head">
        <h4>{name}</h4>
        {pick && <span className="offer-pick">推薦</span>}
      </div>
      {price && <p className="offer-price">{price}</p>}
      {text && <p className="offer-note">{text}</p>}
      {good.length + bad.length > 0 && (
        <ul className="offer-points">
          {good.map((point) => (
            <li key={point}>
              <Icon name="check" size={15} />
              <span className="visually-hidden">優點：</span>
              {point}
            </li>
          ))}
          {bad.map((point) => (
            <li key={point} className="is-bad">
              <Icon name="minus" size={15} />
              <span className="visually-hidden">缺點：</span>
              {point}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

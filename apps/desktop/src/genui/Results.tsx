import { useFocusAfter } from "../ui/useFocusAfter";
import { useNear } from "../ui/useNear";
import { useKept } from "./kept";
import { Part } from "./Part";
import { usePictures } from "./pictures";
import type { ComponentOf, Found } from "./types";

/** More than these are a list to search, not an answer. */
const FIRST = 5;

/** The site as the address has it: a model could name another one. */
const siteOf = (url: string) => new URL(url).hostname.replace(/^www\./, "");

/** What was found, each to be recognised at a glance and opened. */
export function Results({ title, items, id }: ComponentOf<"results"> & { id: string }) {
  const [isWhole, setWhole] = useKept(`${id}/whole`, false);
  const firstNew = useFocusAfter<HTMLLIElement>(isWhole);
  const { node, isNear } = useNear();
  const shown = isWhole ? items : items.slice(0, FIRST);
  const sources = shown.flatMap(({ src }) => (src ? [src] : []));
  const loaded = usePictures(isNear ? sources : []);
  const pictureOf = ({ src }: Found) => (src ? loaded[sources.indexOf(src)] : undefined);
  const rest = items.length - shown.length;
  return (
    <Part kind="results" title={title}>
      <div ref={node} />
      <ol className="results">
        {shown.map((item, at) => {
          const picture = pictureOf(item);
          const from = [item.url ? siteOf(item.url) : item.source, item.date].filter(Boolean);
          return (
            <li
              key={at}
              className="result"
              ref={at === FIRST ? firstNew : undefined}
              tabIndex={at === FIRST ? -1 : undefined}
            >
              <div>
                {from.length > 0 && <p className="result-from">{from.join("，")}</p>}
                <h4>
                  {item.url ? (
                    <a href={item.url} target="_blank" rel="noreferrer">
                      {item.title}
                    </a>
                  ) : (
                    item.title
                  )}
                </h4>
                {item.text && <p className="result-text">{item.text}</p>}
              </div>
              {picture && <img className="result-picture" src={picture.url} alt="" />}
            </li>
          );
        })}
      </ol>
      {rest > 0 && (
        <button type="button" className="button results-more" onClick={() => setWhole(true)}>
          {`再看 ${rest} 筆`}
        </button>
      )}
    </Part>
  );
}

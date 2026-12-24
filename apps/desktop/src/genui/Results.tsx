import { useFocusAfter } from "../ui/useFocusAfter";
import { Glint } from "../ui/Glint";
import { Icon } from "../ui/Icon";
import { useNear } from "../ui/useNear";
import { useKept } from "./kept";
import { Part } from "./Part";
import { type Loaded, usePictures } from "./pictures";
import type { ComponentOf, Found } from "./types";

/** More than these are a list to search, not an answer. */
const FIRST = 5;

/** The site as the address has it: a model could name another one. */
const siteOf = (url: string) => new URL(url).hostname.replace(/^www\./, "");

/** The host has it only for sites that the user let Loki read. */
const iconOf = ({ url }: Found) => (url ? `icon:${siteOf(url)}` : undefined);

/** What was found, each to be recognised at a glance and opened. */
export function Results({ title, items, id }: ComponentOf<"results"> & { id: string }) {
  const [isWhole, setWhole] = useKept(`${id}/whole`, false);
  const firstNew = useFocusAfter<HTMLLIElement>(isWhole);
  const { node, isNear } = useNear<HTMLOListElement>();
  const shown = isWhole ? items : items.slice(0, FIRST);
  // Pictures first: they are what is waited for.
  const sources = [...shown.map(({ src }) => src), ...shown.map(iconOf)].filter(
    (src) => src !== undefined,
  );
  const loaded = usePictures(isNear ? sources : []);
  const find = (src?: string): Loaded =>
    src ? (isNear ? (loaded[sources.indexOf(src)] ?? null) : null) : false;
  const rest = items.length - shown.length;
  return (
    <Part kind="results" title={title}>
      <ol ref={node} className="results">
        {shown.map((item, at) => {
          const picture = find(item.src);
          const from = [item.url ? siteOf(item.url) : item.source, item.date].filter(Boolean);
          return (
            <li
              key={at}
              className="result"
              ref={at === FIRST ? firstNew : undefined}
              tabIndex={at === FIRST ? -1 : undefined}
            >
              <div>
                {from.length > 0 && (
                  <p className="result-from">
                    <Source icon={find(iconOf(item))} isSite={item.url !== undefined} />
                    {from.join("，")}
                  </p>
                )}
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
              {picture !== false && (
                <div className="result-picture">
                  {picture ? <img src={picture.url} alt="" /> : <Glint />}
                </div>
              )}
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

function Source({ icon, isSite }: { icon: Loaded; isSite: boolean }) {
  return (
    <span className="result-icon">
      {icon ? <img src={icon.url} alt="" /> : <Icon name={isSite ? "web" : "file"} size={16} />}
    </span>
  );
}

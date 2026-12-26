import { useEffect, useRef, useState } from "react";
import { clock } from "../../lib/format";
import type { TurnView } from "../../protocol/TurnView";
import { archiveHost, BOUND, pictureFor } from "../../state/remarks";
import { useLoki } from "../../state/store";
import { Dialog } from "../../ui/Dialog";

/** Off-screen rows keep no image data. The attachment lives on its original Client. */
export function RemarkPicture({ turn }: { turn: TurnView }) {
  const session = useLoki((state) => state.session);
  const host = session ? archiveHost(session) : null;
  const root = useRef<HTMLDivElement>(null);
  const [active, setActive] = useState(false);
  const [large, setLarge] = useState(false);
  const [photo, setPhoto] = useState<Awaited<ReturnType<typeof pictureFor>>>();
  const [problem, setProblem] = useState(false);

  useEffect(() => {
    if (!root.current || typeof IntersectionObserver === "undefined") {
      setActive(true);
      return;
    }
    const observer = new IntersectionObserver(([row]) => setActive(!!row?.isIntersecting), { rootMargin: "500px" });
    observer.observe(root.current);
    return () => observer.disconnect();
  }, []);

  const visible = active || large;
  useEffect(() => {
    setPhoto(undefined);
    if (host === null || !visible) return;
    let sequence = 0;
    const load = () => {
      const ticket = ++sequence;
      setProblem(false);
      void pictureFor(host, turn.conversation_id, turn.id)
        .then((result) => { if (ticket === sequence) setPhoto(result); })
        .catch(() => { if (ticket === sequence) setProblem(true); });
    };
    const ready = (e: Event) => { if ((e as CustomEvent).detail === turn.id) load(); };
    window.addEventListener(BOUND, ready);
    load();
    return () => { sequence++; window.removeEventListener(BOUND, ready); };
  }, [host, turn.conversation_id, turn.id, visible]);

  return (
    <div className="remark-attachment" ref={root}>
      <time className="said-at">主動搭話 · {clock(turn.created_at)}{photo?.score != null && ` · ${photo.score} / 10 分 · 門檻 ${photo.threshold ?? "未知"}`}</time>
      {problem ? <span>無法讀取本機截圖</span> : photo === null ? <span>截圖保留在原本的電腦上</span> : photo?.jpeg === "" ? <span>截圖已依 1 GiB 容量上限清理</span> : (
        <button type="button" disabled={!photo} className="remark-photo" aria-label="放大當時的截圖" onClick={() => setLarge(true)}>
          {photo && <img alt="主動搭話時的截圖" src={photo.jpeg} />}
        </button>
      )}
      {large && photo?.jpeg && (
        <Dialog label="主動搭話時的截圖" className="remark-dialog" onClose={() => setLarge(false)}>
          <button type="button" className="button button-small" onClick={() => setLarge(false)}>關閉</button>
          <img src={photo.jpeg} alt="當時的完整截圖" />
        </Dialog>
      )}
    </div>
  );
}

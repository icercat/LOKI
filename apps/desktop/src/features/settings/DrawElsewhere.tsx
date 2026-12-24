import type { ReactNode } from "react";
import { CopyButton } from "../../ui/CopyButton";
import { Icon } from "../../ui/Icon";

interface Props {
  title: ReactNode;
  prompt: string;
  isBusy: boolean;
  onPick(picture: File): void;
}

/** The prompt for another image tool, and the way back with its picture. */
export function DrawElsewhere({ title, prompt, isBusy, onPick }: Props) {
  return (
    <div className="token">
      <p className="setting-name">{title}</p>
      <p className="setting-note">把提示詞貼到圖片產生工具，再匯入產生的圖</p>
      <pre className="prompt data">{prompt}</pre>
      <div className="settings-actions">
        <CopyButton label="複製提示詞" text={prompt} />
        <label className="button button-small file" aria-disabled={isBusy}>
          <Icon name="picture" size={15} />
          匯入圖片
          <input
            type="file"
            className="visually-hidden"
            accept="image/png,image/jpeg,image/webp"
            disabled={isBusy}
            onChange={(event) => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (file) onPick(file);
            }}
          />
        </label>
      </div>
    </div>
  );
}

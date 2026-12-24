import { CodexLogin } from "./CodexLogin";
import type { CodexLink } from "./useCodex";

/** What it means to let ChatGPT listen, whatever model does the thinking. */
export function CodexHearing({ link }: { link: CodexLink }) {
  return (
    <>
      <p className="setting-note">
        錄音會傳給 OpenAI，聊天用的模型不受影響。這不是 OpenAI 公開提供的連線方式，可能會突然失效
      </p>
      <CodexLogin link={link} />
    </>
  );
}

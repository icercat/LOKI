import { useTheme } from "../../lib/theme";
import { moveWelcome } from "../../state/welcome";
import { useAct } from "./acting";
import { Sheet } from "./Sheet";

export function Meet() {
  const name = useTheme((state) => state.theme.name);
  useAct("happy");
  return (
    <Sheet
      title={`嗨，我是 ${name}`}
      lead="我住在你的電腦裡，陪你聊天、查資料，也幫你動手做事"
      next={{ label: "開始", run: () => void moveWelcome(1) }}
    />
  );
}

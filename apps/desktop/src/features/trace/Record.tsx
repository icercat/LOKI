import { useState } from "react";
import { findStep } from "../../lib/phases";
import { lastRequest } from "../../lib/requests";
import { useTheme } from "../../lib/theme";
import type { TraceStep } from "../../protocol/TraceStep";
import { CopyButton } from "../../ui/CopyButton";
import { Segments } from "../../ui/Segments";

type Tab = "prompt" | "response" | "reasoning";

const TABS: readonly { value: Tab; label: string }[] = [
  { value: "prompt", label: "提示" },
  { value: "response", label: "回應" },
  { value: "reasoning", label: "思考" },
];

const ROLES: { [role: string]: string } = { system: "系統", user: "你", tool: "工具" };

interface WireMessage {
  role: string;
  content: string;
  tool_calls?: { function: { name: string; arguments: string } }[];
}

/** What went to the model and what came back, word for word. */
export function Record({ steps }: { steps: readonly TraceStep[] }) {
  const [tab, setTab] = useState<Tab>("prompt");
  // The last request holds what the earlier ones led to.
  const request = lastRequest(steps);
  if (!request) return null;

  const done = findStep(steps, "completed")?.detail;
  const failed = findStep(steps, "failed")?.detail;
  const reasoning =
    done?.reasoning || failed?.reasoning || findStep(steps, "cancelled")?.detail.reasoning;
  const tabs = TABS.filter(({ value }) => value !== "reasoning" || reasoning);

  return (
    <>
      <Segments role="tabs" label="紀錄" options={tabs} value={tab} onChange={(next: Tab) => setTab(next)} />
      <div className="record">
        {tab === "prompt" && <Prompt body={request} />}
        {tab === "response" && (
          <p className="record-text data">
            {done
              ? JSON.stringify(
                  { finish: done.finish, usage: done.usage, reply: done.reply },
                  null,
                  2,
                )
              : (failed?.response ?? failed?.error.detail ?? "沒有完整的回應")}
          </p>
        )}
        {tab === "reasoning" && <p className="record-text">{reasoning}</p>}
      </div>
    </>
  );
}

function Prompt({ body }: { body: unknown }) {
  const name = useTheme((state) => state.theme.name);
  const { messages = [], ...rest } = body as { messages?: WireMessage[] };
  const settings = Object.entries(rest).filter(([, value]) => typeof value !== "object");
  return (
    <>
      <ol>
        {messages.map((message, index) => (
          // The recorded prompt never changes, so its order is its identity.
          <li key={index} className="record-message">
            <p className="record-role">{message.role === "assistant" ? name : (ROLES[message.role] ?? message.role)}</p>
            {message.content && <p className="record-text">{message.content}</p>}
            {message.tool_calls?.map(({ function: call }, place) => (
              <p key={place} className="record-text data">
                {call.name}({call.arguments})
              </p>
            ))}
          </li>
        ))}
      </ol>
      <div className="record-foot">
        <span className="data">{settings.map(([key, value]) => `${key} ${value}`).join("　")}</span>
        <CopyButton label="複製 JSON" text={JSON.stringify(body, null, 2)} />
      </div>
    </>
  );
}

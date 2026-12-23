import { type Acting, Checklist, Choices, Form } from "./Actions";
import { Chart } from "./Chart";
import { Card, Stats, Table, Timeline } from "./Static";
import { Timer } from "./Timer";
import type { Component } from "./types";

function One({ component, ...acting }: { component: Component } & Acting) {
  switch (component.type) {
    case "stats":
      return <Stats {...component} />;
    case "table":
      return <Table {...component} />;
    case "chart":
      return <Chart {...component} />;
    case "card":
      return <Card {...component} />;
    case "timeline":
      return <Timeline {...component} />;
    case "checklist":
      return <Checklist {...component} {...acting} />;
    case "choices":
      return <Choices {...component} {...acting} />;
    case "form":
      return <Form {...component} {...acting} />;
    case "timer":
      return <Timer {...component} isLive={acting.isLive} />;
  }
}

interface Props extends Acting {
  components: Component[];
  /** More of the block is still on its way. */
  isOpen: boolean;
}

/** One `ui` block of a reply. */
export function Components({ components, isOpen, ...acting }: Props) {
  if (!components.length) {
    return <p className="parts-note">{isOpen ? "正在整理版面" : "這部分內容無法顯示"}</p>;
  }
  return (
    <div className="parts">
      {components.map((component, place) => (
        <One key={place} component={component} {...acting} />
      ))}
    </div>
  );
}

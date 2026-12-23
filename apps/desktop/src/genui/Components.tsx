import { Component as Boundary, type ReactNode } from "react";
import { type Acting, Checklist, Choices, Form } from "./Actions";
import { Chart } from "./Chart";
import { Card, Stats, Table, Timeline } from "./Static";
import { Timer } from "./Timer";
import type { Component } from "./types";

const UNREADABLE = <p className="parts-note">這部分內容無法顯示</p>;

/** One component that fails must not take the window with it. */
class Fence extends Boundary<{ children: ReactNode }, { hasFailed: boolean }> {
  override state = { hasFailed: false };
  static getDerivedStateFromError = () => ({ hasFailed: true });
  override render() {
    return this.state.hasFailed ? UNREADABLE : this.props.children;
  }
}

function One({ component, id, ...acting }: { component: Component; id: string } & Acting) {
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
      return <Timer {...component} id={id} isLive={acting.isLive} />;
  }
}

interface Props extends Acting {
  /** Names this block among all replies. */
  id: string;
  components: Component[];
  /** More of the block is still on its way. */
  isOpen: boolean;
}

/** One `ui` block of a reply. */
export function Components({ components, isOpen, id, ...acting }: Props) {
  if (!components.length) {
    return isOpen ? <p className="parts-note">正在整理版面</p> : UNREADABLE;
  }
  return (
    <div className="parts">
      {components.map((component, place) => (
        <Fence key={place}>
          <One component={component} id={`${id}/${place}`} {...acting} />
        </Fence>
      ))}
    </div>
  );
}

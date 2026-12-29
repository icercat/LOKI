import { Component as Boundary, type ReactNode } from "react";
import { type Acting, Checklist, Choices, Form } from "./Actions";
import { Calendar } from "./Calendar";
import { Chart } from "./Chart";
import { Colors } from "./Colors";
import { Compare } from "./Compare";
import { Draft } from "./Draft";
import { Photos } from "./Photos";
import { Progress } from "./Progress";
import { Quiz } from "./Quiz";
import { Results } from "./Results";
import { Route } from "./Route";
import { Card, Stats, Table, Timeline } from "./Static";
import { Steps } from "./Steps";
import { Timer } from "./Timer";
import type { Component } from "./types";
import { Weather } from "./Weather";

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
      return <Form {...component} id={id} {...acting} />;
    case "timer":
      return <Timer {...component} id={id} isLive={acting.isLive} />;
    case "photos":
      return <Photos {...component} id={id} />;
    case "compare":
      return <Compare {...component} {...acting} />;
    case "results":
      return <Results {...component} id={id} />;
    case "steps":
      return <Steps {...component} id={id} />;
    case "draft":
      return <Draft {...component} id={id} {...acting} />;
    case "weather":
      return <Weather {...component} />;
    case "progress":
      return <Progress {...component} />;
    case "route":
      return <Route {...component} />;
    case "calendar":
      return <Calendar {...component} {...acting} />;
    case "quiz":
      return <Quiz {...component} id={id} />;
    case "colors":
      return <Colors {...component} />;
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
    return isOpen ? <p className="parts-note shimmer">正在整理版面</p> : UNREADABLE;
  }
  return (
    <div className="parts">
      {components.map((component, place) => (
        <Fence key={`${id}/${place}`}>
          <One component={component} id={`${id}/${place}`} {...acting} />
        </Fence>
      ))}
    </div>
  );
}

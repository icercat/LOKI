import {
  Add01Icon,
  Alert02Icon,
  ArrowDown02Icon,
  ArrowDownRight01Icon,
  ArrowRight02Icon,
  ArrowUp02Icon,
  ArrowUpRight01Icon,
  BrainIcon,
  Cancel01Icon,
  ChartGanttIcon,
  Clock01Icon,
  CommandIcon,
  ComputerIcon,
  ComputerTerminal01Icon,
  Copy01Icon,
  CpuIcon,
  Delete02Icon,
  File02Icon,
  Folder01Icon,
  Globe02Icon,
  ImageUpload01Icon,
  LinkSquare02Icon,
  Mic01Icon,
  PaintBoardIcon,
  PauseIcon,
  PencilEdit02Icon,
  PlayIcon,
  RefreshIcon,
  Search01Icon,
  Settings01Icon,
  Shield01Icon,
  SmileIcon,
  Tick02Icon,
  ViewIcon,
  VolumeHighIcon,
  Wrench01Icon,
} from "@hugeicons/core-free-icons";
import { HugeiconsIcon } from "@hugeicons/react";

const ICONS = {
  add: Add01Icon,
  alert: Alert02Icon,
  character: SmileIcon,
  check: Tick02Icon,
  clock: Clock01Icon,
  close: Cancel01Icon,
  compose: PencilEdit02Icon,
  copy: Copy01Icon,
  delete: Delete02Icon,
  devices: ComputerIcon,
  down: ArrowDown02Icon,
  expand: LinkSquare02Icon,
  eye: ViewIcon,
  fall: ArrowDownRight01Icon,
  file: File02Icon,
  flat: ArrowRight02Icon,
  folder: Folder01Icon,
  keys: CommandIcon,
  memory: BrainIcon,
  mic: Mic01Icon,
  model: CpuIcon,
  pause: PauseIcon,
  picture: ImageUpload01Icon,
  play: PlayIcon,
  retry: RefreshIcon,
  rise: ArrowUpRight01Icon,
  search: Search01Icon,
  settings: Settings01Icon,
  shield: Shield01Icon,
  terminal: ComputerTerminal01Icon,
  theme: PaintBoardIcon,
  tool: Wrench01Icon,
  trace: ChartGanttIcon,
  up: ArrowUp02Icon,
  voice: VolumeHighIcon,
  web: Globe02Icon,
};

export type IconName = keyof typeof ICONS;

interface Props {
  name: IconName;
  size?: number;
}

/** One thin stroke throughout; only the smallest are drawn a little firmer. */
export function Icon({ name, size = 18 }: Props) {
  const strokeWidth = size < 16 ? 1.75 : 1.5;
  return (
    <HugeiconsIcon icon={ICONS[name]} size={size} strokeWidth={strokeWidth} aria-hidden="true" />
  );
}

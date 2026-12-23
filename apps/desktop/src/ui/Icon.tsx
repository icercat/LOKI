import {
  Add01Icon,
  ArrowDown02Icon,
  ArrowUp02Icon,
  ArrowUpRight01Icon,
  ArrowDownRight01Icon,
  ArrowRight02Icon,
  KeyboardIcon,
  ArrowExpandIcon,
  PauseIcon,
  PlayIcon,
  Brain02Icon,
  Cancel01Icon,
  Clock01Icon,
  ComputerPhoneSyncIcon,
  Copy01Icon,
  CpuIcon,
  Delete02Icon,
  File02Icon,
  Folder01Icon,
  Globe02Icon,
  ImageUpload01Icon,
  PaintBoardIcon,
  PencilEdit02Icon,
  RefreshIcon,
  Route01Icon,
  Search01Icon,
  Settings01Icon,
  SmileIcon,
  Tick02Icon,
  ViewIcon,
  VolumeHighIcon,
  Wrench01Icon,
} from "@hugeicons/core-free-icons";
import { HugeiconsIcon } from "@hugeicons/react";

const ICONS = {
  add: Add01Icon,
  character: SmileIcon,
  check: Tick02Icon,
  clock: Clock01Icon,
  close: Cancel01Icon,
  compose: PencilEdit02Icon,
  copy: Copy01Icon,
  delete: Delete02Icon,
  devices: ComputerPhoneSyncIcon,
  down: ArrowDown02Icon,
  expand: ArrowExpandIcon,
  fall: ArrowDownRight01Icon,
  flat: ArrowRight02Icon,
  keys: KeyboardIcon,
  pause: PauseIcon,
  play: PlayIcon,
  rise: ArrowUpRight01Icon,
  eye: ViewIcon,
  file: File02Icon,
  folder: Folder01Icon,
  memory: Brain02Icon,
  model: CpuIcon,
  picture: ImageUpload01Icon,
  retry: RefreshIcon,
  search: Search01Icon,
  settings: Settings01Icon,
  theme: PaintBoardIcon,
  tool: Wrench01Icon,
  trace: Route01Icon,
  up: ArrowUp02Icon,
  voice: VolumeHighIcon,
  web: Globe02Icon,
};

export type IconName = keyof typeof ICONS;

interface Props {
  name: IconName;
  size?: number;
}

/** Thinner strokes at larger sizes, so every icon looks equally heavy. */
export function Icon({ name, size = 18 }: Props) {
  const strokeWidth = size <= 16 ? 1.8 : 1.6;
  return (
    <HugeiconsIcon icon={ICONS[name]} size={size} strokeWidth={strokeWidth} aria-hidden="true" />
  );
}

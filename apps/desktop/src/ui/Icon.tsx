import {
  Add01Icon,
  ArrowDown02Icon,
  ArrowUp02Icon,
  Cancel01Icon,
  Delete02Icon,
  PencilEdit02Icon,
  Settings01Icon,
} from "@hugeicons/core-free-icons";
import { HugeiconsIcon } from "@hugeicons/react";

const ICONS = {
  add: Add01Icon,
  close: Cancel01Icon,
  compose: PencilEdit02Icon,
  delete: Delete02Icon,
  down: ArrowDown02Icon,
  settings: Settings01Icon,
  up: ArrowUp02Icon,
};

interface Props {
  name: keyof typeof ICONS;
  size?: number;
}

export function Icon({ name, size = 18 }: Props) {
  return <HugeiconsIcon icon={ICONS[name]} size={size} strokeWidth={1.75} aria-hidden="true" />;
}

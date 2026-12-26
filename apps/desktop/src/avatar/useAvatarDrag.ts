import { getCurrentWindow } from "@tauri-apps/api/window";
import { useRef, useState, type MouseEvent, type PointerEvent } from "react";
import { dragAvatar, haltAvatar } from "../lib/platform";

interface Press {
  id: number;
  x: number;
  y: number;
  screenX: number;
  screenY: number;
}

/** Drags the character. Two clicks open it, or one press of a key. */
export function useAvatarDrag(open: () => void, bounded = true) {
  const [held, setHeld] = useState(false);
  const press = useRef<Press | null>(null);
  const moved = useRef(false);
  const pending = useRef(false);
  const again = useRef(false);

  // At most one window move in flight. Read the current cursor on the host
  // so a backlog of pointer events cannot pull the window back.
  const move = async (down: Press) => {
    if (pending.current) {
      again.current = true;
      return;
    }
    pending.current = true;
    try {
      do {
        again.current = false;
        await dragAvatar(down.x, down.y);
      } while (again.current && press.current === down);
    } catch {
      // The native drag loop bypasses the work-area limits.
      if (!bounded && press.current === down) {
        await getCurrentWindow().startDragging().catch(console.error);
      }
    } finally {
      pending.current = false;
    }
  };

  const end = (event: PointerEvent) => {
    if (press.current?.id !== event.pointerId) return;
    press.current = null;
    setHeld(false);
  };

  return {
    held,
    handlers: {
      onPointerDown(event: PointerEvent<HTMLButtonElement>) {
        if (event.button !== 0 || !event.isPrimary) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        moved.current = false;
        setHeld(true);
        void haltAvatar().catch(console.error);
        press.current = {
          id: event.pointerId, x: event.clientX, y: event.clientY,
          screenX: event.screenX, screenY: event.screenY,
        };
      },
      onPointerMove(event: PointerEvent) {
        const down = press.current;
        if (!down || down.id !== event.pointerId) return;
        if (!(event.buttons & 1)) return end(event);
        if (!moved.current && Math.hypot(event.screenX - down.screenX, event.screenY - down.screenY) < 4) return;
        moved.current = true;
        void move(down);
      },
      onPointerUp: end,
      onPointerCancel: end,
      onLostPointerCapture: end,
      onDragStart: (event: React.DragEvent) => event.preventDefault(),
      onClick(event: MouseEvent) {
        const isKey = event.detail === 0;
        if (isKey || (event.detail === 2 && !moved.current)) open();
        moved.current = false;
      },
    },
  };
}

import { type ReactNode, useEffect, useRef } from "react";

interface Props {
  className?: string;
  label: string;
  onClose(): void;
  children: ReactNode;
}

/** The browser's own modal: focus stays inside and returns on close. */
export function Dialog({ className = "", label, onClose, children }: Props) {
  const ref = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = ref.current;
    dialog?.showModal();
    return () => dialog?.close();
  }, []);

  return (
    <dialog
      ref={ref}
      className={`dialog ${className}`}
      aria-label={label}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onPointerDown={(event) => {
        if (event.target === ref.current) onClose();
      }}
    >
      {children}
    </dialog>
  );
}

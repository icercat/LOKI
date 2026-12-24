import { useId } from "react";

interface Props {
  name: string;
  note: string;
  isOn: boolean;
  isDisabled: boolean;
  onToggle(): void;
}

export function SwitchRow({ name, note, isOn, isDisabled, onToggle }: Props) {
  const id = useId();
  return (
    <div className="setting-row">
      <div>
        <p className="setting-name" id={id}>
          {name}
        </p>
        <p className="setting-note">{note}</p>
      </div>
      <button
        type="button"
        className="switch"
        role="switch"
        aria-checked={isOn}
        aria-labelledby={id}
        disabled={isDisabled}
        onClick={onToggle}
      />
    </div>
  );
}

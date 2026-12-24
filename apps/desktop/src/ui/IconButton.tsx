import { Icon, type IconName } from "./Icon";

interface Props {
  icon: IconName;
  label: string;
  onClick(): void;
  className?: string;
  isDisabled?: boolean;
}

/** A button that shows only an icon; the label is its name and its tooltip. */
export function IconButton({ icon, label, onClick, className = "icon-button", isDisabled }: Props) {
  return (
    <button
      type="button"
      className={className}
      aria-label={label}
      title={label}
      disabled={isDisabled}
      onClick={onClick}
    >
      <Icon name={icon} size={17} />
    </button>
  );
}

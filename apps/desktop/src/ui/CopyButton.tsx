import { useEffect, useState } from "react";

const SHOWN_MS = 1_500;

interface Props {
  text: string;
  label: string;
  className?: string;
}

export function CopyButton({ text, label, className = "button button-small" }: Props) {
  const [copied, setCopied] = useState<boolean | null>(null);

  useEffect(() => {
    if (copied === null) return;
    const timer = setTimeout(() => setCopied(null), SHOWN_MS);
    return () => clearTimeout(timer);
  }, [copied]);

  const copy = () =>
    navigator.clipboard.writeText(text).then(
      () => setCopied(true),
      () => setCopied(false),
    );

  return (
    <button type="button" className={className} onClick={copy} aria-live="polite">
      {copied === null ? label : copied ? "已複製" : "無法複製"}
    </button>
  );
}

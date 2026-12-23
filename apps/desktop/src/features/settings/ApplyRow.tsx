interface Props {
  isReady: boolean;
  isApplying: boolean;
  problem: string | null;
}

export function ApplyRow({ isReady, isApplying, problem }: Props) {
  return (
    <div className="settings-actions">
      <button type="submit" className="button button-key" disabled={!isReady || isApplying}>
        {isApplying ? "套用中…" : "套用"}
      </button>
      {problem && (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      )}
    </div>
  );
}
